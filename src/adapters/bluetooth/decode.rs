use super::sensors::*;
use crate::model::Capability;
use ccm::{
    Ccm, KeyInit,
    aead::AeadInOut,
    consts::{U4, U13},
};
use serde_json::{Map, Value, json};
use std::collections::HashMap;

/// The parts of an advertisement that carry readings: by service UUID and by the maker's company id. Some formats are
/// known only by the device's name.
#[derive(Clone, Default)]
pub(super) struct Advert {
    pub name: String,
    pub service: HashMap<u16, Vec<u8>>,
    pub maker: HashMap<u16, Vec<u8>>,
}

pub(super) const BTHOME: u16 = 0xfcd2;
const ENVIRONMENT: u16 = 0x181a;
type Read = fn(mac: [u8; 6], heard: &Advert, key: Option<&str>) -> Option<Reading>;
/// Every format the hub understands, by the id of what carries it. The id is stored with a device.
pub(super) const FORMATS: &[(u16, Read)] = &[
    (BTHOME, |mac, heard, key| bthome(mac, heard.service.get(&BTHOME)?, key)),
    (ENVIRONMENT, |_, heard, _| xiaomi(heard.service.get(&ENVIRONMENT)?)),
    (RUUVI, |_, heard, _| ruuvi(heard.maker.get(&RUUVI)?)),
    (SWITCHBOT, |_, heard, _| switchbot(heard)),
    (AIRTHINGS, |_, heard, _| airthings(heard.maker.get(&AIRTHINGS)?)),
    (VICTRON, |_, heard, key| victron(heard.maker.get(&VICTRON)?, key)),
    (EDDYSTONE, |_, heard, _| eddystone(heard.service.get(&EDDYSTONE)?)),
    (COMBUSTION, |_, heard, _| combustion(heard.maker.get(&COMBUSTION)?)),
    (TELTONIKA, |_, heard, _| eye(heard.maker.get(&TELTONIKA)?)),
    (ELA, |_, heard, _| ela(heard)),
    (ARANET, |_, heard, _| aranet(heard.maker.get(&ARANET)?)),
    (GOVEE, |_, heard, _| govee(heard)),
    (GOVEE_DOOR, |_, heard, _| govee_door(heard.maker.get(&GOVEE_DOOR)?)),
    (INKBIRD, |_, heard, _| inkbird(heard)),
    (THERMOPRO, |_, heard, _| thermopro(heard)),
    (MOPEKA, |_, heard, _| mopeka(heard)),
];

/// A sensor that speaks in secret until its owner types the key. The key is kept in `config.bindKey`, whoever made it.
pub(super) struct Locked {
    pub format: u16,
    pub model: &'static str,
    pub kind: &'static str,
    pub label: &'static str,
    pub ask: &'static str,
}

impl Advert {
    pub fn locked(&self) -> Option<Locked> {
        if self.service.get(&BTHOME).is_some_and(|d| d.len() >= 11 && d[0] & 0xe1 == 0x41) {
            return Some(Locked {
                format: BTHOME,
                model: "BTHome v2",
                kind: "other",
                label: "BTHome bind key (32 hex digits)",
                ask: "Enter the sensor's 32-digit hexadecimal BTHome bind key.",
            });
        }
        let &(_, model, kind, ..) = victron_record(self.maker.get(&VICTRON)?)?;
        Some(Locked {
            format: VICTRON,
            model,
            kind,
            label: "Victron encryption key (32 hex digits)",
            ask: "Enter the device's current encryption key from the VictronConnect app: 32 hexadecimal digits.",
        })
    }
}

#[derive(Default)]
pub(super) struct Reading {
    pub format: u16,
    pub model: &'static str,
    /// Set by a decoder that knows what the device is; otherwise the readings tell.
    pub kind: &'static str,
    pub packet: Option<u8>,
    pub counter: Option<u32>,
    /// Speaks only when something happens: silence says nothing about it.
    pub quiet: bool,
    pub caps: Vec<Capability>,
    pub values: Map<String, Value>,
}

