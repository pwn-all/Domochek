//! SmartThings (Samsung's appliances and TVs, and whatever else is in that app): https://developer.smartthings.com/docs
//! A device is a list of capabilities with their readings; one question brings those of all devices, and an event names one reading.
//! What Samsung's own capabilities (`samsungce.…`) take, and which switches are none, comes from Home Assistant (Apache-2.0).
//!
//! shortcut: only the main part of a device is read, and the compartments of a fridge; the second drum of a washing machine, the lower
//! oven or the second button of a switch would each need a device of their own, once somebody has one.
use super::*;
use crate::adapters::{
    driven,
    mqtt::entities::{self, color, color_command, rgb},
};

/// Samsung wants to know who listens, in words.
const AGENT: &str = "Domochek hub";
const PLAN: &str =
    "Samsung refused. Check in its Developer Console that the plan is active and has requests left, and that the app has all permissions.";

pub struct SmartThings {
    pub api: String,
}
impl Default for SmartThings {
    fn default() -> Self {
        Self { api: "https://api.smartthings.com".into() }
    }
}

/// A camera is missing: its pictures do not come this way, so it is taken for what else it can do.
fn kind(of: &str) -> Option<&'static str> {
    Some(match of {
        "AirConditioner" => "ac",
        "AirPurifier" | "Fan" | "Humidifier" => "freshener",
        "AirQualityDetector" | "HumiditySensor" | "TempHumiditySensor" | "TempSensor" => "climate_sensor",
        "Battery" => "battery",
        "Blind" | "Shade" => "cover",
        "CoffeeMaker" => "coffee_machine",
        "ContactSensor" | "MultiFunctionalSensor" => "contact",
        "Cooktop" | "Oven" | "Range" | "Stove" => "stove",
        "CubeRefrigerator" | "KimchiRefrigerator" | "KitchenHood" | "Refrigerator" | "WineCellar" | "ClothingCareMachine" => "appliance",
        "CurbPowerMeter" | "PowerMeter" => "meter",
        "Dehumidifier" => "dehumidifier",
        "Dishwasher" => "dishwasher",
        "Dryer" => "dryer",
        "Feeder" => "feeder",
        "GasValve" => "switch",
        "Irrigation" => "sprinkler",
        "GarageDoor" => "gate",
        "GasMeter" => "gas_meter",
        "HomeTheater" | "NetworkAudio" | "Receiver" | "Speaker" => "media",
        "LeakSensor" => "leak",
        "Light" => "light",
        "Microwave" => "microwave",
        "MotionSensor" | "PresenceSensor" => "motion",
        "RobotCleaner" | "StickVacuumCleaner" => "vacuum",
        "SmartLock" => "lock",
        "SmartPlug" => "plug",
        "SmokeDetector" => "smoke",
        "SolarPanel" => "solar",
        "Switch" => "switch",
        "Television" => "tv",
        "Thermostat" => "thermostat",
        "Washer" => "washer",
        "WaterHeater" => "boiler",
        "WaterValve" => "valve",
        "WeatherStation" => "weather",
        _ => return None,
    })
}

fn words(list: &Value) -> Vec<&str> {
    list.as_array().into_iter().flatten().filter_map(Value::as_str).take(64).collect()
}

/// `rinseOnly` → `rinse_only`, and the words that we call differently.
fn word(raw: &str) -> String {
    match raw {
        "wind" | "fan" | "fanOnly" | "fanonly" => return "fan_only".into(),
        "dryair" => return "dry".into(),
        "fixed" => return "off".into(),
        "all" => return "both".into(),
        "aIComfort" => return "ai_comfort".into(),
        _ => {}
    }
    let mut out = String::new();
    for c in raw.chars() {
        if c.is_ascii_uppercase() && out.ends_with(|c: char| c.is_ascii_lowercase()) {
            out.push('_');
        }
        out.push(if c == ' ' { '_' } else { c.to_ascii_lowercase() });
    }
    out
}

/// One part of a device: the readings of each capability, without those of which Samsung says that this model lacks them.
struct Part<'a>(&'a str, HashMap<&'a str, &'a Value>);
impl<'a> Part<'a> {
    fn of(d: &'a Value, id: &'a str) -> Self {
        let parts = d["components"].as_array().into_iter().flatten();
        let list = parts.filter(|c| c["id"] == id).flat_map(|c| c["capabilities"].as_array().into_iter().flatten());
        let mut all: HashMap<_, _> = list.filter_map(|c| Some((c["id"].as_str()?, &c["status"]))).collect();
        let off = all.get("custom.disabledCapabilities").map(|s| words(&s["disabledCapabilities"]["value"])).unwrap_or_default();
        all.retain(|id, _| !off.contains(id));
        Self(id, all)
    }
    fn has(&self, capability: &str) -> bool {
        self.1.contains_key(capability)
    }
    fn full(&self, capability: &str, attribute: &str) -> &'a Value {
        self.1.get(capability).map_or(&Value::Null, |s| &s[attribute])
    }
    fn get(&self, capability: &str, attribute: &str) -> &'a Value {
        &self.full(capability, attribute)["value"]
    }
    fn unit(&self, capability: &str, attribute: &str) -> &'a str {
        self.full(capability, attribute)["unit"].as_str().unwrap_or_default()
    }
    fn degrees(&self, capability: &str, attribute: &str) -> Option<f64> {
        celsius(self.get(capability, attribute), self.unit(capability, attribute))
    }
}

/// The device in the making. `how` keeps the command behind everything that can be set, as [part, capability, command, more]: for words
/// and switches one for each value, where `more` are the arguments; for numbers one, where `more` is what the number has to become.
struct Draft {
    t: Thing,
    how: Map<String, Value>,
}
impl Draft {
    fn set(&mut self, cap: Capability, value: Value, how: Value) {
        if !self.how.contains_key(&cap.id) {
            self.how.insert(cap.id.clone(), how);
            self.t.can(cap.clone().writable());
            self.t.says(cap, value);
        }
    }
    fn switch(&mut self, cap: Capability, now: Option<bool>, [capability, yes, no]: [&str; 3]) {
        self.set(cap, json!(now), json!({"true": ["main", capability, yes], "false": ["main", capability, no]}));
    }
    /// One of the words the device itself offers; it may be at another one right now.
    fn choice(&mut self, id: &str, [capability, command]: [&str; 2], list: Vec<(String, &str)>, now: Option<String>) {
        let (mut how, mut words) = (Map::new(), vec![]);
        for (ours, raw) in &list {
            if how.insert(ours.clone(), json!(["main", capability, command, [raw]])).is_none() {
                words.push(ours.as_str());
            }
        }
        if !words.is_empty() {
            self.set(Capability::list(id, "enum", &words), json!(now), Value::Object(how));
        }
    }
    fn target(&mut self, cap: Capability, part: &Part, side: &str) {
        let capability = if side == "cooling" { "thermostatCoolingSetpoint" } else { "thermostatHeatingSetpoint" };
        let (now, span) = (format!("{side}Setpoint"), format!("{side}SetpointRange"));
        let Some(value) = part.degrees(capability, &now) else { return };
        let (unit, range) = (part.unit(capability, &now), part.full(capability, &span));
        let limit = |end: &str| {
            let own = celsius(&range["value"][end], range["unit"].as_str().unwrap_or(unit));
            own.or_else(|| part.degrees("custom.thermostatSetpointControl", &format!("{end}Setpoint")))
        };
        let step = range["value"]["step"].as_f64();
        let step = if unit == "F" { Some(step.unwrap_or(1.) * ONE_F) } else { step };
        let command = if side == "cooling" { "setCoolingSetpoint" } else { "setHeatingSetpoint" };
        // Many do not say how far it goes.
        self.set(
            Capability { min: limit("minimum").or(cap.min), max: limit("maximum").or(cap.max), step, ..cap },
            json!(value),
            json!([part.0, capability, command, unit, range["value"]["step"]]),
        );
    }
}

/// Minutes until a time like `2025-02-07T03:54:45Z`.
fn left(until: &Value) -> Option<i64> {
    let until = chrono::DateTime::parse_from_rfc3339(until.as_str()?).ok()?.timestamp_millis();
    Some(((until - now_ms()).max(0) + 59_999) / 60_000)
}

