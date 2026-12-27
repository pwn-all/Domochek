//! Capability conventions shared by MQTT discovery and Home Assistant.
use crate::model::Capability as Cap;
use serde_json::{Value, json};
use std::collections::HashMap;

/// A light that is not quite off shines with the lowest step at least.
pub fn dimmed(v: f64) -> f64 {
    if v > 0. { v.round().max(1.) } else { 0. }
}
pub fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}
pub fn num(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()).filter(|n| n.is_finite())
}

fn slug(name: &str) -> String {
    let s = name.split(|c: char| !c.is_alphanumeric()).filter(|s| !s.is_empty()).take(12).collect::<Vec<_>>().join("_").to_lowercase();
    if s.is_empty() { "value".into() } else { s.chars().take(80).collect() }
}

const ROLES: &[(&[&str], &str)] = &[
    (&["remaining", "remaining_time", "time_remaining", "remaining_programme_time", "remaining_program_time"], "remaining"),
    (&["progress", "program_progress"], "progress"),
    (&["program", "programme", "active_program", "selected_program", "current_course", "wash_mode"], "program"),
    (&["status", "operation_state", "machine_state", "job_state", "current_status", "run_state", "work_state"], "status"),
    (&["soil_moisture"], "soil_moisture"),
    (&["food_level", "feed_level"], "food"),
    (&["litter_level"], "litter"),
    (&["waste_drawer", "waste_drawer_level", "waste_bin_level", "dust_bin_level"], "waste"),
    (&["water_level", "water_tank_level"], "water_level"),
    (&["portions", "portions_today", "portions_per_day", "portions_dispensed_today"], "portions"),
];

/// Whether the name of a counter says that it counts what is sold.
pub fn is_sold(id: &str) -> bool {
    // A feeding station sells nothing.
    ["export", "returned", "feed_in"].iter().any(|w| id.contains(w)) || id.split("feedin").skip(1).any(|rest| !rest.starts_with('g'))
}
fn sensor_id(domain: &str, class: &str, name: &str) -> String {
    let id = slug(name);
    let sold = is_sold(&id);
    let known = match class {
        "atmospheric_pressure" => "pressure",
        "carbon_dioxide" => "co2",
        "volatile_organic_compounds" | "volatile_organic_compounds_parts" => "voc",
        "sound_pressure" => "noise",
        "precipitation" => "rain",
        "precipitation_intensity" => "rain_rate",
        "opening" | "window" | "door" | "garage_door" => "contact",
        // Water on the floor for a detector, dampness of the soil for a sensor.
        "moisture" => {
            if domain == "binary_sensor" {
                "leak"
            } else {
                "soil_moisture"
            }
        }
        "volume_flow_rate" => "flow",
        "presence" => "occupancy",
        // Only that it is low, and not how full it is.
        "battery" if domain == "binary_sensor" => "battery_low",
        "pm2_5" | "pm2.5" => "pm25",
        "wind_speed" if id.contains("direction") => "wind_direction",
        "energy" if sold => "energy_export",
        "power" if sold => "power_export",
        "wind_speed" if id.contains("gust") => "wind_gust",
        "battery" if id.split('_').any(|w| w.ends_with("soc")) || id.contains("state_of_charge") => "soc",
        "" | "enum" | "duration" => {
            // Appliances and pet devices: what a maker calls a reading, and what it is called here.
            for (words, field) in ROLES {
                if words.iter().any(|w| id == *w || id.ends_with(&format!("_{w}"))) {
                    return (*field).into();
                }
            }
            // They are no use of electricity, whatever their names end with.
            if id.contains("reactive") || id.contains("apparent") {
                return id;
            }
            for field in &[
                "wind_speed",
                "wind_direction",
                "wind_gust",
                "uv_index",
                "temperature",
                "humidity",
                "pressure",
                "illuminance",
                "co2",
                "pm25",
                "rain",
                "battery",
                "soc",
                "power_export",
                "power",
                "energy_export",
                "energy",
                "voltage",
                "current",
                "motion",
                "occupancy",
                "contact",
                "leak",
                "smoke",
            ] {
                if id == *field || id.ends_with(&format!("_{field}")) {
                    return if sold && ["energy", "power"].contains(field) { format!("{field}_export") } else { field.to_string() };
                }
            }
            return id;
        }
        s => s,
    };
    slug(known)
}

