//! Homematic CCU3 and RaspberryMatic over XML-RPC: "HomeMatic XML-RPC-Schnittstelle" V2.16 and its Homematic IP addendum V2.10,
//! https://www.eq-3.de/downloads/download/homematic/hm_web_ui_doku/HM_XmlRpc_API.pdf. The channel types and data points of
//! Homematic IP are not in there: their names, units and ranges come from the device descriptions in
//! https://github.com/SukramJ/pydevccu, and what thermostat modes, levels and lock states mean from
//! https://github.com/SukramJ/aiohomematic (both MIT).
use super::*;
use crate::adapters::{
    driven,
    mqtt::entities::{color, color_command, num, rgb},
};
use futures_util::future::join_all;
use std::collections::BTreeMap;

pub struct Ccu {
    /// Homematic IP, Homematic by radio and Homematic by wire.
    ports: Vec<u16>,
    /// What is known of the channels behind each link, by the address of the device and their number in it.
    houses: Mutex<HashMap<String, House>>,
}
impl Default for Ccu {
    fn default() -> Self {
        Self { ports: vec![2010, 2001, 2000], houses: Mutex::default() }
    }
}
type House = BTreeMap<(String, u32), Channel>;

#[derive(Clone)]
struct Channel {
    kind: String,
    model: String,
    port: u16,
    values: Map<String, Value>,
    /// When it said a value by itself.
    said: HashMap<String, Instant>,
}

const BUSY_AIR: &str = "The CCU has used up its radio time for this hour. Try again later.";
const WHO: &str = "The CCU asks for a user name and a password. Type those of an administrator of the CCU.";
const FAR: &str = "The device does not answer the CCU. Check its battery and its distance.";

// ── XML-RPC ───────────────────────────────────────────────────────────────────

/// A value as XML, without line breaks: the CCU does not understand them.
fn xml(v: &Value) -> String {
    let inner = match v {
        Value::Bool(b) => format!("<boolean>{}</boolean>", *b as u8),
        Value::Number(n) if n.is_f64() => format!("<double>{:?}</double>", n.as_f64().unwrap_or(0.)),
        Value::Number(n) => format!("<i4>{n}</i4>"),
        Value::Array(all) => format!("<array><data>{}</data></array>", all.iter().map(xml).collect::<String>()),
        Value::Object(all) => {
            let member = |(k, v): (&String, &Value)| format!("<member><name>{}</name>{}</member>", escaped(k), xml(v));
            format!("<struct>{}</struct>", all.iter().map(member).collect::<String>())
        }
        _ => format!("<string>{}</string>", escaped(v.as_str().unwrap_or_default())),
    };
    format!("<value>{inner}</value>")
}
fn escaped(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}
fn value(node: roxmltree::Node, depth: u8) -> Value {
    let Some(typed) = node.children().find(|n| n.is_element()) else { return json!(node.text().unwrap_or_default()) };
    let text = typed.text().unwrap_or_default().trim();
    let elements = |of: roxmltree::Node<'_, '_>, name: &'static str| -> Vec<Value> {
        of.children().filter(|n| n.has_tag_name(name)).map(|n| value(n, depth + 1)).collect()
    };
    match typed.tag_name().name() {
        "i4" | "int" | "i8" => json!(text.parse::<i64>().ok()),
        "double" => json!(text.parse::<f64>().ok()),
        "boolean" => json!(text == "1" || text == "true"),
        "array" if depth < 10 => typed.children().find(|n| n.has_tag_name("data")).map_or(json!([]), |data| json!(elements(data, "value"))),
        "struct" if depth < 10 => {
            let member = |m: roxmltree::Node| {
                let name = m.children().find(|n| n.has_tag_name("name"))?.text()?.to_string();
                Some((name, value(m.children().find(|n| n.has_tag_name("value"))?, depth + 1)))
            };
            Value::Object(typed.children().filter(|n| n.has_tag_name("member")).filter_map(member).collect())
        }
        _ => json!(text),
    }
}
/// The method, if it is a call, and the values of a call or of an answer.
fn parsed(bytes: &[u8]) -> Result<(String, Vec<Value>)> {
    // The CCU writes Latin-1, others UTF-8.
    let text = String::from_utf8(bytes.to_vec()).unwrap_or_else(|_| bytes.iter().map(|b| *b as char).collect());
    let doc = roxmltree::Document::parse(&text).ok().context("The answer makes no sense. Is this the right address?")?;
    if let Some(fault) = doc.root_element().children().find(|n| n.has_tag_name("fault")) {
        let fault = fault.children().find(|n| n.is_element()).map(|v| value(v, 0)).unwrap_or_default();
        refused(&fault)?;
    }
    let name = doc.root_element().children().find(|n| n.has_tag_name("methodName")).and_then(|n| n.text()).unwrap_or_default();
    let params = doc.root_element().children().find(|n| n.has_tag_name("params"));
    let params = params.into_iter().flat_map(|p| p.children()).filter(|n| n.has_tag_name("param"));
    let values = params.filter_map(|p| p.children().find(|n| n.has_tag_name("value"))).map(|v| value(v, 0)).collect();
    Ok((name.trim().to_string(), values))
}
fn refused(fault: &Value) -> Result<()> {
    match fault["faultCode"].as_i64() {
        None => Ok(()),
        Some(-8) => bail!(BUSY_AIR),
        Some(-9 | -1) => bail!(FAR),
        Some(code) => bail!("The answer was an error: {code}"),
    }
}

