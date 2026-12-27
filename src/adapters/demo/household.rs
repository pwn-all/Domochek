//! What virtual appliances do on their own: programs run, tanks fill, a cat comes and goes.
//! Their minutes are short, so that a whole washing programme can be watched.

use super::noise;
use crate::model::Capability;
use chrono::{Local, TimeZone};
use serde_json::{Map, Value, json};

type State = Map<String, Value>;

pub(super) const KINDS: &[(&str, &str)] = &[
    ("vacuum", "Robot vacuum"),
    ("heater", "Heater"),
    ("ac", "Air conditioner"),
    ("dehumidifier", "Dehumidifier"),
    ("freshener", "Air freshener"),
    ("boiler", "Water heater"),
    ("heat_pump", "Heat pump"),
    ("valve", "Main water valve"),
    ("planter", "Smart flower pot"),
    ("feeder", "Pet feeder"),
    ("litter_box", "Cat toilet"),
    ("mower", "Robot mower"),
    ("sprinkler", "Sprinkler"),
    ("stove", "Oven"),
    ("microwave", "Microwave"),
    ("coffee_machine", "Coffee machine"),
    ("dishwasher", "Dishwasher"),
    ("washer", "Washing machine"),
    ("dryer", "Tumble dryer"),
    ("tv", "TV"),
    ("media", "Speaker"),
];

pub(super) fn capabilities(kind: &str) -> Option<Vec<Capability>> {
    let n = Capability::number;
    let on = || Capability::bool("on").writable();
    let status = |options: &[&str]| Capability::list("status", "enum", options);
    let choice = |id: &str, options: &[&str]| Capability::list(id, "enum", options).writable();
    let action = |options: &[&str]| Capability::list("action", "action", options).writable();
    let target = |min, max, step| Capability { step: Some(step), ..n("target_temperature", "°C").writable().range(min, max) };
    let minutes = |max, step| Capability { step: Some(step), ..n("duration", "min").writable().range(step, max) };
    let child_lock = || Capability { setting: true, ..Capability::bool("child_lock").writable() };
    let named = |cap: Capability, name: &str| Capability { name: Some(name.into()), ..cap };
    let program = ["idle", "running", "paused", "done"];
    let player = ["previous", "play", "pause", "next"];
    let volume = || n("volume", "%").writable().range(0.0, 100.0);
    let laundry = ["cotton", "synthetics", "delicate", "quick"];
    Some(match kind {
        "vacuum" => vec![
            status(&["docked", "cleaning", "paused", "returning"]),
            action(&["start", "pause", "dock"]),
            choice("fan_mode", &["quiet", "standard", "strong"]),
            n("battery", "%"),
            n("area", "m²"),
            n("waste", "%"),
        ],
        "heater" => vec![on(), n("temperature", "°C"), target(5.0, 30.0, 0.5), n("power", "W"), child_lock()],
        "ac" => vec![
            n("temperature", "°C"),
            target(16.0, 30.0, 0.5),
            choice("mode", &["off", "auto", "cool", "heat", "dry", "fan_only"]),
            choice("fan_mode", &["auto", "low", "medium", "high"]),
            choice("swing_mode", &["off", "on"]),
            n("power", "W"),
        ],
        "dehumidifier" => vec![
            on(),
            n("humidity", "%"),
            Capability { step: Some(5.0), ..n("target_humidity", "%").writable().range(30.0, 70.0) },
            n("tank", "%"),
            n("power", "W"),
        ],
        "freshener" => vec![on(), choice("intensity", &["low", "medium", "high"]), n("liquid", "%"), n("power", "W")],
        "boiler" => {
            vec![n("water_temperature", "°C"), target(35.0, 75.0, 1.0), choice("mode", &["off", "eco", "performance"]), n("power", "W")]
        }
        "heat_pump" => vec![
            n("temperature", "°C"),
            target(10.0, 30.0, 0.5),
            choice("mode", &["off", "auto", "heat", "cool"]),
            n("water_temperature", "°C"),
            named(Capability::bool("hot_water_boost").writable(), "More hot water"),
            named(n("supply_temperature", "°C"), "Flow temperature"),
            named(n("return_temperature", "°C"), "Return temperature"),
            named(n("outdoor_temperature", "°C"), "Outdoor temperature"),
            named(Capability::bool("compressor"), "Compressor"),
            named(Capability::bool("defrost"), "Defrosting"),
            named(n("cop", ""), "Heat per electricity (COP)"),
            n("power", "W"),
            // Writable, so that one can see what a fault looks like.
            named(Capability::bool("failure").writable(), "Fault"),
        ],
        // It counts nothing: the virtual water meter does, and the same litres would be there twice.
        "valve" => vec![on(), n("flow", "L/min"), n("water_temperature", "°C")],
        "planter" => vec![n("soil_moisture", "%"), status(&["ready", "watering"]), action(&["water"]), on(), n("water_level", "%"), n("power", "W")],
        "feeder" => vec![
            status(&["ready", "feeding"]),
            action(&["feed"]),
            n("portions", ""),
            n("food", "%"),
            n("battery", "%"),
            Capability { step: Some(5.0), setting: true, ..n("portion", "g").writable().range(5.0, 60.0) },
        ],
        "litter_box" => {
            vec![status(&["ready", "occupied", "cleaning"]), action(&["clean"]), n("visits", ""), n("waste", "%"), n("litter", "%"), child_lock()]
        }
        "mower" => {
            vec![status(&["docked", "mowing", "paused", "returning"]), action(&["start", "pause", "dock"]), n("battery", "%")]
        }
        "sprinkler" => vec![on(), n("remaining", "min"), Capability { setting: true, ..minutes(60.0, 5.0) }],
        "stove" => vec![
            status(&["idle", "heating", "running", "done"]),
            action(&["start", "stop"]),
            choice("program", &["bake", "grill", "convection"]),
            target(50.0, 250.0, 5.0),
            minutes(180.0, 5.0),
            n("oven_temperature", "°C"),
            n("progress", "%"),
            n("remaining", "min"),
            n("power", "W"),
            child_lock(),
        ],
        "microwave" => vec![
            status(&program),
            action(&["start", "pause", "stop"]),
            choice("program", &["heat", "defrost", "grill"]),
            minutes(30.0, 1.0),
            n("progress", "%"),
            n("remaining", "min"),
            n("power", "W"),
        ],
        "coffee_machine" => vec![
            status(&["idle", "running", "done"]),
            action(&["start", "stop"]),
            choice("program", &["espresso", "coffee", "cappuccino"]),
            n("progress", "%"),
            n("water_level", "%"),
            n("beans", "%"),
            n("waste", "%"),
            n("power", "W"),
        ],
        "dishwasher" | "washer" | "dryer" => {
            let mut out = vec![
                status(&program),
                action(&["start", "pause", "stop"]),
                choice("program", if kind == "dishwasher" { &["eco", "auto", "quick", "intensive"] } else { &laundry }),
            ];
            if kind == "washer" {
                out.push(Capability { step: Some(200.0), ..n("spin", "rpm").writable().range(400.0, 1400.0) });
            }
            out.extend([n("progress", "%"), n("remaining", "min"), n("power", "W"), child_lock()]);
            out
        }
        "tv" => vec![
            on(),
            status(&["off", "playing", "paused"]),
            action(&player),
            choice("source", &["TV", "HDMI 1", "HDMI 2", "Apps"]),
            volume(),
            Capability::bool("mute").writable(),
            n("power", "W"),
        ],
        "media" => vec![on(), status(&["off", "playing", "paused"]), action(&player), volume(), Capability::bool("mute").writable()],
        _ => return None,
    })
}