// Canonical value = wire value * scale + offset.
pub fn conversion(unit: &str) -> (&str, f64, f64) {
    match unit {
        "°F" | "F" => ("°C", 5. / 9., -32. * 5. / 9.),
        "more °F" => ("°C", 5. / 9., 0.),
        "C" => ("°C", 1., 0.),
        "warm K" => ("°C", 1., -273.15),
        "kW" => ("W", 1000., 0.),
        "MW" => ("W", 1e6, 0.),
        "mW" => ("W", 0.001, 0.),
        "mWh" => ("kWh", 1e-6, 0.),
        "Wh" => ("kWh", 0.001, 0.),
        "MWh" => ("kWh", 1000., 0.),
        "GWh" => ("kWh", 1e6, 0.),
        "J" => ("kWh", 1. / 3.6e6, 0.),
        "kJ" => ("kWh", 1. / 3600., 0.),
        "MJ" => ("kWh", 1. / 3.6, 0.),
        "GJ" => ("kWh", 1000. / 3.6, 0.),
        "cal" => ("kWh", 4.184 / 3.6e6, 0.),
        "kcal" => ("kWh", 4184. / 3.6e6, 0.),
        "Mcal" => ("kWh", 4184. / 3600., 0.),
        "Gcal" => ("kWh", 4184. / 3.6, 0.),
        "m3" => ("m³", 1., 0.),
        "L" => ("m³", 0.001, 0.),
        "gal" => ("m³", 0.003785411784, 0.),
        "ft³" => ("m³", 0.028316846592, 0.),
        "CCF" => ("m³", 2.8316846592, 0.),
        "MCF" => ("m³", 28.316846592, 0.),
        "km/h" => ("m/s", 1. / 3.6, 0.),
        "mph" => ("m/s", 0.44704, 0.),
        "kn" | "knots" => ("m/s", 0.514444, 0.),
        "in" => ("mm", 25.4, 0.),
        "in/h" => ("mm/h", 25.4, 0.),
        "Pa" => ("hPa", 0.01, 0.),
        "kPa" => ("hPa", 10., 0.),
        "bar" => ("hPa", 1000., 0.),
        "mbar" => ("hPa", 1., 0.),
        "inHg" => ("hPa", 33.86389, 0.),
        "mA" => ("A", 0.001, 0.),
        "mV" => ("V", 0.001, 0.),
        "water m³/h" => ("L/min", 1000. / 60., 0.),
        "water L/h" => ("L/min", 1. / 60., 0.),
        "water L/s" => ("L/min", 60., 0.),
        "water gal/min" => ("L/min", 3.785411784, 0.),
        "left s" => ("min", 1. / 60., 0.),
        "left h" => ("min", 60., 0.),
        "left d" => ("min", 1440., 0.),
        _ => (unit, 1., 0.),
    }
}

pub fn unit(a: &Value) -> &str {
    match a["temperature_unit"].as_str().unwrap_or_else(|| text(a, "unit_of_measurement")) {
        // Two degrees more are not two degrees.
        "°F" | "F" if text(a, "device_class") == "temperature_delta" => "more °F",
        // The kelvins of white light stay what they are.
        "K" if text(a, "device_class") == "temperature" => "warm K",
        unit => unit,
    }
}

pub fn normalize(a: &Value, x: f64) -> f64 {
    let (_, scale, offset) = conversion(unit(a));
    let ours = x * scale + offset;
    // The last minute is one, too. Not a hair above ten minutes, though.
    if unit(a).starts_with("left ") { ((ours * 1e6).round() / 1e6).ceil() } else { ours }
}
pub fn wire(a: &Value, x: f64) -> f64 {
    let (_, scale, offset) = conversion(unit(a));
    let v = (x - offset) / scale;
    // 21.111 °C are 70 °F, and a template that cuts off the rest must not make 69 of them.
    if !unit(a).ends_with('F') { v } else { (v * 100.).round() / 100. }
}

/// A tap tells its flow in litres a minute. Gas and the air of a ventilation unit are counted alike and keep the unit of their sensor.
pub fn litres(cap: &mut Cap, unit: &mut Value) -> bool {
    let water = format!("water {}", unit.as_str().unwrap_or_default());
    let known = cap.id.starts_with("flow") && conversion(&water).0 == "L/min";
    if known {
        let scale = conversion(&water).1;
        [&mut cap.min, &mut cap.max, &mut cap.step].into_iter().flatten().for_each(|v| *v *= scale);
        (cap.unit, *unit) = (Some("L/min".into()), json!(water));
    }
    known
}

/// What is left of a programme is told in minutes by everybody.
pub fn minutes(cap: &mut Cap, unit: &mut Value) {
    let short = match unit.as_str().unwrap_or_default() {
        "sec" | "secs" | "second" | "seconds" => "s",
        "hr" | "hrs" | "hour" | "hours" => "h",
        other => other,
    };
    let left = format!("left {short}");
    if !cap.writable && conversion(&left).0 == "min" {
        (cap.unit, *unit) = (Some("min".into()), json!(left));
    }
}