async fn call(http: &Client, link: &Link, port: u16, method: &str, params: &[Value]) -> Result<Value> {
    let params: String = params.iter().map(|p| format!("<param>{}</param>", xml(p))).collect();
    let body = format!(r#"<?xml version="1.0"?><methodCall><methodName>{method}</methodName><params>{params}</params></methodCall>"#);
    let mut request = http.post(format!("http://{}/", link.at(port)?)).header("content-type", "text/xml").timeout(Duration::from_secs(15));
    if !link.get("user").is_empty() {
        request = request.basic_auth(link.get("user"), Some(link.get("password")));
    }
    Ok(parsed(&bytes(request.body(body)).await?)?.1.into_iter().next().unwrap_or_default())
}

/// The address of a channel, a data point of it, its value.
type Event = (String, String, Value);
/// What the CCU tells the hub. The answer it wants is always about nothing.
fn told(body: &[u8]) -> Result<(String, Vec<Event>)> {
    let mut events = vec![];
    let mut one = |name: &str, params: &[Value]| {
        if let ("event", [_, Value::String(address), Value::String(key), v]) = (name, params) {
            events.push((address.clone(), key.clone(), v.clone()));
        }
        if ["newDevices", "deleteDevices"].contains(&name) {
            // A reason to look, as when one cannot be reached.
            events.push((":0".into(), "UNREACH".into(), Value::Null));
        }
        match name {
            // The hub asks by itself for what it wants to know.
            "listDevices" => json!([]),
            "system.listMethods" => json!(["event", "listDevices", "newDevices", "deleteDevices", "updateDevice", "system.multicall"]),
            _ => json!(""),
        }
    };
    let (name, params) = parsed(body)?;
    let answer = match (name.as_str(), params.first().and_then(Value::as_array)) {
        ("system.multicall", Some(calls)) => {
            let each = calls.iter().map(|c| json!([one(c["methodName"].as_str().unwrap_or_default(), c["params"].as_array().map_or(&[], |p| p))]));
            Value::Array(each.collect())
        }
        _ => one(&name, &params),
    };
    let answer = format!(r#"<?xml version="1.0"?><methodResponse><params><param>{}</param></params></methodResponse>"#, xml(&answer));
    Ok((answer, events))
}

// ── Channels ──────────────────────────────────────────────────────────────────

/// Channels whose values are worth asking for.
const READ: &[&str] = &[
    "MAINTENANCE",
    "SWITCH",
    "SWITCH_TRANSMITTER",
    "SIMPLE_SWITCH_RECEIVER",
    "WATER_SWITCH_TRANSMITTER",
    "DIMMER",
    "DIMMER_TRANSMITTER",
    "UNIVERSAL_LIGHT_RECEIVER",
    "BLIND",
    "JALOUSIE",
    "WINMATIC",
    "BLIND_TRANSMITTER",
    "SHUTTER_TRANSMITTER",
    "SHADING_RECEIVER",
    "DOOR_RECEIVER",
    "KEYMATIC",
    "DOOR_LOCK_STATE_TRANSMITTER",
    "SHUTTER_CONTACT",
    "SHUTTER_CONTACT_TRANSCEIVER",
    "ROTARY_HANDLE_SENSOR",
    "ROTARY_HANDLE_TRANSCEIVER",
    "TILT_SENSOR",
    "MULTI_MODE_INPUT_TRANSMITTER",
    "MOTION_DETECTOR",
    "MOTIONDETECTOR_TRANSCEIVER",
    "PRESENCEDETECTOR_TRANSCEIVER",
    "SMOKE_DETECTOR",
    "WATERDETECTIONSENSOR",
    "WATER_DETECTION_TRANSMITTER",
    "WEATHER",
    "WEATHER_TRANSMIT",
    "CLIMATE_TRANSCEIVER",
    "RAIN_DETECTION_TRANSMITTER",
    "BRIGHTNESS_TRANSMITTER",
    "CARBON_DIOXIDE_RECEIVER",
    "TEMP_HUMIDITY_PARTICULATE_MATTER_TRANSMITTER",
    "HEATING_CLIMATECONTROL_TRANSCEIVER",
    "CLIMATECONTROL_RT_TRANSCEIVER",
    "THERMALCONTROL_TRANSMIT",
    "POWERMETER",
    "POWERMETER_IGL",
    "ENERGIE_METER_TRANSMITTER",
    "FLOW_METER_TRANSMITTER",
];
const METERS: [&str; 4] = ["POWERMETER", "POWERMETER_IGL", "ENERGIE_METER_TRANSMITTER", "FLOW_METER_TRANSMITTER"];

/// What the values of one channel mean, and what kind of device that is.
fn read(t: &mut Thing, ch: &Channel) -> &'static str {
    let n = |name: &str| ch.values.get(name).and_then(num);
    let first = |names: &[&str]| names.iter().find_map(|name| n(name));
    // Some interfaces say the word of a list, others its number.
    let word = |name: &str, words: &[&'static str]| {
        let v = ch.values.get(name)?;
        words.iter().copied().enumerate().find(|(i, w)| v.as_u64() == Some(*i as u64) || v == w).map(|(_, w)| w)
    };
    let yes = |name: &str| ch.values.get(name).and_then(|v| v.as_bool().or(num(v).map(|v| v != 0.)));
    let level = |name: &str| n(name).filter(|l| *l >= 0.).map(|l| (l.min(1.) * 100.).round());
    let (on, share) = (Capability::bool("on").writable(), |id: &str| Capability::number(id, "%").writable().range(0., 100.));
    let measure = |t: &mut Thing| {
        t.says(Capability::number("temperature", "°C"), json!(first(&["ACTUAL_TEMPERATURE", "TEMPERATURE"]).filter(|t| (-60. ..150.).contains(t))));
        t.says(Capability::number("humidity", "%"), json!(first(&["HUMIDITY", "ACTUAL_HUMIDITY"])));
        t.says(Capability::number("co2", "ppm"), json!(n("CONCENTRATION")));
    };
    match ch.kind.as_str() {
        "SWITCH" | "SWITCH_TRANSMITTER" | "SIMPLE_SWITCH_RECEIVER" | "WATER_SWITCH_TRANSMITTER" => {
            t.can(on.clone());
            t.says(on, json!(yes("STATE")));
            match ch.kind.starts_with("WATER") {
                true => "sprinkler",
                false if ["-PS", "-Pl"].iter().any(|p| ch.model.contains(p)) => "plug",
                false => "switch",
            }
        }
        "DIMMER" | "DIMMER_TRANSMITTER" | "UNIVERSAL_LIGHT_RECEIVER" => {
            t.can(on.clone());
            t.says(on, json!(level("LEVEL").map(|l| l > 0.)));
            t.can(share("brightness"));
            t.says(share("brightness"), json!(level("LEVEL")));
            if ch.kind.starts_with("UNIVERSAL") {
                let white = Capability::number("color_temp", "K").writable().range(2000., 6500.);
                t.can(white.clone());
                // Beyond the range there is no white, only a colour.
                t.says(white, json!(n("COLOR_TEMPERATURE").filter(|k| (1000. ..=10_000.).contains(k))));
                let paint = Capability { kind: "text".into(), ..Capability::number("color", "").writable() };
                t.can(paint.clone());
                let hue = n("HUE").filter(|h| *h <= 360.).zip(level("SATURATION"));
                t.says(paint, json!(hue.and_then(|(h, s)| color("hs", &json!([h, s])))));
            }
            "light"
        }
        "BLIND" | "JALOUSIE" | "WINMATIC" | "BLIND_TRANSMITTER" | "SHUTTER_TRANSMITTER" | "SHADING_RECEIVER" => {
            // Here 1 is open.
            let [status, action] = driven(true);
            t.can(action);
            let moves = word("ACTIVITY_STATE", &["UNKNOWN", "UP", "DOWN", "STABLE"]).or(word("DIRECTION", &["NONE", "UP", "DOWN"]));
            let now = match (moves, level("LEVEL")) {
                (Some("UP"), _) => Some("opening"),
                (Some("DOWN"), _) => Some("closing"),
                (_, l) => l.map(|l| if l > 0. { "open" } else { "closed" }),
            };
            t.says(status, json!(now));
            t.can(share("position"));
            t.says(share("position"), json!(level("LEVEL")));
            "cover"
        }
        "DOOR_RECEIVER" => {
            let [status, action] = driven(true);
            t.can(action);
            let state = word("DOOR_STATE", &["CLOSED", "OPEN", "VENTILATION_POSITION"]);
            t.knows(
                status,
                json!(state.map(|s| match s {
                    "CLOSED" => "closed",
                    "OPEN" => "open",
                    // A gap for the air: it can go on both ways.
                    _ => "stopped",
                })),
            );
            "gate"
        }
        "KEYMATIC" | "DOOR_LOCK_STATE_TRANSMITTER" => {
            let locked = match word("LOCK_STATE", &["UNKNOWN", "LOCKED", "UNLOCKED"]) {
                Some("UNKNOWN") => None,
                Some(state) => Some(state == "LOCKED"),
                None => yes("STATE").map(|open| !open),
            };
            t.can(Capability::bool("lock").writable());
            t.says(Capability::bool("lock").writable(), json!(locked));
            "lock"
        }
        "SHUTTER_CONTACT"
        | "SHUTTER_CONTACT_TRANSCEIVER"
        | "ROTARY_HANDLE_SENSOR"
        | "ROTARY_HANDLE_TRANSCEIVER"
        | "TILT_SENSOR"
        | "MULTI_MODE_INPUT_TRANSMITTER" => {
            let open = word("STATE", &["CLOSED", "TILTED", "OPEN"]).map(|s| s != "CLOSED").or(yes("STATE"));
            t.can(Capability::bool("contact"));
            t.knows(Capability::bool("contact"), json!(open));
            "contact"
        }
        "MOTION_DETECTOR" | "MOTIONDETECTOR_TRANSCEIVER" | "PRESENCEDETECTOR_TRANSCEIVER" => {
            t.says(Capability::bool("motion"), json!(yes("MOTION")));
            t.says(Capability::bool("occupancy"), json!(yes("PRESENCE_DETECTION_STATE")));
            t.says(Capability::number("illuminance", "lx"), json!(first(&["CURRENT_ILLUMINATION", "ILLUMINATION"])));
            "motion"
        }
        "SMOKE_DETECTOR" => {
            // An intrusion alarm only makes the detector howl.
            let alarm = word("SMOKE_DETECTOR_ALARM_STATUS", &["IDLE_OFF", "PRIMARY_ALARM", "INTRUSION_ALARM", "SECONDARY_ALARM"]);
            let smoke = alarm.map(|a| ["PRIMARY_ALARM", "SECONDARY_ALARM"].contains(&a)).or(yes("STATE"));
            t.can(Capability::bool("smoke"));
            t.says(Capability::bool("smoke"), json!(smoke));
            "smoke"
        }
        "WATERDETECTIONSENSOR" | "WATER_DETECTION_TRANSMITTER" => {
            let wet = word("STATE", &["DRY", "WET", "WATER"]).map(|s| s != "DRY");
            let signs = ["ALARMSTATE", "MOISTURE_DETECTED", "WATERLEVEL_DETECTED"].iter().filter_map(|k| yes(k));
            t.can(Capability::bool("leak"));
            t.says(Capability::bool("leak"), json!(wet.into_iter().chain(signs).reduce(|a, b| a || b)));
            "leak"
        }
        "HEATING_CLIMATECONTROL_TRANSCEIVER" | "CLIMATECONTROL_RT_TRANSCEIVER" | "THERMALCONTROL_TRANSMIT" => {
            measure(t);
            let target = Capability { step: Some(0.5), ..Capability::number("target_temperature", "°C") }.writable().range(5., 30.);
            t.can(target.clone());
            t.says(target, json!(first(&["SET_POINT_TEMPERATURE", "SET_TEMPERATURE"])));
            let mode = match word("SET_POINT_MODE", &["auto", "heat", "away"]) {
                Some(_) if yes("BOOST_MODE") == Some(true) => Some("boost"),
                Some(mode) => Some(mode),
                None => word("CONTROL_MODE", &["AUTO-MODE", "MANU-MODE", "PARTY-MODE", "BOOST-MODE"]).map(|m| match m {
                    "AUTO-MODE" => "auto",
                    "MANU-MODE" => "heat",
                    "PARTY-MODE" => "away",
                    _ => "boost",
                }),
            };
            // "Away" is set at the CCU, with the day on which it ends.
            let modes = ["auto", "heat", "boost"];
            t.can(Capability::list("mode", "enum", &modes).writable());
            t.says(Capability::list("mode", "enum", &modes).writable(), json!(mode));
            let valve = level("LEVEL").or(n("VALVE_STATE").filter(|_| ch.kind.starts_with("CLIMATE")));
            t.says(Capability { name: Some("Valve opening".into()), ..Capability::number("valve", "%") }, json!(valve));
            "thermostat"
        }
        "POWERMETER" | "POWERMETER_IGL" | "ENERGIE_METER_TRANSMITTER" | "FLOW_METER_TRANSMITTER" => {
            let thousandth = |name: &str| json!(n(name).map(|v| v / 1000.));
            // It has the numbers of both of its sensors, and those of the one that is not plugged in stay at zero.
            let idle = |own: &str, other: &str| n(own) == Some(0.) && n(other).is_some_and(|v| v > 0.);
            if !idle("ENERGY_COUNTER", "GAS_ENERGY_COUNTER") {
                t.says(Capability::number("power", "W"), json!(n("POWER")));
                t.says(Capability::number("energy", "kWh"), thousandth("ENERGY_COUNTER"));
            }
            t.says(Capability::number("energy_export", "kWh"), thousandth("ENERGY_COUNTER_FEED_IN"));
            t.says(Capability::number("voltage", "V"), json!(n("VOLTAGE")));
            t.says(Capability::number("current", "A"), thousandth("CURRENT"));
            let gas = first(&["GAS_VOLUME", "GAS_ENERGY_COUNTER"]).filter(|_| !idle("GAS_ENERGY_COUNTER", "ENERGY_COUNTER"));
            t.says(Capability::number("gas", "m³"), json!(gas));
            t.says(Capability::number("water", "m³"), thousandth("WATER_VOLUME"));
            let flow = n("GAS_FLOW").or(n("WATER_FLOW").map(|litres| litres * 0.06));
            t.says(Capability::number("flow", "m³/h"), json!(flow));
            let has = |cap: &str| t.state.contains_key(cap);
            match () {
                _ if has("water") => "water_meter",
                _ if has("gas") && !has("energy") && !has("power") => "gas_meter",
                _ => "meter",
            }
        }
        _ => {
            measure(t);
            t.says(Capability::number("pressure", "hPa"), json!(n("AIR_PRESSURE")));
            t.says(Capability::number("pm25", "µg/m³"), json!(n("MASS_CONCENTRATION_PM_2_5")));
            t.says(Capability::number("illuminance", "lx"), json!(first(&["CURRENT_ILLUMINATION", "ILLUMINATION", "LUX"])));
            t.says(Capability::number("wind_speed", "m/s"), json!(n("WIND_SPEED").map(|kmh| (kmh / 0.36).round() / 10.)));
            t.says(Capability::number("wind_direction", "°"), json!(first(&["WIND_DIR", "WIND_DIRECTION"])));
            t.says(Capability { name: Some("It is raining".into()), ..Capability::bool("raining") }, json!(yes("RAINING")));
            if t.state.contains_key("raining") || t.state.contains_key("wind_speed") { "weather" } else { "climate_sensor" }
        }
    }
}

fn things<'a>(house: impl Iterator<Item = (&'a (String, u32), &'a Channel)>) -> Vec<Thing> {
    let (mut out, mut from, mut base): (Vec<Thing>, usize, Option<&Channel>) = (vec![], 0, None);
    let mut device = "";
    for ((address, index), ch) in house {
        if address != device {
            (device, from, base) = (address, out.len(), None);
        }
        if ch.kind == "MAINTENANCE" {
            base = Some(ch);
            continue;
        }
        // Homematic IP says what is by one channel and takes orders by the next.
        if ch.kind.ends_with("_VIRTUAL_RECEIVER") {
            if let Some(t) = out[from..].last_mut().filter(|t| t.config["type"].as_str().is_some_and(|k| k.ends_with("TRANSMITTER"))) {
                t.config.entry("to").or_insert(json!(format!("{address}:{index}")));
            }
            continue;
        }
        // A small light that shows a state, not a lamp. And an input is a contact only in boxes made for contacts.
        let signal = ch.kind == "DIMMER_TRANSMITTER" && ch.values.contains_key("COLOR");
        let button = ch.kind.starts_with("MULTI_MODE") && !["-FCI", "-DRI", "-FIO"].iter().any(|m| ch.model.contains(m));
        if !READ.contains(&ch.kind.as_str()) || signal || button {
            continue;
        }
        // The meter in a socket belongs to its switch. A box at the electricity meter has several, each with a counter of its own.
        let meters = |t: &Thing| t.config["type"].as_str().is_some_and(|k| METERS.contains(&k));
        if METERS.contains(&ch.kind.as_str()) && out.len() == from + 1 && !meters(&out[from]) {
            read(&mut out[from], ch);
            continue;
        }
        let mut t = Thing::new(format!("ccu:{address}:{index}"), format!("{} {address}:{index}", ch.model), "");
        t.kind = read(&mut t, ch).into();
        t.model = Some(ch.model.clone());
        if let Some(base) = base {
            let is = |names: &[&str]| names.iter().find_map(|n| base.values.get(*n)).and_then(Value::as_bool);
            t.online = is(&["UNREACH"]) != Some(true);
            t.says(Capability { name: Some("Battery is low".into()), ..Capability::bool("battery_low") }, json!(is(&["LOW_BAT", "LOWBAT"])));
        }
        if t.caps.iter().any(|c| c.id != "battery_low") {
            t.config.extend([("device".into(), json!(address)), ("type".into(), json!(ch.kind)), ("port".into(), json!(ch.port))]);
            out.push(t);
        }
    }
    for t in &mut out {
        let own = json!(t.key.trim_start_matches("ccu:"));
        t.config.entry("to").or_insert(own);
    }
    out
}

