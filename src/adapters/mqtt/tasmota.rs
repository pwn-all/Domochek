//! Tasmota announces itself in words of its own. Here they become those of Home Assistant's discovery, which the hub knows already.
//! What its numbers mean is written in its firmware and in hatasmota (MIT).
use super::{discovery::valid_topic, entities::text};
use serde_json::{Map, Value, json};

pub const PLACE: &str = "tasmota/discovery/";

/// What its sensors call a reading, and the name, the class and the unit it has here.
const READINGS: [(&str, &str, &str, &str); 22] = [
    ("Total", "Total energy", "energy", "kWh"),
    ("ExportActiveTotal", "Total energy export", "energy", "kWh"),
    ("ExportActive", "Energy export", "energy", "kWh"),
    ("PowerTotal", "Total power", "power", "W"),
    ("Power", "Power", "power", "W"),
    ("Voltage", "Voltage", "voltage", "V"),
    ("Current", "Current", "current", "A"),
    // So the examples for reading heads on electricity meters call them.
    ("Total_in", "Energy", "energy", "kWh"),
    ("E_in", "Energy", "energy", "kWh"),
    ("Total_out", "Energy export", "energy", "kWh"),
    ("E_out", "Energy export", "energy", "kWh"),
    ("Power_curr", "Power", "power", "W"),
    ("Temperature", "Temperature", "temperature", "°C"),
    ("Humidity", "Humidity", "humidity", "%"),
    ("Pressure", "Pressure", "pressure", "hPa"),
    ("Illuminance", "Illuminance", "illuminance", "lx"),
    ("CarbonDioxide", "CO2", "carbon_dioxide", "ppm"),
    ("eCO2", "CO2", "carbon_dioxide", "ppm"),
    ("PM2.5", "PM2.5", "pm25", "µg/m³"),
    ("PM10", "PM10", "pm10", "µg/m³"),
    ("Noise", "Noise", "sound_pressure", "dB"),
    ("Battery", "Battery", "battery", "%"),
];

/// How warm the chip itself is says nothing of the room.
const CHIPS: [&str; 2] = ["ESP32", "BL0940"];

