//! Matter through the open Matter server (WebSocket, port 5580), which keeps the fabric and does the pairing.
//! Cluster and attribute numbers are those of the Matter Application Cluster Specification.
use super::*;
use crate::adapters::{
    driven,
    mqtt::entities::{color, color_command, rgb, tap},
};
use futures_util::SinkExt;
use std::collections::BTreeMap;
use tokio_tungstenite::tungstenite::Message;

const SERVER: &str = "Start the Matter server and check its address.";

pub struct Matter;

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn open(link: &Link) -> Result<Socket> {
    let url = link.url("ws", "/ws")?;
    let mut ws = home_socket(&url).await.ok().context(SERVER)?;
    // It introduces itself before anything else.
    ensure!(receive(&mut ws).await?["schema_version"].is_number(), SERVER);
    Ok(ws)
}
async fn receive(ws: &mut Socket) -> Result<Value> {
    serde_json::from_str(&message(ws).await.context(SERVER)?).ok().context(SERVER)
}
async fn call(ws: &mut Socket, command: &str, args: Value) -> Result<Value> {
    let id = new_id();
    ws.send(Message::Text(json!({"message_id": id, "command": command, "args": args}).to_string().into())).await.ok().context(SERVER)?;
    loop {
        let mut reply = receive(ws).await?;
        if reply["message_id"] == id.as_str() {
            if !reply["error_code"].is_null() {
                bail!("Matter: {}", reply["details"].as_str().unwrap_or("the device refused"));
            }
            let result = reply["result"].take();
            // A refusal of the device itself comes inside an answer that looks like a success.
            let refused = result["status"].as_u64().or(result[0]["Status"].as_u64()).filter(|s| *s != 0);
            if let Some(code) = refused {
                bail!("The device refused, code {code}.");
            }
            return Ok(result);
        }
    }
}

/// Everything a node says, by endpoint and cluster. Bridged devices are nodes of their own for the owner.
fn things(node: &Value) -> Vec<Thing> {
    let Some(attributes) = node["attributes"].as_object() else { return vec![] };
    let mut ends: BTreeMap<u32, BTreeMap<u32, BTreeMap<u32, &Value>>> = BTreeMap::new();
    for (path, v) in attributes {
        let mut n = path.split('/').map(|n| n.parse::<u32>());
        if let (Some(Ok(end)), Some(Ok(cluster)), Some(Ok(attribute))) = (n.next(), n.next(), n.next()) {
            ends.entry(end).or_default().entry(cluster).or_default().insert(attribute, v);
        }
    }
    let id = &node["node_id"];
    let up = node["available"] != false;
    let text = |end: u32, cluster: u32, attribute: u32| {
        let v = ends.get(&end)?.get(&cluster)?.get(&attribute)?.as_str()?.trim();
        (!v.is_empty()).then(|| v.to_string())
    };
    let about = |end: u32, cluster: u32| {
        let model = [text(end, cluster, 1), text(end, cluster, 3)].into_iter().flatten().collect::<Vec<_>>().join(" ");
        (text(end, cluster, 5).or((!model.is_empty()).then(|| model.clone())).unwrap_or_else(|| format!("Matter {id}")), model)
    };
    type Clusters<'a> = BTreeMap<u32, BTreeMap<u32, &'a Value>>;
    let make = |key: String, ends: Vec<(u32, &Clusters)>, (name, model): (String, String), up: bool| {
        let mut t = Thing::new(key, name, "other");
        t.online = up;
        t.model = (!model.is_empty()).then_some(model);
        t.config.insert("node".into(), id.clone());
        let mut kinds: Vec<&str> = vec![];
        for (end, clusters) in ends {
            let types = clusters.get(&29).and_then(|c| c.get(&0)).and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let types: Vec<u64> = types.iter().filter_map(|t| t["0"].as_u64()).collect();
            kinds.extend(types.iter().filter_map(|t| kind(*t)));
            endpoint(&mut t, end, &types, clusters);
        }
        // A plug that measures is a plug, an oven with a thermometer is an oven.
        const VAGUE: [&str; 5] = ["other", "meter", "climate_sensor", "switch", "motion"];
        // The thermostats of a heat pump are its zones.
        let pump = kinds.iter().find(|k| **k == "heat_pump");
        t.kind = pump.or(kinds.iter().find(|k| !VAGUE.contains(k))).or(kinds.first()).unwrap_or(&"other").to_string();
        if t.kind == "valve" {
            t.kind = tap(&format!("{} {}", t.name, t.model.as_deref().unwrap_or_default())).into();
            if let Some(c) = t.caps.iter_mut().find(|c| c.id == "flow") {
                c.unit = Some("L/min".into());
                t.state.extend(t.state.get("flow").and_then(Value::as_f64).map(|v| ("flow".into(), json!((v * 1e4 / 6.).round() / 100.))));
            }
        }
        // Matter counts what panels give as negative power and exported energy; here both are their yield.
        if t.kind == "solar" {
            if let Some(w) = t.state.get("power").and_then(Value::as_f64) {
                t.state.insert("power".into(), json!(0. - w));
            }
            t.caps.retain(|c| c.id != "energy");
            t.state.remove("energy");
            if let Some(c) = t.caps.iter_mut().find(|c| c.id == "energy_export") {
                c.id = "energy".into();
            }
            if let Some(v) = t.state.remove("energy_export") {
                t.state.insert("energy".into(), v);
            }
        }
        t
    };
    // A bridge names each device behind it with cluster 57; the parts of such a device follow in its list.
    let bridged: Vec<u32> = ends.iter().filter(|(_, c)| c.contains_key(&57)).map(|(e, _)| *e).collect();
    let parts = |end: u32| -> Vec<u32> {
        let list = ends[&end].get(&29).and_then(|c| c.get(&3)).and_then(|v| v.as_array());
        list.into_iter().flatten().filter_map(|n| n.as_u64()).map(|n| n as u32).filter(|n| !bridged.contains(n)).collect()
    };
    let mut out: Vec<Thing> = bridged
        .iter()
        .map(|end| {
            let mine = std::iter::once(*end).chain(parts(*end)).filter_map(|e| Some((e, ends.get(&e)?))).collect();
            let reachable = ends[end][&57].get(&17).is_none_or(|v| **v != json!(false));
            make(format!("matter:{id}:{end}"), mine, about(*end, 57), up && reachable)
        })
        .collect();
    if bridged.is_empty() {
        out.push(make(format!("matter:{id}"), ends.iter().map(|(e, c)| (*e, c)).collect(), about(0, 40), up));
    }
    out.retain(|t| !t.caps.is_empty());
    out
}