/// Which data points get which values. Several go out together.
fn orders(d: &Device, cap: &str, value: &Value) -> Result<Vec<(&'static str, Value)>> {
    let kind = d.config["type"].as_str().unwrap_or_default();
    let number = || value.as_f64().context("a number is needed");
    let state = |id: &str| d.state.get(id).and_then(Value::as_f64);
    let bright = state("brightness").filter(|b| *b >= 1.).unwrap_or(100.) / 100.;
    let level = |v: f64| vec![("LEVEL", json!(v))];
    Ok(match (kind, cap, value.as_str().unwrap_or_default()) {
        ("DIMMER" | "DIMMER_TRANSMITTER" | "UNIVERSAL_LIGHT_RECEIVER", "on", _) => level(if value == true { bright } else { 0. }),
        (_, "on", _) => vec![("STATE", json!(value == true))],
        (_, "brightness" | "position", _) => level(number()?.clamp(0., 100.) / 100.),
        (_, "color_temp", _) => {
            vec![("COLOR_TEMPERATURE", json!(number()?.clamp(1000., 10_000.).round() as i64)), ("LEVEL", json!(bright))]
        }
        (_, "color", _) => {
            let hs = color_command("hs", rgb(value).context("a color is needed")?);
            let (h, s) = (hs["h"].as_f64().unwrap_or(0.).round() as i64 % 360, hs["s"].as_f64().unwrap_or(0.) / 100.);
            vec![("HUE", json!(h)), ("SATURATION", json!(s)), ("LEVEL", json!(bright))]
        }
        ("DOOR_RECEIVER", "action", "open") => vec![("DOOR_COMMAND", json!(1))],
        ("DOOR_RECEIVER", "action", "stop") => vec![("DOOR_COMMAND", json!(2))],
        ("DOOR_RECEIVER", "action", "close") => vec![("DOOR_COMMAND", json!(3))],
        (_, "action", "open") => level(1.),
        (_, "action", "close") => level(0.),
        (_, "action", "stop") => vec![("STOP", json!(true))],
        ("KEYMATIC", "lock", _) => vec![("STATE", json!(value != true))],
        (_, "lock", _) => vec![("LOCK_TARGET_LEVEL", json!((value != true) as u8))],
        ("HEATING_CLIMATECONTROL_TRANSCEIVER", "target_temperature", _) => vec![("SET_POINT_TEMPERATURE", json!(number()?.clamp(5., 30.)))],
        (_, "target_temperature", _) => vec![("SET_TEMPERATURE", json!(number()?.clamp(5., 30.)))],
        (_, "mode", "boost") => vec![("BOOST_MODE", json!(true))],
        ("HEATING_CLIMATECONTROL_TRANSCEIVER", "mode", mode @ ("auto" | "heat")) => {
            let mut out = vec![("CONTROL_MODE", json!((mode == "heat") as u8))];
            if d.state.get("mode") == Some(&json!("boost")) {
                out.push(("BOOST_MODE", json!(false)));
            }
            // By hand it wants to know how warm.
            out.extend(state("target_temperature").filter(|_| mode == "heat").map(|t| ("SET_POINT_TEMPERATURE", json!(t))));
            out
        }
        (_, "mode", "auto") => vec![("AUTO_MODE", json!(true))],
        (_, "mode", "heat") => vec![("MANU_MODE", json!(state("target_temperature").unwrap_or(20.)))],
        _ => bail!("the device cannot do that"),
    })
}