/// Actions of a player or a vacuum cleaner. Home Assistant lists what a device can do as bits, MQTT as words.
fn actions(a: &Value, list: &[(&str, &str, u64)]) -> Option<Cap> {
    let can = |word: &str, bit: u64| match &a["supported_features"] {
        Value::Array(words) => words.iter().any(|w| w == word),
        v => v.as_u64().is_some_and(|bits| bits & bit != 0),
    };
    let options: Vec<_> = list.iter().filter(|(_, word, bit)| can(word, *bit)).map(|(name, ..)| name.to_string()).collect();
    (!options.is_empty()).then(|| Cap { kind: "action".into(), options, ..Cap::number("action", "").writable() })
}

fn choices(id: &str, list: &Value) -> Cap {
    let options: Vec<_> = list.as_array().into_iter().flatten().filter_map(Value::as_str).take(256).map(String::from).collect();
    Cap { kind: if options.is_empty() { "text" } else { "enum" }.into(), options, ..Cap::number(id, "").writable() }
}

pub fn fields(domain: &str, a: &Value, name: &str) -> Vec<Cap> {
    let class = text(a, "device_class");
    let n = Cap::number;
    let on = || Cap::bool("on").writable();
    let number = |id: &str, min: &str, max: &str, step: &str| {
        let (u, scale, _) = conversion(unit(a));
        let convert = |k: &str| num(&a[k]).map(|v| normalize(a, v)).filter(|v| v.is_finite());
        Cap { min: convert(min), max: convert(max), step: num(&a[step]).map(|s| s * scale).filter(|v| v.is_finite()), ..n(id, u).writable() }
    };
    match domain {
        "sensor" | "number" | "binary_sensor" => {
            let id = sensor_id(domain, class, name);
            // What Zigbee2MQTT calls so has gone through a meter the other way. Elsewhere it is mostly what the sun has made.
            let produced = || ["produced_energy", "energy_produced"].iter().any(|w| slug(name).contains(w));
            let id = if ["energy", "energy_produced"].contains(&id.as_str()) && a["origin"]["name"] == "Zigbee2MQTT" && produced() {
                "energy_export".into()
            } else {
                id
            };
            let u = conversion(unit(a)).0;
            // The colour of a light, and not how warm it is.
            let id = if u == "K" && id == "temperature" { slug(name) } else { id };
            let c = match domain {
                // The class of a gas meter and of a gas alarm has the same name. Carbon monoxide is as dangerous as any gas.
                "binary_sensor" => Cap::bool(match id.as_str() {
                    "gas" | "carbon_monoxide" => "gas_leak",
                    // Only that there is some, and not how much.
                    "power" => "powered",
                    id => id,
                }),
                "number" => number(&id, "min", "max", "step"),
                _ if class == "enum"
                    || u.is_empty()
                        && a["state_class"].is_null()
                        && !matches!(
                            id.as_str(),
                            "uv_index"
                                | "co2"
                                | "pm25"
                                | "linkquality"
                                | "temperature"
                                | "humidity"
                                | "power"
                                | "power_export"
                                | "energy"
                                | "energy_export"
                                | "battery"
                                | "voltage"
                                | "current"
                                | "pressure"
                                | "wind_speed"
                                | "wind_gust"
                                | "wind_direction"
                                | "rain"
                                | "soc"
                                | "illuminance"
                                | "voc"
                                | "noise"
                                | "cop"
                        ) =>
                {
                    Cap { kind: "text".into(), ..n(&id, "") }
                }
                _ => n(&id, u),
            };
            vec![c]
        }
        "switch" | "input_boolean" => vec![on()],
        "lock" => vec![Cap::bool("lock").writable()],
        "cover" => {
            let position = n("position", "%").range(0., 100.);
            let features = a["supported_features"].as_u64();
            let can = |bit: u64| features.is_none_or(|f| f & bit != 0);
            if nature(domain, a) != "gate" && can(4) {
                return vec![position.writable()];
            }
            // Most gates only run from one end to the other. An explicit null means that there is no stopping them.
            let mut caps = crate::adapters::driven(can(8) && a.get("payload_stop") != Some(&Value::Null)).to_vec();
            caps.iter_mut().for_each(|c| c.options.retain(|o| c.kind != "action" || !(o == "open" && !can(1) || o == "close" && !can(2))));
            caps.retain(|c| c.kind != "action" || !c.options.is_empty());
            if a["set_position_topic"].is_string() || features.is_some_and(|f| f & 4 != 0) {
                caps.push(position.writable());
            } else if a["position_topic"].is_string() || a["current_position"].is_number() {
                caps.push(position);
            }
            caps
        }
        "valve" => {
            let can = |bits: u64| a["supported_features"].as_u64().map(|f| f & bits == bits);
            let mut out = vec![Cap { writable: can(3) != Some(false), ..on() }];
            if a["reports_position"] == true || can(4) == Some(true) || a["current_position"].is_number() {
                out.push(Cap { writable: can(4) != Some(false), ..n("position", "%").range(0., 100.) });
            }
            out
        }
        "select" | "input_select" => vec![choices(&slug(name), &a["options"])],
        "light" => {
            let modes = |mode: &str| a["supported_color_modes"].as_array().is_some_and(|v| v.iter().any(|m| m == mode));
            let has = |mode: &str| {
                modes(mode) || a[mode] == true || a[format!("{mode}_command_topic")].is_string() || a[format!("{mode}_state_topic")].is_string()
            };
            // White ones also say which colour their white is like.
            let bare = !a["supported_color_modes"].is_array();
            let color = ["hs", "xy", "rgb", "rgbw", "rgbww"].iter().any(|m| has(m)) || bare && a["rgb_color"].is_array();
            let temp = has("color_temp") || a["color_temp_kelvin"].is_number() || a["color_temp"].is_number();
            let mut out = vec![on()];
            if color || temp || has("brightness") || a["brightness"].is_number() || modes("white") {
                out.push(n("brightness", "%").range(0., 100.).writable());
            }
            if temp {
                let bound = |k: &str, m: &str, default: f64| {
                    num(&a[k])
                        .or_else(|| num(&a[k.replace("color_temp_", "")]))
                        .or_else(|| num(&a[m]).map(|x| (1e6 / x).round()))
                        .filter(|v| v.is_finite() && *v > 0.)
                        .unwrap_or(default)
                };
                out.push(
                    n("color_temp", "K")
                        .range(bound("min_color_temp_kelvin", "max_mireds", 2000.), bound("max_color_temp_kelvin", "min_mireds", 6536.))
                        .writable(),
                );
            }
            if color {
                out.push(Cap { kind: "text".into(), ..n("color", "").writable() })
            }
            out
        }
        "climate" => {
            let mut target =
                number("target_temperature", "min_temp", "max_temp", if a["temp_step"].is_number() { "temp_step" } else { "target_temp_step" });
            target.unit = Some("°C".into());
            let modes = json!(["auto", "off", "cool", "heat", "dry", "fan_only"]);
            let mode = choices("mode", ["modes", "hvac_modes"].into_iter().map(|k| &a[k]).find(|v| v.is_array()).unwrap_or(&modes));
            let mut out = vec![n("temperature", "°C"), target, mode];
            // Between two temperatures is all that some of them know, and they refuse a single one.
            if a["supported_features"].as_u64().is_some_and(|f| f & 1 == 0) {
                out.retain(|c| c.id != "target_temperature");
            }
            if a["current_humidity"].is_number() || a["current_humidity_topic"].is_string() {
                out.push(n("humidity", "%"));
            }
            for (id, list, usual) in
                [("fan_mode", "fan_modes", json!(["auto", "low", "medium", "high"])), ("swing_mode", "swing_modes", json!(["on", "off"]))]
            {
                if a[list].is_array() || a[format!("{id}_command_topic")].is_string() {
                    out.push(choices(id, if a[list].is_array() { &a[list] } else { &usual }));
                }
            }
            out
        }
        "water_heater" => {
            let mut target = number("target_temperature", "min_temp", "max_temp", "target_temp_step");
            // The range Home Assistant assumes for a boiler that does not name its own.
            (target.unit, target.min, target.max) = (Some("°C".into()), target.min.or(Some(43.3)), target.max.or(Some(60.)));
            let modes = json!(["off", "eco", "electric", "gas", "heat_pump", "high_demand", "performance"]);
            let list = ["modes", "operation_list"].into_iter().map(|k| &a[k]).find(|v| v.is_array()).unwrap_or(&modes);
            let mut mode = choices("mode", list);
            let mut out = vec![n("water_temperature", "°C")];
            // Home Assistant says what a boiler can be told: a temperature (1), how it heats (2).
            let can = |bit| a["supported_features"].as_u64().is_none_or(|f| f & bit != 0);
            if can(1) {
                out.push(target);
            }
            mode.writable = can(2);
            out.push(mode);
            out
        }
        "vacuum" => {
            let known = ["cleaning", "docked", "paused", "idle", "returning", "error"].map(String::from);
            let mut out = vec![Cap { kind: "enum".into(), options: known.into(), ..n("status", "") }];
            out.extend(actions(
                a,
                &[("start", "start", 8192), ("pause", "pause", 4), ("stop", "stop", 8), ("dock", "return_home", 16), ("locate", "locate", 512)],
            ));
            if a["fan_speed_list"].is_array() {
                out.push(choices("fan_mode", &a["fan_speed_list"]));
            }
            out
        }
        "lawn_mower" => {
            let known = ["docked", "mowing", "paused", "returning", "error"].map(String::from);
            let mut out = vec![Cap { kind: "enum".into(), options: known.into(), ..n("status", "") }];
            out.extend(actions(a, &[("start", "", 1), ("pause", "", 2), ("dock", "", 4)]));
            out
        }
        "media_player" => {
            let can = |bit: u64| a["supported_features"].as_u64().is_some_and(|bits| bits & bit != 0);
            let mut power = Cap::bool("on");
            power.writable = can(128) && can(256);
            let mut out = vec![power, Cap { kind: "text".into(), ..n("status", "") }, Cap { kind: "text".into(), ..n("title", "") }];
            out.extend(actions(a, &[("previous", "", 16), ("play", "", 16384), ("pause", "", 1), ("next", "", 32)]));
            if can(2048) && a["source_list"].is_array() {
                out.push(choices("source", &a["source_list"]));
            }
            if can(4) {
                out.push(n("volume", "%").range(0., 100.).writable());
            }
            if can(8) {
                out.push(Cap::bool("mute").writable());
            }
            out
        }
        "humidifier" => {
            let target = Cap { step: Some(1.), ..n("target_humidity", "%") }
                .range(num(&a["min_humidity"]).unwrap_or(0.), num(&a["max_humidity"]).unwrap_or(100.))
                .writable();
            let mut out = vec![on(), target];
            if a["current_humidity"].is_number() || a["current_humidity_topic"].is_string() {
                out.push(n("humidity", "%"));
            }
            out.extend(["modes", "available_modes"].into_iter().find(|k| a[*k][0].is_string()).map(|k| choices("mode", &a[k])));
            out
        }
        "fan" => {
            let mut out = vec![on()];
            if a["percentage"].is_number() || a["percentage_step"].is_number() || a["percentage_command_topic"].is_string() {
                out.push(n("speed", "%").range(0., 100.).writable());
            }
            if a["preset_modes"][0].is_string() {
                out.push(choices("mode", &a["preset_modes"]));
            }
            out
        }
        "button" | "input_button" => {
            vec![Cap { kind: "action".into(), options: vec!["press".into()], ..n(&slug(name), "").writable() }]
        }
        "camera" => vec![Cap { kind: "stream".into(), ..n("stream", "") }],
        _ => vec![],
    }
}