fn thing(d: &Value) -> Option<Thing> {
    let id = d["deviceId"].as_str().filter(|id| plain(id))?;
    let main = Part::of(d, "main");
    let part = d["components"].as_array()?.iter().find(|c| c["id"] == "main")?;
    let categories = part["categories"].as_array().map(Vec::as_slice).unwrap_or_default();
    // The owner may have said what it is.
    let of = categories.iter().find(|c| c["categoryType"] == "user").or(categories.first()).and_then(|c| c["name"].as_str()).unwrap_or_default();
    let name = d["label"].as_str().or(d["name"].as_str()).unwrap_or("SmartThings");
    let pump = main.1.keys().any(|c| c.starts_with("samsungce.ehs"));
    let kind = match of {
        // Only a sensor sits on this one.
        "GarageDoor" if !main.has("doorControl") && !main.has("garageDoorControl") => "contact",
        "Switch" if main.has("switchLevel") => "light",
        // Samsung's own heat pumps come as a thermostat or as an air conditioner.
        _ if pump => "heat_pump",
        "WaterValve" => entities::tap(name),
        _ => kind(of).unwrap_or_default(),
    };
    let mut m = Draft { t: Thing::new(id, name, kind), how: Map::new() };
    m.t.model = d["ocf"]["modelNumber"].as_str().and_then(|s| s.split('|').next()).filter(|s| !s.is_empty()).map(String::from);
    m.t.online = d["healthState"]["state"] != "OFFLINE";
    let (n, bool) = (Capability::number, Capability::bool);
    let named = |id: &str, name: &str| Capability { name: Some(name.into()), ..Capability::bool(id) };
    let is = |capability: &str, attribute: &str, word: &str| main.get(capability, attribute).as_str().map(|s| s == word);

    let machine = ["washer", "dryer", "dishwasher"].into_iter().map(|w| (w, format!("{w}OperatingState"))).find(|(_, c)| main.has(c));
    let oven = main.has("ovenOperatingState");
    // On these it says that there is current, and cannot be switched.
    let fixed = matches!(of, "Washer" | "Dryer" | "Dishwasher" | "Microwave" | "Cooktop" | "Oven" | "Range" | "RobotCleaner" | "ClothingCareMachine");
    // The first one of a name stays: of a tap with a switch, the tap.
    if main.has("valve") {
        m.switch(bool("on"), is("valve", "valve", "open"), ["valve", "open", "close"]);
    }
    if main.has("switch") && machine.is_none() && !oven && !fixed {
        m.switch(bool("on"), is("switch", "switch", "on"), ["switch", "on", "off"]);
    }
    if main.has("lock") {
        let locked = is("lock", "lock", "locked").filter(|_| main.get("lock", "lock") != "unknown");
        m.switch(bool("lock"), locked, ["lock", "lock", "unlock"]);
    }
    if main.has("audioMute") {
        m.switch(bool("mute"), is("audioMute", "mute", "muted"), ["audioMute", "mute", "unmute"]);
    }
    for (id, name, capability) in [("supercool", "Fast cooling", "samsungce.powerCool"), ("superfrost", "Fast freezing", "samsungce.powerFreeze")] {
        if let Some(on) = main.get(capability, "activated").as_bool() {
            m.switch(named(id, name), Some(on), [capability, "activate", "deactivate"]);
        }
    }

    for (id, unit, capability, attribute) in [
        ("humidity", "%", "relativeHumidityMeasurement", "humidity"),
        ("illuminance", "lx", "illuminanceMeasurement", "illuminance"),
        ("co2", "ppm", "carbonDioxideMeasurement", "carbonDioxide"),
        ("pm25", "µg/m³", "dustSensor", "fineDustLevel"),
        ("pm25", "µg/m³", "fineDustSensor", "fineDustLevel"),
        ("power", "W", "powerMeter", "power"),
        (if of == "Battery" { "soc" } else { "battery" }, "%", "battery", "battery"),
        ("progress", "%", "ovenOperatingState", "progress"),
        ("progress", "%", "dishwasherOperatingState", "progress"),
        ("progress", "%", "samsungce.dishwasherOperation", "progressPercentage"),
        ("progress", "%", "samsungce.washerOperatingState", "progress"),
        ("progress", "%", "samsungce.dryerOperatingState", "progress"),
    ] {
        if let v @ Value::Number(_) = main.get(capability, attribute) {
            m.t.says(n(id, unit), v.clone());
        } else if id == "progress" && main.has(capability) {
            // A programme that was cancelled is not at 73 % for ever.
            m.t.state.entry("progress").or_insert(Value::Null);
        }
    }
    for (cap, capability, attribute, word) in [
        (bool("contact"), "contactSensor", "contact", "open"),
        (bool("motion"), "motionSensor", "motion", "active"),
        (bool("occupancy"), "presenceSensor", "presence", "present"),
        (bool("leak"), "waterSensor", "water", "wet"),
        (bool("smoke"), "smokeDetector", "smoke", "detected"),
        (bool("gas_leak"), "gasDetector", "gas", "detected"),
        (named("gas_leak", "Carbon monoxide"), "carbonMonoxideDetector", "carbonMonoxide", "detected"),
    ] {
        // A detector is one before it has told anything, and one that does not know any more is not quiet.
        let detector = m.t.kind == cap.id || cap.id == "gas_leak" || (m.t.kind == "motion" && cap.id == "occupancy");
        let found = is(capability, attribute, word);
        match m.t.state.get(&cap.id) {
            // One of two gases is enough, and while one of them is not known the other does not clear it.
            Some(Value::Bool(true)) => {}
            Some(Value::Null) if found == Some(false) => {}
            _ if found.is_none() && main.has(capability) => {
                if detector {
                    m.t.can(cap.clone());
                }
                m.t.knows(cap, Value::Null);
            }
            _ => m.t.says(cap, json!(found)),
        }
    }
    // Appliances have no meter, but report what they have used, in Wh.
    let report = main.get("powerConsumptionReport", "powerConsumption");
    let scale = match main.unit("energyMeter", "energy") {
        "Wh" => 1000.,
        "mWh" => 1e6,
        _ => 1.,
    };
    let energy = main.get("energyMeter", "energy").as_f64().map(|v| v / scale);
    m.t.says(n("energy", "kWh"), json!(energy.or_else(|| Some(report["energy"].as_f64()? / 1000.))));
    if !m.t.state.contains_key("power") && report["power"].is_number() {
        m.t.says(n("power", "W"), report["power"].clone());
    }
    // It does not know any more how much it draws, and may not go on drawing what it said last.
    if !m.t.state.contains_key("power") && ["powerMeter", "powerConsumptionReport"].iter().any(|c| main.has(c)) {
        m.t.reads("power", Value::Null);
    }

    let warm = match m.t.kind.as_str() {
        _ if oven => "oven_temperature",
        // The main part of a heat pump is its tank, the zones are parts of their own.
        "boiler" | "heat_pump" => "water_temperature",
        _ => "temperature",
    };
    m.t.says(n(warm, "°C"), json!(main.degrees("temperatureMeasurement", "temperature")));
    // With two targets, the one that its mode works towards.
    let has = |side: &str| main.get(&format!("thermostat{side}ingSetpoint"), &format!("{}ingSetpoint", side.to_lowercase())).is_number();
    let air =
        main.get("airConditionerMode", "airConditionerMode").as_str().filter(|_| main.get("airConditionerMode", "supportedAcModes")[0].is_string());
    let cools = match air {
        // The mode that is shown is this one, and whatever does not heat cools.
        Some(mode) => word(mode) != "heat",
        None => is("thermostatMode", "thermostatMode", "cool") == Some(true),
    };
    let cools = cools && has("Cool") || !has("Heat");
    m.target(n("target_temperature", "°C"), &main, if cools { "cooling" } else { "heating" });
    for (id, capability, command, list, now) in [
        ("mode", "airConditionerMode", "setAirConditionerMode", "supportedAcModes", "airConditionerMode"),
        ("mode", "thermostatMode", "setThermostatMode", "supportedThermostatModes", "thermostatMode"),
        ("fan_mode", "airConditionerFanMode", "setFanMode", "supportedAcFanModes", "fanMode"),
        ("fan_mode", "thermostatFanMode", "setThermostatFanMode", "supportedThermostatFanModes", "thermostatFanMode"),
        ("fan_mode", "airPurifierFanMode", "setAirPurifierFanMode", "supportedAirPurifierFanModes", "airPurifierFanMode"),
        ("fan_mode", "fanMode", "setFanMode", "supportedFanModes", "fanMode"),
        ("swing_mode", "fanOscillationMode", "setFanOscillationMode", "supportedFanOscillationModes", "fanOscillationMode"),
        ("program", "samsungce.dishwasherWashingCourse", "setWashingCourse", "supportedCourses", "washingCourse"),
    ] {
        let list = words(main.get(capability, list)).into_iter().map(|raw| (word(raw), raw)).collect();
        m.choice(id, [capability, command], list, main.get(capability, now).as_str().map(word));
    }

    // shortcut: the zones only tell whether the pump defrosts, their dials are for the first owner of one who asks.
    if pump {
        let defrost = ["INDOOR", "INDOOR1"].iter().find_map(|id| Part::of(d, id).get("samsungce.ehsDefrostMode", "status").as_str());
        m.t.says(named("defrost", "Defrosting"), json!(defrost.map(|s| s != "off")));
    }

    let mut doors = main.has("contactSensor").then(|| is("contactSensor", "contact", "open")).into_iter().collect::<Vec<_>>();
    for (id, cap) in [
        ("cooler", n("target_temperature", "°C").range(0., 10.)),
        ("freezer", Capability { name: Some("Freezer".into()), ..n("freezer_temperature", "°C").range(-30., 0.) }),
    ] {
        // One layout for all of them, and what this model has not got is named.
        if words(main.get("custom.disabledComponents", "disabledComponents")).contains(&id) {
            continue;
        }
        let part = Part::of(d, id);
        m.target(cap, &part, "cooling");
        doors.extend(part.has("contactSensor").then(|| part.get("contactSensor", "contact").as_str().map(|s| s == "open")));
        if id == "cooler" {
            m.t.says(n("temperature", "°C"), json!(part.degrees("temperatureMeasurement", "temperature")));
        }
    }
    if !doors.is_empty() {
        // One that does not know may be the open one.
        let shut = if doors.contains(&None) { None } else { Some(false) };
        m.t.knows(bool("contact"), json!(if doors.contains(&Some(true)) { Some(true) } else { shut }));
    }

    if main.has("windowShadeLevel") {
        let now = main.get("windowShadeLevel", "shadeLevel");
        m.set(n("position", "%").range(0., 100.), now.clone(), json!(["main", "windowShadeLevel", "setShadeLevel"]));
    }
    if main.has("switchLevel") {
        let id = if main.has("windowShade") {
            "position"
        } else if of == "Fan" {
            "speed"
        } else {
            "brightness"
        };
        m.set(n(id, "%").range(0., 100.), main.get("switchLevel", "level").clone(), json!(["main", "switchLevel", "setLevel"]));
    }
    if main.has("fanSpeed") {
        // Three steps, as in Home Assistant; Samsung names no upper end.
        let now = main.get("fanSpeed", "fanSpeed").as_f64().map(|v| (v / 3. * 100.).min(100.));
        // Three of them must not lie a hair beyond the end.
        m.set(Capability { step: Some(33.3333333), ..n("speed", "%").range(0., 100.) }, json!(now), json!(["main", "fanSpeed", "setFanSpeed", 3]));
    }
    if main.has("colorTemperature") {
        let range = main.get("colorTemperature", "colorTemperatureRange");
        let end = |e: &str, usual: f64| range[e].as_f64().unwrap_or(usual);
        let cap = n("color_temp", "K").range(end("minimum", 2000.), end("maximum", 6500.));
        m.set(cap, main.get("colorTemperature", "colorTemperature").clone(), json!(["main", "colorTemperature", "setColorTemperature"]));
    }
    if main.has("colorControl") {
        // They count the hue up to 100.
        let hue = main.get("colorControl", "hue").as_f64().map(|h| h * 3.6);
        let saturation = main.get("colorControl", "saturation");
        // Without any it shines white, and how warm says the other reading.
        let white = main.get("colorTemperature", "colorTemperature").is_number() && saturation.as_f64() == Some(0.);
        let now = color("hs", &json!({"h": hue, "s": saturation})).filter(|_| !white);
        m.set(Capability { kind: "text".into(), ..n("color", "") }, json!(now), json!(["main", "colorControl", "setColor"]));
    }

    let act = |capability: &str, command: &str, arguments: Value| json!(["main", capability, command, arguments]);
    let mut actions = |t: &mut Thing, list: Vec<(&str, Value)>| {
        let words: Vec<&str> = list.iter().map(|(w, _)| *w).collect();
        if !words.is_empty() && !m.how.contains_key("action") {
            t.can(Capability::list("action", "action", &words).writable());
            m.how.insert("action".into(), list.into_iter().map(|(w, how)| (w.to_string(), how)).collect());
        }
    };
    let t = &mut m.t;
    for (capability, attribute) in [("windowShade", "windowShade"), ("doorControl", "door"), ("garageDoorControl", "door")] {
        let Some(now) = main.get(capability, attribute).as_str() else {
            if main.has(capability) {
                t.reads("status", Value::Null);
            }
            continue;
        };
        let stops = words(main.get(capability, "supportedWindowShadeCommands")).contains(&"pause");
        let [status, action] = driven(stops);
        let now = match now {
            "partially open" | "paused" => Some("stopped"),
            _ => ["open", "closed", "opening", "closing"].into_iter().find(|w| *w == now),
        };
        t.can(status.clone());
        t.knows(status, json!(now));
        let theirs = |w: &str| if w == "stop" { "pause".to_string() } else { w.to_string() };
        actions(t, action.options.iter().map(|w| (w.as_str(), act(capability, &theirs(w), json!([])))).collect());
    }
    let works = |t: &mut Thing, options: &[&str], now: Option<&str>| {
        let cap = Capability::list("status", "enum", options);
        t.can(cap.clone());
        t.says(cap, json!(now));
    };
    const STATUS: &[&str] = &["idle", "delayed", "running", "paused", "done"];
    let mut until = None;
    if let Some((what, capability)) = &machine {
        let job = main.get(capability, &format!("{what}JobState")).as_str().unwrap_or_default();
        let now = match (main.get(capability, "machineState").as_str(), job) {
            (Some("run" | "stop"), "finish" | "finished") => Some("done"),
            (Some("run"), "delayWash") => Some("delayed"),
            (Some("run"), _) => Some("running"),
            (Some("pause"), _) => Some("paused"),
            (Some("stop"), _) => Some("idle"),
            _ => None,
        };
        works(t, STATUS, now);
        until = Some((main.get(capability, "completionTime"), now));
        let state = |word: &str| act(capability, "setMachineState", json!([word]));
        actions(t, vec![("start", state("run")), ("pause", state("pause")), ("stop", state("stop"))]);
    }
    if oven {
        let now = match main.get("ovenOperatingState", "machineState").as_str() {
            _ if is("ovenOperatingState", "ovenJobState", "finished") == Some(true) => Some("done"),
            Some("running") => Some("running"),
            Some("paused") => Some("paused"),
            Some("ready") => Some("idle"),
            _ => None,
        };
        works(t, STATUS, now);
        until = Some((main.get("ovenOperatingState", "completionTime"), now));
        // Nobody lights an oven from afar.
        actions(t, vec![("stop", act("ovenOperatingState", "stop", json!([])))]);
    }
    if let Some((until, now)) = until {
        let minutes = if matches!(now, Some("running" | "paused")) { left(until) } else { Some(0) };
        // While it reckons anew nobody knows.
        t.knows(n("remaining", "min"), json!(minutes));
    }
    for (capability, attribute, dock) in [
        ("samsungce.robotCleanerOperatingState", "operatingState", "returnToHome"),
        ("robotCleanerOperatingState", "operatingState", "goHome"),
        ("robotCleanerMovement", "robotCleanerMovement", ""),
    ] {
        let Some(now) = main.get(capability, attribute).as_str() else { continue };
        let now = match now {
            "cleaning" | "running" | "moving" | "point" | "exploring" | "patrol" | "mopping" => Some("cleaning"),
            "paused" | "pause" | "mopWashingPaused" => Some("paused"),
            "homing" | "seekingCharger" => Some("returning"),
            "charging" | "chargingForRemainingJob" => Some("charging"),
            "charged" | "flexCharged" | "docked" | "washingMop" | "dryingMop" | "sterilizingMop" | "spinDrying" | "emitDust" | "supplyingWater" => {
                Some("docked")
            }
            "idle" | "stopped" | "powerOff" | "powerSaving" | "reserve" => Some("idle"),
            "error"
            | "alarm"
            | "stuck"
            | "unableToStartOrResume"
            | "unableToCompleteOperation"
            | "failedToFindChargingDock"
            | "dustBinMissing"
            | "dustBinFull"
            | "waterTankEmpty"
            | "waterTankMissing"
            | "waterTankLidOpen"
            | "mopCleaningPadMissing" => Some("error"),
            _ => None,
        };
        if t.caps.iter().any(|c| c.id == "status") {
            break;
        }
        works(t, &["docked", "cleaning", "paused", "returning", "charging", "idle", "error"], now);
        actions(
            t,
            if dock.is_empty() {
                let clean = |word: &str| act("robotCleanerCleaningMode", "setRobotCleanerCleaningMode", json!([word]));
                let go = |word: &str| act(capability, "setRobotCleanerMovement", json!([word]));
                vec![("start", clean("auto")), ("pause", go("pause")), ("stop", clean("stop")), ("dock", go("homing"))]
            } else {
                vec![
                    ("start", act(capability, "start", json!([]))),
                    ("pause", act(capability, "pause", json!([]))),
                    ("dock", act(capability, dock, json!([]))),
                ]
            },
        );
    }
    if main.has("mediaPlayback") && !t.caps.iter().any(|c| c.id == "status") {
        let now = main.get("mediaPlayback", "playbackStatus").as_str().map(|s| match s {
            "stopped" => "idle",
            "paused" => "paused",
            _ => "playing",
        });
        works(t, &["off", "idle", "playing", "paused"], now);
        let can = words(main.get("mediaPlayback", "supportedPlaybackCommands"));
        actions(t, ["play", "pause", "stop"].into_iter().filter(|w| can.contains(w)).map(|w| (w, act("mediaPlayback", w, json!([])))).collect());
    }
    let track = main.get("audioTrackData", "audioTrackData");
    let title: Vec<&str> = ["artist", "title"].iter().filter_map(|k| track[*k].as_str()).filter(|s| !s.is_empty()).collect();
    if main.has("audioTrackData") {
        t.says(Capability { kind: "text".into(), ..n("title", "") }, title.join(" – "));
    }
    if main.has("audioVolume") {
        m.set(n("volume", "%").range(0., 100.), main.get("audioVolume", "volume").clone(), json!(["main", "audioVolume", "setVolume"]));
    }
    // A TV knows its inputs by the names the owner gave them, and two may have the same.
    let inputs = main.get("samsungvd.mediaInputSource", "supportedInputSourcesMap").as_array().map(Vec::as_slice).unwrap_or_default();
    let mut list: Vec<(String, &str)> = vec![];
    for input in inputs.iter().take(32) {
        let Some(id) = input["id"].as_str() else { continue };
        let name = input["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(id);
        list.push((if list.iter().any(|(n, _)| n == name) { format!("{name} ({id})") } else { name.into() }, id));
    }
    let now = main.get("samsungvd.mediaInputSource", "inputSource");
    // Its own tuner is not always on the list.
    let now = list.iter().find(|(_, id)| now == id).map(|(name, _)| name.clone()).or_else(|| now.as_str().map(String::from));
    m.choice("source", ["samsungvd.mediaInputSource", "setInputSource"], list, now);
    let usual = words(main.get("mediaInputSource", "supportedInputSources")).into_iter().map(|raw| (raw.to_string(), raw)).collect();
    m.choice("source", ["mediaInputSource", "setInputSource"], usual, main.get("mediaInputSource", "inputSource").as_str().map(String::from));

    if m.t.kind.is_empty() {
        const DOMAINS: [(&str, &str); 7] = [
            ("valve", "valve"),
            ("robotCleanerMovement", "vacuum"),
            ("mediaPlayback", "media_player"),
            ("thermostatMode", "climate"),
            ("windowShade", "cover"),
            ("lock", "lock"),
            ("switchLevel", "light"),
        ];
        let domains: Vec<&str> = DOMAINS.iter().filter(|(c, _)| main.has(c)).map(|(_, d)| *d).collect();
        m.t.kind = entities::kind(&m.t.caps, name, &domains);
    }
    m.t.config.insert("how".into(), Value::Object(m.how));
    m.t.config.insert("remote".into(), json!(main.has("remoteControlStatus")));
    Some(m.t).filter(|t| !t.caps.is_empty())
}

/// The body of a command.
fn order(d: &Device, cap: &str, value: &Value) -> Result<Value> {
    let how = &d.config["how"][cap];
    let (how, arguments) = match value {
        Value::Number(_) => {
            let v = match &how[3] {
                // Most count in whole degrees, some in halves.
                Value::String(unit) if unit == "F" => match how[4].as_f64().filter(|s| *s > 0. && *s < 1.) {
                    Some(step) => json!(((value.as_f64().unwrap_or_default() * 1.8 + 32.) / step).round() * step),
                    None => json!(fahrenheit(value)),
                },
                Value::Number(steps) => json!((value.as_f64().unwrap_or_default() / 100. * steps.as_f64().unwrap_or_default()).round() as i64),
                _ => value.clone(),
            };
            (how, json!([v]))
        }
        _ if cap == "color" => {
            let hs = color_command("hs", rgb(value).context("Use a color such as #ff8000.")?);
            (how, json!([{"hue": hs["h"].as_f64().unwrap_or_default() / 3.6, "saturation": hs["s"]}]))
        }
        _ => {
            let one = &how[value.as_str().map_or(value.to_string(), String::from)];
            (one, one.get(3).cloned().unwrap_or(json!([])))
        }
    };
    ensure!(how[2].is_string(), GONE);
    Ok(json!({"commands": [{"component": how[0], "capability": how[1], "command": how[2], "arguments": arguments}]}))
}

/// Writes an event into what is known of all devices, and says what is different now.
fn heard(all: &mut [Value], said: &Said) -> Vec<Change> {
    let event: Value = serde_json::from_str(&said.data).unwrap_or_default();
    match event["eventType"].as_str() {
        Some("DEVICE_EVENT") => {
            let e = &event["deviceEvent"];
            let (Some(id), Some(attribute)) = (e["deviceId"].as_str(), e["attribute"].as_str()) else { return vec![] };
            let Some(d) = all.iter_mut().find(|d| d["deviceId"] == id) else { return vec![Change::Look] };
            // Whoever speaks is there, even if it was away when all of them were asked.
            d["healthState"] = Value::Null;
            let was = thing(d);
            let write = |d: &mut Value, value: Value| {
                let parts = d["components"].as_array_mut().into_iter().flatten().filter(|c| c["id"].is_string() && c["id"] == e["componentId"]);
                let mut capabilities = parts.flat_map(|c| c["capabilities"].as_array_mut().into_iter().flatten());
                let c = capabilities.find(|c| c["id"] == e["capability"] && c["status"].is_object())?;
                // The event does not name the unit; it is still the one that was asked for.
                if !c["status"][attribute].is_object() {
                    c["status"][attribute] = json!({});
                }
                c["status"][attribute]["value"] = value;
                Some(())
            };
            let mut blank = d.clone();
            let (Some(()), Some(()), Some(was)) = (write(&mut blank, Value::Null), write(d, e["value"].clone()), was) else { return vec![] };
            // Without anything left to say it is as good as away.
            let Some(now) = thing(d) else { return vec![Change::Look] };
            // A mode also decides what an order goes to, and this list may be old: that is asked for.
            let mode = attribute.ends_with("Mode");
            let mut changes = news(&was, &now);
            if !changes.is_empty() || !now.online {
                let look = mode && !changes.iter().any(|c| matches!(c, Change::Look));
                changes.extend(look.then_some(Change::Look));
                return changes;
            }
            // Nothing new for this list, but the hub has asked in between and may know something else.
            let (without, config) = thing(&blank).map(|t| (t.state, t.config)).unwrap_or_default();
            let state: Map<_, _> = now.state.into_iter().filter(|(k, v)| without.get(k) != Some(v)).collect();
            let orders = (config != now.config || mode).then_some(Change::Look);
            let says = (!state.is_empty()).then_some(Change::Says { key: now.key, state });
            says.into_iter().chain(orders).collect()
        }
        Some("DEVICE_LIFECYCLE_EVENT" | "DEVICE_HEALTH_EVENT") => vec![Change::Look],
        _ => vec![],
    }
}

impl SmartThings {
    async fn ask(&self, link: &Link, request: RequestBuilder) -> Result<Value> {
        let (status, body) = answer(request.bearer_auth(link.get("access")).header("user-agent", AGENT)).await?;
        // Signing in again would not help here.
        ensure!(!matches!(status, StatusCode::PAYMENT_REQUIRED | StatusCode::FORBIDDEN), PLAN);
        Ok(serde_json::from_slice(&good(status, body)?).unwrap_or_default())
    }
    /// Everything about all devices, in one question.
    async fn devices(&self, http: &Client, link: &Link) -> Result<Vec<Value>> {
        let mut url = format!("{}/v1/devices?includeStatus=true&includeHealth=true", self.api);
        let mut out = vec![];
        for _ in 0..10 {
            let mut page = self.ask(link, http.get(&url)).await?;
            ensure!(page["items"].is_array(), "The answer makes no sense. Is this the right address?");
            out.append(page["items"].as_array_mut().context(SILENT)?);
            // The token goes to nobody else.
            match page["_links"]["next"]["href"].as_str().filter(|next| next.starts_with(&format!("{}/", self.api))) {
                Some(next) => url = next.into(),
                None => break,
            }
        }
        Ok(out)
    }
    fn token(&self, http: &Client, link: &Link, form: &[(&str, &str)]) -> RequestBuilder {
        http.post(format!("{}/oauth/token", self.api)).basic_auth(link.get("client"), Some(link.get("secret"))).form(form)
    }
}

#[async_trait]
impl Maker for SmartThings {
    fn about(&self) -> About {
        let needs = vec![ask("client", "Client ID"), secret("secret", "Client Secret"), ask("redirect", "Return address")];
        About { id: "smartthings", name: "SmartThings", cloud: true, kind: "appliance", needs, mdns: None }
    }
    async fn connect(&self, _: &Client, link: &Link) -> Result<Step> {
        let query = [
            ("client_id", link.get("client")),
            ("scope", "r:devices:* x:devices:* sse"),
            ("response_type", "code"),
            ("redirect_uri", link.get("redirect")),
            ("state", link.id.as_str()),
        ];
        let url = reqwest::Url::parse_with_params(&format!("{}/oauth/authorize", self.api), query)?;
        Ok(Step::Agree { url: url.into(), code: None, keys: Map::new() })
    }
    async fn finish(&self, http: &Client, link: &Link, code: &str) -> Result<Option<Map<String, Value>>> {
        let (client, redirect) = (link.get("client"), link.get("redirect"));
        let form = [("grant_type", "authorization_code"), ("client_id", client), ("code", code), ("redirect_uri", redirect)];
        granted(self.token(http, link, &form)).await
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        let form = [("grant_type", "refresh_token"), ("client_id", link.get("client")), ("refresh_token", link.get("refresh"))];
        renewed(self.token(http, link, &form)).await
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        Ok(self.devices(http, link).await?.iter().filter_map(thing).collect())
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        ensure!(plain(&d.key), GONE);
        let at = format!("{}/v1/devices/{}", self.api, d.key);
        if d.config["remote"] == true && (value == "start" || cap == "program") {
            // Somebody has to allow it on the machine, for each load anew, and a refusal would not reach us.
            let now = self.ask(link, http.get(format!("{at}/components/main/capabilities/remoteControlStatus/status"))).await?;
            ensure!(now["remoteControlEnabled"]["value"] != "false", REMOTE);
        }
        let done = self.ask(link, http.post(format!("{at}/commands")).json(&order(d, cap, value)?)).await?;
        ensure!(done["results"][0]["status"] != "FAILED", "The appliance does not allow this right now.");
        Ok(())
    }
    fn every(&self, _: usize) -> Duration {
        // About 9,000 of the 100,000 requests a month, however many devices; the event stream is faster anyway.
        Duration::from_secs(300)
    }
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        // Two subscriptions may exist at a time, and Samsung does not list them.
        let all = format!("{}/v1/sse/subscriptions", self.api);
        if plain(link.get("subscription")) {
            let _ = self.ask(link, http.delete(format!("{all}/{}", link.get("subscription")))).await;
        }
        let events = ["DEVICE_EVENT", "DEVICE_LIFECYCLE_EVENT", "DEVICE_HEALTH_EVENT"];
        let body = json!({"name": AGENT, "subscriptionFilters": [{"type": "LOCATIONIDS", "value": ["ALL"], "eventType": events}]});
        let made = self.ask(link, http.post(&all).json(&body)).await?;
        tx.send(Change::Keep(Map::from_iter([("subscription".into(), made["subscriptionId"].clone())]))).await?;
        let mut devices = self.devices(http, link).await?;
        // Samsung names a server of the region, like `spigot-regional.api.smartthings.com`.
        let url = theirs(made["registrationUrl"].as_str().context(SILENT)?, &self.api, &["api.smartthings.com"])?;
        let request = http.get(url).bearer_auth(link.get("access")).header("user-agent", AGENT);
        // It says "welcome" again and again; Samsung's libraries give up after two minutes without it.
        stream(request, Duration::from_secs(120), &tx, |said| heard(&mut devices, &said)).await
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::added, *};
    use crate::db::Db;
    use axum::{
        Form, Json, Router,
        extract::{Path, State},
        http::HeaderMap,
        response::IntoResponse,
        routing::{delete, get, post},
    };

    /// A device of the list, out of parts written as in `/devices/{id}/status`.
    fn device(of: &str, parts: Value) -> Value {
        let part = |(id, all): (&String, &Value)| {
            let list: Vec<Value> = all.as_object().unwrap().iter().map(|(id, status)| json!({"id": id, "version": 1, "status": status})).collect();
            json!({"id": id, "capabilities": list, "categories": [{"name": of, "categoryType": "manufacturer"}]})
        };
        let parts: Vec<Value> = parts.as_object().unwrap().iter().map(part).collect();
        json!({"deviceId": "80e26532-85d4", "name": "x", "label": "Mine", "components": parts, "healthState": {"state": "ONLINE"}})
    }
    fn state(t: &Thing) -> Value {
        Value::Object(t.state.clone())
    }

    #[test]
    fn a_plug_that_does_not_know_what_it_draws_says_so() {
        let of = |power: Value, more: Value| {
            let mut main = json!({"switch": {"switch": {"value": "off"}}, "powerMeter": {"power": {"value": power, "unit": "W"}}});
            main.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            let t = thing(&device("SmartPlug", json!({"main": main}))).unwrap();
            (t.state.get("power").cloned(), t.lacks.iter().any(|id| id == "power"))
        };
        assert_eq!(of(json!(1200), json!({})), (Some(json!(1200)), false));
        assert_eq!(of(Value::Null, json!({})), (None, true));
        assert_eq!(
            of(Value::Null, json!({"powerConsumptionReport": {"powerConsumption": {"value": {"power": 40, "energy": 1000}}}})).0,
            Some(json!(40))
        );
        // A machine without a meter reports it another way.
        let machine = json!({"main": {"powerConsumptionReport": {"powerConsumption": {"value": {"power": null, "energy": 1235}}}}});
        assert!(thing(&device("Washer", machine)).unwrap().lacks.iter().any(|id| id == "power"));
        let tap = json!({"main": {"switch": {"switch": {"value": "on"}}, "valve": {"valve": {"value": "closed"}}}});
        assert_eq!(thing(&device("WaterValve", tap)).unwrap().state["on"], false, "the tap, and not a switch beside it");
    }

    #[test]
    fn a_light_a_lock_and_a_blind() {
        let light = json!({"main": {"switch": {"switch": {"value": "on"}}, "switchLevel": {"level": {"value": 50, "unit": "%"}, "levelRange": {"value": {"maximum": 100, "minimum": 1}, "unit": "%"}},
            "colorTemperature": {"colorTemperatureRange": {"value": {"minimum": 2000, "maximum": 6535}, "unit": "K"}, "colorTemperature": {"value": 2842, "unit": "K"}},
            "colorControl": {"saturation": {"value": 100}, "hue": {"value": 0}}}});
        let t = thing(&device("Light", light)).unwrap();
        assert_eq!((t.kind.as_str(), state(&t)), ("light", json!({"on": true, "brightness": 50, "color_temp": 2842, "color": "#ff0000"})));
        // In white its warmth tells the colour, if it has ever told it.
        let white = |warmth: Value| {
            let said = json!({"main": {"colorTemperature": {"colorTemperature": {"value": warmth}}, "colorControl": {"saturation": {"value": 0}, "hue": {"value": 0}}}});
            thing(&device("Light", said)).unwrap().state.get("color").cloned()
        };
        assert_eq!((white(json!(2842)), white(Value::Null)), (None, Some(json!("#ffffff"))));
        let d = added(&t);
        let to = |cap: &str, v: Value| order(&d, cap, &v).unwrap()["commands"][0].take();
        assert_eq!(to("on", json!(false)), json!({"component": "main", "capability": "switch", "command": "off", "arguments": []}));
        assert_eq!(to("brightness", json!(30)), json!({"component": "main", "capability": "switchLevel", "command": "setLevel", "arguments": [30]}));
        assert_eq!(to("color", json!("#00ff00"))["arguments"][0]["saturation"], 100.0);
        assert!((to("color", json!("#00ff00"))["arguments"][0]["hue"].as_f64().unwrap() - 33.33).abs() < 0.01);
        assert!(order(&d, "on", &json!("sideways")).is_err() && order(&d, "volume", &json!(3)).is_err());

        let t =
            thing(&device("SmartLock", json!({"main": {"lock": {"lock": {"value": "locked"}}, "battery": {"battery": {"value": 86, "unit": "%"}}}})))
                .unwrap();
        assert_eq!(state(&t), json!({"lock": true, "battery": 86}));
        assert_eq!(order(&added(&t), "lock", &json!(false)).unwrap()["commands"][0]["command"], "unlock");

        let blind = json!({"main": {"windowShade": {"supportedWindowShadeCommands": {"value": ["open", "close", "pause"]}, "windowShade": {"value": "partially open"}},
            "windowShadeLevel": {"shadeLevel": {"value": 32, "unit": "%"}}}});
        let t = thing(&device("Blind", blind)).unwrap();
        assert_eq!((t.kind.as_str(), state(&t)), ("cover", json!({"status": "stopped", "position": 32})));
        assert_eq!(order(&added(&t), "action", &json!("stop")).unwrap()["commands"][0]["command"], "pause");

        let gases =
            json!({"main": {"gasDetector": {"gas": {"value": "detected"}}, "carbonMonoxideDetector": {"carbonMonoxide": {"value": "clear"}}}});
        assert_eq!(state(&thing(&device("Other", gases)).unwrap()), json!({"gas_leak": true}));
        for (gas, monoxide) in [(Value::Null, json!("clear")), (json!("clear"), Value::Null), (Value::Null, Value::Null)] {
            let unsure = json!({"main": {"gasDetector": {"gas": {"value": gas}}, "carbonMonoxideDetector": {"carbonMonoxide": {"value": monoxide}}}});
            assert_eq!(state(&thing(&device("Other", unsure)).unwrap()), json!({"gas_leak": null}));
        }
        let both = json!({"main": {"contactSensor": {"contact": {"value": "closed"}}, "motionSensor": {"motion": {"value": null}}}});
        assert_eq!(state(&thing(&device("MultiFunctionalSensor", both)).unwrap()), json!({"contact": false, "motion": null}));
        // A sensor on a garage door is no gate, a home battery has a charge, and a mode may be missing in the device's own list.
        let door = json!({"main": {"contactSensor": {"contact": {"value": "closed"}}}});
        assert_eq!(thing(&device("GarageDoor", door)).unwrap().kind, "contact");
        assert_eq!(
            state(&thing(&device("Battery", json!({"main": {"battery": {"battery": {"value": 35, "unit": "%"}}}}))).unwrap()),
            json!({"soc": 35})
        );
        let modes = json!({"main": {"thermostatMode": {"thermostatMode": {"value": "heat"}, "supportedThermostatModes": {"value": ["off", "cool", "auxheatonly", "auto"]}}}});
        assert_eq!(state(&thing(&device("Thermostat", modes)).unwrap()), json!({"mode": "heat"}));
        assert!(thing(&Value::Null).is_none() && thing(&json!({"deviceId": "a/../b", "components": []})).is_none());
        // Nobody knows any more whether it is closed.
        let gate = json!({"main": {"doorControl": {"door": {"value": null}}, "battery": {"battery": {"value": 50}}}});
        assert_eq!(state(&thing(&device("GarageDoor", gate)).unwrap()), json!({"battery": 50, "status": null}));
        // With two targets, the one of the mode that is shown.
        for (mode, target, command) in
            [("cool", 25.0, "setCoolingSetpoint"), ("dry", 25.0, "setCoolingSetpoint"), ("heat", 20.0, "setHeatingSetpoint")]
        {
            let degrees = |v: i32| json!({"value": v, "unit": "C"});
            let air = json!({"main": {"airConditionerMode": {"airConditionerMode": {"value": mode}, "supportedAcModes": {"value": ["cool", "dry", "heat"]}},
                "thermostatHeatingSetpoint": {"heatingSetpoint": degrees(20)}, "thermostatCoolingSetpoint": {"coolingSetpoint": degrees(25)}}});
            let t = thing(&device("AirConditioner", air.clone())).unwrap();
            assert_eq!(state(&t), json!({"mode": mode, "target_temperature": target}));
            assert_eq!(order(&added(&t), "target_temperature", &json!(23)).unwrap()["commands"][0]["command"], command);
            // The mode told again: what an order goes to may be another one at the hub by now.
            let event = json!({"eventType": "DEVICE_EVENT", "deviceEvent": {"deviceId": "80e26532-85d4", "componentId": "main", "capability": "airConditionerMode", "attribute": "airConditionerMode", "value": mode}});
            let again = heard(&mut [device("AirConditioner", air.clone())], &Said { data: event.to_string(), ..Default::default() });
            assert!(matches!(&again[..], [Change::Says { .. }, Change::Look]), "{mode}");
            // And told for the first time, with the target of a list that may be old.
            let mut old = device("AirConditioner", air.clone());
            old["components"][0]["capabilities"].as_array_mut().unwrap().iter_mut().filter(|c| c["id"] == "airConditionerMode").for_each(|c| {
                c["status"]["airConditionerMode"]["value"] = json!("auto");
            });
            let first = heard(&mut [old], &Said { data: event.to_string(), ..Default::default() });
            assert!(matches!(&first[..], [Change::Says { .. } | Change::Is(_), Change::Look]), "{mode}");
        }
        // Without the modes it knows there is none to show, and an order still depends on it.
        let quiet = json!({"main": {"thermostatMode": {"thermostatMode": {"value": "heat"}}, "thermostatHeatingSetpoint": {"heatingSetpoint": {"value": 20, "unit": "C"}}}});
        let event = json!({"eventType": "DEVICE_EVENT", "deviceEvent": {"deviceId": "80e26532-85d4", "componentId": "main", "capability": "thermostatMode", "attribute": "thermostatMode", "value": "heat"}});
        assert!(
            heard(&mut [device("Thermostat", quiet)], &Said { data: event.to_string(), ..Default::default() })
                .iter()
                .any(|c| matches!(c, Change::Look))
        );
        // Halves of a degree Fahrenheit.
        let range = |step: Value| json!({"main": {"thermostatHeatingSetpoint": {"heatingSetpoint": {"value": 70, "unit": "F"}, "heatingSetpointRange": {"value": {"minimum": 59, "maximum": 86, "step": step}, "unit": "F"}}}});
        for (step, sent) in [(json!(0.5), json!([72.5])), (json!(1), json!([73])), (Value::Null, json!([73]))] {
            let t = thing(&device("Thermostat", range(step))).unwrap();
            assert_eq!(order(&added(&t), "target_temperature", &json!(22.5)).unwrap()["commands"][0]["arguments"], sent);
        }
    }

    #[test]
    fn a_fridge_an_air_conditioner_and_a_tv() {
        let cold = |now: i32, min: i32, max: i32| {
            json!({"temperatureMeasurement": {"temperature": {"value": now, "unit": "F"}}, "contactSensor": {"contact": {"value": "closed"}},
            "thermostatCoolingSetpoint": {"coolingSetpointRange": {"value": {"minimum": min, "maximum": max, "step": 1}, "unit": "F"}, "coolingSetpoint": {"value": now, "unit": "F"}}})
        };
        let main = json!({"contactSensor": {"contact": {"value": "open"}}, "custom.disabledCapabilities": {"disabledCapabilities": {"value": ["temperatureMeasurement"]}},
            "temperatureMeasurement": {"temperature": {"value": 0, "unit": "F"}}, "samsungce.powerCool": {"activated": {"value": false}},
            "powerConsumptionReport": {"powerConsumption": {"value": {"energy": 1446085, "deltaEnergy": 21, "power": 74}}}});
        let t = thing(&device("Refrigerator", json!({"main": main, "cooler": cold(37, 34, 44), "freezer": cold(0, -8, 5)}))).unwrap();
        assert_eq!(
            state(&t),
            json!({"contact": true, "supercool": false, "energy": 1446.085, "power": 74, "temperature": 2.8, "target_temperature": 2.8, "freezer_temperature": -17.8})
        );
        let doors = |main: Value, freezer: Value| {
            let part = |v: Value| json!({"contactSensor": {"contact": {"value": v}}});
            thing(&device("Refrigerator", json!({"main": part(main), "cooler": part(json!("closed")), "freezer": part(freezer)}))).unwrap().state["contact"].clone()
        };
        let (open, closed) = (json!("open"), json!("closed"));
        let says = [doors(closed.clone(), closed.clone()), doors(closed, Value::Null), doors(open, Value::Null)];
        assert_eq!(says, [json!(false), Value::Null, json!(true)]);
        let mut single =
            json!({"main": {"contactSensor": {"contact": {"value": "closed"}}}, "freezer": {"contactSensor": {"contact": {"value": null}}}});
        single["main"]["custom.disabledComponents"] = json!({"disabledComponents": {"value": ["freezer"]}});
        assert_eq!(thing(&device("Refrigerator", single)).unwrap().state["contact"], false, "it has no freezer");
        let want = json!({"component": "freezer", "capability": "thermostatCoolingSetpoint", "command": "setCoolingSetpoint", "arguments": [-4]});
        assert_eq!(order(&added(&t), "freezer_temperature", &json!(-20)).unwrap()["commands"][0], want);

        let ac = json!({"main": {"switch": {"switch": {"value": "off"}}, "temperatureMeasurement": {"temperature": {"value": 25, "unit": "C"}},
            "custom.thermostatSetpointControl": {"minimumSetpoint": {"value": 16, "unit": "C"}, "maximumSetpoint": {"value": 30, "unit": "C"}},
            "thermostatCoolingSetpoint": {"coolingSetpointRange": {"value": null}, "coolingSetpoint": {"value": 25, "unit": "C"}},
            "airConditionerMode": {"supportedAcModes": {"value": ["cool", "dry", "wind", "auto", "heat"]}, "airConditionerMode": {"value": "wind"}},
            "fanOscillationMode": {"supportedFanOscillationModes": {"value": ["vertical", "fixed", "horizontal", "all"]}, "fanOscillationMode": {"value": "fixed"}}}});
        let t = thing(&device("AirConditioner", ac)).unwrap();
        assert_eq!(state(&t), json!({"on": false, "temperature": 25.0, "target_temperature": 25.0, "mode": "fan_only", "swing_mode": "off"}));
        assert_eq!(t.caps.iter().find(|c| c.id == "target_temperature").map(|c| (c.min, c.max)), Some((Some(16.), Some(30.))));
        assert_eq!(order(&added(&t), "mode", &json!("fan_only")).unwrap()["commands"][0]["arguments"], json!(["wind"]));

        let tv = json!({"main": {"switch": {"switch": {"value": "on"}}, "audioVolume": {"volume": {"value": 13, "unit": "%"}}, "audioMute": {"mute": {"value": "muted"}},
            "mediaPlayback": {"supportedPlaybackCommands": {"value": ["play", "pause", "stop", "fastForward", "rewind"]}, "playbackStatus": {"value": null}},
            "samsungvd.mediaInputSource": {"inputSource": {"value": "HDMI3"}, "supportedInputSourcesMap": {"value": [{"id": "dtv", "name": "TV"}, {"id": "HDMI2", "name": "HT-CT370"}, {"id": "HDMI3", "name": "HT-CT370"}]}}}});
        let t = thing(&device("Television", tv)).unwrap();
        assert_eq!((t.kind.as_str(), state(&t)), ("tv", json!({"on": true, "volume": 13, "mute": true, "source": "HT-CT370 (HDMI3)"})));
        assert_eq!(order(&added(&t), "source", &json!("TV")).unwrap()["commands"][0]["arguments"], json!(["dtv"]));
        assert_eq!(order(&added(&t), "mute", &json!(false)).unwrap()["commands"][0]["command"], "unmute");
    }

    #[test]
    fn a_tap_and_a_heat_pump() {
        let named = |of: &str, name: &str| {
            let mut d = device(of, json!({"main": {"valve": {"valve": {"value": "closed"}}}}));
            d["label"] = json!(name);
            thing(&d).unwrap()
        };
        let main = named("WaterValve", "Main");
        assert_eq!((main.kind.as_str(), state(&main)), ("valve", json!({"on": false})));
        assert_eq!(order(&added(&main), "on", &json!(true)).unwrap()["commands"][0]["command"], "open");
        assert_eq!(
            [("WaterValve", "Garden"), ("Irrigation", "Beds"), ("GasValve", "Cooker"), ("Other", "Hall")].map(|(of, name)| named(of, name).kind),
            ["sprinkler", "sprinkler", "switch", "valve"]
        );

        // From the test data of Home Assistant: the tank, and one zone.
        let degrees = |v: f64| json!({"value": v, "unit": "C"});
        let tank = json!({"switch": {"switch": {"value": "on"}}, "samsungce.ehsThermostat": {"connectionState": {"value": "disconnected"}},
            "temperatureMeasurement": {"temperature": degrees(49.6)}, "thermostatCoolingSetpoint": {"coolingSetpoint": degrees(52.)},
            "custom.thermostatSetpointControl": {"minimumSetpoint": degrees(40.), "maximumSetpoint": degrees(57.)},
            "airConditionerMode": {"supportedAcModes": {"value": ["eco", "std", "power", "force"]}, "airConditionerMode": {"value": "std"}}});
        let zone = json!({"samsungce.ehsDefrostMode": {"status": {"value": "off"}}, "temperatureMeasurement": {"temperature": degrees(31.2)}});
        for of in ["AirConditioner", "Thermostat"] {
            let t = thing(&device(of, json!({"main": tank, "INDOOR1": zone}))).unwrap();
            let all = json!({"on": true, "water_temperature": 49.6, "target_temperature": 52.0, "mode": "std", "defrost": false});
            assert_eq!((t.kind.as_str(), state(&t)), ("heat_pump", all));
        }
    }

    /// From the page on which the owner agrees to a refused start. The first two tokens run out at once, and each refresh token works once.
    #[tokio::test]
    async fn tokens_change_and_a_machine_wants_to_be_asked() {
        type Asked = Arc<Mutex<Vec<String>>>;
        let count = |asked: &Asked| asked.lock().unwrap().iter().filter(|a| a.starts_with("token ")).count();
        async fn token(State(asked): State<Asked>, headers: HeaderMap, Form(form): Form<HashMap<String, String>>) -> axum::response::Response {
            assert_eq!(headers["authorization"], "Basic bWU6cw==");
            let mut asked = asked.lock().unwrap();
            let given = asked.iter().filter(|a| a.starts_with("token ")).count();
            let good = match form["grant_type"].as_str() {
                "authorization_code" => form["code"] == "c0de" && form["redirect_uri"] == "https://hub.local/agreed" && form["client_id"] == "me",
                _ => form["refresh_token"] == format!("r{given}"),
            };
            if !good {
                return (StatusCode::BAD_REQUEST, Json(json!({"error": "invalid_grant"}))).into_response();
            }
            asked.push(format!("token {}", form["grant_type"]));
            let given = given + 1;
            let lives = if given < 3 { 0 } else { 86399 };
            Json(json!({"access_token": format!("a{given}"), "refresh_token": format!("r{given}"), "expires_in": lives})).into_response()
        }
        async fn devices(State(asked): State<Asked>, headers: HeaderMap) -> axum::response::Response {
            let given = asked.lock().unwrap().iter().filter(|a| a.starts_with("token ")).count();
            if headers["authorization"] != format!("Bearer a{given}") {
                return StatusCode::UNAUTHORIZED.into_response();
            }
            let until = chrono::DateTime::from_timestamp_millis(now_ms() + 90 * 60_000 - 5000).unwrap().to_rfc3339();
            let washer = json!({"main": {"switch": {"switch": {"value": "off"}}, "remoteControlStatus": {"remoteControlEnabled": {"value": "true"}}, "samsungce.washerOperatingState": {"progress": {"value": 40, "unit": "%"}},
                "washerOperatingState": {"completionTime": {"value": until}, "machineState": {"value": "run"}, "washerJobState": {"value": "wash"}, "supportedMachineStates": {"value": ["stop", "run", "pause"]}}}});
            Json(json!({"items": [device("Washer", washer)], "_links": {}})).into_response()
        }
        let asked = Asked::default();
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api = format!("http://{}", server.local_addr().unwrap());
        let stream = json!({"subscriptionId": "sub-1", "registrationUrl": format!("{api}/filters/1/activate?integration=true")});
        let event = json!({"eventTime": 1536708654731i64, "eventType": "DEVICE_EVENT", "deviceEvent": {"deviceId": "80e26532-85d4", "componentId": "main", "capability": "washerOperatingState",
            "attribute": "washerJobState", "value": "finish", "valueType": "string", "stateChange": true}});
        let events = format!("event: CONTROL_EVENT\ndata: welcome\n\nevent: DEVICE_EVENT\ndata: {event}\n\n");
        let app = Router::new()
            .route("/oauth/token", post(token))
            .route("/v1/devices", get(devices))
            .route(
                "/v1/devices/{id}/components/main/capabilities/remoteControlStatus/status",
                get(|| async { Json(json!({"remoteControlEnabled": {"value": "false"}})) }),
            )
            .route(
                "/v1/devices/{id}/commands",
                post(|State(asked): State<Asked>, body: String| async move {
                    asked.lock().unwrap().push(body);
                    Json(json!({"results": [{"id": "1", "status": "ACCEPTED"}]}))
                }),
            )
            .route(
                "/v1/sse/subscriptions",
                post(move |headers: HeaderMap| async move {
                    assert_eq!(headers["user-agent"], AGENT);
                    Json(stream)
                }),
            )
            .route(
                "/v1/sse/subscriptions/{id}",
                delete(|State(asked): State<Asked>, Path(id): Path<String>| async move { asked.lock().unwrap().push(format!("delete {id}")) }),
            )
            .route("/filters/1/activate", get(move || async move { events }))
            .with_state(asked.clone());
        tokio::spawn(async move { axum::serve(server, app).await });

        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let made = Made::new(&hub, Box::new(SmartThings { api: api.clone() })).unwrap();
        hub.add_adapter(made.clone());
        let answers = [("client", "me"), ("secret", "s"), ("redirect", "https://hub.local/agreed")].map(|(k, v)| (k.to_string(), json!(v)));
        let step = made.connect(&hub, None, Map::from_iter(answers)).await.unwrap();
        let want = format!(
            "{api}/oauth/authorize?client_id=me&scope=r%3Adevices%3A*+x%3Adevices%3A*+sse&response_type=code&redirect_uri=https%3A%2F%2Fhub.local%2Fagreed&state="
        );
        assert!(step["url"].as_str().unwrap().starts_with(&want), "{step}");
        assert_eq!(made.finish(&hub, step["id"].as_str().unwrap(), "c0de").await.unwrap()["found"], 1);

        let mut events = hub.events.subscribe();
        hub.discover("session-1".into(), "smartthings", None).unwrap();
        while !matches!(events.recv().await.unwrap(), crate::hub::Event::DiscoveryDone { .. }) {}
        let d = hub.add_device("session-1", "80e26532-85d4", None, None, Map::new()).await.unwrap();
        let status = |hub: &Hub| hub.device(&d.id).unwrap().state.get("status").cloned();
        timeout(Duration::from_secs(5), async {
            while status(&hub) != Some(json!("running")) {
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        let washer = hub.device(&d.id).unwrap();
        assert_eq!(
            (washer.kind.as_str(), Value::Object(washer.state)),
            ("washer", json!({"status": "running", "remaining": 90.0, "progress": 40.0}))
        );
        assert_eq!(hub.command(&d.id, "action", json!("start")).await.unwrap_err().to_string(), REMOTE);
        hub.command(&d.id, "action", json!("pause")).await.unwrap();
        assert_eq!(count(&asked), 3, "twice renewed, each time with the latest token");
        let pause =
            json!({"commands": [{"component": "main", "capability": "washerOperatingState", "command": "setMachineState", "arguments": ["pause"]}]});
        assert!(asked.lock().unwrap().iter().any(|a| serde_json::from_str::<Value>(a).is_ok_and(|a| a == pause)));

        // An event names one reading; the rest comes from memory.
        let link = Link { keys: Map::from_iter([("access".into(), json!("a3")), ("subscription".into(), json!("sub-0"))]), ..Default::default() };
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        SmartThings { api }.listen(&Client::new(), &link, tx).await.unwrap();
        assert!(asked.lock().unwrap().contains(&"delete sub-0".to_string()));
        assert!(matches!(rx.recv().await, Some(Change::Keep(k)) if k["subscription"] == "sub-1"));
        assert!(
            matches!(rx.recv().await, Some(Change::Says { state, .. }) if Value::Object(state.clone()) == json!({"status": "done", "remaining": 0}))
        );
        assert!(rx.recv().await.is_none());
    }

    /// A reading as it is written in the list.
    fn says(capability: &str, attribute: &str, value: Value) -> Value {
        json!({"main": {capability: {attribute: {"value": value}}}})
    }

    #[test]
    fn every_category_of_the_app_is_a_kind() {
        for (of, ours) in [
            ("AirPurifier", "freshener"),
            ("TempSensor", "climate_sensor"),
            ("CoffeeMaker", "coffee_machine"),
            ("ContactSensor", "contact"),
            ("Range", "stove"),
            ("PowerMeter", "meter"),
            ("Dehumidifier", "dehumidifier"),
            ("Dishwasher", "dishwasher"),
            ("Dryer", "dryer"),
            ("Feeder", "feeder"),
            ("GasMeter", "gas_meter"),
            ("Speaker", "media"),
            ("LeakSensor", "leak"),
            ("Microwave", "microwave"),
            ("MotionSensor", "motion"),
            ("StickVacuumCleaner", "vacuum"),
            ("SmartPlug", "plug"),
            ("SmokeDetector", "smoke"),
            ("SolarPanel", "solar"),
            ("Switch", "switch"),
            ("WaterHeater", "boiler"),
            ("WeatherStation", "weather"),
        ] {
            assert_eq!(thing(&device(of, says("battery", "battery", json!(50)))).unwrap().kind, ours, "{of}");
        }
        assert_eq!(thing(&device("GarageDoor", says("doorControl", "door", json!("opening")))).unwrap().kind, "gate");
        let lost = thing(&device("GarageDoor", says("doorControl", "door", json!("unknown")))).unwrap();
        assert_eq!(state(&lost), json!({"status": null}));
        assert_eq!(thing(&device("Switch", says("switchLevel", "level", json!(50)))).unwrap().kind, "light", "a dimmer in the wall");
        assert_eq!(
            ["dryair", "aIComfort", "rinseOnly", "fan", "Heavy Duty"].map(word),
            ["dry", "ai_comfort", "rinse_only", "fan_only", "heavy_duty"]
        );
    }

    #[test]
    fn robots_ovens_machines_and_players() {
        for (now, ours) in [
            ("cleaning", "cleaning"),
            ("paused", "paused"),
            ("homing", "returning"),
            ("charging", "charging"),
            ("dryingMop", "docked"),
            ("reserve", "idle"),
            ("dustBinFull", "error"),
        ] {
            let t = thing(&device("RobotCleaner", says("samsungce.robotCleanerOperatingState", "operatingState", json!(now)))).unwrap();
            assert_eq!((t.kind.as_str(), state(&t)), ("vacuum", json!({"status": ours})), "{now}");
        }
        let sent = |d: &Value, cap: &str, v: Value| {
            let c = order(&added(&thing(d).unwrap()), cap, &v).unwrap()["commands"][0].take();
            format!("{} {} {}", c["capability"].as_str().unwrap(), c["command"].as_str().unwrap(), c["arguments"])
        };
        let new = device("RobotCleaner", says("samsungce.robotCleanerOperatingState", "operatingState", json!("charged")));
        assert_eq!(sent(&new, "action", json!("dock")), "samsungce.robotCleanerOperatingState returnToHome []");
        // The oldest ones know two capabilities for this; one is enough.
        let mut old = says("robotCleanerMovement", "robotCleanerMovement", json!("somersault"));
        assert_eq!(state(&thing(&device("RobotCleaner", old.clone())).unwrap()), json!({"status": null}));
        assert_eq!(
            sent(&device("RobotCleaner", old.clone()), "action", json!("start")),
            r#"robotCleanerCleaningMode setRobotCleanerCleaningMode ["auto"]"#
        );
        assert_eq!(sent(&device("RobotCleaner", old.clone()), "action", json!("dock")), r#"robotCleanerMovement setRobotCleanerMovement ["homing"]"#);
        old["main"]["robotCleanerOperatingState"] = json!({"operatingState": {"value": "stopped"}});
        assert_eq!(state(&thing(&device("RobotCleaner", old)).unwrap()), json!({"status": "idle"}));

        for (now, job, ours) in [
            ("running", "cooking", Some("running")),
            ("paused", "cooking", Some("paused")),
            ("ready", "none", Some("idle")),
            ("ready", "finished", Some("done")),
            ("?", "?", None),
        ] {
            let oven = json!({"main": {"switch": {"switch": {"value": "on"}}, "temperatureMeasurement": {"temperature": {"value": 350, "unit": "F"}},
                "ovenOperatingState": {"machineState": {"value": now}, "ovenJobState": {"value": job}, "progress": {"value": 40}, "completionTime": {"value": "2020-01-01T00:00:00Z"}}}});
            let t = thing(&device("Oven", oven.clone())).unwrap();
            assert_eq!(
                (t.state.get("status").and_then(Value::as_str), &t.state["oven_temperature"], &t.state["progress"], &t.state["remaining"]),
                (ours, &json!(176.7), &json!(40), &json!(0))
            );
            assert!(!t.caps.iter().any(|c| c.id == "on"));
            assert_eq!(sent(&device("Oven", oven), "action", json!("stop")), "ovenOperatingState stop []");
        }
        // It pauses and reckons anew.
        let washer = json!({"main": {"washerOperatingState": {"machineState": {"value": "pause"}, "completionTime": {"value": null}}}});
        assert_eq!(thing(&device("Washer", washer)).unwrap().state.get("remaining"), Some(&Value::Null));
        // Somebody has cancelled the programme.
        let dishes = json!({"main": {"dishwasherOperatingState": {"machineState": {"value": "stop"}}, "samsungce.dishwasherOperation": {"progressPercentage": {"value": null}}}});
        assert_eq!(thing(&device("Dishwasher", dishes)).unwrap().state.get("progress"), Some(&Value::Null));
        for (now, job, ours) in
            [("run", "delayWash", Some("delayed")), ("pause", "wash", Some("paused")), ("stop", "none", Some("idle")), ("?", "", None)]
        {
            let washer = json!({"main": {"washerOperatingState": {"machineState": {"value": now}, "washerJobState": {"value": job}}}});
            assert_eq!(thing(&device("Washer", washer)).unwrap().state.get("status").and_then(Value::as_str), ours, "{now}");
        }
        for (now, ours) in [("playing", "playing"), ("paused", "paused"), ("stopped", "idle")] {
            let speaker = json!({"main": {"mediaPlayback": {"playbackStatus": {"value": now}, "supportedPlaybackCommands": {"value": ["play", "stop"]}},
                "audioTrackData": {"audioTrackData": {"value": {"artist": "Kino", "title": "Aluminium Cucumbers", "album": ""}}}}});
            assert_eq!(state(&thing(&device("Speaker", speaker)).unwrap()), json!({"status": ours, "title": "Kino – Aluminium Cucumbers"}));
        }
        let fan = json!({"main": {"fanSpeed": {"fanSpeed": {"value": 2}}, "energyMeter": {"energy": {"value": 1500, "unit": "Wh"}}}});
        let speed =
            |v: u8| state(&thing(&device("Fan", json!({"main": {"fanSpeed": {"fanSpeed": {"value": v}}}}))).unwrap())["speed"].as_f64().unwrap();
        // Each of them is a step of the slider.
        assert!((0..=3).all(|v| (speed(v) - f64::from(v) * 33.3333333).abs() < 1e-5) && speed(3) == 100.);
        assert_eq!(state(&thing(&device("Fan", fan.clone())).unwrap())["energy"], 1.5);
        assert_eq!(sent(&device("Fan", fan), "speed", json!(100)), "fanSpeed setFanSpeed [3]");
        let meter = json!({"main": {"energyMeter": {"energy": {"value": 2_500_000, "unit": "mWh"}}}});
        assert_eq!(state(&thing(&device("PowerMeter", meter)).unwrap()), json!({"energy": 2.5}));
        let level = |of: &str, more: Value| {
            let mut parts = says("switchLevel", "level", json!(20));
            parts["main"].as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            state(&thing(&device(of, parts)).unwrap())
        };
        assert_eq!(
            (level("Fan", json!({})), level("Blind", json!({"windowShade": {"windowShade": {"value": "closed"}}}))),
            (json!({"speed": 20}), json!({"position": 20, "status": "closed"}))
        );
    }

    #[test]
    fn news_about_what_was_not_known_before() {
        let mut all = [device("Light", json!({"main": {"switch": {}}}))];
        let mut hear = |event: Value| heard(&mut all, &Said { data: event.to_string(), ..Default::default() });
        let event = |device: &str, capability: &str| json!({"eventType": "DEVICE_EVENT", "deviceEvent": {"deviceId": device, "componentId": "main", "capability": capability, "attribute": "switch", "value": "on"}});
        assert!(matches!(&hear(event("80e26532-85d4", "switch"))[..], [Change::Says { state, .. }] if state["on"] == true));
        assert!(
            matches!(&hear(event("80e26532-85d4", "switch"))[..], [Change::Says { state, .. }] if state["on"] == true && state.len() == 1),
            "said again"
        );
        assert!(matches!(hear(event("new", "switch"))[..], [Change::Look]), "a device that was added in the app");
        // It was away when the stream was opened, and has come back since.
        let mut away = [device("Light", json!({"main": {"switch": {}}}))];
        away[0]["healthState"] = json!({"state": "OFFLINE"});
        let back = Said { data: event("80e26532-85d4", "switch").to_string(), ..Default::default() };
        assert!(matches!(&heard(&mut away, &back)[..], [Change::Says { state, .. }] if state["on"] == true));
        assert!(matches!(hear(json!({"eventType": "DEVICE_LIFECYCLE_EVENT"}))[..], [Change::Look]));
        for nothing in [event("80e26532-85d4", "teleport"), json!({"eventType": "DEVICE_EVENT"}), json!({"eventType": "MODE_EVENT"}), json!([7])] {
            assert!(hear(nothing).is_empty());
        }
        // Neither the event nor what stands in the list has a name.
        let mut all = [json!({"deviceId": "d", "components": [1, "x"]})];
        let event = json!({"eventType": "DEVICE_EVENT", "deviceEvent": {"deviceId": "d", "attribute": "switch"}});
        assert!(heard(&mut all, &Said { data: event.to_string(), ..Default::default() }).is_empty());
    }

    #[tokio::test]
    async fn a_list_of_several_pages_and_a_plan_without_requests() {
        use crate::adapters::makers::{
            lifx::tests::link,
            tests::{maker, since},
        };
        let at = Arc::new(OnceLock::<String>::new());
        let own = at.clone();
        let (api, asked) = maker(move |h, q| match q {
            _ if h["authorization"] != "Bearer good" => json!(403),
            "GET /v1/devices?includeStatus=true&includeHealth=true" => {
                json!({"items": [device("Light", says("switch", "switch", json!("on")))], "_links": {"next": {"href": format!("{}/v1/devices?page=1", own.get().unwrap())}}})
            }
            "GET /v1/devices?page=1" => json!({"items": [device("Light", says("switch", "switch", json!("off")))], "_links": {"next": {"href": "https://elsewhere.example/v1/devices?page=2"}}}),
            _ => json!({"results": [{"status": "FAILED"}]}),
        })
        .await;
        at.set(api.clone()).unwrap();
        let (samsung, http) = (SmartThings { api }, Client::new());
        let all = samsung.list(&http, &link("", &[("access", "good")])).await.unwrap();
        assert_eq!((all.len(), since(&asked).len()), (2, 2), "the token goes to nobody else");
        let refused = samsung.command(&http, &link("", &[("access", "good")]), &added(&all[0]), "on", &json!(false)).await.unwrap_err();
        assert_eq!(refused.to_string(), "The appliance does not allow this right now.");
        assert_eq!(samsung.list(&http, &link("", &[("access", "spent")])).await.unwrap_err().to_string(), PLAN);
    }
}