/// `c` is what it says of itself, `sensors` what they told when it did.
/// shortcut: buttons and switches that it only reports (SetOption73 and 114) are left out, add them when somebody asks
/// shortcut: channels that are dimmed one by one (SetOption68) are only switched, as is white light apart from the colour
pub fn described(c: &Value, sensors: &Value) -> Option<Value> {
    let mac = text(c, "mac");
    let full = c["ft"].as_str()?.replace("%topic%", c["t"].as_str()?).replace("%hostname%", text(c, "hn"));
    let full = full.replace("%id%", mac.get(mac.len().saturating_sub(6)..)?);
    let place = |i: usize| Some(full.replace("%prefix%", c["tp"][i].as_str()?).trim_end_matches('/').to_string());
    let (cmnd, stat, tele) = (place(0)?, place(1)?, place(2)?);
    if ![&cmnd, &stat, &tele].into_iter().all(|t| t.len() < 400 && valid_topic(t)) {
        return None;
    }
    let set = |option: &str| c["so"][option] == 1;
    let relays = c["rl"].as_array()?;
    let fan = c["if"] == 1;
    let several = fan || relays.iter().filter(|r| **r != 0).count() > 1;
    let power = |i: usize| if several { format!("POWER{}", i + 1) } else { "POWER".into() };
    let main = format!("{stat}/RESULT");
    let mut parts = vec![main.clone(), format!("{tele}/STATE"), format!("{tele}/SENSOR")];
    if set("4") {
        parts.extend(["DIMMER", "HSBCOLOR", "CT", "FANSPEED"].map(|w| format!("{stat}/{w}")));
        parts.extend((0..relays.len().min(32)).map(|i| format!("{stat}/{}", power(i))));
    }
    let mut out = Map::new();
    let alone = relays.iter().filter(|r| **r == 2).count() == 1 && !set("68");
    let light = c["lt_st"].as_u64().filter(|_| alone).unwrap_or(0);
    for (i, relay) in relays.iter().enumerate().take(32).filter(|(_, r)| **r == 1 || **r == 2) {
        let name = c["fn"][i].as_str().filter(|n| !n.is_empty()).map_or_else(|| format!("Relay {}", i + 1), String::from);
        let lamp = *relay == 2 || set("30");
        let mut a = json!({"platform": if lamp { "light" } else { "switch" }, "name": name, "command_topic": format!("{cmnd}/{}", power(i)),
            "value_template": format!("{{{{ value_json.{} }}}}", power(i)), "payload_on": "ON", "payload_off": "OFF",
            "state_on": c["state"][1].as_str().unwrap_or("ON"), "state_off": c["state"][0].as_str().unwrap_or("OFF")});
        let mut goes = |what: &str, command: &str, template: &str| {
            a[format!("{what}_command_topic")] = json!(format!("{cmnd}/{command}"));
            a[format!("{what}_state_topic")] = json!(main);
            a[format!("{what}_value_template")] = json!(template);
        };
        if *relay == 2 && light > 0 {
            goes("brightness", "Dimmer", "{{ value_json.Dimmer }}");
            if light > 2 {
                goes("hs", "HSBColor", "{{ value_json.HSBColor }}");
            }
            if light == 2 || light == 5 {
                goes("color_temp", "CT", "{{ value_json.CT }}");
            }
            a["brightness_scale"] = json!(100);
            (a["min_mireds"], a["max_mireds"]) = if set("82") { (json!(200), json!(380)) } else { (json!(153), json!(500)) };
            if light > 3 {
                let white = if light == 5 { "color_temp" } else { "white" };
                a["color_mode_state_topic"] = json!(main);
                a["color_mode_value_template"] = json!(format!("{{{{ '{white}' if value_json.White > 0 else 'hs' }}}}"));
            }
        }
        out.insert(power(i), a);
    }
    if fan {
        let speed = format!("{cmnd}/FanSpeed");
        out.insert("Speed".into(), json!({"platform": "fan", "name": "Fan", "command_topic": speed, "payload_on": "2", "payload_off": "0", "state_on": "ON", "state_off": "OFF",
            "state_value_template": "{{ 'OFF' if value_json.FanSpeed == 0 else 'ON' }}", "percentage_command_topic": speed,
            "percentage_state_topic": main, "percentage_value_template": "{{ value_json.FanSpeed }}", "speed_range_min": 1, "speed_range_max": 3}));
    }
    // Each has two relays. Up to version 12 `sho` has four entries, whether there are any shutters or not.
    for i in 0..relays.iter().filter(|r| **r == 3).count() / 2 {
        let (id, turned) = (format!("Shutter{}", i + 1), c["sho"][i].as_u64().unwrap_or(0) & 1 == 1);
        let (open, closed) = if turned { (0, 100) } else { (100, 0) };
        out.insert(
            id.clone(),
            json!({"platform": "cover", "name": format!("Shutter {}", i + 1), "device_class": "shutter", "position_topic": main,
            "position_template": format!("{{{{ value_json['{id}']['Position'] }}}}"), "position_open": open, "position_closed": closed,
            "set_position_topic": format!("{cmnd}/ShutterPosition{}", i + 1)}),
        );
    }
    for (from, said) in sensors.as_object()?.iter().filter(|(k, _)| !CHIPS.contains(&k.as_str()) && !k.contains('\'')).take(40) {
        for (key, v) in said.as_object().into_iter().flatten().take(40) {
            let same = |r: &&(&str, &str, &str, &str)| r.0 == key || r.0 == key.trim_end_matches(|c: char| c.is_ascii_digit());
            let Some((_, name, class, unit)) = READINGS.iter().find(same) else { continue };
            // “Power” may be there for each phase, and beside it what they make together.
            let each = v.as_array().map_or(vec![(String::new(), String::new())], |all| {
                (0..all.len().min(8)).map(|i| (format!("[{i}]"), format!(" {}", i + 1))).collect()
            });
            if !(v.is_array() || v.is_number() || v.is_null()) {
                continue;
            }
            let unit = match *class {
                "temperature" => sensors["TempUnit"].as_str().map_or("°C", |u| if u == "F" { "°F" } else { "°C" }),
                "pressure" => sensors["PressureUnit"].as_str().unwrap_or(unit),
                _ => unit,
            };
            let whose = if from == "ENERGY" { String::new() } else { format!("{from} ") };
            for (at, number) in each {
                out.insert(
                    format!("{from}_{key}{at}"),
                    json!({"platform": "sensor", "name": format!("{whose}{name}{number}"), "device_class": class,
                    "unit_of_measurement": unit, "value_template": format!("{{{{ value_json['{from}']['{key}']{at} }}}}")}),
                );
            }
        }
    }
    for (id, a) in &mut out {
        a["unique_id"] = json!(format!("{mac}_{id}"));
    }
    let name = [text(c, "dn"), c["fn"][0].as_str().unwrap_or_default(), "Tasmota"].into_iter().find(|n| !n.is_empty());
    let mut d = json!({"device": {"identifiers": [format!("tasmota_{mac}")], "name": name, "model": text(c, "md")}, "components": out,
        "state_topic": main, "parts": parts});
    // One that sleeps to save its battery is away most of the time, and still there.
    if c["dslp"] != 1 {
        d["availability_topic"] = json!(format!("{tele}/LWT"));
        (d["payload_available"], d["payload_not_available"]) = (c["onln"].clone(), c["ofln"].clone());
        // Without a value it answers with all it knows, and does not wait for its five minutes.
        d["ask_topic"] = json!(format!("{cmnd}/TelePeriod"));
    }
    Some(d)
}