/// Which names the abilities of a device have been given, by where they come from. Automations and the history know them by these names.
pub type Kept = HashMap<String, String>;

/// The key in `kept` of an ability of this entity. One that is called only by the name of its entity, as a choice or a button, is
/// still the same after the owner has given that another name.
pub fn origin(entity: &str, role: &str, domain: &str, a: &Value, kept: &Kept) -> String {
    let from = format!("{entity} {role}");
    // That there is power was called like the watts once, and automations go by that name.
    let was = format!("{entity} power");
    if role == "powered" && !kept.contains_key(&from) && kept.contains_key(&was) {
        return was;
    }
    let own = fields(domain, a, "");
    if kept.contains_key(&from) || own.len() != 1 || own[0].id == role {
        return from;
    }
    let mut old = kept.iter().filter(|(k, _)| k.rsplit_once(' ').is_some_and(|(of, _)| of == entity));
    match old.next() {
        Some((key, id)) if old.all(|(_, other)| other == id) => key.clone(),
        _ => from,
    }
}

/// What all abilities of this blind or gate end with, if others of the device have the names already: the order of one must not go
/// with the position of another.
pub fn drive(domain: &str, entity: &str, caps: &[Cap], kept: &Kept) -> String {
    // A status may be that of something else.
    let taken = |c: &Cap, n: &str| {
        ["position", "action"].iter().any(|id| c.id == format!("{id}{n}")) || c.id == format!("status{n}") && c.options.iter().any(|o| o == "closing")
    };
    if domain != "cover" {
        return String::new();
    }
    // What a known one tells only later belongs to the same drive.
    if let Some(id) = ["action", "position", "status"].iter().find_map(|role| kept.get(&format!("{entity} {role}"))) {
        return crate::recorder::channel(id).1.to_string();
    }
    let named = |n: &str| kept.values().any(|x| ["position", "action"].iter().any(|id| *x == format!("{id}{n}")));
    let free = |n: &String| !named(n) && !caps.iter().any(|c| taken(c, n));
    std::iter::once(String::new()).chain((2..).map(|i| format!("_{i}"))).find(free).unwrap_or_default()
}

