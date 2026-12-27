//! Sensors that speak their maker's own format. Company ids are shared and even made up, so every decoder checks the length,
//! the fixed bytes and the ranges, and says nothing about what it is not sure of.
use super::decode::{Advert, Reading};
use crate::model::Capability;
use aes::{
    Aes128,
    cipher::{BlockCipherDecrypt, BlockCipherEncrypt, KeyInit},
};
use serde_json::json;

fn le(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?))
}
fn be(d: &[u8], at: usize) -> Option<u16> {
    le(d, at).map(u16::swap_bytes)
}
fn bit(byte: u8, n: u8) -> bool {
    byte >> n & 1 == 1
}

impl Reading {
    fn of(model: &'static str) -> Self {
        Self { model, ..Default::default() }
    }
    fn temperature(&mut self, t: f64) -> Option<()> {
        (-40. ..=100.).contains(&t).then(|| self.number("temperature", "°C", t))
    }
    fn percent(&mut self, id: &str, n: f64) -> Option<()> {
        (0. ..=100.).contains(&n).then(|| self.number(id, "%", n))
    }
    fn named(&mut self, id: &str, unit: &str, name: &str, n: f64) {
        let name = (!name.is_empty()).then(|| name.into());
        self.add(Capability { name, ..Capability::number(id, unit) }, json!(n));
    }
    fn flag(&mut self, id: &str, on: bool) {
        self.add(Capability::bool(id), json!(on));
    }
    fn checked(self) -> Option<Self> {
        (!self.caps.is_empty()).then_some(self)
    }
}

// ── Ruuvi: https://docs.ruuvi.com/communication/bluetooth-advertisements ─────

pub(super) const RUUVI: u16 = 0x0499;

/// Formats 5 (RuuviTag), 6 and E1 (Ruuvi Air on Bluetooth 4 and 5). A value that is not available is left out.
pub(super) fn ruuvi(d: &[u8]) -> Option<Reading> {
    let (model, packet) = match (d.first()?, d.len()) {
        (5, 24) => ("RuuviTag", d[17]),
        (6, 20) => ("Ruuvi Air", d[15]),
        (0xe1, 40) => ("Ruuvi Air", d[27]),
        _ => return None,
    };
    let mut r = Reading { packet: Some(packet), ..Reading::of(model) };
    let known = |at| be(d, at).filter(|n| *n != 0xffff).map(f64::from);
    if let Some(t) = be(d, 1).filter(|n| *n != 0x8000) {
        r.number("temperature", "°C", t as i16 as f64 / 200.);
    }
    if let Some(n) = known(3).filter(|n| *n <= 40000.) {
        r.number("humidity", "%", n / 400.);
    }
    if let Some(n) = known(5) {
        r.number("pressure", "hPa", (n + 50000.) / 100.);
    }
    if d[0] == 5 {
        let mv = be(d, 13)? >> 5;
        if mv != 2047 {
            r.number("voltage", "V", (mv + 1600) as f64 / 1000.);
        }
        return r.checked();
    }
    let (dust, co2, voc, flags): (&[_], _, _, _) =
        if d[0] == 6 { (&[("pm25", "", 7)], 9, 11, 16) } else { (&[("pm1", "PM1", 7), ("pm25", "", 9), ("pm10", "", 13)], 15, 17, 28) };
    for (id, name, at) in dust {
        if let Some(n) = known(*at) {
            r.named(id, "µg/m³", name, n / 10.);
        }
    }
    if let Some(n) = known(co2) {
        r.number("co2", "ppm", n);
    }
    for (id, name, at, low) in [("voc", "", voc, 6), ("nox", "NOx", voc + 1, 7)] {
        let n = (d[at] as u16) << 1 | bit(d[flags], low) as u16;
        if n != 0x1ff {
            r.named(id, "", name, n as f64);
        }
    }
    let lux = if d[0] == 6 {
        (d[13] != 255).then(|| ((d[13] as f64 * 65536f64.ln() / 254.).exp_m1() * 100.).round())
    } else {
        Some(u32::from_be_bytes([0, d[19], d[20], d[21]])).filter(|n| *n != 0xffffff).map(f64::from)
    };
    if let Some(n) = lux {
        r.number("illuminance", "lx", n / 100.);
    }
    r.checked()
}