/// Device types of the Matter Device Library.
fn kind(id: u64) -> Option<&'static str> {
    Some(match id {
        0x0100 | 0x0101 | 0x010c | 0x010d => "light",
        0x010a | 0x010b => "plug",
        0x000f | 0x0103..=0x0105 | 0x010f | 0x0110 => "switch",
        0x0015 => "contact",
        0x0107 => "motion",
        0x0302 | 0x0307 | 0x002c | 0x0305 | 0x0106 => "climate_sensor",
        0x0076 => "smoke",
        0x0043 => "leak",
        0x0041 | 0x0044 => "weather",
        0x0045 => "planter",
        0x000a => "lock",
        0x0202 => "cover",
        0x0230 => "gate",
        0x0042 => "valve",
        0x0301 => "thermostat",
        0x0309 => "heat_pump",
        0x0072 => "ac",
        0x002b | 0x002d => "freshener",
        0x0070 | 0x007a => "appliance",
        0x0073 => "washer",
        0x0074 => "vacuum",
        0x0075 => "dishwasher",
        0x0077 | 0x0078 | 0x007b => "stove",
        0x0079 => "microwave",
        0x007c => "dryer",
        0x050c => "ev_charger",
        0x050f => "boiler",
        0x0017 => "solar",
        0x0018 => "battery",
        0x0510 | 0x0511 | 0x0514 => "meter",
        0x0023 | 0x0028 => "tv",
        0x0022 => "media",
        _ => return None,
    })
}

/// Emptying the bin, washing the mop and filling the tank (67–69) happen at the dock.
const STATES: [(u64, &str); 10] = [
    (0, "idle"),
    (1, "running"),
    (2, "paused"),
    (3, "error"),
    (64, "returning"),
    (65, "charging"),
    (66, "docked"),
    (67, "docked"),
    (68, "docked"),
    (69, "docked"),
];
/// Clusters with a list of modes: the oven's, washer's, refrigerator's, vacuum's (what to do, how to clean), dishwasher's,
/// microwave's, EV charger's, water heater's, and the general one.
const MODES: [(u32, &str); 10] = [
    (73, "program"),
    (81, "program"),
    (82, "mode"),
    (84, "program"),
    (85, "fan_mode"),
    (89, "program"),
    (94, "program"),
    (157, "mode"),
    (158, "mode"),
    (80, "mode"),
];