/// Sensors come last: the plain names are for what a device is there for.
pub fn is_sensor(domain: &str) -> bool {
    ["sensor", "binary_sensor"].contains(&domain)
}

/// “Node status: alive” is about the connection, and a gate or a robot says itself what it does.
pub fn status_of_its_own(domain: &str, category: &Value, name: &str, caps: &[Cap], c: &mut Cap) {
    if domain == "sensor" && c.id == "status" && (category == "diagnostic" || caps.iter().any(|x| x.id == "status")) {
        c.id = slug(name);
        if c.id == "status" {
            c.id = "other_status".into()
        }
    }
}

pub fn add(caps: &mut Vec<Cap>, c: Cap, name: &str) -> String {
    add_again(caps, c, name, "", &Kept::new())
}

pub fn add_again(caps: &mut Vec<Cap>, mut c: Cap, name: &str, from: &str, kept: &Kept) -> String {
    // “LED at night” is a switch and “Temperature offset” a temperature, but not the device's own.
    if c.setting && !name.is_empty() {
        c.id = slug(name)
    }
    let taken = |caps: &[Cap], id: &str| caps.iter().any(|x| x.id == id);
    // What is sold and was taken for what is bought does not keep that name.
    let other = |id: &str| {
        let both = (crate::recorder::channel(id).0, crate::recorder::channel(&c.id).0);
        ["energy", "power"].iter().any(|of| both.0 != both.1 && [both.0, both.1].iter().all(|x| x == of || x.strip_suffix("_export") == Some(of)))
    };
    // Nor does a child lock go on as that of a door.
    let door = |id: &str| c.setting && crate::recorder::channel(id).0 == "lock" && crate::recorder::channel(&c.id).0 != "lock";
    if let Some(id) = kept.get(from).filter(|id| !taken(caps, id) && !other(id) && !door(id)) {
        c.id = id.clone();
    } else {
        let base = c.id.clone();
        let mut i = 1;
        while taken(caps, &c.id) || kept.values().any(|id| *id == c.id) {
            i += 1;
            c.id = format!("{base}_{i}")
        }
    }
    if !name.is_empty() {
        c.name = Some(name.to_string())
    }
    let id = c.id.clone();
    caps.push(c);
    id
}