// ── SwitchBot: https://github.com/OpenWonderLabs/SwitchBotAPI-BLE ────────────

pub(super) const SWITCHBOT: u16 = 0x0969;

/// The letter in the service data tells what it is. Records grow with new firmware, so only what is read has to be there.
pub(super) fn switchbot(heard: &Advert) -> Option<Reading> {
    let svc = [0xfd3d, 0x000d].iter().find_map(|id| heard.service.get(id))?.as_slice();
    let mfr = [SWITCHBOT, 0x0059].iter().find_map(|id| heard.maker.get(id)).map_or(&[][..], Vec::as_slice);
    let climate = |r: &mut Reading, said: &[u8]| {
        let &[tenths, whole, humidity] = said else { return None };
        if said == [0; 3] || tenths & 15 > 9 {
            return None;
        }
        let t = ((whole & 127) as f64 * 10. + (tenths & 15) as f64) / 10.;
        r.temperature(if bit(whole, 7) { t } else { -t })?;
        r.percent("humidity", (humidity & 127) as f64)
    };
    let mut r;
    let letter = svc.first()? & 127;
    match letter {
        b'T' | b'i' | b'4' | b'5' | b'w' => {
            r = Reading::of("SwitchBot Meter");
            climate(&mut r, mfr.get(8..11).or(svc.get(3..6))?)?;
            if letter == b'5' {
                r.number("co2", "ppm", be(mfr, 13)? as f64);
            }
            r.percent("battery", (svc.get(2)? & 127) as f64)?;
        }
        b'v' => {
            r = Reading::of("SwitchBot Hub 2");
            climate(&mut r, mfr.get(13..16)?)?;
        }
        b'd' => {
            let &[_, seen, battery, door, _, _, _, _, _] = svc else { return None };
            r = Reading { kind: "contact", ..Reading::of("SwitchBot Contact Sensor") };
            // 2 is "open for too long".
            r.flag("contact", Some(door >> 1 & 3).filter(|n| *n < 3)? > 0);
            r.flag("motion", bit(seen, 6));
            r.percent("battery", (battery & 127) as f64)?;
        }
        b's' => {
            let &[_, seen, battery, _, _, _] = svc else { return None };
            r = Reading::of("SwitchBot Motion Sensor");
            r.flag("motion", bit(seen, 6));
            r.percent("battery", (battery & 127) as f64)?;
        }
        b'&' => {
            r = Reading::of("SwitchBot Water Leak Detector");
            r.flag("leak", bit(*mfr.get(8)?, 0));
            r.percent("battery", (mfr[7] & 127) as f64)?;
        }
        b'o' | b'$' => {
            r = Reading { kind: "lock", ..Reading::of("SwitchBot Lock") };
            let pro = letter == b'$';
            let (said, door) = (*mfr.get(7)?, *mfr.get(8)?);
            let state = if pro { said >> 3 & 15 } else { said >> 4 & 7 };
            // Only 0 is surely locked; the others are open, on their way or stuck.
            r.flag("lock", Some(state).filter(|n| *n < 7)? == 0);
            r.flag("contact", if pro { bit(door, 4) } else { bit(said, 2) });
            if pro {
                r.percent("battery", (mfr.get(9)? & 127) as f64)?;
            }
        }
        b'g' | b'j' | b'?' => {
            r = Reading { kind: "plug", ..Reading::of("SwitchBot Plug Mini") };
            let on = match mfr.get(7)? {
                0x80 => true,
                0 => false,
                _ => return None,
            };
            r.flag("on", on);
            r.number("power", "W", (be(mfr, 10)? & 0x7fff) as f64 / 10.);
        }
        // shortcut: no Bot (layout unknown), Curtain and Blind Tilt (which end is 100 unknown), Hub 3, Presence and Weather
        // Station (letter unknown), add them when a source tells.
        _ => return None,
    }
    Some(r)
}

// ── Airthings: https://github.com/Airthings/waveplus-reader ──────────────────

pub(super) const AIRTHINGS: u16 = 0x0334;
const WAVE_PLUS: u128 = 0xb42e2a68_ade7_11e4_89d3_123b93f75cba;
const WAVE_RADON: u128 = 0xb42e4dcc_ade7_11e4_89d3_123b93f75cba;
const WAVE_MINI: u128 = 0xb42e3b98_ade7_11e4_89d3_123b93f75cba;
/// The characteristics that hold the readings.
pub(super) const WAVES: [u128; 3] = [WAVE_PLUS, WAVE_RADON, WAVE_MINI];