impl Reading {
    pub fn add(&mut self, mut cap: Capability, value: Value) {
        if self.values.contains_key(&cap.id) {
            let mut n = 2;
            while self.values.contains_key(&format!("{}_{n}", cap.id)) {
                n += 1;
            }
            cap.id = format!("{}_{n}", cap.id);
        }
        self.values.insert(cap.id.clone(), value);
        self.caps.push(cap);
    }
    pub fn number(&mut self, id: &str, unit: &str, n: f64) {
        self.add(Capability::number(id, unit), json!(n));
    }
    pub fn kind(&self) -> &'static str {
        if !self.kind.is_empty() {
            return self.kind;
        }
        for (cap, kind) in [
            ("smoke", "smoke"),
            ("gas_leak", "gas_leak"),
            ("water", "water_meter"),
            ("gas", "gas_meter"),
            ("leak", "leak"),
            ("motion", "motion"),
            ("occupancy", "motion"),
            ("contact", "contact"),
            ("lock", "lock"),
            ("power", "meter"),
            ("energy", "meter"),
            ("soil_moisture", "planter"),
            ("rain", "weather"),
            ("wind_speed", "weather"),
            ("temperature", "climate_sensor"),
            ("humidity", "climate_sensor"),
            ("on", "switch"),
        ] {
            if self.values.contains_key(cap) {
                return kind;
            }
        }
        "other"
    }
}

pub(super) fn xiaomi(data: &[u8]) -> Option<Reading> {
    let (model, temp, rh, mv, battery, packet) = match data {
        [_, _, _, _, _, _, a, b, h, p, c, d, n] => {
            ("ATC1441", i16::from_be_bytes([*a, *b]) as f64 / 10., *h as f64, u16::from_be_bytes([*c, *d]), p, n)
        }
        [_, _, _, _, _, _, a, b, c, d, e, f, p, n, _] => {
            ("pvvx", i16::from_le_bytes([*a, *b]) as f64 / 100., u16::from_le_bytes([*c, *d]) as f64 / 100., u16::from_le_bytes([*e, *f]), p, n)
        }
        _ => return None,
    };
    if rh > 100. || *battery > 100 {
        return None;
    }
    let mut r = Reading { model, packet: Some(*packet), ..Default::default() };
    r.number("temperature", "°C", temp);
    r.number("humidity", "%", rh);
    r.number("battery", "%", *battery as f64);
    r.number("voltage", "V", mv as f64 / 1000.);
    Some(r)
}