pub(super) fn initial(kind: &str) -> Value {
    match kind {
        "vacuum" => json!({ "status": "docked", "fan_mode": "standard", "battery": 100, "area": 0, "waste": 20 }),
        "heater" => json!({ "on": true, "target_temperature": 22, "child_lock": false }),
        "ac" => json!({ "target_temperature": 23, "mode": "auto", "fan_mode": "auto", "swing_mode": "on" }),
        "dehumidifier" => json!({ "on": true, "target_humidity": 45, "tank": 35 }),
        "freshener" => json!({ "on": true, "intensity": "medium", "liquid": 70 }),
        "boiler" => json!({ "water_temperature": 52, "target_temperature": 55, "mode": "eco" }),
        "heat_pump" => {
            json!({ "target_temperature": 21.5, "mode": "auto", "water_temperature": 48, "hot_water_boost": false, "supply_temperature": 30,
                "return_temperature": 29.5, "compressor": false, "defrost": false, "cop": 0, "failure": false })
        }
        "valve" => json!({ "on": true, "flow": 0 }),
        "planter" => json!({ "status": "ready", "soil_moisture": 48, "water_level": 80, "on": true }),
        "feeder" => json!({ "status": "ready", "food": 75, "portions": 2, "portion": 20 }),
        "litter_box" => json!({ "status": "ready", "waste": 30, "litter": 80, "visits": 3, "child_lock": false }),
        "mower" => json!({ "status": "docked", "battery": 100 }),
        "sprinkler" => json!({ "on": false, "duration": 10, "remaining": 0 }),
        "stove" => {
            json!({ "status": "idle", "program": "bake", "target_temperature": 180, "oven_temperature": 22, "duration": 30, "progress": 0, "remaining": 0, "child_lock": false })
        }
        "microwave" => json!({ "status": "idle", "program": "heat", "duration": 3, "progress": 0, "remaining": 0 }),
        "coffee_machine" => json!({ "status": "idle", "program": "cappuccino", "progress": 0, "water_level": 70, "beans": 60, "waste": 25 }),
        "dishwasher" => json!({ "status": "idle", "program": "eco", "progress": 0, "remaining": 0, "child_lock": false }),
        "washer" => json!({ "status": "idle", "program": "cotton", "spin": 1000, "progress": 0, "remaining": 0, "child_lock": false }),
        "dryer" => json!({ "status": "idle", "program": "cotton", "progress": 0, "remaining": 0, "child_lock": false }),
        "tv" => json!({ "on": false, "status": "off", "source": "TV", "volume": 25, "mute": false }),
        "media" => json!({ "on": false, "status": "off", "volume": 30, "mute": false }),
        _ => Value::Null,
    }
}