/// It broadcasts only its serial number; the readings have to be asked for, see `wave`.
pub(super) fn airthings(d: &[u8]) -> Option<Reading> {
    (d.len() == 6).then(|| Reading { kind: "climate_sensor", ..Reading::of("Airthings Wave") })
}

pub(super) fn wave(characteristic: u128, d: &[u8]) -> Option<Reading> {
    if d.len() != 20 {
        return None;
    }
    let known = |at| le(d, at).filter(|n| *n != 0xffff).map(f64::from);
    let mini = characteristic == WAVE_MINI;
    let mut r = Reading::of(match characteristic {
        WAVE_MINI => "Airthings Wave Mini",
        WAVE_RADON => "Airthings Wave Radon",
        _ => "Airthings Wave Plus",
    });
    let (pressure, voc) = if mini { (4, 8) } else { (10, 14) };
    if mini {
        r.temperature((known(2)? - 27315.) / 100.)?;
        r.percent("humidity", known(6)? / 100.)?;
    } else {
        if d[0] != 1 {
            return None;
        }
        r.temperature(le(d, 8)? as i16 as f64 / 100.)?;
        r.percent("humidity", d[1] as f64 / 2.)?;
        for (id, name, at) in [("radon", "Radon, 24 hours", 4), ("radon_long", "Radon, long term", 6)] {
            if let Some(n) = known(at).filter(|n| *n <= 16383.) {
                r.named(id, "Bq/m³", name, n);
            }
        }
        if let Some(n) = known(12) {
            r.number("co2", "ppm", n);
        }
    }
    if let Some(n) = known(pressure) {
        r.number("pressure", "hPa", n / 50.);
    }
    if let Some(n) = known(voc) {
        r.number("voc", "ppb", n);
    }
    Some(r)
}

// ── Victron Instant Readout: "Extra Manufacturer Data", 14 December 2022 ─────