impl Ccu {
    /// What devices there are, on every interface that answers. One that is still starting has what it had.
    async fn channels(&self, http: &Client, link: &Link, known: &House) -> Result<House> {
        let answers = join_all(self.ports.iter().map(|port| async { (*port, call(http, link, *port, "listDevices", &[]).await) })).await;
        ensure!(answers.iter().any(|(_, a)| a.is_ok()), "{}", answers.into_iter().find_map(|(_, a)| a.err()).unwrap_or(anyhow::anyhow!(SILENT)));
        let mut house = House::new();
        for (port, answer) in answers {
            if answer.is_err() {
                house.extend(known.iter().filter(|(_, ch)| ch.port == port).map(|(key, ch)| (key.clone(), ch.clone())));
            }
            for d in answer.unwrap_or_default().as_array().into_iter().flatten().take(20_000) {
                let text = |name: &str| d[name].as_str().unwrap_or_default().to_string();
                let (kind, address) = (text("TYPE"), text("ADDRESS"));
                let Some((device, index)) = address.split_once(':').and_then(|(d, i)| Some((d, i.parse().ok()?))) else { continue };
                if READ.contains(&kind.as_str()) || kind.ends_with("_VIRTUAL_RECEIVER") {
                    house
                        .insert((device.into(), index), Channel { kind, model: text("PARENT_TYPE"), port, values: Map::new(), said: HashMap::new() });
                }
            }
        }
        Ok(house)
    }
    /// Their values, of all or only of some devices. A device that cannot be read at all is not there any more.
    async fn values(&self, http: &Client, link: &Link, house: &mut House, only: Option<&HashSet<&str>>) -> Result<()> {
        let mut there: HashMap<String, bool> = HashMap::new();
        let (mut answered, mut failed) = (false, None);
        for port in &self.ports {
            let wanted = house.iter().filter(|((d, _), ch)| ch.port == *port && only.is_none_or(|o| o.contains(d.as_str())));
            let keys: Vec<_> = wanted.filter(|(_, ch)| !ch.kind.ends_with("_VIRTUAL_RECEIVER")).map(|(key, _)| key.clone()).collect();
            for some in keys.chunks(50) {
                let ask = |(d, i): &(String, u32)| json!({"methodName": "getParamset", "params": [format!("{d}:{i}"), "VALUES"]});
                let calls: Vec<Value> = some.iter().map(ask).collect();
                let answers = match call(http, link, *port, "system.multicall", &[json!(calls)]).await {
                    Ok(answers) => answers,
                    // Its devices are away, those of the other interfaces are not.
                    Err(e) => {
                        failed = Some(e);
                        keys.iter().for_each(|(device, _)| _ = there.entry(device.clone()).or_insert(false));
                        break;
                    }
                };
                answered = true;
                for (key, answer) in some.iter().zip(answers.as_array().into_iter().flatten()) {
                    // A channel that cannot be read brings a fault instead.
                    *there.entry(key.0.clone()).or_default() |= answer[0].is_object();
                    if let (Some(ch), Some(values)) = (house.get_mut(key), answer[0].as_object()) {
                        ch.values = values.clone();
                    }
                }
            }
        }
        house.retain(|(device, _), _| there.get(device) != Some(&false));
        failed.filter(|_| !answered).map_or(Ok(()), Err)
    }

    /// Takes in what a channel said and tells what that changes.
    fn heard(&self, link: &Link, address: &str, key: String, v: Value) -> Vec<Change> {
        let Some((device, index)) = address.split_once(':').and_then(|(d, i)| Some((d.to_string(), i.parse().ok()?))) else { return vec![] };
        if key == "UNREACH" {
            return vec![Change::Look];
        }
        let mut houses = self.houses.lock().unwrap();
        let Some(house) = houses.get_mut(&link.id) else { return vec![] };
        let of = |house: &House| things(house.range((device.clone(), 0)..=(device.clone(), u32::MAX)));
        let was = of(house);
        let Some(ch) = house.get_mut(&(device.clone(), index)) else { return vec![] };
        ch.said.insert(key.clone(), Instant::now());
        ch.values.insert(key, v);
        let now = of(house);
        was.iter().filter_map(|w| Some(news(w, now.iter().find(|n| n.key == w.key)?))).flatten().collect()
    }
}

/// What a channel has said while it was asked for is newer than the answer, also if it is what it had said before: a door was
/// opened and shut. `known`: how it was at the `start`.
fn said_since(house: &mut House, start: Instant, known: Option<&House>, now: Option<&House>) {
    for (key, now) in now.into_iter().flatten() {
        let was = known.and_then(|h| h.get(key));
        let said = |name: &String| now.said.get(name).is_some_and(|at| *at >= start);
        let news = now.values.iter().filter(|(name, v)| said(name) || was.is_none_or(|w| w.values.get(*name) != Some(v)));
        if let Some(ch) = house.get_mut(key) {
            ch.said = now.said.clone();
            ch.values.extend(news.map(|(name, v)| (name.clone(), v.clone())));
        }
    }
}

/// Who it is comes first: nobody else gets the hub to read anything, or to wait for it.
struct Only(tokio::net::TcpListener, IpAddr);
impl axum::serve::Listener for Only {
    type Io = tokio::net::TcpStream;
    type Addr = SocketAddr;
    async fn accept(&mut self) -> (Self::Io, SocketAddr) {
        loop {
            let (io, from) = axum::serve::Listener::accept(&mut self.0).await;
            if from.ip() == self.1 {
                return (io, from);
            }
        }
    }
    fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.0.local_addr()
    }
}