fn number(s: &State, k: &str) -> f64 {
    s.get(k).and_then(Value::as_f64).unwrap_or_default()
}
fn text<'a>(s: &'a State, k: &str) -> &'a str {
    s.get(k).and_then(Value::as_str).unwrap_or_default()
}
fn is(s: &State, k: &str) -> bool {
    s.get(k).and_then(Value::as_bool) == Some(true)
}
fn set(s: &mut State, k: &str, v: impl Into<Value>) {
    s.insert(k.into(), v.into());
}
/// Adds to a level that runs from 0 to 100.
fn pour(s: &mut State, k: &str, by: f64) {
    set(s, k, ((number(s, k) + by).clamp(0.0, 100.0) * 1e6).round() / 1e6)
}
/// Moves a temperature towards `to`, at most `by` degrees.
fn drift_to(s: &mut State, k: &str, to: f64, by: f64) {
    let v = number(s, k);
    set(s, k, ((v + (to - v).clamp(-by, by)) * 10.0).round() / 10.0)
}

/// Length of the chosen programme in its own minutes, and how many seconds such a minute really takes.
fn program(kind: &str, s: &State) -> Option<(f64, f64)> {
    let by_name = |list: [f64; 4]| match text(s, "program") {
        "cotton" | "eco" => list[0],
        "synthetics" | "auto" => list[1],
        "delicate" | "intensive" => list[2],
        _ => list[3],
    };
    Some(match kind {
        "washer" => (by_name([120.0, 75.0, 50.0, 30.0]), 1.0),
        "dryer" => (by_name([90.0, 60.0, 45.0, 30.0]), 1.0),
        "dishwasher" => (by_name([180.0, 120.0, 150.0, 30.0]), 1.0),
        "stove" => (number(s, "duration").max(1.0), 2.0),
        "microwave" => (number(s, "duration").max(1.0), 10.0),
        "coffee_machine" => (1.0, 30.0),
        _ => return None,
    })
}

/// Until the air is as dry as wanted, or its tank is full.
fn dries(s: &State) -> bool {
    number(s, "tank") < 100.0 && number(s, "humidity") > number(s, "target_humidity")
}

/// Watts drawn now; None for kinds without a power reading.
pub(super) fn draw(kind: &str, s: &State) -> Option<f64> {
    let (on, status) = (is(s, "on"), text(s, "status"));
    let running = |full: f64| if status == "running" { full } else { 1.0 };
    let standby = |full: f64, idle: f64| if on { full } else { idle };
    Some(match kind {
        "heater" => standby(if number(s, "temperature") < number(s, "target_temperature") { 1500.0 } else { 5.0 }, 0.5),
        "ac" => match text(s, "mode") {
            "off" => 2.0,
            "fan_only" => 40.0,
            _ => 850.0,
        },
        "dehumidifier" => standby(if dries(s) { 290.0 } else { 3.0 }, 1.0),
        "freshener" => standby(6.0, 0.3),
        "boiler" => match text(s, "mode") {
            "off" => 0.0,
            // It cools by three degrees before it heats again, and then up to the end.
            m if number(s, "water_temperature") < number(s, "target_temperature") - if number(s, "power") > 100.0 { 0.0 } else { 3.0 } => {
                if m == "eco" { 1200.0 } else { 2000.0 }
            }
            _ => 3.0,
        },
        "heat_pump" if is(s, "defrost") => 900.0,
        // The colder it is, the more heat the house wants and the less of it comes for a watt.
        "heat_pump" if is(s, "compressor") => {
            let heat = (3000.0 + 200.0 * (15.0 - number(s, "outdoor_temperature"))).clamp(3000.0, 9000.0);
            (heat / number(s, "cop").max(1.0)).round()
        }
        "heat_pump" => 12.0,
        "planter" => standby(14.0, 1.0),
        "stove" if status == "heating" => 2200.0,
        "stove" => running(900.0),
        "microwave" => running(1100.0),
        "coffee_machine" => running(1300.0),
        "dishwasher" => running(1200.0),
        "washer" => running(500.0),
        "dryer" => running(900.0),
        "tv" => standby(95.0, 0.6),
        _ => return None,
    })
}

/// What follows from the rest of the state: time left and power.
fn settle(kind: &str, s: &mut State) {
    if let Some((minutes, _)) = program(kind, s) {
        let busy = matches!(text(s, "status"), "running" | "paused" | "heating");
        // A few seconds are no minute more.
        let left = minutes * (1.0 - number(s, "progress") / 100.0) - 0.05;
        set(s, "remaining", if busy { left.max(0.0).ceil() } else { 0.0 });
    }
    if kind == "valve" && !is(s, "on") {
        set(s, "flow", 0.0);
    }
    if let Some(w) = draw(kind, s) {
        set(s, "power", w);
    }
}