// https://bthome.io/encryption/ uses the address in display order, followed by little-endian UUID and counter.
fn bthome(mac: [u8; 6], data: &[u8], key: Option<&str>) -> Option<Reading> {
    let (&info, body) = data.split_first()?;
    if info >> 5 != 2 || data.len() > 255 || (info & 1 != 0) != key.is_some() {
        return None;
    }
    let mut r = Reading { model: "BTHome v2", quiet: info & 4 != 0, ..Default::default() };
    let mut plain;
    let mut objects = if let Some(key) = key {
        let (cipher, tail) = body.split_at_checked(body.len().checked_sub(8)?)?;
        let (count, tag) = tail.split_at(4);
        let mut nonce = [0u8; 13];
        nonce[..6].copy_from_slice(&mac);
        nonce[6..9].copy_from_slice(&[0xd2, 0xfc, info]);
        nonce[9..].copy_from_slice(count);
        let aes = Ccm::<aes::Aes128, U4, U13>::new_from_slice(&hex::decode(key).ok()?).ok()?;
        plain = cipher.to_vec();
        aes.decrypt_inout_detached((&nonce).into(), &[], plain.as_mut_slice().into(), tag.try_into().ok()?).ok()?;
        r.counter = Some(u32::from_le_bytes(count.try_into().ok()?));
        plain.as_slice()
    } else {
        body
    };

    // Widths from https://bthome.io/format/. Skip unsupported objects only if their full width is known.
    while let Some((&id, rest)) = objects.split_first() {
        let len = match id {
            0 | 1 | 9 | 0x0f..=0x11 | 0x15..=0x2f | 0x3a | 0x46 | 0x57..=0x59 | 0x60 | 0x64 | 0x65 | 0x67 => 1,
            2
            | 3
            | 6..=8
            | 0x0c..=0x0e
            | 0x12..=0x14
            | 0x3c
            | 0x3d
            | 0x3f..=0x41
            | 0x43..=0x45
            | 0x47..=0x4a
            | 0x51
            | 0x52
            | 0x56
            | 0x5a
            | 0x5d..=0x5f
            | 0x61
            | 0x66
            | 0xf0 => 2,
            4 | 5 | 0x0a | 0x0b | 0x42 | 0x4b | 0xf2 => 3,
            0x3e | 0x4c..=0x50 | 0x55 | 0x5b | 0x5c | 0x62 | 0x63 | 0xf1 => 4,
            0x53 | 0x54 => 1 + *rest.first()? as usize,
            0x3b => 2 + (*rest.first()? & 31) as usize,
            _ => return None,
        };
        let (v, next) = rest.split_at_checked(len)?;
        objects = next;
        if len > 4 {
            continue;
        }
        let mut bytes = [0u8; 4];
        bytes[..len].copy_from_slice(v);
        let n = u32::from_le_bytes(bytes) as f64;
        let signed = match len {
            1 => v[0] as i8 as f64,
            2 => i16::from_le_bytes([v[0], v[1]]) as f64,
            _ => i32::from_le_bytes(bytes) as f64,
        };
        let (name, unit, value) = match id {
            0 => {
                r.packet = Some(v[0]);
                continue;
            }
            1 => ("battery", "%", n),
            2 => ("temperature", "°C", signed / 100.),
            3 => ("humidity", "%", n / 100.),
            4 => ("pressure", "hPa", n / 100.),
            5 => ("illuminance", "lx", n / 100.),
            0x0a | 0x4d => ("energy", "kWh", n / 1000.),
            0x0b => ("power", "W", n / 100.),
            0x4b | 0x4c => ("gas", "m³", n / 1000.),
            0x4f => ("water", "m³", n / 1e6),
            0x49 => ("flow", "m³/h", n / 1000.),
            0x0c => ("voltage", "V", n / 1000.),
            0x0d => ("pm25", "µg/m³", n),
            0x0e => ("pm10", "µg/m³", n),
            0x12 => ("co2", "ppm", n),
            0x13 => ("voc", "µg/m³", n),
            0x14 => ("soil_moisture", "%", n / 100.),
            0x2e => ("humidity", "%", n),
            0x2f => ("soil_moisture", "%", n),
            0x43 => ("current", "A", n / 1000.),
            0x44 => ("wind_speed", "m/s", n / 100.),
            0x45 => ("temperature", "°C", signed / 10.),
            0x46 => ("uv_index", "", n / 10.),
            0x4a => ("voltage", "V", n / 10.),
            0x57 => ("temperature", "°C", signed),
            0x58 => ("temperature", "°C", signed * 35. / 100.),
            0x5c => ("power", "W", signed / 100.),
            0x5d => ("current", "A", signed / 1000.),
            0x5e => ("wind_direction", "°", n / 100.),
            0x5f => ("rain", "mm", n / 10.),
            0x62 => ("wind_speed", "m/s", signed / 1e6),
            0x67 => ("position", "%", n),
            _ => {
                let name = match id {
                    0x0f | 0x10 => "on",
                    0x11 | 0x1a | 0x1b | 0x2d => "contact",
                    0x1f => "lock",
                    0x1c => "gas_leak",
                    0x20 => "leak",
                    0x21 => "motion",
                    0x23 | 0x25 => "occupancy",
                    0x29 => "smoke",
                    _ => continue,
                };
                if v[0] <= 1 {
                    r.add(Capability::bool(name), json!((v[0] != 0) ^ (id == 0x1f)));
                }
                continue;
            }
        };
        r.number(name, unit, value);
    }
    (!r.caps.is_empty()).then_some(r)
}