fn endpoint(t: &mut Thing, end: u32, types: &[u64], clusters: &BTreeMap<u32, BTreeMap<u32, &Value>>) {
    let get = |cluster: u32, attribute: u32| clusters.get(&cluster).and_then(|c| c.get(&attribute)).copied().unwrap_or(&Value::Null);
    let num = |cluster: u32, attribute: u32| get(cluster, attribute).as_f64();
    let has = |cluster: u32| clusters.contains_key(&cluster);
    let n = Capability::number;
    // The second thermometer of a node becomes temperature_2; what to do with a value is remembered beside it.
    let mut add = |mut cap: Capability, value: Value, route: Value| {
        let base = cap.id.clone();
        let mut i = 2;
        while t.caps.iter().any(|c| c.id == cap.id) {
            cap.id = format!("{base}_{i}");
            i += 1;
        }
        if !route.is_null() {
            let mut route = route;
            route["end"] = json!(end);
            t.config.insert(cap.id.clone(), route);
        }
        if !value.is_null() {
            t.state.insert(cap.id.clone(), value);
        }
        t.can(cap);
    };
    let is = |list: &[u64]| types.iter().any(|t| list.contains(t));

    if has(6) && !is(&[0x0103, 0x0104, 0x0105]) {
        add(Capability::bool("on").writable(), get(6, 0).clone(), json!({"do": "on"}));
    }
    if has(8) && !is(&[0x0022, 0x0104, 0x0105]) {
        let v = num(8, 0).map(|v| (v * 100. / 254.).round().max(1.));
        add(n("brightness", "%").writable().range(1., 100.), json!(v), json!({"do": "level"}));
    }
    if has(768) {
        if get(768, 7).is_number() {
            let k = |m: Option<f64>, or: f64| m.filter(|m| *m > 0.).map_or(or, |m| (1e6 / m).round());
            let cap = n("color_temp", "K").writable().range(k(num(768, 16396), 2000.), k(num(768, 16395), 6500.));
            add(cap, json!(num(768, 7).filter(|m| *m > 0.).map(|m| (1e6 / m).round())), json!({"do": "warmth"}));
        }
        let pair = |a: u32, b: u32, x: f64, y: f64| Some(json!([num(768, a)? * x, num(768, b)? * y]));
        let hs = pair(0, 1, 360. / 254., 100. / 254.).map(|v| ("hs", v));
        if let Some((mode, v)) = hs.or(pair(3, 4, 1. / 65536., 1. / 65536.).map(|v| ("xy", v))) {
            let cap = Capability { kind: "text".into(), ..n("color", "").writable() };
            add(cap, color(mode, &v).unwrap_or(Value::Null), json!({"do": mode}));
        }
    }
    if has(257) {
        let v = num(257, 0).filter(|v| *v == 1. || *v == 2.).map(|v| v == 1.);
        add(Capability::bool("lock").writable(), json!(v), json!({"do": "lock"}));
        if let Some(open) = num(257, 3) {
            add(Capability::bool("contact"), json!(open != 1.), Value::Null);
        }
    }
    if has(258) {
        // Matter counts how far a blind is closed.
        let v = num(258, 14).map(|v| (100. - v / 100.).round());
        add(n("position", "%").writable().range(0., 100.), json!(v), json!({"do": "position"}));
        let [mut status, action] = driven(true);
        status.options.pop();
        let moving = num(258, 10).map_or(0, |v| v as u32 & 3);
        let word = match (moving, v) {
            (1, _) => "opening",
            (2, _) => "closing",
            (_, Some(0.)) => "closed",
            _ => "open",
        };
        add(status, json!(word), Value::Null);
        add(action, Value::Null, json!({"do": "cover"}));
    }
    if has(260) {
        let word = match (num(260, 1), get(260, 3)["0"].as_u64(), get(260, 4)["0"].as_u64()) {
            (Some(1.), _, Some(0)) => "closing",
            (Some(1.), ..) => "opening",
            (_, Some(0), _) => "closed",
            _ => "open",
        };
        let [mut status, action] = driven(true);
        status.options.pop();
        add(status, json!(word), Value::Null);
        add(action, Value::Null, json!({"do": "closure"}));
    }
    if has(129) {
        add(Capability::bool("on").writable(), json!(num(129, 4).map(|v| v != 0.)), json!({"do": "valve"}));
        if num(129, 65532).unwrap_or(0.) as u32 & 2 != 0 {
            add(n("position", "%").writable().range(0., 100.), json!(num(129, 6)), json!({"do": "level of a valve"}));
        }
        if let Some(faults) = num(129, 9) {
            add(Capability::bool("leak"), json!(faults as u32 & 4 != 0), Value::Null);
            add(Capability { name: Some("Fault".into()), ..Capability::bool("failure") }, json!(faults as u32 & !4 != 0), Value::Null);
        }
    }
    if has(513) {
        add(n("temperature", "°C"), json!(num(513, 0).map(|v| v / 100.)), Value::Null);
        let mode = num(513, 28).unwrap_or(0.) as u32;
        let features = num(513, 65532).unwrap_or(0.) as u32;
        let (heats, cools) = (get(513, 18).is_number(), get(513, 17).is_number());
        let attribute = if cools && (mode == 3 || !heats) { 17 } else { 18 };
        let limits = if attribute == 17 { (num(513, 5), num(513, 6)) } else { (num(513, 3), num(513, 4)) };
        let cap = n("target_temperature", "°C").writable().range(limits.0.map_or(5., |v| v / 100.), limits.1.map_or(32., |v| v / 100.));
        add(Capability { step: Some(0.5), ..cap }, json!(num(513, attribute).map(|v| v / 100.)), json!({"do": "target", "attribute": attribute}));
        let mut modes = vec!["off"];
        modes.extend((features & 32 != 0).then_some("auto"));
        modes.extend(heats.then_some("heat"));
        modes.extend(cools.then_some("cool"));
        let now = THERMOSTAT.iter().find(|(id, _)| *id == mode).map(|(_, w)| *w);
        modes.extend(now.filter(|w| !modes.contains(w)));
        add(Capability::list("mode", "enum", &modes).writable(), json!(now), json!({"do": "climate"}));
    }
    if has(514) {
        const FAN: [&str; 6] = ["off", "low", "medium", "high", "on", "auto"];
        // Which of the speeds the fan knows is FanModeSequence.
        let modes: &[&str] = match num(514, 1).unwrap_or(0.) as u32 {
            0 => &["off", "low", "medium", "high"],
            1 => &["off", "low", "high"],
            2 => &["off", "low", "medium", "high", "auto"],
            3 => &["off", "low", "high", "auto"],
            4 => &["off", "high", "auto"],
            _ => &["off", "high"],
        };
        let now = num(514, 0).and_then(|v| FAN.get(v as usize)).filter(|w| modes.contains(w));
        add(Capability::list("fan_mode", "enum", modes).writable(), json!(now), json!({"do": "fan"}));
    }

    let cent = |cluster| num(cluster, 0).map(|v| v / 100.);
    if has(1026) {
        add(n("temperature", "°C"), json!(cent(1026)), Value::Null);
    }
    if has(1029) {
        add(n("humidity", "%"), json!(cent(1029)), Value::Null);
    }
    if has(1027) {
        add(n("pressure", "hPa"), json!(num(1027, 0)), Value::Null);
    }
    if has(1024) {
        add(n("illuminance", "lx"), json!(num(1024, 0).map(|v| if v < 1. { 0. } else { 10f64.powf((v - 1.) / 10000.).round() })), Value::Null);
    }
    if has(1072) {
        add(n("soil_moisture", "%"), json!(num(1072, 1)), Value::Null);
    }
    if has(1030) {
        add(Capability::bool("occupancy"), json!(num(1030, 0).map(|v| v as u32 & 1 == 1)), Value::Null);
    }
    if has(1028) {
        add(n("flow", "m³/h"), json!(num(1028, 0).map(|v| v / 10.)), Value::Null);
    }
    for (cluster, id, unit) in [(1037, "co2", "ppm"), (1066, "pm25", "µg/m³"), (1069, "pm10", "µg/m³"), (1070, "voc", "")] {
        if has(cluster) {
            add(n(id, unit), json!(num(cluster, 0)), Value::Null);
        }
    }
    if let Some(on) = get(69, 0).as_bool() {
        // One cluster, and what it means depends on the device: a closed contact is “true”.
        let (id, v) = if is(&[0x0043]) { ("leak", on) } else { ("contact", !on) };
        if !is(&[0x0041, 0x0044]) {
            add(Capability::bool(id), json!(v), Value::Null);
        }
    }
    if has(92) {
        let alarm = |a| num(92, a).unwrap_or(0.) > 0.;
        add(Capability::bool("smoke"), json!(alarm(1) || alarm(2)), Value::Null);
    }
    if let Some(alarms) = num(87, 2) {
        add(Capability::bool("contact"), json!(alarms as u32 & 1 == 1), Value::Null); // a refrigerator left open
    }
    if let Some(half) = num(47, 12) {
        add(n("battery", "%"), json!(half / 2.), Value::Null);
    }
    if has(144) {
        for (attribute, id, unit) in [(8, "power", "W"), (4, "voltage", "V"), (5, "current", "A")] {
            if let Some(milli) = num(144, attribute) {
                add(n(id, unit), json!(milli / 1000.), Value::Null);
            }
        }
    }
    for (attribute, id) in [(1, "energy"), (2, "energy_export")] {
        if let Some(mwh) = get(145, attribute)["0"].as_f64() {
            add(n(id, "kWh"), json!(mwh / 1e6), Value::Null);
        }
    }

    for (cluster, robot) in [(96, false), (97, true), (72, false)] {
        if !has(cluster) {
            continue;
        }
        let word = num(cluster, 4).and_then(|v| STATES.iter().find(|(id, _)| *id as f64 == v)).map(|(_, w)| *w);
        let states: &[&str] =
            if robot { &["idle", "running", "paused", "error", "returning", "charging", "docked"] } else { &["idle", "running", "paused", "error"] };
        add(Capability::list("status", "enum", states), json!(word), Value::Null);
        // Only what the device says it obeys. A robot always starts, by its modes.
        let obeys = |id: u64| get(cluster, 65529).as_array().is_none_or(|l| l.contains(&json!(id)));
        let actions = if robot { [("start", 0), ("pause", 0), ("dock", 128)] } else { [("start", 2), ("pause", 0), ("stop", 1)] };
        let actions: Vec<&str> = actions.into_iter().filter(|(w, id)| (robot && *w == "start") || obeys(*id)).map(|(w, _)| w).collect();
        if !actions.is_empty() {
            add(Capability::list("action", "action", &actions).writable(), Value::Null, json!({"do": "work", "cluster": cluster}));
        }
        if get(cluster, 0).as_array().is_some_and(|p| !p.is_empty()) {
            let phase = num(cluster, 1).and_then(|i| get(cluster, 0)[i as usize].as_str());
            add(Capability { kind: "text".into(), ..n("phase", "") }, json!(phase.unwrap_or("")), Value::Null);
        }
        if !robot {
            add(n("remaining", "min"), json!((num(cluster, 2).unwrap_or(0.) / 60.).ceil()), Value::Null);
        }
    }
    for (cluster, id) in MODES {
        let Some(list) = get(cluster, 0).as_array().filter(|l| l.len() > 1) else { continue };
        let modes: Vec<(&str, u64)> = list.iter().filter_map(|m| Some((m["0"].as_str()?, m["1"].as_u64()?))).collect();
        let now = num(cluster, 1).and_then(|v| modes.iter().find(|(_, m)| *m as f64 == v)).map(|(l, _)| *l);
        let options: Vec<&str> = modes.iter().map(|(l, _)| *l).collect();
        // Tag 0x4001 marks the modes in which a robot cleans, 0x4000 the one in which it waits.
        let tagged = |tag: u64| list.iter().find(|m| m["2"].as_array().is_some_and(|t| t.iter().any(|t| t["1"] == tag))).map(|m| m["1"].clone());
        let route = json!({"do": "mode", "cluster": cluster, "modes": Map::from_iter(modes.iter().map(|(l, m)| (l.to_string(), json!(m)))), "clean": tagged(0x4001), "idle": tagged(0x4000)});
        add(Capability::list(id, "enum", &options).writable(), json!(now), route);
    }
    if has(86)
        && let Some(v) = num(86, 0)
    {
        let cap = n("target_temperature", "°C").writable().range(num(86, 1).map_or(-30., |v| v / 100.), num(86, 2).map_or(300., |v| v / 100.));
        add(Capability { step: num(86, 3).map(|v| v / 100.), ..cap }, json!(v / 100.), json!({"do": "setpoint"}));
    }
    if has(153) {
        let word = match num(153, 0).unwrap_or(0.) as u32 {
            0 => "idle",
            3 => "charging",
            6 => "error",
            _ => "ready",
        };
        add(Capability::list("status", "enum", &["idle", "ready", "charging", "error"]), json!(word), Value::Null);
        add(Capability::bool("on").writable(), json!(num(153, 1).is_some_and(|v| v == 1.)), json!({"do": "charge", "max": get(153, 7)}));
    }
    if has(148) {
        add(n("tank", "%"), json!(num(148, 4)), Value::Null);
    }
}