/// The domain of an entity, or something more exact where its settings tell: `ac`, `tv`, `dehumidifier`, `gate`, `gas_valve`.
pub fn nature<'a>(domain: &'a str, a: &Value) -> &'a str {
    let mode = |m: &str| ["modes", "hvac_modes"].iter().any(|k| a[*k].as_array().is_some_and(|v| v.iter().any(|x| x == m)));
    let air = a["swing_modes"].is_array() || a["swing_mode_command_topic"].is_string() || mode("dry") || mode("fan_only");
    match domain {
        // A thermostat may cool too, but it blows no air of its own.
        "climate" if mode("cool") && air => "ac",
        "media_player" if a["device_class"] == "tv" => "tv",
        "humidifier" if a["device_class"] == "dehumidifier" => "dehumidifier",
        "cover" if a["device_class"].as_str().is_some_and(|c| matches!(c, "garage" | "gate" | "door")) => "gate",
        "valve" if a["device_class"] == "gas" => "gas_valve",
        "lawn_mower" => "mower",
        _ => domain,
    }
}

/// A lock on the buttons of a plug or a radiator, and not on a door: Zigbee2MQTT tells both as a lock.
pub fn child_lock(domain: &str, name: &str, a: &Value) -> bool {
    let told = format!("{name} {} {}", text(a, "friendly_name"), text(a, "value_template")).to_lowercase().replace('_', " ");
    (domain == "lock" || domain == "binary_sensor" && a["device_class"] == "lock")
        && ["child lock", "keypad lock", "button lock"].iter().any(|w| told.contains(w))
}

/// Beginnings of words by which a name or a model gives an appliance away. The first match wins.
const NAMES: &[(&str, &[&str])] = &[
    ("dishwasher", &["dishwasher", "посудомо"]),
    ("washer", &["washer", "washing", "washdryer", "стирал"]),
    ("dryer", &["dryer", "сушилк", "сушильн"]),
    ("coffee_machine", &["coffee", "espresso", "кофе"]),
    ("microwave", &["microwave", "микроволн", "свч"]),
    ("stove", &["oven", "stove", "cooktop", "духов", "плита"]),
    ("litter_box", &["litter", "лоток", "лотк"]),
    ("feeder", &["feeder", "petfeeder", "кормуш"]),
    ("planter", &["planter", "flowerpot", "горшок"]),
    ("dehumidifier", &["dehumidif", "осушит"]),
    ("freshener", &["freshener", "purifier", "humidifier", "diffuser", "освежит", "очистит", "увлажн"]),
    ("mower", &["mower", "lawnmower", "газонокос"]),
    ("sprinkler", &["sprinkler", "irrigation", "полив"]),
    ("vacuum", &["vacuum", "roborock", "roomba", "пылесос"]),
    ("tv", &["tv", "television", "телевизор"]),
    ("boiler", &["boiler", "бойлер", "водонагрев"]),
    ("heater", &["heater", "radiator", "convector", "обогрев", "радиатор", "конвектор"]),
    ("appliance", &["fridge", "refrigerator", "freezer", "kettle", "холодильн", "чайник"]),
];