#[async_trait]
impl Maker for Ccu {
    fn about(&self) -> About {
        // Only where the owner has switched on that the CCU asks for them.
        let user = Need { optional: true, ..ask("user", "User name, if the CCU asks for one") };
        let password = Need { optional: true, ..secret("password", "Password, if the CCU asks for one") };
        let needs = vec![host(), user, password];
        About { id: "ccu", name: "Homematic CCU / RaspberryMatic", cloud: false, kind: "other", needs, mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        match self.channels(http, link, &House::new()).await {
            Err(e) if e.to_string() == SIGN_IN => bail!(WHO),
            other => other.map(|_| Step::Done(Map::new())),
        }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let start = Instant::now();
        let known = self.houses.lock().unwrap().get(&link.id).cloned();
        let mut house = self.channels(http, link, &House::new()).await?;
        self.values(http, link, &mut house, None).await?;
        let mut houses = self.houses.lock().unwrap();
        said_since(&mut house, start, known.as_ref(), houses.get(&link.id));
        let all = things(house.iter());
        houses.insert(link.id.clone(), house);
        Ok(all)
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let start = Instant::now();
        let known = self.houses.lock().unwrap().get(&link.id).cloned();
        let only: HashSet<&str> = devices.iter().filter_map(|d| d.config["device"].as_str()).collect();
        let mut house = known.clone().unwrap_or_default();
        // One of them was away the last time, as after a power cut, when one interface of the CCU starts long after the other.
        if !only.is_subset(&house.keys().map(|(device, _)| device.as_str()).collect()) {
            house = self.channels(http, link, &house).await?;
        }
        self.values(http, link, &mut house, Some(&only)).await?;
        let mut houses = self.houses.lock().unwrap();
        said_since(&mut house, start, known.as_ref(), houses.get(&link.id));
        let all = things(house.iter().filter(|((d, _), _)| only.contains(d.as_str())));
        houses.insert(link.id.clone(), house);
        Ok(all)
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let (to, port) = d.config["to"].as_str().zip(d.config["port"].as_u64()).context(GONE)?;
        let port = u16::try_from(port).ok().context(GONE)?;
        let orders = orders(d, cap, value)?;
        match &orders[..] {
            [(key, v)] => call(http, link, port, "setValue", &[json!(to), json!(key), v.clone()]).await?,
            several => {
                let set: Map<String, Value> = several.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
                call(http, link, port, "putParamset", &[json!(to), json!("VALUES"), json!(set)]).await?
            }
        };
        Ok(())
    }

    /// The CCU calls a small server of the hub, which lives as long as this does and listens to nobody else.
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let ccu = link.socket(self.ports[0]).await?;
        let probe = UdpSocket::bind("0.0.0.0:0").await?;
        probe.connect(ccu).await?;
        let server = tokio::net::TcpListener::bind((probe.local_addr()?.ip(), 0)).await?;
        // Only the CCU is told this path.
        let path = format!("/{}", new_id());
        let me = format!("http://{}{path}", server.local_addr()?);
        let (heard, mut events) = tokio::sync::mpsc::channel(256);
        let answer = move |request: axum::extract::Request| async move {
            let known = request.uri().path() == path;
            let body = known.then(|| axum::body::to_bytes(request.into_body(), 8 << 20)).ok_or(StatusCode::FORBIDDEN)?;
            let body = timeout(Duration::from_secs(10), body).await.ok().and_then(Result::ok).ok_or(StatusCode::BAD_REQUEST)?;
            let (answer, events) = told(&body).ok().ok_or(StatusCode::FORBIDDEN)?;
            heard.send(events).await.ok().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
            Ok::<_, StatusCode>(([("content-type", "text/xml")], answer))
        };
        // It names all its devices at the start.
        let app = axum::Router::new().fallback(answer);
        let serve = axum::serve(Only(server, ccu.ip()), app);

        let (id, open) = (|port: u16| json!(format!("domochek-{port}")), Mutex::new(vec![]));
        let enter = async |port: u16| {
            let known = open.lock().unwrap().contains(&port);
            if !known && call(http, link, port, "init", &[json!(me), id(port)]).await.is_ok() {
                open.lock().unwrap().push(port);
                tx.send(Change::Look).await?;
            }
            anyhow::Ok(())
        };
        let follow = async {
            for port in &self.ports {
                enter(*port).await?;
            }
            ensure!(!open.lock().unwrap().is_empty(), SILENT);
            let (mut alive, mut last) = (tokio::time::interval(Duration::from_secs(60)), tokio::time::Instant::now());
            loop {
                tokio::select! {
                    // The answer to a ping comes as an event: a CCU that was restarted has forgotten the hub.
                    _ = alive.tick() => {
                        ensure!(last.elapsed() < Duration::from_secs(150), SILENT);
                        let there = open.lock().unwrap().clone();
                        for port in there {
                            call(http, link, port, "ping", &[id(port)]).await?;
                        }
                    }
                    Some(said) = events.recv() => {
                        last = tokio::time::Instant::now();
                        for (address, key, v) in said {
                            for change in self.heard(link, &address, key, v) {
                                tx.send(change).await?;
                            }
                        }
                    }
                }
            }
        };
        // After a power cut one interface may start minutes after the others. Beside the rest, because a closed port takes its time.
        let late = async {
            loop {
                sleep(Duration::from_secs(60)).await;
                for port in &self.ports {
                    enter(*port).await?;
                }
            }
        };
        tokio::select! {
            _ = async { serve.await } => bail!(SILENT),
            done = follow => done,
            lost = late => lost,
        }
    }
    /// Seldom, in case the CCU cannot reach the hub. It answers from its memory, without the radio.
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(300)
    }
}

#[cfg(test)]
mod tests {
    use super::{super::lifx::tests::added, *};
    use axum::{Router, extract::State, routing::post};

    fn channel(kind: &str, model: &str, values: Value) -> Channel {
        Channel { kind: kind.into(), model: model.into(), port: 2010, values: values.as_object().unwrap().clone(), said: HashMap::new() }
    }
    fn house() -> House {
        let mut out = House::new();
        let mut put = |device: &str, model: &str, all: &[(u32, &str, Value)]| {
            for (i, kind, values) in all {
                out.insert((device.into(), *i), channel(kind, model, values.clone()));
            }
        };
        let base = |unreach: bool| (0, "MAINTENANCE", json!({"UNREACH": unreach, "LOW_BAT": false}));
        let empty = || json!({});
        put(
            "A1",
            "HmIP-PSM",
            &[
                base(false),
                (2, "SWITCH_TRANSMITTER", json!({"STATE": true})),
                (3, "SWITCH_VIRTUAL_RECEIVER", empty()),
                (4, "SWITCH_VIRTUAL_RECEIVER", empty()),
                (6, "ENERGIE_METER_TRANSMITTER", json!({"POWER": 12.5, "ENERGY_COUNTER": 1500.0, "CURRENT": 60.0})),
            ],
        );
        put(
            "B1",
            "HmIP-BROLL",
            &[base(true), (3, "SHUTTER_TRANSMITTER", json!({"LEVEL": 0.4, "ACTIVITY_STATE": 2})), (4, "SHUTTER_VIRTUAL_RECEIVER", empty())],
        );
        put(
            "C1",
            "HM-CC-RT-DN",
            &[(
                4,
                "CLIMATECONTROL_RT_TRANSCEIVER",
                json!({"ACTUAL_TEMPERATURE": 20.3, "SET_TEMPERATURE": 21.0, "CONTROL_MODE": 1, "VALVE_STATE": 30}),
            )],
        );
        put(
            "D1",
            "HmIP-eTRV",
            &[(
                1,
                "HEATING_CLIMATECONTROL_TRANSCEIVER",
                json!({"ACTUAL_TEMPERATURE": 19.8, "SET_POINT_TEMPERATURE": 22.0, "SET_POINT_MODE": 0, "BOOST_MODE": true, "LEVEL": 0.5}),
            )],
        );
        put("E1", "HmIP-SWSD", &[(1, "SMOKE_DETECTOR", json!({"SMOKE_DETECTOR_ALARM_STATUS": 2, "STATE": true}))]);
        put("F1", "HM-Sec-RHS", &[(1, "ROTARY_HANDLE_SENSOR", json!({"STATE": 1}))]);
        put("G1", "HmIP-DLD", &[(1, "DOOR_LOCK_STATE_TRANSMITTER", json!({"LOCK_STATE": "LOCKED"}))]);
        put("H1", "HmIP-FSI16", &[(1, "MULTI_MODE_INPUT_TRANSMITTER", json!({"STATE": false}))]);
        put("I1", "HmIP-FCI1", &[(1, "MULTI_MODE_INPUT_TRANSMITTER", json!({"STATE": true}))]);
        let igl = |energy: f64, gas: f64| json!({"POWER": 0.0, "ENERGY_COUNTER": energy, "GAS_POWER": 0.0, "GAS_ENERGY_COUNTER": gas});
        put("J1", "HM-ES-TX-WM", &[(1, "POWERMETER_IGL", igl(0., 1234.5))]);
        put("K1", "HM-ES-TX-WM", &[(1, "POWERMETER_IGL", igl(2000., 0.))]);
        out
    }