const THERMOSTAT: [(u32, &str); 6] = [(0, "off"), (1, "auto"), (3, "cool"), (4, "heat"), (7, "fan_only"), (8, "dry")];

/// The requests that do what a control says: a cluster command or an attribute to write.
fn requests(config: &Value, state: &Map<String, Value>, cap: &str, value: &Value) -> Result<Vec<(&'static str, Value)>> {
    let route = &config[cap];
    let (node, end) = (&config["node"], &route["end"]);
    let command = |cluster: u64, name: &str, payload: Value| {
        ("device_command", json!({"node_id": node, "endpoint_id": end, "cluster_id": cluster, "command_name": name, "payload": payload}))
    };
    let write = |path: String, v: Value| ("write_attribute", json!({"node_id": node, "attribute_path": format!("{end}/{path}"), "value": v}));
    // Locks, chargers and gates only obey inside a timed interaction.
    let timed = |mut c: (&'static str, Value)| {
        c.1["timed_request_timeout_ms"] = json!(1000);
        c
    };
    let options = |mut p: Value| {
        p["optionsMask"] = json!(1);
        p["optionsOverride"] = json!(1);
        p
    };
    let n = value.as_f64().unwrap_or(0.);
    let word = value.as_str().unwrap_or_default();
    Ok(vec![match route["do"].as_str().context(GONE)? {
        "on" => command(6, if value == true { "On" } else { "Off" }, json!({})),
        "level" => command(8, "MoveToLevelWithOnOff", options(json!({"level": (n * 2.54).round() as u32, "transitionTime": 0}))),
        "warmth" => {
            command(768, "MoveToColorTemperature", options(json!({"colorTemperatureMireds": (1e6 / n.max(1.)).round() as u32, "transitionTime": 0})))
        }
        "xy" => {
            let c = color_command("xy", rgb(value).context("Use a color such as #ff8000.")?);
            let of = |key: &str| (c[key].as_f64().unwrap_or(0.) * 65536.).round().min(65279.) as u32;
            command(768, "MoveToColor", options(json!({"colorX": of("x"), "colorY": of("y"), "transitionTime": 0})))
        }
        "hs" => {
            let c = color_command("hs", rgb(value).context("Use a color such as #ff8000.")?);
            let of = |key: &str, max: f64| (c[key].as_f64().unwrap_or(0.) / max * 254.).round() as u32;
            let p = json!({"hue": of("h", 360.), "saturation": of("s", 100.), "transitionTime": 0});
            command(768, "MoveToHueAndSaturation", options(p))
        }
        // shortcut: a lock that wants its PIN with every remote command refuses, until someone owns one and a PIN field can be tried.
        "lock" => timed(command(257, if value == true { "LockDoor" } else { "UnlockDoor" }, json!({}))),
        "position" => command(258, "GoToLiftPercentage", json!({"liftPercent100thsValue": ((100. - n) * 100.).round() as u32})),
        "cover" => command(
            258,
            match word {
                "open" => "UpOrOpen",
                "close" => "DownOrClose",
                _ => "StopMotion",
            },
            json!({}),
        ),
        "closure" if word == "stop" => command(260, "Stop", json!({})),
        "closure" => timed(command(260, "MoveTo", json!({"position": if word == "open" { 1 } else { 0 }}))),
        "level of a valve" if n > 0. => command(129, "Open", json!({"targetLevel": n.round() as u8})),
        "valve" | "level of a valve" => command(129, if value == true { "Open" } else { "Close" }, json!({})),
        "target" => write(format!("513/{}", route["attribute"]), json!((n * 100.).round() as i64)),
        "climate" => {
            let (id, _) = THERMOSTAT.iter().find(|(_, w)| *w == word).context("Choose a mode.")?;
            write("513/28".into(), json!(id))
        }
        "fan" => {
            let id = ["off", "low", "medium", "high", "on", "auto"].iter().position(|w| *w == word).context("Choose a speed.")?;
            write("514/0".into(), json!(id))
        }
        "work" => {
            let cluster = route["cluster"].as_u64().context(GONE)?;
            if word == "start" && state.get("status").is_some_and(|s| s == "paused") {
                command(cluster, "Resume", json!({}))
            } else if word == "start" && cluster == 97 {
                // A robot starts by going over to a mode in which it cleans.
                let run = config.as_object().into_iter().flatten().find(|(_, r)| r["cluster"] == 84);
                let mode = run.map(|(_, r)| r["clean"].clone()).filter(|m| !m.is_null()).context("This robot can only be started in its own app.")?;
                command(84, "ChangeToMode", json!({"newMode": mode}))
            } else {
                command(
                    cluster,
                    match word {
                        "start" => "Start",
                        "pause" => "Pause",
                        "dock" => "GoHome",
                        _ => "Stop",
                    },
                    json!({}),
                )
            }
        }
        "mode" => command(route["cluster"].as_u64().context(GONE)?, "ChangeToMode", json!({"newMode": route["modes"][word]})),
        "setpoint" => command(86, "SetTemperature", json!({"targetTemperature": (n * 100.).round() as i64})),
        "charge" if value == true => {
            let max = route["max"].as_u64().unwrap_or(32_000);
            let p = json!({"chargingEnabledUntil": null, "minimumChargeCurrent": 6000, "maximumChargeCurrent": max});
            timed(command(153, "EnableCharging", p))
        }
        "charge" => timed(command(153, "Disable", json!({}))),
        _ => bail!(GONE),
    }])
}