/// Whether the name says that it opens and closes a pipe.
fn is_tap(name: &str) -> bool {
    let name = name.to_lowercase();
    ["valve", "water shut", "stopcock", "absperr", "клапан"].iter().any(|s| name.contains(s))
        // “Ventilator” and “экран” are no taps.
        || name.split(|c: char| !c.is_alphanumeric()).any(|w| w.ends_with("ventil") || w.ends_with("hahn") || w.starts_with("кран"))
}

/// What a tap is, by its name: `valve` shuts off the water of the house, `sprinkler` waters the garden. The tap of a gas pipe or of a
/// radiator is a `switch`: nobody should take it for the water.
pub fn tap(name: &str) -> &'static str {
    let name = format!(" {} ", name.to_lowercase().replace('_', " "));
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    if has(&["garden", "garten", "sprinkler", "irrigat", "watering", "water timer", "lawn", "rasen", "hose", "drip", "bewässer", " rain"])
        || has(&["полив", " сад", "огород", "газон"])
    {
        "sprinkler"
    } else if has(&["radiator", "thermostat", "trv", "heating", "heizkörper", "heizung", "радиатор", "термо", "отоплен", "тёплый пол", "теплый пол"])
        || has(&[" gas", "/gas", " газ"]) && !has(&["water", "wasser", "вод"])
    {
        "switch"
    } else {
        "valve"
    }
}

/// What a plain switch is: a tap if its name says so.
pub fn switched(name: &str) -> &'static str {
    if is_tap(name) { tap(name) } else { "switch" }
}

/// Whether the name says heat pump. A dryer has one too, and is still a dryer.
pub fn heat_pump(name: &str) -> bool {
    let name = name.to_lowercase().replace(['_', '-'], " ");
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    has(&["heat pump", "heatpump", "wärmepumpe", "waermepumpe", "тепловой насос", "теплонасос"]) && !has(&["dryer", "trockner", "сушил"])
}

pub fn kind(caps: &[Cap], model: &str, domains: &[&str]) -> String {
    let m = model.to_lowercase();
    let has = |id: &str| caps.iter().any(|c| c.id == id);
    let like = |words: &[&str]| words.iter().any(|s| m.contains(s));
    // TVOC is what an air sensor measures.
    let words: Vec<&str> = m.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.starts_with("tvoc")).collect();
    let named = NAMES.iter().find(|(_, starts)| words.iter().any(|w| starts.iter().any(|s| w.starts_with(s))));
    let named = if heat_pump(&m) {
        Some("heat_pump")
    } else if like(&["water heater", "water_heater"]) {
        Some("boiler")
    } else {
        named.map(|(kind, _)| *kind)
    };
    let water = match domains.contains(&"valve") {
        true => tap(&m),
        false if domains.contains(&"switch") => switched(&m),
        false => "switch",
    };
    let water = (water != "switch").then_some(if has("soil_moisture") { "sprinkler" } else { water });
    // A door or leak sensor on a washing machine carries its name too, but nothing that shows it at work.
    let works = ["status", "program", "progress", "remaining", "on", "power", "energy", "soil_moisture"].iter().any(|c| has(c))
        || caps.iter().any(|c| c.kind == "action");
    let climate = ["temperature", "humidity", "co2", "pressure"].iter().any(|c| has(c));
    let guard = ["leak", "smoke", "gas_leak", "motion", "occupancy"].iter().any(|c| has(c));
    if domains.contains(&"camera") {
        "camera"
    } else if let Some(d) = ["vacuum", "mower", "ac", "tv", "dehumidifier", "gate"].into_iter().find(|d| domains.contains(d)) {
        d
    } else if domains.contains(&"water_heater") {
        if named == Some("heat_pump") { "heat_pump" } else { "boiler" }
    } else if domains.contains(&"media_player") {
        if named == Some("tv") { "tv" } else { "media" }
    } else if domains.contains(&"humidifier") {
        "freshener"
    } else if domains.contains(&"climate") {
        match named {
            Some("heat_pump") => "heat_pump",
            Some("heater") if !like(&["thermostat", "trv", "valve", "термостат", "термоголов"]) => "heater",
            _ => "thermostat",
        }
    } else if let Some(k) = water {
        k
    } else if let Some(k) = named.filter(|_| works && !guard && !like(&["plug", "outlet", "socket"]) && domains.iter().any(|d| *d != "light")) {
        k
    } else if domains.contains(&"lock") {
        // Before its own lamp: doors are watched over.
        "lock"
    } else if domains.contains(&"light") {
        "light"
    } else if domains.contains(&"cover") {
        "cover"
    } else if like(&["evse", "wallbox", "ev charger", "ev_charger"]) {
        "ev_charger"
    } else if like(&["solar", "inverter"]) {
        "solar"
    } else if has("soil_moisture") {
        "planter"
    } else if like(&["weather"]) || has("wind_speed") || has("rain") {
        "weather"
    } else if has("smoke") {
        "smoke"
    } else if has("gas_leak") {
        "gas_leak"
    } else if has("water") {
        "water_meter"
    } else if has("gas") && !has("energy") && !has("power") {
        "gas_meter"
    } else if has("leak") {
        "leak"
    } else if has("lock") {
        // A sensor that only tells whether it is locked is watched over as well.
        "lock"
    } else if has("contact") {
        "contact"
    } else if has("motion") || has("occupancy") {
        "motion"
    } else if has("soc") || like(&["battery storage", "powerwall", "home battery"]) {
        "battery"
    } else if like(&["plug", "outlet", "socket"]) || has("on") && (has("power") || has("energy")) {
        "plug"
    } else if has("on") {
        "switch"
    } else if ["power", "power_export", "energy", "energy_export"].iter().any(|c| has(c)) || has("voltage") && !has("battery") && !climate {
        "meter"
    } else if climate {
        "climate_sensor"
    } else {
        // Also a remote: that there is a battery in it does not make it one for the house.
        "other"
    }
    .into()
}