pub(super) const VICTRON: u16 = 0x02e1;
/// First bit, width (below zero: signed), what to add, what to divide by, id, unit, name.
type Field = (u32, i32, f64, f64, &'static str, &'static str, &'static str);
/// Record type, model, kind, shortest length in bytes, fields.
type Record = (u8, &'static str, &'static str, usize, &'static [Field]);
/// The time to go is left out: it ends when charging begins, and the hub cannot take a number back.
const RECORDS: &[Record] = &[
    (
        0x01,
        "Victron solar charger",
        "solar",
        12,
        &[
            (64, 16, 0., 1., "power", "W", ""),
            (48, 16, 0., 100., "energy", "kWh", ""),
            (16, -16, 0., 100., "voltage", "V", "Battery voltage"),
            (32, -16, 0., 10., "current", "A", "Battery current"),
        ],
    ),
    (
        0x02,
        "Victron battery monitor",
        "battery",
        15,
        &[(108, 10, 0., 10., "soc", "%", ""), (16, -16, 0., 100., "voltage", "V", ""), (66, -22, 0., 1000., "current", "A", "")],
    ),
    (
        0x03,
        "Victron inverter",
        "other",
        11,
        &[
            (40, 16, 0., 1., "apparent_power", "VA", "Apparent power"),
            (56, 15, 0., 100., "voltage", "V", ""),
            (71, 11, 0., 10., "current", "A", ""),
            (24, -16, 0., 100., "battery_voltage", "V", "Battery voltage"),
        ],
    ),
    (
        0x04,
        "Victron DC/DC converter",
        "other",
        10,
        &[(16, 16, 0., 100., "input_voltage", "V", "Input voltage"), (32, -16, 0., 100., "output_voltage", "V", "Output voltage")],
    ),
    (0x05, "Victron SmartLithium", "battery", 16, &[(104, 12, 0., 100., "voltage", "V", ""), (120, 7, -40., 1., "temperature", "°C", "")]),
    (
        0x06,
        "Victron Inverter RS",
        "solar",
        12,
        &[
            (48, 16, 0., 1., "power", "W", ""),
            (64, 16, 0., 100., "energy", "kWh", ""),
            (16, -16, 0., 100., "voltage", "V", "Battery voltage"),
            (32, -16, 0., 10., "current", "A", "Battery current"),
            (80, -16, 0., 1., "output_power", "W", "Output power"),
        ],
    ),
    (
        0x08,
        "Victron AC charger",
        "other",
        13,
        &[
            (16, 13, 0., 100., "voltage", "V", ""),
            (29, 11, 0., 10., "current", "A", ""),
            (40, 13, 0., 100., "voltage_2", "V", ""),
            (53, 11, 0., 10., "current_2", "A", ""),
            (64, 13, 0., 100., "voltage_3", "V", ""),
            (77, 11, 0., 10., "current_3", "A", ""),
            (88, 7, -40., 1., "temperature", "°C", ""),
        ],
    ),
    (
        0x09,
        "Victron Smart Battery Protect",
        "other",
        15,
        &[(56, -16, 0., 100., "input_voltage", "V", "Input voltage"), (72, 16, 0., 100., "output_voltage", "V", "Output voltage")],
    ),
    (
        0x0a,
        "Victron Lynx Smart BMS",
        "battery",
        16,
        &[
            (90, 10, 0., 10., "soc", "%", ""),
            (24, -16, 0., 100., "voltage", "V", ""),
            (40, -16, 0., 10., "current", "A", ""),
            (120, 7, -40., 1., "temperature", "°C", ""),
        ],
    ),
    (
        0x0b,
        "Victron Multi RS",
        "solar",
        14,
        &[
            (80, 16, 0., 1., "power", "W", ""),
            (96, 16, 0., 100., "energy", "kWh", ""),
            (32, 14, 0., 100., "voltage", "V", "Battery voltage"),
            (16, -16, 0., 10., "current", "A", "Battery current"),
            (48, -16, 0., 1., "input_power", "W", "Input power"),
            (64, -16, 0., 1., "output_power", "W", "Output power"),
        ],
    ),
    (
        0x0c,
        "Victron VE.Bus",
        "battery",
        13,
        &[
            (95, 7, 0., 1., "soc", "%", ""),
            (32, 14, 0., 100., "voltage", "V", ""),
            (16, -16, 0., 10., "current", "A", ""),
            (48, -19, 0., 1., "input_power", "W", "Input power"),
            (67, -19, 0., 1., "output_power", "W", "Output power"),
            (88, 7, -40., 1., "temperature", "°C", ""),
        ],
    ),
    (0x0d, "Victron DC energy meter", "other", 11, &[(16, -16, 0., 100., "voltage", "V", ""), (66, -22, 0., 1000., "current", "A", "")]),
    (
        0x0f,
        "Victron Orion XS",
        "other",
        14,
        &[
            (16, 16, 0., 100., "output_voltage", "V", "Output voltage"),
            (32, 16, 0., 10., "output_current", "A", "Output current"),
            (48, 16, 0., 100., "input_voltage", "V", "Input voltage"),
            (64, 16, 0., 10., "input_current", "A", "Input current"),
        ],
    ),
];

/// What kind of Victron device it is can be read without the key.
pub(super) fn victron_record(d: &[u8]) -> Option<&'static Record> {
    if *d.first()? != 0x10 {
        return None;
    }
    RECORDS.iter().find(|r| Some(&r.0) == d.get(4) && d.len() >= 8 + r.3)
}

pub(super) fn victron(d: &[u8], key: Option<&str>) -> Option<Reading> {
    let (record, model, kind, _, fields) = victron_record(d)?;
    let key = hex::decode(key?).ok()?;
    // The first byte of the key is sent in the open: another one means that the owner has a new key.
    if key.first()? != d.get(7)? {
        return None;
    }
    // AES-CTR. A record always fits into the first block.
    let mut pad = [0; 16];
    pad[..2].copy_from_slice(d.get(5..7)?);
    let mut pad = pad.into();
    Aes128::new_from_slice(&key).ok()?.encrypt_block(&mut pad);
    let mut plain = [0; 16];
    for ((p, c), k) in plain.iter_mut().zip(&d[8..]).zip(pad) {
        *p = c ^ k;
    }
    let plain = u128::from_le_bytes(plain);
    let bits = |from: u32, width: u32| (plain >> from) as u32 & ((1 << width) - 1);

    let mut r = Reading { kind, ..Reading::of(model) };
    for &(from, width, add, divide, id, unit, name) in *fields {
        let (signed, width) = (width < 0, width.unsigned_abs());
        let (n, all) = (bits(from, width), (1 << width) - 1);
        // "Not known" is the largest value, except that the 22-bit current has all its bits set.
        if n == if signed && width != 22 { all >> 1 } else { all } {
            continue;
        }
        let n = if signed { ((n << (32 - width)) as i32 >> (32 - width)) as f64 } else { n as f64 };
        let n = (n + add) / divide;
        if unit == "%" && n > 100. {
            return None;
        }
        r.named(id, unit, name, n);
    }
    // What the auxiliary input of these two measures is up to the owner; 2 is a temperature.
    let aux = bits(48, 16);
    if matches!(record, 0x02 | 0x0d) && bits(64, 2) == 2 && aux != 0xffff {
        r.temperature((aux as f64 - 27315.) / 100.)?;
    }
    if *kind == "battery"
        && let (Some(v), Some(a)) = (r.values.get("voltage"), r.values.get("current"))
    {
        let watts = v.as_f64()? * a.as_f64()?;
        r.number("power", "W", (watts * 10.).round() / 10.);
    }
    r.checked()
}

// ── Eddystone TLM, Combustion, Teltonika EYE, ELA ────────────────────────────

pub(super) const EDDYSTONE: u16 = 0xfeaa;

/// https://github.com/google/eddystone/blob/master/eddystone-tlm/tlm-plain.md
pub(super) fn eddystone(d: &[u8]) -> Option<Reading> {
    if d.len() != 14 || d[..2] != [0x20, 0] {
        return None;
    }
    let mut r = Reading::of("Eddystone beacon");
    if let Some(t) = be(d, 4).filter(|n| *n != 0x8000) {
        r.temperature(t as i16 as f64 / 256.)?;
    }
    if let Some(mv) = be(d, 2).filter(|n| *n > 0) {
        r.number("voltage", "V", mv as f64 / 1000.);
    }
    r.checked()
}

pub(super) const COMBUSTION: u16 = 0x09c7;

/// https://github.com/combustion-inc/combustion-documentation: a probe with eight sensors that tells which one is in the core.
pub(super) fn combustion(d: &[u8]) -> Option<Reading> {
    if d.len() < 23 || d[0] != 1 {
        return None;
    }
    let mut all = [0; 16];
    all[..13].copy_from_slice(&d[5..18]);
    let sensor = |n: u8| ((u128::from_le_bytes(all) >> (13 * n) & 0x1fff) as f64 - 400.) / 20.;
    let mut r = Reading { kind: "other", ..Reading::of("Combustion thermometer") };
    match d[18] & 3 {
        0 => {
            r.number("temperature", "°C", sensor(d[19] >> 1 & 7));
            r.number("oven_temperature", "°C", sensor((d[19] >> 6) + 4));
        }
        // Instant read: only the tip measures.
        1 => r.number("temperature", "°C", sensor(0)),
        _ => return None,
    }
    Some(r)
}

pub(super) const TELTONIKA: u16 = 0x089a;

/// https://wiki.teltonika-gps.com/view/BTSMP1: the flags tell which fields follow.
pub(super) fn eye(d: &[u8]) -> Option<Reading> {
    let &[1, flags, ref fields @ ..] = d else { return None };
    let mut fields = fields;
    let mut r = Reading::of("Teltonika EYE");
    // shortcut: movement, angle and the magnet are skipped, add the magnet when it is known which state means "near".
    for (field, len) in [(0, 2), (1, 1), (4, 2), (5, 3), (7, 1)] {
        if !bit(flags, field) {
            continue;
        }
        let (v, rest) = fields.split_at_checked(len)?;
        fields = rest;
        match field {
            0 => r.temperature(be(v, 0)? as i16 as f64 / 100.)?,
            1 => r.percent("humidity", v[0] as f64)?,
            7 => r.number("voltage", "V", (200 + v[0] as u16) as f64 / 100.),
            _ => {}
        }
    }
    if fields.is_empty() { r.checked() } else { None }
}

pub(super) const ELA: u16 = 0x0757;
const TEMPERATURE: u16 = 0x2a6e;

/// "BLE Frame specifications 11B": either one service per reading, or a list in the maker's data.
pub(super) fn ela(heard: &Advert) -> Option<Reading> {
    let mut r = Reading::of("ELA Blue");
    if let Some(d) = heard.service.get(&TEMPERATURE) {
        let &[a, b] = &d[..] else { return None };
        r.temperature(i16::from_le_bytes([a, b]) as f64 / 100.)?;
        for (id, name) in [(0x2a6f, "humidity"), (0x2a19, "battery")] {
            if let Some(d) = heard.service.get(&id) {
                let &[n] = &d[..] else { return None };
                r.percent(name, n as f64)?;
            }
        }
        return Some(r);
    }
    let mut list = heard.maker.get(&ELA)?.as_slice();
    while let Some((id, rest)) = list.split_first() {
        // In every id that is documented with an example the low digit is the length of the value.
        let (v, rest) = rest.split_at_checked((id & 15) as usize)?;
        list = rest;
        match id {
            0x12 => r.temperature(le(v, 0)? as i16 as f64 / 100.)?,
            0x21 => r.percent("humidity", v[0] as f64)?,
            0xf1 => r.percent("battery", v[0] as f64)?,
            0x32 | 0x42 | 0x56 | 0x62 | 0x72 | 0x92 | 0xf2 => {}
            _ => return None,
        }
    }
    r.values.contains_key("temperature").then_some(r)
}

// ── Known from open decoders only: the bytes may change with new firmware ────

pub(super) const ARANET: u16 = 0x0702;

/// https://github.com/Anrijs/Aranet4-Python. Only Aranet4 has no type byte in front.
pub(super) fn aranet(d: &[u8]) -> Option<Reading> {
    let (model, flags) = match (d.len(), d.first()?) {
        (22, flags) => ("Aranet4", *flags),
        (24, 1) => ("Aranet2", d[1]),
        (24, 3) => ("Aranet Radon", d[1]),
        // shortcut: Aranet Radiation is left out, its notes disagree about the scale of the dose rate.
        _ => return None,
    };
    if !bit(flags, 5) {
        return None;
    }
    let mut r = Reading { kind: "climate_sensor", ..Reading::of(model) };
    let known = |at, below: u16| le(d, at).filter(|n| *n < below).map(f64::from);
    if model == "Aranet4"
        && let Some(n) = known(8, 0x8000)
    {
        r.number("co2", "ppm", n);
    }
    if model == "Aranet Radon"
        && let Some(n) = known(8, 0x1f00)
    {
        r.named("radon", "Bq/m³", "Radon", n);
    }
    if let Some(n) = known(10, 0x4000) {
        r.temperature(n / 20.)?;
    }
    if model != "Aranet2"
        && let Some(n) = known(12, 0x8000)
    {
        r.number("pressure", "hPa", n / 10.);
    }
    if model == "Aranet4" {
        r.percent("humidity", d[14] as f64)?;
        r.percent("battery", d[15] as f64)?;
    } else {
        if let Some(n) = known(14, 0x8000) {
            r.percent("humidity", n / 10.)?;
        }
        r.percent("battery", d[17] as f64)?;
    }
    Some(r)
}

pub(super) const GOVEE: u16 = 0xec88;

/// https://github.com/Bluetooth-Devices/govee-ble. The company ids are borrowed, so the name has to tell the model.
pub(super) fn govee(heard: &Advert) -> Option<Reading> {
    let model = ["GVH", "GV", "Govee_H"].iter().find_map(|p| heard.name.strip_prefix(p)?.get(..4)?.parse::<u16>().ok())?;
    heard.maker.iter().find_map(|(id, d)| govee_model(model, *id, d))
}

fn govee_model(model: u16, id: u16, d: &[u8]) -> Option<Reading> {
    let mut r = Reading::of("Govee thermometer");
    // Temperature and humidity share one decimal number: 214612 is 21.4 °C and 61.2 %.
    let packed = |v: [u8; 3]| {
        let v = u32::from_be_bytes([0, v[0], v[1], v[2]]);
        let n = v & 0x7fffff;
        ((n / 1000) as f64 / if v == n { 10. } else { -10. }, (n % 1000) as f64 / 10.)
    };
    let mut channel = "";
    let ((t, humidity), battery) = match (model, id, d) {
        (5072 | 5075 | 5129, GOVEE, &[_, a, b, c, battery, _]) => (packed([a, b, c]), Some(battery)),
        (5100..=5105 | 5108 | 5110 | 5174 | 5177 | 5179, 1, &[_, _, a, b, c, battery]) => (packed([a, b, c]), Some(battery)),
        (5074, GOVEE, &[_, a, b, c, e, battery, _])
        | (5051 | 5052 | 5071, GOVEE, &[_, a, b, c, e, battery, _, _, _])
        | (5179, 0x8801, &[_, _, _, _, a, b, c, e, battery]) => {
            ((i16::from_le_bytes([a, b]) as f64 / 100., u16::from_le_bytes([c, e]) as f64 / 100.), Some(battery))
        }
        (5178, 1, &[_, _, sensor @ 0..=1, a, b, c, battery, _, _]) => {
            channel = if sensor == 1 { "_2" } else { "" };
            (packed([a, b, c]), Some(battery))
        }
        (5106, 1, &[_, _, a, b, c, e]) => {
            let v = u32::from_be_bytes([a, b, c, e]);
            let n = v & 0x7fffffff;
            r.number("pm25", "µg/m³", (n % 1000) as f64);
            (((n / 1_000_000) as f64 / if v == n { 10. } else { -10. }, (n / 1000 % 1000) as f64 / 10.), None)
        }
        (5140, 1, &[_, _, a, b, c, e, f, 0]) => {
            r.number("co2", "ppm", u16::from_be_bytes([e, f]) as f64);
            (packed([a, b, c]), None)
        }
        _ => return None,
    };
    if !(-40. ..=100.).contains(&t) {
        return None;
    }
    r.kind = "climate_sensor";
    r.number(&format!("temperature{channel}"), "°C", t);
    r.percent(&format!("humidity{channel}"), humidity)?;
    if let Some(n) = battery {
        // The top bit tells of a broken sensor, which makes it more than 100 %.
        r.percent("battery", n as f64)?;
    }
    Some(r)
}

pub(super) const GOVEE_DOOR: u16 = 0xef88;

/// H5123. The key is the time in the message itself, and a checksum guards it.
pub(super) fn govee_door(d: &[u8]) -> Option<Reading> {
    if d.len() != 24 {
        return None;
    }
    let sum = d[6..22]
        .iter()
        .fold(0x1d0fu16, |sum, byte| (0..8).fold(sum ^ (*byte as u16) << 8, |s, _| if s & 0x8000 == 0 { s << 1 } else { s << 1 ^ 0x1021 }));
    if sum != be(d, 22)? {
        return None;
    }
    let mut key = [0; 16];
    key[..4].copy_from_slice(&d[2..6]);
    key.reverse();
    let mut block: [u8; 16] = d[6..22].try_into().ok()?;
    block.reverse();
    let mut plain = block.into();
    Aes128::new(&key.into()).decrypt_block(&mut plain);
    plain.reverse();
    // shortcut: its relatives (motion, buttons) are left out, add them when it is known what their states mean.
    if plain[2] != 2 {
        return None;
    }
    let mut r = Reading::of("Govee H5123");
    r.flag("contact", plain[5] == 2);
    r.percent("battery", plain[4] as f64)?;
    Some(r)
}

/// Some makers write readings where the company id belongs. Which of two such entries is new cannot be told; there is one
/// as long as the scanner asks for `duplicate_data`, because BlueZ then forgets the last one.
fn whole(heard: &Advert) -> Option<Vec<u8>> {
    let mut all = heard.maker.iter();
    let (id, d) = all.next()?;
    all.next().is_none().then(|| [&id.to_le_bytes()[..], d].concat())
}

pub(super) const INKBIRD: u16 = 0x2449;

/// https://github.com/Bluetooth-Devices/inkbird-ble
pub(super) fn inkbird(heard: &Advert) -> Option<Reading> {
    let mut r = Reading::of("Inkbird thermometer");
    let name = heard.name.trim().to_ascii_uppercase();
    let (t, humidity, battery) = if matches!(name.as_str(), "SPS" | "TPS") {
        let d = whole(heard)?;
        if d.len() != 9 || d[4] > 1 || !matches!(d[8], 6 | 8) {
            return None;
        }
        (le(&d, 0)? as i16 as f64 / 100., le(&d, 2)? as f64 / 100., Some(d[7]))
    } else if ["ITH-11", "ITH-13", "ITH-21", "IBS-P02B"].iter().any(|n| name.contains(n)) {
        let d = heard.maker.get(&INKBIRD).filter(|d| d.len() == 16)?;
        (le(d, 4)? as i16 as f64 / 10., le(d, 6)? as f64 / 10., Some(d[8]))
    } else if name.contains("IAM-T2") {
        let d = heard.maker.get(&0x3254).filter(|d| d.len() == 15)?;
        r.number("co2", "ppm", be(d, 12)? as f64);
        (be(d, 8)? as i16 as f64 / 10., be(d, 10)? as f64 / 10., None)
    } else {
        return None;
    };
    r.temperature(t)?;
    // A model without a humidity sensor says 0.
    if humidity > 0. {
        r.percent("humidity", humidity)?;
    }
    if let Some(n) = battery {
        r.percent("battery", n as f64)?;
    }
    Some(r)
}

/// Not a company id: the one byte that all its thermometers begin with.
pub(super) const THERMOPRO: u16 = 0x00c2;

/// https://github.com/Bluetooth-Devices/thermopro-ble
pub(super) fn thermopro(heard: &Advert) -> Option<Reading> {
    let d = whole(heard)?;
    if heard.name.starts_with("TP96") {
        // The temperatures of a meat probe: inside, battery (its curve is not known), around.
        let &[probe @ 0..=3, a, b, _, _, c, e] = &d[..] else { return None };
        let mut r = Reading { kind: "other", ..Reading::of("ThermoPro meat thermometer") };
        let channel = if probe == 0 { String::new() } else { format!("_{}", probe + 1) };
        for (id, n) in [("temperature", [a, b]), ("oven_temperature", [c, e])] {
            let t = u16::from_le_bytes(n) as f64 - 30.;
            if t > 400. {
                return None;
            }
            r.number(&format!("{id}{channel}"), "°C", t);
        }
        return Some(r);
    }
    if !["TP34", "TP35", "TP39", "TP59"].iter().any(|n| heard.name.starts_with(n)) || d.len() < 6 || d[0] as u16 != THERMOPRO {
        return None;
    }
    let mut r = Reading::of("ThermoPro thermometer");
    r.temperature(le(&d, 1)? as i16 as f64 / 10.)?;
    r.percent("humidity", d[3] as f64)?;
    if let Some(n) = [1., 50., 100.].get((d[4] & 3) as usize) {
        r.number("battery", "%", *n);
    }
    Some(r)
}

/// The company id belongs to the maker of the radio chip, so this service has to be there too.
pub(super) const MOPEKA: u16 = 0xfee5;

/// https://github.com/Bluetooth-Devices/mopeka-iot-ble: ultrasound from below the tank.
pub(super) fn mopeka(heard: &Advert) -> Option<Reading> {
    heard.service.get(&MOPEKA)?;
    let d = heard.maker.get(&0x0059).filter(|d| d.len() == 10)?;
    // How fast sound travels depends on what is in the tank: propane, or water for the H2O model.
    let [c0, c1, c2] = match d[0] {
        3 | 4 | 6 | 8 | 0x12 => [0.573045, -0.002822, -0.00000535],
        5 => [0.600592, 0.003124, -0.00001368],
        // shortcut: TD40 and Universal are left out, add them when the owner can say what is in the tank.
        _ => return None,
    };
    let volts = d[1] as f64 / 32.;
    let t = (d[2] & 127) as f64;
    if !(1.5..=4.).contains(&volts) {
        return None;
    }
    let mut r = Reading { kind: "other", ..Reading::of("Mopeka tank sensor") };
    // Quality 0: no echo.
    if d[4] >> 6 > 0 {
        r.named("level", "mm", "Level in the tank", ((le(d, 3)? & 0x3fff) as f64 * (c0 + c1 * t + c2 * t * t)).floor());
    }
    r.temperature(t - 40.)?;
    r.number("battery", "%", ((volts - 2.2) / 0.65 * 100.).clamp(0., 100.).round());
    Some(r)
}