/// A heat pump that warms the house in turns of twenty minutes, longer ones in the cold, and now and then the tank.
fn pump(s: &mut State, seed: u64, t: i64, dt: f64) {
    let (out, water, mode) = (number(s, "outdoor_temperature"), number(s, "water_temperature"), text(s, "mode").to_string());
    let cools = mode == "cool" || mode == "auto" && out > 24.0;
    let heats = mode == "heat" || mode == "auto" && out < 18.0;
    let short = (number(s, "target_temperature") - number(s, "temperature")) * if cools { -1.0 } else { 1.0 };
    let colder = if cools { out - 16.0 } else { 20.0 - out };
    let share = colder / 28.0 + short / 4.0;
    let turn = (t + (seed % 1200) as i64).rem_euclid(1200) as f64 / 1200.0;
    // Once it has begun with the tank, which its hot flow shows, it goes on to the end.
    let begun = is(s, "compressor") && number(s, "supply_temperature") > water + 1.0;
    let boost = is(s, "hot_water_boost");
    let tank = boost || mode != "off" && (water < 44.0 || begun && water < 50.0);
    let runs = tank || (heats || cools) && short > -1.0 && turn < share;
    // The tank is not left half warm for it.
    let defrosts = runs && !tank && !cools && out < 5.0 && t.rem_euclid(2700) < 240;
    if tank {
        drift_to(s, "water_temperature", if boost { 55.0 } else { 50.0 }, 0.02 * dt);
    } else if t.rem_euclid(120) < dt as i64 {
        drift_to(s, "water_temperature", 21.0, 0.1);
    }
    if boost && number(s, "water_temperature") >= 55.0 {
        set(s, "hot_water_boost", false);
    }
    let (flow, spread) = match (runs, tank) {
        _ if defrosts => (25.0, 1.0),
        (_, true) => (number(s, "water_temperature") + 6.0, 5.0),
        (true, _) if cools => (12.0, -4.0),
        (true, _) => ((30.0 + 0.6 * (20.0 - out)).clamp(25.0, 50.0), 5.0),
        _ => (number(s, "temperature") + 3.0, 0.5),
    };
    // Hot at once for the tank: that is how the next round knows what has begun.
    let speed = if tank {
        10.0
    } else if runs {
        3.0
    } else {
        0.05
    };
    drift_to(s, "supply_temperature", flow, speed * dt);
    let flow = number(s, "supply_temperature");
    set(s, "return_temperature", ((flow - spread) * 10.0).round() / 10.0);
    let cop = 0.45 * (flow + 273.0) / (flow - out).abs().max(15.0);
    set(s, "cop", if runs && !defrosts { (cop.clamp(1.0, 5.5) * 10.0).round() / 10.0 } else { 0.0 });
    set(s, "compressor", runs);
    set(s, "defrost", defrosts);
}

/// Somebody has pressed a button or changed a value.
pub(super) fn act(kind: &str, s: &mut State, cap: &str, v: &Value) {
    let status = text(s, "status").to_string();
    match (cap, v.as_str().unwrap_or_default()) {
        ("action", "start") if matches!(kind, "vacuum" | "mower") => {
            if status != "paused" && kind == "vacuum" {
                set(s, "area", 0.0);
            }
            set(s, "status", if kind == "mower" { "mowing" } else { "cleaning" });
        }
        ("action", "start") => {
            if status != "paused" {
                set(s, "progress", 0.0);
            }
            set(s, "status", if kind == "stove" { "heating" } else { "running" });
        }
        ("action", "pause") if matches!(status.as_str(), "running" | "cleaning" | "mowing" | "returning" | "playing") => set(s, "status", "paused"),
        ("action", "stop") => {
            set(s, "status", "idle");
            set(s, "progress", 0.0);
        }
        ("action", "dock") if status != "docked" => set(s, "status", "returning"),
        ("action", "play" | "next" | "previous") => {
            set(s, "on", true);
            set(s, "status", "playing");
        }
        ("action", "feed") => {
            set(s, "status", "feeding");
            set(s, "portions", number(s, "portions") + 1.0);
            pour(s, "food", -number(s, "portion") / 5.0);
        }
        ("action", "clean") => {
            set(s, "status", "cleaning");
            set(s, "waste", 0.0);
        }
        ("action", "water") => {
            set(s, "status", "watering");
            pour(s, "soil_moisture", 30.0);
            pour(s, "water_level", -8.0);
        }
        ("action", _) => {}
        ("on", _) if kind == "sprinkler" => {
            set(s, "on", v.clone());
            set(s, "remaining", if v == true { number(s, "duration") } else { 0.0 });
        }
        ("on", _) if matches!(kind, "tv" | "media") => {
            set(s, "on", v.clone());
            set(s, "status", if v == true { "playing" } else { "off" });
        }
        _ => set(s, cap, v.clone()),
    }
    settle(kind, s);
}