pub fn rgb(v: &Value) -> Option<[u8; 3]> {
    let s = v.as_str()?.strip_prefix('#')?;
    if s.len() != 6 {
        return None;
    }
    let mut bytes = [0; 3];
    hex::decode_to_slice(s, &mut bytes).ok()?;
    Some(bytes)
}

pub fn color(mode: &str, v: &Value) -> Option<Value> {
    let list = if let Some(s) = v.as_str() { json!(s.split(',').take(5).collect::<Vec<_>>()) } else { Value::Null };
    let read = |index: usize, key: &str| num(&v[key]).or_else(|| num(&v[index])).or_else(|| num(&list[index]));
    let values = match mode {
        "hs" => {
            let h = read(0, "h")?.rem_euclid(360.) / 60.;
            let s = (read(1, "s")? / 100.).clamp(0., 1.);
            [5., 3., 1.].map(|n| {
                let k = (n + h) % 6.;
                255. * (1. - s * k.min(4. - k).clamp(0., 1.))
            })
        }
        "xy" => {
            let (x, y) = (read(0, "x")?, read(1, "y")?);
            if !(0.0..=1.).contains(&x) || y <= 0. || y > 1. {
                return None;
            }
            let z = 1. - x - y;
            let channels =
                [1.656492 * x - 0.354851 * y - 0.255038 * z, -0.707196 * x + 1.655397 * y + 0.036152 * z, 0.051713 * x - 0.121364 * y + 1.011530 * z];
            let peak = channels.into_iter().fold(0., f64::max);
            if peak <= 0. {
                return None;
            }
            channels.map(|x| {
                let x = x / peak;
                255. * if x <= 0.0031308 { 12.92 * x } else { 1.055 * x.powf(1. / 2.4) - 0.055 }
            })
        }
        _ => {
            // Light of its own white LEDs is light, too.
            let white = match mode {
                "rgbw" => read(3, "w").unwrap_or(0.),
                "rgbww" => read(3, "c").unwrap_or(0.).max(read(4, "w").unwrap_or(0.)),
                _ => 0.,
            };
            [read(0, "r")?, read(1, "g")?, read(2, "b")?].map(|x| (x + white).min(255.))
        }
    };
    Some(json!(format!("#{}", hex::encode(values.map(|x| x.round() as u8)))))
}

pub fn color_command(mode: &str, [r, g, b]: [u8; 3]) -> Value {
    let a = [r, g, b].map(|v| v as f64 / 255.);
    match mode {
        "hs" => {
            let [r, g, b] = a;
            let max = r.max(g).max(b);
            let delta = max - r.min(g).min(b);
            let h = if delta == 0. {
                0.
            } else if max == r {
                ((g - b) / delta).rem_euclid(6.)
            } else if max == g {
                (b - r) / delta + 2.
            } else {
                (r - g) / delta + 4.
            };
            json!({"h":h*60.,"s":if max==0.{0.}else{delta/max*100.}})
        }
        "xy" => {
            let [r, g, b] = a.map(|v| if v > 0.04045 { ((v + 0.055) / 1.055).powf(2.4) } else { v / 12.92 });
            let x = r * 0.664511 + g * 0.154324 + b * 0.162028;
            let y = r * 0.283881 + g * 0.668433 + b * 0.047685;
            let sum = (x + y + r * 0.000088 + g * 0.072310 + b * 0.986039).max(f64::EPSILON);
            json!({"x":x/sum,"y":y/sum})
        }
        _ => json!({"r":r,"g":g,"b":b}),
    }
}