#[async_trait]
impl Maker for Matter {
    fn about(&self) -> About {
        let server = Need { value: Some("127.0.0.1:5580".into()), ..ask("host", "Address of the Matter server") };
        About { id: "matter", name: "Matter", cloud: false, kind: "other", needs: vec![server], mdns: None }
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        let mut ws = open(link).await?;
        let nodes = call(&mut ws, "get_nodes", json!({})).await?;
        Ok(nodes.as_array().context(SERVER)?.iter().flat_map(things).collect())
    }
    async fn command(&self, _: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let mut ws = open(link).await?;
        for (name, args) in requests(&d.config, &d.state, cap, value)? {
            call(&mut ws, name, args).await?;
        }
        Ok(())
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(300) // changes come by themselves
    }
    async fn listen(&self, _: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let mut ws = open(link).await?;
        let list = call(&mut ws, "start_listening", json!({})).await?;
        let mut nodes: HashMap<String, Value> = list.as_array().context(SERVER)?.iter().map(|n| (n["node_id"].to_string(), n.clone())).collect();
        loop {
            let mut said = receive(&mut ws).await?;
            let data = said["data"].take();
            match said["event"].as_str().unwrap_or_default() {
                "attribute_updated" => {
                    let (Some(node), Some(path)) = (nodes.get_mut(&data[0].to_string()), data[1].as_str()) else { continue };
                    let Some(all) = node.get_mut("attributes").and_then(Value::as_object_mut) else { continue };
                    all.insert(path.into(), data[2].clone());
                    for t in things(node) {
                        // A reading would call it reachable.
                        tx.send(if t.online { Change::Says { key: t.key, state: t.state } } else { Change::Look }).await?;
                    }
                }
                "node_added" | "node_updated" | "node_removed" => {
                    if data.is_object() {
                        nodes.insert(data["node_id"].to_string(), data);
                    }
                    tx.send(Change::Look).await?;
                }
                _ => {}
            }
        }
    }
    fn adds(&self) -> Vec<Need> {
        vec![
            ask("code", "Matter pairing code, or the text of its QR code"),
            Need { optional: true, ..ask("ssid", "Wi-Fi name, for a device that is not in the network yet") },
            Need { optional: true, ..secret("wifi", "Wi-Fi password") },
        ]
    }
    async fn add(&self, _: &Client, link: &Link, answers: &Map<String, Value>) -> Result<Thing> {
        let text = |id: &str| answers.get(id).and_then(Value::as_str).unwrap_or_default().trim();
        let mut ws = open(link).await?;
        if !text("ssid").is_empty() {
            call(&mut ws, "set_wifi_credentials", json!({"ssid": text("ssid"), "credentials": text("wifi")})).await?;
        }
        // Without Wi-Fi to hand over, the device must be in the network already, usually shared by another app.
        let node = call(
            &mut ws,
            "commission_with_code",
            json!({"code": text("code").replace([' ', '-'], ""), "network_only": text("ssid").is_empty(), "discovery_timeout_s": 90}),
        )
        .await?;
        let mut found = things(&node);
        ensure!(found.len() < 2, "This is a bridge, {} devices are connected through it. Search again and choose them.", found.len());
        found.pop().context("The device was added to the Matter server, but it has nothing the hub can show.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: u64, attributes: Value) -> Value {
        json!({"node_id": id, "available": true, "attributes": attributes})
    }

    #[test]
    fn a_colour_lamp_a_lock_and_a_blind() {
        let lamp = &things(&node(
            5,
            json!({
                "0/40/1": "Nanoleaf", "0/40/3": "Essentials A19", "0/40/5": "", "0/29/0": [{"0": 22, "1": 1}],
                "1/29/0": [{"0": 269, "1": 1}], "1/6/0": true, "1/8/0": 127, "1/768/0": 0, "1/768/1": 254, "1/768/7": 370, "1/768/16395": 153, "1/768/16396": 500,
            }),
        ))[0];
        assert_eq!((lamp.key.as_str(), lamp.name.as_str(), lamp.kind.as_str()), ("matter:5", "Nanoleaf Essentials A19", "light"));
        assert_eq!(Value::Object(lamp.state.clone()), json!({"on": true, "brightness": 50.0, "color_temp": 2703.0, "color": "#ff0000"}));
        let config = Value::Object(lamp.config.clone());
        let (name, args) = &requests(&config, &Map::new(), "color", &json!("#00ff00")).unwrap()[0];
        assert_eq!((*name, &args["payload"]["hue"], &args["endpoint_id"]), ("device_command", &json!(85), &json!(1)));
        assert_eq!(requests(&config, &Map::new(), "brightness", &json!(100)).unwrap()[0].1["payload"]["level"], 254);
        // Many lamps know a colour only as a point of the CIE diagram.
        let lamp = &things(&node(5, json!({"1/29/0": [{"0": 269}], "1/768/3": 45914, "1/768/4": 19615})))[0];
        assert_eq!(lamp.state["color"], "#ff0000");
        let red = &requests(&Value::Object(lamp.config.clone()), &Map::new(), "color", &json!("#ff0000")).unwrap()[0].1;
        assert_eq!((&red["command_name"], &red["payload"]["colorX"]), (&json!("MoveToColor"), &json!(45915)));

        let blind = &things(&node(6, json!({"1/29/0": [{"0": 514}], "1/258/14": 2500, "1/258/10": 0})))[0];
        assert_eq!((blind.kind.as_str(), &blind.state["position"], &blind.state["status"]), ("cover", &json!(75.0), &json!("open")));
        let config = Value::Object(blind.config.clone());
        assert_eq!(requests(&config, &Map::new(), "position", &json!(0)).unwrap()[0].1["payload"]["liftPercent100thsValue"], 10000);

        let lock = &things(&node(7, json!({"1/29/0": [{"0": 10}], "1/257/0": 1, "1/47/12": 180})))[0];
        assert_eq!((&lock.state["lock"], &lock.state["battery"]), (&json!(true), &json!(90.0)));
        assert_eq!(requests(&Value::Object(lock.config.clone()), &Map::new(), "lock", &json!(false)).unwrap()[0].1["timed_request_timeout_ms"], 1000);
    }

    #[test]
    fn a_washing_machine_and_a_robot_are_run_by_their_modes() {
        let washer = &things(&node(
            8,
            json!({
                "1/29/0": [{"0": 0x73}], "1/96/0": ["Pre-soak", "Wash", "Spin"], "1/96/1": 1, "1/96/2": 1830, "1/96/4": 1,
                "1/81/0": [{"0": "Cotton", "1": 1, "2": [{"1": 16384}]}, {"0": "Wool", "1": 2, "2": []}], "1/81/1": 2,
            }),
        ))[0];
        let want = json!({"status": "running", "phase": "Wash", "remaining": 31.0, "program": "Wool"});
        assert_eq!((washer.kind.as_str(), Value::Object(washer.state.clone())), ("washer", want));
        let config = Value::Object(washer.config.clone());
        assert_eq!(requests(&config, &Map::new(), "action", &json!("pause")).unwrap()[0].1["command_name"], "Pause");
        assert_eq!(requests(&config, &Map::new(), "program", &json!("Cotton")).unwrap()[0].1["payload"]["newMode"], 1);

        let robot = &things(&node(
            9,
            json!({
                "1/29/0": [{"0": 0x74}], "1/97/0": null, "1/97/4": 0x42,
                "1/84/0": [{"0": "Idle", "1": 0, "2": [{"1": 0x4000}]}, {"0": "Cleaning", "1": 1, "2": [{"1": 0x4001}]}], "1/84/1": 0,
            }),
        ))[0];
        assert_eq!((robot.kind.as_str(), &robot.state["status"]), ("vacuum", &json!("docked")));
        let config = Value::Object(robot.config.clone());
        let start = &requests(&config, &Map::new(), "action", &json!("start")).unwrap()[0].1;
        assert_eq!((&start["cluster_id"], &start["payload"]["newMode"]), (&json!(84), &json!(1)));
        assert_eq!(requests(&config, &Map::new(), "action", &json!("dock")).unwrap()[0].1["command_name"], "GoHome");
        let paused = Map::from_iter([("status".to_string(), json!("paused"))]);
        assert_eq!(requests(&config, &paused, "action", &json!("start")).unwrap()[0].1["command_name"], "Resume");

        let sun = json!({"1/29/0": [{"0": 23}, {"0": 1296}], "1/144/8": -2_500_000, "1/145/1": {"0": 5}, "1/145/2": {"0": 7_000_000}});
        let sun = &things(&node(11, sun))[0];
        assert_eq!((sun.kind.as_str(), Value::Object(sun.state.clone())), ("solar", json!({"power": 2500.0, "energy": 7.0})));

        let gate = &things(&node(10, json!({"1/29/0": [{"0": 0x230}], "1/260/1": 1, "1/260/3": {"0": 0}, "1/260/4": {"0": 1}})))[0];
        assert_eq!((gate.kind.as_str(), &gate.state["status"]), ("gate", &json!("opening")));
        let open = &requests(&Value::Object(gate.config.clone()), &Map::new(), "action", &json!("open")).unwrap()[0].1;
        assert_eq!(
            (&open["command_name"], &open["payload"], &open["timed_request_timeout_ms"]),
            (&json!("MoveTo"), &json!({"position": 1}), &json!(1000))
        );
    }

    #[test]
    fn a_tap_and_a_heat_pump() {
        let tap = |name: &str| {
            let all = json!({"0/40/5": name, "1/29/0": [{"0": 0x42}], "1/129/4": 1, "1/129/6": 40, "1/129/9": 4, "1/129/65532": 2, "1/1028/0": 6});
            things(&node(12, all)).remove(0)
        };
        let main = tap("Main");
        let state = json!({"on": true, "position": 40.0, "leak": true, "failure": false, "flow": 10.0});
        assert_eq!((main.kind.as_str(), Value::Object(main.state.clone())), ("valve", state));
        assert_eq!((tap("Garden").kind.as_str(), tap("Gas").kind.as_str()), ("sprinkler", "switch"));
        let config = Value::Object(main.config.clone());
        let sent = |cap: &str, v: Value| {
            let r = requests(&config, &Map::new(), cap, &v).unwrap().remove(0).1;
            (r["command_name"].as_str().unwrap().to_string(), r["payload"].clone())
        };
        assert_eq!([sent("on", json!(true)), sent("on", json!(false))], [("Open".into(), json!({})), ("Close".into(), json!({}))]);
        assert_eq!(sent("position", json!(70)), ("Open".into(), json!({"targetLevel": 70})));
        assert_eq!(sent("position", json!(0)), ("Close".into(), json!({})));

        let zones = json!({"1/29/0": [{"0": 0x301}], "1/513/0": 2150, "1/513/18": 2100, "1/513/28": 4, "2/29/0": [{"0": 0x309}, {"0": 0x510}], "2/144/8": 900_000});
        let pump = &things(&node(13, zones))[0];
        let state = json!({"temperature": 21.5, "target_temperature": 21.0, "mode": "heat", "power": 900.0});
        assert_eq!((pump.kind.as_str(), Value::Object(pump.state.clone())), ("heat_pump", state));
    }

    #[test]
    fn a_bridge_shows_every_device_behind_it() {
        let list = things(&node(
            3,
            json!({
                "0/40/1": "Hub maker", "1/29/0": [{"0": 14}], "1/29/3": [2, 3, 4],
                "2/29/0": [{"0": 19}, {"0": 770}], "2/57/5": "Bedroom", "2/57/17": true, "2/1026/0": 2150,
                "3/29/0": [{"0": 19}, {"0": 21}], "3/57/5": "Front door", "3/57/17": false, "3/69/0": false,
                "4/29/0": [{"0": 19}, {"0": 67}], "4/57/5": "Sink", "4/69/0": false,
            }),
        ));
        let short: Vec<_> =
            list.iter().map(|t| (t.key.as_str(), t.name.as_str(), t.kind.as_str(), t.online, Value::Object(t.state.clone()))).collect();
        assert_eq!(
            short,
            [
                ("matter:3:2", "Bedroom", "climate_sensor", true, json!({"temperature": 21.5})),
                ("matter:3:3", "Front door", "contact", false, json!({"contact": true})),
                ("matter:3:4", "Sink", "leak", true, json!({"leak": false})),
            ]
        );
    }
}