    #[test]
    fn what_was_said_meanwhile_is_newer() {
        let of =
            |open: bool, low: bool| House::from([(("F1".into(), 1), channel("SHUTTER_CONTACT", "HM-Sec-SC", json!({"STATE": open, "LOWBAT": low})))]);
        let mut answer = of(true, true);
        let start = Instant::now();
        said_since(&mut answer, start, Some(&of(true, false)), Some(&of(false, false)));
        assert_eq!(answer[&("F1".into(), 1)].values, *json!({"STATE": false, "LOWBAT": true}).as_object().unwrap());
        // Shut, opened for a moment while the answer was on its way, and shut again.
        let mut now = of(false, false);
        now.get_mut(&("F1".into(), 1)).unwrap().said.insert("STATE".into(), Instant::now());
        for (since, open) in [(start, false), (Instant::now() + Duration::from_secs(1), true)] {
            let mut answer = of(true, false);
            said_since(&mut answer, since, Some(&of(false, false)), Some(&now));
            assert_eq!(answer[&("F1".into(), 1)].values["STATE"], open);
        }
    }

    #[test]
    fn channels_become_devices() {
        let house = house();
        let all = things(house.iter());
        let is = |key: &str, kind: &str, to: &str, state: Value| {
            let t = all.iter().find(|t| t.key == format!("ccu:{key}")).unwrap_or_else(|| panic!("{key}"));
            assert_eq!((t.kind.as_str(), t.config["to"].as_str().unwrap(), Value::Object(t.state.clone())), (kind, to, state));
        };
        is("A1:2", "plug", "A1:3", json!({"on": true, "power": 12.5, "energy": 1.5, "current": 0.06, "battery_low": false}));
        is("B1:3", "cover", "B1:4", json!({"position": 40.0, "status": "closing", "battery_low": false}));
        is("C1:4", "thermostat", "C1:4", json!({"temperature": 20.3, "target_temperature": 21.0, "mode": "heat", "valve": 30.0}));
        is("D1:1", "thermostat", "D1:1", json!({"temperature": 19.8, "target_temperature": 22.0, "mode": "boost", "valve": 50.0}));
        is("E1:1", "smoke", "E1:1", json!({"smoke": false}));
        is("F1:1", "contact", "F1:1", json!({"contact": true}));
        is("G1:1", "lock", "G1:1", json!({"lock": true}));
        is("I1:1", "contact", "I1:1", json!({"contact": true}));
        is("J1:1", "gas_meter", "J1:1", json!({"gas": 1234.5}));
        is("K1:1", "meter", "K1:1", json!({"power": 0.0, "energy": 2.0}));
        assert_eq!(all.len(), 10, "a wall button is not a contact");
        assert_eq!((all[0].name.as_str(), all[0].online, all[1].online), ("HmIP-PSM A1:2", true, false));
        // Two tariffs are two counters.
        let of = |i: u32, values: Value| (("L1".to_string(), i), channel("ENERGIE_METER_TRANSMITTER", "HmIP-ESI", values));
        let two = House::from_iter([of(1, json!({"POWER": 410.0, "ENERGY_COUNTER": 100500.0})), of(2, json!({"ENERGY_COUNTER": 20000.0}))]);
        let energy: Vec<_> = things(two.iter()).iter().map(|t| (t.key.clone(), t.state["energy"].clone())).collect();
        assert_eq!(energy, [("ccu:L1:1".to_string(), json!(100.5)), ("ccu:L1:2".to_string(), json!(20.0))]);
    }

    #[test]
    fn commands_for_old_and_new_devices() {
        let house = house();
        let all: Vec<Device> = things(house.iter()).iter().map(added).collect();
        let say = |i: usize, cap: &str, v: Value| Value::from_iter(orders(&all[i], cap, &v).unwrap().into_iter().map(|(k, v)| (k.to_string(), v)));
        assert_eq!(say(0, "on", json!(false)), json!({"STATE": false}));
        assert_eq!(say(1, "position", json!(75)), json!({"LEVEL": 0.75}));
        assert_eq!(say(1, "action", json!("stop")), json!({"STOP": true}));
        assert_eq!(say(2, "mode", json!("auto")), json!({"AUTO_MODE": true}));
        assert_eq!(say(2, "target_temperature", json!(19.5)), json!({"SET_TEMPERATURE": 19.5}));
        assert_eq!(say(3, "mode", json!("heat")), json!({"CONTROL_MODE": 1, "BOOST_MODE": false, "SET_POINT_TEMPERATURE": 22.0}));
        assert_eq!(say(6, "lock", json!(false)), json!({"LOCK_TARGET_LEVEL": 1}));
    }

    #[test]
    fn values_go_through_xml_and_back() {
        let v = json!({"a<b": [true, 7, -1.0, "x & y"], "empty": []});
        let text = format!("<methodResponse><params><param>{}</param></params></methodResponse>", xml(&v));
        assert_eq!(parsed(text.as_bytes()).unwrap().1, std::slice::from_ref(&v));
        assert_eq!(
            parsed(b"<methodCall><methodName>x</methodName><params><param><value>K\xfcche</value></param></params></methodCall>").unwrap().1,
            ["Küche"]
        );
        let fault = format!("<methodResponse><fault>{}</fault></methodResponse>", xml(&json!({"faultCode": -8, "faultString": "x"})));
        assert_eq!(parsed(fault.as_bytes()).unwrap_err().to_string(), BUSY_AIR);
        let deep = format!(
            "<methodResponse><params><param>{}<i4>1</i4>{}</param></params></methodResponse>",
            "<value><array><data>".repeat(50),
            "</data></array></value>".repeat(50)
        );
        assert!(parsed(deep.as_bytes()).is_ok() && parsed(b"<a").is_err());
    }

    type Shared = Arc<Mutex<Vec<(String, Vec<Value>)>>>;
    /// Answers like a CCU with one socket, and calls back whoever signs in.
    async fn ccu(State(asked): State<Shared>, headers: axum::http::HeaderMap, body: axum::body::Bytes) -> Result<String, StatusCode> {
        if headers.get("authorization").is_none_or(|a| a != "Basic YWRtaW46cHc=") {
            return Err(StatusCode::UNAUTHORIZED);
        }
        let (name, params) = parsed(&body).unwrap();
        asked.lock().unwrap().push((name.clone(), params.clone()));
        let gone = asked.lock().unwrap().iter().any(|(name, _)| name == "gone");
        let answer = match name.as_str() {
            "listDevices" => {
                let channel =
                    |i: u32, kind: &str| json!({"TYPE": kind, "ADDRESS": format!("A1:{i}"), "PARENT": "A1", "PARENT_TYPE": "HmIP-PS", "INDEX": i});
                json!([{"TYPE": "HmIP-PS", "ADDRESS": "A1"}, channel(0, "MAINTENANCE"), channel(1, "KEY_TRANSCEIVER"), channel(2, "SWITCH_TRANSMITTER"),
                    channel(3, "SWITCH_VIRTUAL_RECEIVER")])
            }
            "system.multicall" => {
                let one = |c: &Value| {
                    if c["params"][0] == "A1:2" && !gone { json!([{"STATE": false}]) } else { json!({"faultCode": -2, "faultString": "?"}) }
                };
                Value::from_iter(params[0].as_array().unwrap().iter().map(one))
            }
            "init" => {
                let event = |address: &str, key: &str, v: Value| json!({"methodName": "event", "params": [params[1], address, key, v]});
                let calls =
                    json!([event("A1:2", "STATE", json!(true)), event("CENTRAL", "PONG", json!("x")), {"methodName": "listDevices", "params": []}]);
                let call =
                    format!("<methodCall><methodName>system.multicall</methodName><params><param>{}</param></params></methodCall>", xml(&calls));
                let answer = Client::new().post(params[0].as_str().unwrap()).body(call).send().await.unwrap();
                assert_eq!(parsed(&answer.bytes().await.unwrap()).unwrap().1, [json!([[""], [""], [[]]])]);
                json!("")
            }
            _ => json!(true),
        };
        Ok(format!("<methodResponse><params><param>{}</param></params></methodResponse>", xml(&answer)))
    }