/// `dt` seconds pass; the status has not changed for `since` seconds.
pub(super) fn step(kind: &str, s: &mut State, seed: u64, t: i64, since: i64, dt: f64) {
    let status = text(s, "status").to_string();
    match (kind, status.as_str()) {
        ("vacuum", "cleaning") => {
            pour(s, "battery", -0.15 * dt);
            pour(s, "waste", 0.05 * dt);
            set(s, "area", (number(s, "area") + 0.3 * dt).round());
            if number(s, "area") >= 60.0 || number(s, "battery") < 20.0 {
                set(s, "status", "returning");
            }
        }
        ("vacuum" | "mower", "returning") if since >= 12 => set(s, "status", "docked"),
        ("vacuum" | "mower", "docked") => pour(s, "battery", 0.3 * dt),
        ("mower", "mowing") => {
            pour(s, "battery", -0.1 * dt);
            if number(s, "battery") < 20.0 {
                set(s, "status", "returning");
            }
        }
        // A minute of watering takes six seconds.
        ("sprinkler", _) if is(s, "on") => {
            let left = number(s, "remaining") - dt / 6.0;
            let left = if left < 0.01 { 0.0 } else { (left * 10000.0).round() / 10000.0 };
            set(s, "remaining", left);
            if left == 0.0 {
                set(s, "on", false);
            }
        }
        ("feeder", "feeding") | ("planter", "watering") if since >= 5 => set(s, "status", "ready"),
        // Dry soil waters itself, or a plant nobody looks at would complain for ever.
        ("planter", "ready") if number(s, "soil_moisture") < 12.0 && number(s, "water_level") > 5.0 => act(kind, s, "action", &json!("water")),
        ("litter_box", "ready") if t % 600 < 10 && noise(seed, t / 600) > 0.4 => set(s, "status", "occupied"),
        ("litter_box", "occupied") if since >= 20 => {
            set(s, "status", "cleaning");
            set(s, "visits", number(s, "visits") + 1.0);
            pour(s, "waste", 6.0);
            pour(s, "litter", -2.0);
        }
        ("litter_box", "cleaning") if since >= 12 => set(s, "status", "ready"),
        ("stove", "heating") if number(s, "oven_temperature") >= number(s, "target_temperature") => set(s, "status", "running"),
        (_, "running") => {
            let step = program(kind, s).map_or(0.0, |(minutes, pace)| 100.0 * dt / (minutes * pace));
            pour(s, "progress", step);
            // What is missing now was lost by rounding.
            if number(s, "progress") + step / 2.0 >= 100.0 {
                set(s, "progress", 100.0);
                set(s, "status", "done");
                if kind == "coffee_machine" {
                    pour(s, "water_level", -8.0);
                    pour(s, "beans", -5.0);
                    pour(s, "waste", 7.0);
                }
            }
        }
        (_, "done") if since >= 120 => act(kind, s, "action", &json!("stop")),
        _ => {}
    }
    match kind {
        // The target may change while it bakes.
        "stove" if matches!(status.as_str(), "heating" | "running") => drift_to(s, "oven_temperature", number(s, "target_temperature"), 12.0 * dt),
        "stove" => drift_to(s, "oven_temperature", 22.0, 2.0 * dt),
        "planter" => pour(s, "soil_moisture", -0.01 * dt),
        "dehumidifier" if is(s, "on") && dries(s) => pour(s, "tank", 0.05 * dt),
        "freshener" if is(s, "on") => pour(s, "liquid", -0.01 * dt),
        "boiler" if text(s, "mode") == "off" => drift_to(s, "water_temperature", 21.0, 0.05 * dt),
        "boiler" if number(s, "power") > 100.0 => drift_to(s, "water_temperature", number(s, "target_temperature"), 0.2 * dt),
        // By a tenth of a degree now and then: less than that is lost where temperatures are rounded.
        "boiler" if t.rem_euclid(10) < dt as i64 => drift_to(s, "water_temperature", 21.0, 0.1),
        "heat_pump" => pump(s, seed, t, dt),
        // Somebody washes hands or takes a shower, less often at night. When it is wet somewhere an automation has to close it.
        "valve" if is(s, "on") => {
            let awake = (6.0..23.0).contains(&super::hour(t));
            let more = noise(seed, t / 40) - if awake { 0.5 } else { 0.95 };
            set(s, "flow", if more > 0.0 { ((3.0 + 18.0 * more) * 10.0).round() / 10.0 } else { 0.0 });
        }
        _ => {}
    }
    // Somebody refills and empties things within a few minutes.
    if noise(seed ^ 5, t / 120) > 0.3 {
        for (cap, limit, fresh) in [
            ("food", 3.0, 100.0),
            ("water_level", 5.0, 100.0),
            ("beans", 3.0, 100.0),
            ("liquid", 3.0, 100.0),
            ("litter", 3.0, 100.0),
            ("waste", 97.0, 0.0),
            ("tank", 100.0, 0.0),
        ] {
            if s.contains_key(cap) && if fresh > limit { number(s, cap) <= limit } else { number(s, cap) >= limit } {
                set(s, cap, fresh);
            }
        }
    }
    let day = |t| Local.timestamp_opt(t, 0).unwrap().date_naive();
    if day(t) != day(t - dt.ceil() as i64) {
        for cap in ["portions", "visits"].into_iter().filter(|c| s.contains_key(*c)).collect::<Vec<_>>() {
            set(s, cap, 0.0);
        }
    }
    settle(kind, s);
}

