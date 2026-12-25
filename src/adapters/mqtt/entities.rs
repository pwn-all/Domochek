//! Capability conventions shared by MQTT discovery and Home Assistant.
use crate::model::Capability as Cap;
use serde_json::{Value, json};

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

fn sensor_id(domain: &str, class: &str, name: &str) -> String {
    let id = slug(name);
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
        "pm2_5" | "pm2.5" => "pm25",
        "wind_speed" if id.contains("direction") => "wind_direction",
        "energy" if id.contains("export") || id.contains("returned") || id.contains("feed_in") => "energy_export",
        "wind_speed" if id.contains("gust") => "wind_gust",
        "battery" if id.contains("soc") || id.contains("state_of_charge") => "soc",
        "" | "enum" | "duration" => {
            // Appliances and pet devices: what a maker calls a reading, and what it is called here.
            for (words, field) in ROLES {
                if words.iter().any(|w| id == *w || id.ends_with(&format!("_{w}"))) {
                    return (*field).into();
                }
            }
            for field in [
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
                if id == field || id.ends_with(&format!("_{field}")) {
                    return field.into();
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
        "C" => ("°C", 1., 0.),
        "kW" => ("W", 1000., 0.),
        "mW" => ("W", 0.001, 0.),
        "Wh" => ("kWh", 0.001, 0.),
        "MWh" => ("kWh", 1000., 0.),
        "m3" => ("m³", 1., 0.),
        "L" => ("m³", 0.001, 0.),
        "gal" => ("m³", 0.003785411784, 0.),
        "ft³" => ("m³", 0.028316846592, 0.),
        "CCF" => ("m³", 2.8316846592, 0.),
        "km/h" => ("m/s", 1. / 3.6, 0.),
        "mph" => ("m/s", 0.44704, 0.),
        "kn" | "knots" => ("m/s", 0.514444, 0.),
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
        _ => (unit, 1., 0.),
    }
}

pub fn unit(a: &Value) -> &str {
    a["temperature_unit"].as_str().unwrap_or_else(|| text(a, "unit_of_measurement"))
}

pub fn normalize(a: &Value, x: f64) -> f64 {
    let (_, scale, offset) = conversion(unit(a));
    x * scale + offset
}
pub fn wire(a: &Value, x: f64) -> f64 {
    let (_, scale, offset) = conversion(unit(a));
    (x - offset) / scale
}

/// A tap tells its flow in litres a minute. Gas and the air of a ventilation unit are counted alike and keep the unit of their sensor.
pub fn litres(cap: &mut Cap, unit: &mut Value) -> bool {
    let water = format!("water {}", unit.as_str().unwrap_or_default());
    let known = cap.id.starts_with("flow") && conversion(&water).0 == "L/min";
    if known {
        (cap.unit, *unit) = (Some("L/min".into()), json!(water));
    }
    known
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
            let u = conversion(unit(a)).0;
            let c = match domain {
                // The class of a gas meter and of a gas alarm has the same name.
                "binary_sensor" => Cap::bool(if id == "gas" { "gas_leak" } else { &id }),
                "number" => number(&id, "min", "max", "step"),
                _ if u.is_empty()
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
                            | "energy"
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
            let color = ["hs", "xy", "rgb", "rgbw", "rgbww"].iter().any(|m| has(m)) || a["rgb_color"].is_array();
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
            vec![n("water_temperature", "°C"), target, choices("mode", list)]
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

pub fn add(caps: &mut Vec<Cap>, mut c: Cap, name: &str) -> String {
    // “LED at night” is a switch and “Temperature offset” a temperature, but not the device's own.
    if c.setting && !name.is_empty() {
        c.id = slug(name)
    }
    let base = c.id.clone();
    let mut i = 1;
    while caps.iter().any(|x| x.id == c.id) {
        i += 1;
        c.id = format!("{base}_{i}")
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
    let named = NAMES.iter().find(|(_, starts)| m.split(|c: char| !c.is_alphanumeric()).any(|w| starts.iter().any(|s| w.starts_with(s))));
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
    } else if has("power") || has("energy") || has("voltage") {
        "meter"
    } else if has("temperature") || has("humidity") || has("co2") || has("pressure") {
        "climate_sensor"
    } else if has("battery") {
        "battery"
    } else {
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
    let list = if let Some(s) = v.as_str() { json!(s.split(',').take(4).collect::<Vec<_>>()) } else { Value::Null };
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
        _ => [read(0, "r")?, read(1, "g")?, read(2, "b")?],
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