    #[tokio::test]
    async fn a_socket_is_read_switched_and_heard() {
        let asked = Shared::default();
        let app = Router::new().route("/", post(ccu)).with_state(asked.clone());
        let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        // The second interface is not there.
        let maker = Ccu { ports: vec![tcp.local_addr().unwrap().port(), 1], houses: Mutex::default() };
        tokio::spawn(async move { axum::serve(tcp, app).await.unwrap() });
        let (http, link) = (Client::new(), super::super::lifx::tests::link("127.0.0.1", &[("user", "admin"), ("password", "pw")]));
        let stranger = super::super::lifx::tests::link("127.0.0.1", &[]);
        assert_eq!(maker.connect(&http, &stranger).await.err().unwrap().to_string(), WHO);
        assert!(maker.connect(&http, &link).await.is_ok());
        let all = maker.list(&http, &link).await.unwrap();
        assert_eq!((all.len(), &all[0].state["on"], all[0].kind.as_str()), (1, &json!(false), "plug"));
        let socket = added(&all[0]);
        maker.command(&http, &link, &socket, "on", &json!(true)).await.unwrap();
        assert_eq!(asked.lock().unwrap().last().unwrap(), &("setValue".into(), vec![json!("A1:3"), json!("STATE"), json!(true)]));
        assert_eq!(maker.read(&http, &link, std::slice::from_ref(&socket)).await.unwrap().len(), 1);
        // It is taken out of the CCU, and later joins it again.
        for found in [0, 1] {
            asked.lock().unwrap().retain(|(name, _)| name != "gone");
            asked.lock().unwrap().extend((found == 0).then(|| ("gone".into(), vec![])));
            assert_eq!(maker.read(&http, &link, std::slice::from_ref(&socket)).await.unwrap().len(), found);
        }
        let (_, events) =
            told(b"<methodCall><methodName>deleteDevices</methodName><params><param><value>x</value></param></params></methodCall>").unwrap();
        assert!(matches!(maker.heard(&link, &events[0].0, events[0].1.clone(), Value::Null)[..], [Change::Look]));
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let heard = async {
            while let Some(change) = rx.recv().await {
                if let Change::Says { key, state } = change {
                    return (key, state["on"].clone());
                }
            }
            panic!()
        };
        tokio::select! {
            lost = maker.listen(&http, &link, tx) => panic!("{lost:?}"),
            heard = timeout(Duration::from_secs(5), heard) => assert_eq!(heard.unwrap(), ("ccu:A1:2".into(), json!(true))),
        }
        // The other interface has stopped: only what hangs on it is away.
        let of = |port: u16| Channel { port, ..channel("SWITCH", "HM-LC-Sw1", json!({})) };
        let mut house = House::from([(("A1".into(), 2), of(maker.ports[0])), (("B1".into(), 1), of(1))]);
        maker.values(&http, &link, &mut house, None).await.unwrap();
        assert_eq!(house.keys().map(|k| k.0.as_str()).collect::<Vec<_>>(), ["A1"]);
        let mut house = House::from([(("B1".into(), 1), of(1))]);
        assert_eq!(maker.values(&http, &link, &mut house, None).await.unwrap_err().to_string(), SILENT);
        assert_eq!(Ccu { ports: vec![1], houses: Mutex::default() }.list(&http, &link).await.unwrap_err().to_string(), SILENT);
    }

    #[tokio::test]
    async fn an_interface_that_starts_later_is_heard_as_well() {
        let asked = Shared::default();
        let here = async |at: &str| {
            let tcp = tokio::net::TcpListener::bind(at).await.unwrap();
            let port = tcp.local_addr().unwrap().port();
            let app = Router::new().route("/", post(ccu)).with_state(asked.clone());
            (port, tokio::spawn(async move { axum::serve(tcp, app).await.unwrap() }))
        };
        let ((first, _), (late, gone)) = (here("127.0.0.1:0").await, here("127.0.0.1:0").await);
        gone.abort();
        let _ = gone.await;
        let maker = Ccu { ports: vec![first, late], houses: Mutex::default() };
        let (http, link) = (Client::new(), super::super::lifx::tests::link("127.0.0.1", &[("user", "admin"), ("password", "pw")]));
        let (tx, mut rx) = tokio::sync::mpsc::channel(64);
        let told = |id: u16| asked.lock().unwrap().iter().filter(|(name, p)| name == "init" && p[1] == format!("domochek-{id}")).count();
        let later = async {
            assert!(matches!(rx.recv().await, Some(Change::Look)));
            let _serves = here(&format!("127.0.0.1:{late}")).await;
            let minute = async || {
                tokio::time::pause();
                tokio::time::advance(Duration::from_secs(61)).await;
                tokio::time::resume();
            };
            minute().await;
            let look = timeout(Duration::from_secs(5), rx.recv()).await;
            assert!(matches!(look, Ok(Some(Change::Look))), "nobody has asked about its devices yet");
            minute().await;
            sleep(Duration::from_millis(200)).await;
            assert_eq!((told(first), told(late)), (1, 1), "once each");
        };
        tokio::select! {
            lost = maker.listen(&http, &link, tx) => panic!("{lost:?}"),
            _ = later => {}
        }
    }