/// Average watts at an hour of an earlier day, so that charts have a past.
pub(super) fn habit(kind: &str, hour: f64, day: i64) -> Option<f64> {
    let (from, to, watts, idle) = match kind {
        "heater" => (18.0, 23.0, 700.0, 5.0),
        "ac" => (13.0, 16.0, 350.0, 2.0),
        "dehumidifier" => (9.0, 12.0, 290.0, 1.0),
        "freshener" => (7.0, 23.0, 6.0, 0.3),
        "boiler" => (6.0, 8.0, 1200.0, 3.0),
        "heat_pump" => (4.0, 9.0, 1100.0, 350.0),
        "planter" => (8.0, 20.0, 14.0, 1.0),
        "stove" => (18.0, 19.0, 900.0, 1.0),
        "microwave" => (8.0, 8.5, 200.0, 1.0),
        "coffee_machine" => (7.0, 8.0, 160.0, 1.0),
        "dishwasher" => (20.0, 22.0, 450.0, 1.0),
        "washer" if day % 2 == 0 => (10.0, 12.0, 400.0, 1.0),
        "dryer" if day % 2 == 0 => (12.0, 13.5, 800.0, 1.0),
        "washer" | "dryer" => (0.0, 0.0, 0.0, 1.0),
        "tv" => (19.0, 23.0, 95.0, 0.6),
        _ => return None,
    };
    Some(if (from..to).contains(&hour) { watts } else { idle })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lets seconds pass the way the adapter does and returns every status on the way.
    fn live(kind: &str, s: &mut State, seconds: i64) -> Vec<String> {
        let (mut seen, mut since) = (vec![text(s, "status").to_string()], 0);
        for i in 0..seconds / 5 {
            step(kind, s, 7, 1_798_000_300 + i * 5, since, 5.0);
            since += 5;
            if text(s, "status") != seen.last().unwrap() {
                seen.push(text(s, "status").into());
                since = 0;
            }
        }
        seen
    }
    fn fresh(kind: &str) -> State {
        initial(kind).as_object().unwrap().clone()
    }

    #[test]
    fn an_oven_follows_a_target_that_changes_while_it_bakes() {
        let mut s = fresh("stove");
        act("stove", &mut s, "action", &json!("start"));
        live("stove", &mut s, 25);
        assert_eq!((text(&s, "status"), number(&s, "oven_temperature")), ("running", 180.0));
        set(&mut s, "target_temperature", 220);
        live("stove", &mut s, 10);
        assert_eq!((text(&s, "status"), number(&s, "oven_temperature")), ("running", 220.0));
    }

    #[test]
    fn every_kind_starts_with_values_it_declares() {
        for (kind, ..) in KINDS {
            let caps = capabilities(kind).unwrap();
            for (k, v) in fresh(kind) {
                let c = caps.iter().find(|c| c.id == k).unwrap_or_else(|| panic!("{kind} has no {k}"));
                let fits = match c.kind.as_str() {
                    "enum" => c.options.iter().any(|o| v == *o),
                    "bool" => v.is_boolean(),
                    _ => v.is_number(),
                };
                assert!(fits, "{kind}.{k} = {v}");
            }
        }
    }

    #[test]
    fn programs_run_pause_and_finish() {
        for kind in ["washer", "dryer", "dishwasher", "microwave", "coffee_machine", "stove"] {
            let mut s = fresh(kind);
            act(kind, &mut s, "action", &json!("start"));
            assert!(draw(kind, &s).unwrap() > 400.0, "{kind} draws power at once");
            if kind == "washer" {
                assert_eq!(number(&s, "remaining"), 120.0);
                live(kind, &mut s, 30);
                act(kind, &mut s, "action", &json!("pause"));
                let at = number(&s, "progress");
                live(kind, &mut s, 60);
                assert!(at > 0.0 && number(&s, "progress") == at, "a paused machine waits");
                act(kind, &mut s, "action", &json!("start"));
                assert_eq!(number(&s, "progress"), at, "and goes on from there");
            }
            let seen = live(kind, &mut s, 400);
            assert_eq!(seen[seen.len() - 2..], ["done", "idle"], "{kind}: {seen:?}");
        }
    }

    #[test]
    fn a_programme_takes_as_long_as_it_says() {
        let mut s = fresh("dishwasher");
        act("dishwasher", &mut s, "program", &json!("intensive"));
        act("dishwasher", &mut s, "action", &json!("start"));
        let (minutes, pace) = program("dishwasher", &s).unwrap();
        for t in 1..=(minutes * pace / 5.0).ceil() as i64 {
            assert_eq!(text(&s, "status"), "running", "{t}");
            step("dishwasher", &mut s, 1, t * 5, t * 5, 5.0);
        }
        assert_eq!((text(&s, "status"), number(&s, "progress")), ("done", 100.0));
    }

    #[test]
    fn a_heat_pump_works_harder_in_the_cold() {
        /// Every state within two hours at this temperature outside.
        fn hours(out: f64, mode: &str) -> Vec<State> {
            let mut s = fresh("heat_pump");
            s.extend([("outdoor_temperature".into(), json!(out)), ("temperature".into(), json!(21)), ("mode".into(), json!(mode))]);
            (0..1440).map(|i| (step("heat_pump", &mut s, 7, 1_798_000_300 + i * 5, 0, 5.0), s.clone()).1).collect()
        }
        let average = |all: &[State], cap: &str| {
            let on: Vec<f64> = all.iter().filter(|s| is(s, "compressor") && !is(s, "defrost")).map(|s| number(s, cap)).collect();
            (on.iter().sum::<f64>() / on.len() as f64, on.len())
        };
        let (cold, mild) = (hours(-10.0, "auto"), hours(8.0, "auto"));
        let ((bad, long), (good, short)) = (average(&cold, "cop"), average(&mild, "cop"));
        assert!((2.0..3.0).contains(&bad) && (3.5..5.5).contains(&good) && long > short && short < 1440, "{bad} {good} {long} {short}");
        assert!(average(&cold, "power").0 > 2.0 * average(&mild, "power").0);
        assert!(cold.iter().any(|s| is(s, "defrost")) && !mild.iter().any(|s| is(s, "defrost")));
        assert!(cold.iter().chain(&mild).all(|s| number(s, "supply_temperature") > number(s, "return_temperature")));
        // Where the rooms are warm it begins only for the tank, and goes on until that is hot.
        let mut s = fresh("heat_pump");
        s.extend(
            [
                ("outdoor_temperature", 10.0),
                ("temperature", 22.0),
                ("target_temperature", 20.0),
                ("supply_temperature", 25.0),
                ("water_temperature", 43.9),
            ]
            .map(|(k, v)| (k.into(), json!(v))),
        );
        s.extend([("mode".into(), json!("heat")), ("compressor".into(), json!(false))]);
        (0..100).for_each(|i| step("heat_pump", &mut s, 7, 1_798_000_300 + i * 5, 0, 5.0));
        assert!(number(&s, "water_temperature") > 49.0, "{}", number(&s, "water_temperature"));
        // In the frost it does so too.
        s.extend([("outdoor_temperature".into(), json!(2.0)), ("water_temperature".into(), json!(43.9))]);
        (0..100).for_each(|i| step("heat_pump", &mut s, 7, 1_798_000_300 + i * 5, 0, 5.0));
        assert!(number(&s, "water_temperature") > 49.0, "{}", number(&s, "water_temperature"));
        // Switched off it still makes the hot water that somebody asks for, once.
        let mut s = hours(0.0, "off").pop().unwrap();
        assert!(!is(&s, "compressor") && number(&s, "power") < 20.0);
        act("heat_pump", &mut s, "hot_water_boost", &json!(true));
        live("heat_pump", &mut s, 5);
        assert!(is(&s, "compressor") && number(&s, "power") > 500.0);
        live("heat_pump", &mut s, 1800);
        assert!(!is(&s, "compressor") && !is(&s, "hot_water_boost") && number(&s, "water_temperature") > 50.0);
    }

    #[test]
    fn nothing_flows_through_a_closed_valve() {
        let mut s = fresh("valve");
        let flows = |s: &mut State| (0..720).any(|i| (step("valve", s, 7, 1_798_000_300 + i * 60, 0, 5.0), number(s, "flow") > 0.0).1);
        assert!(flows(&mut s));
        set(&mut s, "flow", 9.0);
        act("valve", &mut s, "on", &json!(false));
        assert!(number(&s, "flow") == 0.0 && !flows(&mut s));
    }

    #[test]
    fn what_each_of_them_draws() {
        let with = |kind: &str, more: &[(&str, Value)]| {
            let mut s = fresh(kind);
            s.extend(more.iter().map(|(k, v)| (k.to_string(), v.clone())));
            draw(kind, &s).unwrap()
        };
        assert_eq!([18, 25].map(|t| with("heater", &[("temperature", json!(t))])), [1500.0, 5.0], "a warm room needs no heating");
        assert_eq!(["off", "fan_only", "cool"].map(|m| with("ac", &[("mode", json!(m))])), [2.0, 40.0, 850.0]);
        let dries = [(35, 60), (100, 60), (35, 40)].map(|(t, h)| with("dehumidifier", &[("tank", json!(t)), ("humidity", json!(h))]));
        assert_eq!(dries, [290.0, 3.0, 3.0], "it stops when its tank is full and when the air is dry");
        assert_eq!(
            ["off", "eco", "performance"].map(|m| with("boiler", &[("mode", json!(m)), ("water_temperature", json!(40))])),
            [0.0, 1200.0, 2000.0]
        );
        assert_eq!(
            (with("boiler", &[("water_temperature", json!(60))]), with("planter", &[]), with("freshener", &[("on", json!(false))])),
            (3.0, 14.0, 0.3)
        );
        let minutes = |kind: &str, name: &str| {
            let mut s = fresh(kind);
            act(kind, &mut s, "program", &json!(name));
            act(kind, &mut s, "action", &json!("start"));
            number(&s, "remaining")
        };
        assert_eq!(["cotton", "synthetics", "delicate", "quick"].map(|p| minutes("washer", p)), [120.0, 75.0, 50.0, 30.0]);
        // Whatever draws power has a past to show, and nothing else has.
        for (kind, _) in KINDS {
            let power = capabilities(kind).unwrap().iter().any(|c| c.id == "power");
            let day: Vec<f64> = (0..48).filter_map(|i| habit(kind, i as f64 / 2.0, 2)).collect();
            assert_eq!(day.len(), if power { 48 } else { 0 }, "{kind}");
            assert!(!power || day.iter().any(|w| *w > day[0]) || kind == &"dryer" || day[47] < 1.0, "{kind} was never used: {day:?}");
        }
    }

    #[test]
    fn levels_fall_and_somebody_sees_to_them() {
        // The cat comes, the box cleans itself, and the hub counts the visit.
        let mut s = fresh("litter_box");
        let seen = live("litter_box", &mut s, 3000);
        assert!(seen.windows(4).any(|w| w == ["ready", "occupied", "cleaning", "ready"]) && number(&s, "visits") > 3.0, "{seen:?}");
        act("litter_box", &mut s, "action", &json!("clean"));
        assert_eq!((text(&s, "status"), number(&s, "waste")), ("cleaning", 0.0));
        // A plant that nobody looks at waters itself.
        let mut s = fresh("planter");
        set(&mut s, "soil_moisture", 11);
        assert_eq!(live("planter", &mut s, 20), ["ready", "watering", "ready"]);
        assert!(number(&s, "soil_moisture") > 40.0 && number(&s, "water_level") < 80.0);
        act("planter", &mut s, "action", &json!("prune"));
        assert_eq!(text(&s, "status"), "ready", "it does not know that");
        for (kind, level, low, full) in
            [("freshener", "liquid", 1.0, 100.0), ("dehumidifier", "tank", 100.0, 0.0), ("coffee_machine", "beans", 0.0, 100.0)]
        {
            let mut s = fresh(kind);
            set(&mut s, level, low);
            live(kind, &mut s, 1200);
            assert!((number(&s, level) - full).abs() < 60.0, "{kind} was left alone at {}", number(&s, level));
        }
        // Water cools by three degrees before it is heated again; switched off it goes on cooling.
        let mut s = fresh("boiler");
        set(&mut s, "water_temperature", 55);
        let least = (0..4000)
            .fold(99.0f64, |least, i| (step("boiler", &mut s, 7, 1_798_000_300 + i * 5, 0, 5.0), least.min(number(&s, "water_temperature"))).1);
        assert!((51.0..52.5).contains(&least), "{least}");
        act("boiler", &mut s, "mode", &json!("off"));
        live("boiler", &mut s, 3600);
        assert!(number(&s, "water_temperature") < 30.0);
        // Portions are counted by the day.
        let mut s = fresh("feeder");
        let midnight = Local.from_local_datetime(&Local::now().date_naive().and_hms_opt(0, 0, 2).unwrap()).unwrap().timestamp();
        step("feeder", &mut s, 7, midnight - 60, 0, 5.0);
        assert_eq!(number(&s, "portions"), 2.0);
        step("feeder", &mut s, 7, midnight, 0, 5.0);
        assert_eq!(number(&s, "portions"), 0.0);
    }

    #[test]
    fn robots_and_pet_devices_come_back_to_rest() {
        let mut s = fresh("vacuum");
        act("vacuum", &mut s, "action", &json!("start"));
        assert_eq!(live("vacuum", &mut s, 400), ["cleaning", "returning", "docked"]);
        let mut s = fresh("mower");
        act("mower", &mut s, "action", &json!("start"));
        assert_eq!(live("mower", &mut s, 1200), ["mowing", "returning", "docked"]);
        act("mower", &mut s, "action", &json!("start"));
        act("mower", &mut s, "action", &json!("dock"));
        assert_eq!(live("mower", &mut s, 20), ["returning", "docked"]);
        let mut s = fresh("sprinkler");
        act("sprinkler", &mut s, "on", &json!(true));
        assert_eq!(number(&s, "remaining"), 10.0);
        live("sprinkler", &mut s, 55);
        assert!(is(&s, "on"));
        live("sprinkler", &mut s, 5);
        assert_eq!((is(&s, "on"), number(&s, "remaining")), (false, 0.0));
        let mut s = fresh("feeder");
        act("feeder", &mut s, "action", &json!("feed"));
        assert_eq!((number(&s, "portions"), number(&s, "food")), (3.0, 71.0));
        assert_eq!(live("feeder", &mut s, 20), ["feeding", "ready"]);
        let mut s = fresh("tv");
        act("tv", &mut s, "action", &json!("play"));
        assert!(is(&s, "on"));
        act("tv", &mut s, "on", &json!(false));
        assert_eq!(text(&s, "status"), "off");
    }
}