    /// `{type of the channel, model, values, kind, state}`, one device each.
    #[test]
    fn every_other_channel_with_its_units() {
        let weather = json!({"ACTUAL_TEMPERATURE": -3.5, "HUMIDITY": 80, "ILLUMINATION": 900, "WIND_SPEED": 36.0, "WIND_DIR": 270, "RAINING": true, "AIR_PRESSURE": 1013});
        for (kind, model, says, ours, state) in [
            ("SWITCH", "HM-LC-Sw1", json!({"STATE": false}), "switch", json!({"on": false})),
            ("WATER_SWITCH_TRANSMITTER", "ELV-SH-WSM", json!({"STATE": true}), "sprinkler", json!({"on": true})),
            ("DIMMER", "HM-LC-Dim1", json!({"LEVEL": 0.0}), "light", json!({"on": false, "brightness": 0.0})),
            (
                "UNIVERSAL_LIGHT_RECEIVER",
                "HmIP-RGBW",
                json!({"LEVEL": 1.0, "HUE": 120, "SATURATION": 1.0, "COLOR_TEMPERATURE": 10_050}),
                "light",
                json!({"on": true, "brightness": 100.0, "color": "#00ff00"}),
            ),
            (
                "UNIVERSAL_LIGHT_RECEIVER",
                "HmIP-RGBW",
                json!({"LEVEL": 0.5, "HUE": 361, "SATURATION": 1.0, "COLOR_TEMPERATURE": 2700}),
                "light",
                json!({"on": true, "brightness": 50.0, "color_temp": 2700.0}),
            ),
            ("BLIND", "HM-LC-Bl1", json!({"LEVEL": 0.0, "DIRECTION": 0}), "cover", json!({"position": 0.0, "status": "closed"})),
            ("BLIND", "HM-LC-Bl1", json!({"LEVEL": 0.3, "DIRECTION": 1}), "cover", json!({"position": 30.0, "status": "opening"})),
            ("DOOR_RECEIVER", "HmIP-MOD-HO", json!({"DOOR_STATE": 2}), "gate", json!({"status": "stopped"})),
            ("DOOR_RECEIVER", "HmIP-MOD-HO", json!({"DOOR_STATE": "CLOSED"}), "gate", json!({"status": "closed"})),
            ("DOOR_RECEIVER", "HmIP-MOD-HO", json!({"DOOR_STATE": "POSITION_UNKNOWN"}), "gate", json!({"status": null})),
            ("KEYMATIC", "HM-Sec-Key", json!({"STATE": false}), "lock", json!({"lock": true})),
            ("ROTARY_HANDLE_SENSOR", "HM-Sec-RHS", json!({"STATE": "CLOSED"}), "contact", json!({"contact": false})),
            ("SHUTTER_CONTACT_TRANSCEIVER", "HmIP-SWDO", json!({"STATE": "OPEN"}), "contact", json!({"contact": true})),
            (
                "MOTIONDETECTOR_TRANSCEIVER",
                "HmIP-SMI",
                json!({"MOTION": true, "CURRENT_ILLUMINATION": 12.5}),
                "motion",
                json!({"motion": true, "illuminance": 12.5}),
            ),
            ("PRESENCEDETECTOR_TRANSCEIVER", "HmIP-SPI", json!({"PRESENCE_DETECTION_STATE": false}), "motion", json!({"occupancy": false})),
            ("WATERDETECTIONSENSOR", "HM-Sec-WDS", json!({"STATE": 1}), "leak", json!({"leak": true})),
            ("WATER_DETECTION_TRANSMITTER", "HmIP-SWD", json!({"ALARMSTATE": false, "WATERLEVEL_DETECTED": false}), "leak", json!({"leak": false})),
            (
                "HEATING_CLIMATECONTROL_TRANSCEIVER",
                "HmIP-WTH",
                json!({"SET_POINT_MODE": 2, "HUMIDITY": 50}),
                "thermostat",
                json!({"mode": "away", "humidity": 50.0}),
            ),
            ("CLIMATECONTROL_RT_TRANSCEIVER", "HM-CC-RT-DN", json!({"CONTROL_MODE": "AUTO-MODE"}), "thermostat", json!({"mode": "auto"})),
            ("CLIMATECONTROL_RT_TRANSCEIVER", "HM-CC-RT-DN", json!({"CONTROL_MODE": 2}), "thermostat", json!({"mode": "away"})),
            ("CLIMATECONTROL_RT_TRANSCEIVER", "HM-CC-RT-DN", json!({"CONTROL_MODE": 3}), "thermostat", json!({"mode": "boost"})),
            (
                "FLOW_METER_TRANSMITTER",
                "HmIP-WSM",
                json!({"WATER_FLOW": 10, "WATER_VOLUME": 1500}),
                "water_meter",
                json!({"flow": 0.6, "water": 1.5}),
            ),
            (
                "WEATHER",
                "HmIP-SWO-PR",
                weather,
                "weather",
                json!({"temperature": -3.5, "humidity": 80.0, "illuminance": 900.0, "wind_speed": 10.0, "wind_direction": 270.0,
                "raining": true, "pressure": 1013.0}),
            ),
            (
                "CARBON_DIOXIDE_RECEIVER",
                "HmIP-SCTH230",
                json!({"CONCENTRATION": 800, "ACTUAL_TEMPERATURE": 200}),
                "climate_sensor",
                json!({"co2": 800.0}),
            ),
        ] {
            let house = House::from_iter([(("X1".to_string(), 1), channel(kind, model, says.clone()))]);
            let all: Vec<_> = things(house.iter()).into_iter().map(|t| (t.kind, Value::Object(t.state))).collect();
            assert_eq!(all, [(ours.to_string(), state)], "{kind} {says}");
        }
        // Nobody can order "away" here, so it is not offered, and shown all the same.
        let away =
            House::from_iter([(("T".to_string(), 1), channel("HEATING_CLIMATECONTROL_TRANSCEIVER", "HmIP-WTH", json!({"SET_POINT_MODE": 2})))]);
        let t = &things(away.iter())[0];
        assert_eq!((&t.state["mode"], t.caps.iter().any(|c| c.options.iter().any(|o| o == "away"))), (&json!("away"), false));
        // Only the battery of it is known.
        let house = House::from_iter([
            (("X1".to_string(), 0), channel("MAINTENANCE", "HmIP-STHO", json!({"LOW_BAT": true}))),
            (("X1".into(), 1), channel("WEATHER", "HmIP-STHO", json!({}))),
        ]);
        assert!(things(house.iter()).is_empty());
    }

    #[test]
    fn every_other_command_and_refusal() {
        let say = |kind: &str, values: Value, cap: &str, v: Value| {
            let house = House::from_iter([(("X1".to_string(), 1), channel(kind, "HmIP-X", values))]);
            orders(&added(&things(house.iter())[0]), cap, &v).map(|all| Value::from_iter(all.into_iter().map(|(k, v)| (k.to_string(), v))))
        };
        let half = || json!({"LEVEL": 0.5});
        for (kind, values, cap, v, order) in [
            ("DIMMER", half(), "on", json!(true), half()),
            ("DIMMER", half(), "on", json!(false), json!({"LEVEL": 0.0})),
            ("UNIVERSAL_LIGHT_RECEIVER", half(), "color_temp", json!(3000), json!({"COLOR_TEMPERATURE": 3000, "LEVEL": 0.5})),
            ("UNIVERSAL_LIGHT_RECEIVER", half(), "color", json!("#0000ff"), json!({"HUE": 240, "SATURATION": 1.0, "LEVEL": 0.5})),
            ("DOOR_RECEIVER", json!({}), "action", json!("open"), json!({"DOOR_COMMAND": 1})),
            ("DOOR_RECEIVER", json!({}), "action", json!("stop"), json!({"DOOR_COMMAND": 2})),
            ("DOOR_RECEIVER", json!({}), "action", json!("close"), json!({"DOOR_COMMAND": 3})),
            ("BLIND", half(), "action", json!("open"), json!({"LEVEL": 1.0})),
            ("BLIND", half(), "action", json!("close"), json!({"LEVEL": 0.0})),
            ("KEYMATIC", json!({"STATE": true}), "lock", json!(true), json!({"STATE": false})),
            ("KEYMATIC", json!({"STATE": true}), "lock", json!(false), json!({"STATE": true})),
            ("HEATING_CLIMATECONTROL_TRANSCEIVER", json!({}), "target_temperature", json!(40), json!({"SET_POINT_TEMPERATURE": 30.0})),
            ("HEATING_CLIMATECONTROL_TRANSCEIVER", json!({}), "mode", json!("boost"), json!({"BOOST_MODE": true})),
            ("CLIMATECONTROL_RT_TRANSCEIVER", json!({}), "mode", json!("heat"), json!({"MANU_MODE": 20.0})),
        ] {
            assert_eq!(say(kind, values, cap, v.clone()).unwrap(), order, "{kind} {cap} {v}");
        }
        assert!(say("BLIND", half(), "dance", json!(1)).is_err());
        let no = |code: i64| {
            parsed(format!("<methodResponse><fault>{}</fault></methodResponse>", xml(&json!({"faultCode": code}))).as_bytes())
                .map(|_| ())
                .unwrap_err()
                .to_string()
        };
        assert_eq!((no(-1), no(-5)), (FAR.to_string(), "The answer was an error: -5".to_string()));
        assert!(parsed(b"<methodResponse><fault><value>odd</value></fault></methodResponse>").is_ok());
        // It asks what the hub understands before it calls.
        let (answer, events) = told(b"<methodCall><methodName>system.listMethods</methodName><params/></methodCall>").unwrap();
        assert!(answer.contains("system.multicall") && events.is_empty());
        // Out of reach: that is asked about, not believed.
        let maker = Ccu::default();
        assert!(matches!(maker.heard(&Link::default(), "A1:0", "UNREACH".into(), json!(true))[..], [Change::Look]));
        assert!(maker.heard(&Link::default(), "A1:2", "STATE".into(), json!(true)).is_empty(), "a house nobody has read yet");
    }
}
