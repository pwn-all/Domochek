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
            let status = [&result["status"], &result[0]["Status"], &result["commandResponseState"]["errorStateID"]];
            let refused = status.into_iter().find_map(Value::as_u64).filter(|s| *s != 0);
            if let Some(code) = refused {
                bail!("The device refused, code {code}.");
            }
            return Ok(result);
        }
    }
}

/// Everything a node says, by endpoint and cluster. Bridged devices are nodes of their own for the owner.
/// Every server counts its devices from one.
fn things(link: &str, node: &Value) -> Vec<Thing> {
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
            t.caps.retain(|c| channel(&c.id).0 != "energy");
            t.state.retain(|id, _| channel(id).0 != "energy");
            let ours = |id: &str| match channel(id) {
                ("energy_export", n) => format!("energy{n}"),
                _ => id.to_string(),
            };
            t.caps.iter_mut().for_each(|c| c.id = ours(&c.id));
            let told = std::mem::take(&mut t.state).into_iter().map(|(id, v)| match v.as_f64() {
                Some(w) if channel(&id).0 == "power" => (id, json!(0. - w)),
                _ => (ours(&id), v),
            });
            t.state = told.collect();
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
            make(format!("matter:{link}:{id}:{end}"), mine, about(*end, 57), up && reachable)
        })
        .collect();
    if bridged.is_empty() {
        out.push(make(format!("matter:{link}:{id}"), ends.iter().map(|(e, c)| (*e, c)).collect(), about(0, 40), up));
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
    // What may be null for a while keeps its place, or the next endpoint would take its name.
    let there = |cluster: u32, attribute: u32| clusters.get(&cluster).is_some_and(|c| c.contains_key(&attribute));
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
        // Null is what the device itself says when it does not know.
        if cap.kind != "action" {
            t.state.insert(cap.id.clone(), value);
        }
        let id = cap.id.clone();
        t.can(cap);
        id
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
        // It goes on telling the colour it had before it shone white, and the other way round.
        let mode = num(768, 8);
        let white = mode.map(|mode| mode == 2.);
        if get(768, 7).is_number() {
            let k = |m: Option<f64>, or: f64| m.filter(|m| *m > 0.).map_or(or, |m| (1e6 / m).round());
            let cap = n("color_temp", "K").writable().range(k(num(768, 16396), 2000.), k(num(768, 16395), 6500.));
            add(cap, json!(num(768, 7).filter(|m| *m > 0. && white != Some(false)).map(|m| (1e6 / m).round())), json!({"do": "warmth"}));
        }
        let pair = |a: u32, b: u32, x: f64, y: f64| Some(json!([num(768, a)? * x, num(768, b)? * y]));
        let hs = pair(0, 1, 360. / 254., 100. / 254.).map(|v| ("hs", v));
        let xy = pair(3, 4, 1. / 65536., 1. / 65536.).map(|v| ("xy", v));
        if let Some((mode, v)) = if mode == Some(1.) { xy.or(hs) } else { hs.or(xy) } {
            let cap = Capability { kind: "text".into(), ..n("color", "").writable() };
            add(cap, color(mode, &v).filter(|_| white != Some(true)).unwrap_or_default(), json!({"do": mode}));
        }
    }
    if has(257) {
        let v = match num(257, 0).unwrap_or(0.) as u32 {
            1 => json!(true),
            // Open, or even with its latch drawn back.
            2 | 3 => json!(false),
            _ => Value::Null,
        };
        add(Capability::bool("lock").writable(), v, json!({"do": "lock"}));
        if there(257, 3) {
            // Open, forced open and ajar. Jammed or in error it does not know.
            let open = num(257, 3).and_then(|door| [(0., true), (1., false), (3., true), (5., true)].into_iter().find(|(n, _)| *n == door));
            add(Capability::bool("contact"), json!(open.map(|(_, open)| open)), Value::Null);
        }
    }
    if has(258) {
        // Matter counts how far a blind is closed.
        let v = num(258, 14).map(|v| (100. - v / 100.).round());
        let place = n("position", "%").range(0., 100.);
        // Many motors only know up, down and stop.
        match get(258, 65529).as_array().is_none_or(|orders| orders.contains(&json!(5))) {
            true => drop(add(place.writable(), json!(v), json!({"do": "position"}))),
            _ if there(258, 14) => drop(add(place, json!(v), Value::Null)),
            _ => {}
        }
        let [mut status, action] = driven(true);
        status.options.pop();
        let moving = num(258, 10).map_or(0, |v| v as u32 & 3);
        let word = match (moving, v) {
            (1, _) => Some("opening"),
            (2, _) => Some("closing"),
            (_, Some(0.)) => Some("closed"),
            (_, at) => at.map(|_| "open"),
        };
        add(status, json!(word), Value::Null);
        add(action, Value::Null, json!({"do": "cover"}));
    }
    if has(260) {
        let word = match (num(260, 1), get(260, 3)["0"].as_u64(), get(260, 4)["0"].as_u64()) {
            (Some(1.), _, Some(0)) => Some("closing"),
            (Some(1.), ..) => Some("opening"),
            (_, Some(0), _) => Some("closed"),
            (_, Some(1), _) => Some("open"),
            // On the way, for people on foot or for some air: it can still go both ways.
            (_, at, _) => at.map(|_| "stopped"),
        };
        let [status, action] = driven(true);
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
        // What the owner has set at the device itself comes before what it is built for.
        let [low, high, least, most] = if attribute == 17 { [23, 24, 5, 6] } else { [21, 22, 3, 4] };
        let limits = (num(513, low).or(num(513, least)), num(513, high).or(num(513, most)));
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
            // MeasurementUnit: ppm, ppb, ppt, mg/m³, µg/m³, ng/m³; ours where it says nothing.
            let part = match (unit, num(cluster, 8).map(|u| u as u32)) {
                ("ppm", Some(1)) | ("µg/m³", Some(5)) => 1e-3,
                ("ppm", Some(2)) => 1e-6,
                ("µg/m³", Some(3)) => 1e3,
                ("ppm", Some(3..)) | ("µg/m³", Some(0..=2 | 6..)) => continue,
                _ => 1.,
            };
            add(n(id, unit), json!(num(cluster, 0).map(|v| (v * part * 100.).round() / 100.)), Value::Null);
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
        // An alarm for smoke, for carbon monoxide or for both.
        if there(92, 1) {
            add(Capability::bool("smoke"), json!(num(92, 1).map(|level| level > 0.)), Value::Null);
        }
        if there(92, 2) {
            let gas = Capability { name: Some("Carbon monoxide".into()), ..Capability::bool("gas_leak") };
            add(gas, json!(num(92, 2).map(|level| level > 0.)), Value::Null);
        }
    }
    if let Some(alarms) = num(87, 2) {
        add(Capability::bool("contact"), json!(alarms as u32 & 1 == 1), Value::Null); // a refrigerator left open
    }
    if there(47, 12) {
        add(n("battery", "%"), json!(num(47, 12).map(|half| half / 2.)), Value::Null);
    }
    if has(144) {
        for (attribute, id, unit) in [(8, "power", "W"), (4, "voltage", "V"), (5, "current", "A")] {
            if there(144, attribute) {
                add(n(id, unit), json!(num(144, attribute).map(|milli| milli / 1000.)), Value::Null);
            }
        }
    }
    for (attribute, id) in [(1, "energy"), (2, "energy_export")] {
        if there(145, attribute) {
            add(n(id, "kWh"), json!(get(145, attribute)["0"].as_f64().map(|mwh| mwh / 1e6)), Value::Null);
        }
    }

    for (cluster, robot) in [(96, false), (97, true), (72, false)] {
        if !has(cluster) {
            continue;
        }
        let word = num(cluster, 4).and_then(|v| STATES.iter().find(|(id, _)| *id as f64 == v)).map(|(_, w)| *w);
        let states: &[&str] =
            if robot { &["idle", "running", "paused", "error", "returning", "charging", "docked"] } else { &["idle", "running", "paused", "error"] };
        let status = add(Capability::list("status", "enum", states), json!(word), Value::Null);
        // Only what the device says it obeys. A robot always starts, by its modes.
        let obeys = |id: u64| get(cluster, 65529).as_array().is_none_or(|l| l.contains(&json!(id)));
        let actions = if robot { [("start", 0), ("pause", 0), ("dock", 128)] } else { [("start", 2), ("pause", 0), ("stop", 1)] };
        let actions: Vec<&str> = actions.into_iter().filter(|(w, id)| (robot && *w == "start") || obeys(*id)).map(|(w, _)| w).collect();
        if !actions.is_empty() {
            add(Capability::list("action", "action", &actions).writable(), Value::Null, json!({"do": "work", "cluster": cluster, "status": status}));
        }
        if get(cluster, 0).as_array().is_some_and(|p| !p.is_empty()) {
            let phase = num(cluster, 1).and_then(|i| get(cluster, 0)[i as usize].as_str());
            add(Capability { kind: "text".into(), ..n("phase", "") }, json!(phase.unwrap_or("")), Value::Null);
        }
        if !robot {
            add(n("remaining", "min"), json!(num(cluster, 2).map(|s| (s / 60.).ceil())), Value::Null);
        }
    }
    for (cluster, id) in MODES {
        // The general one begins with its description.
        let first = if cluster == 80 { 2 } else { 0 };
        let Some(list) = get(cluster, first).as_array().filter(|l| l.len() > 1) else { continue };
        let modes: Vec<(&str, u64)> = list.iter().filter_map(|m| Some((m["0"].as_str()?, m["1"].as_u64()?))).collect();
        let now = num(cluster, first + 1).and_then(|v| modes.iter().find(|(_, m)| *m as f64 == v)).map(|(l, _)| *l);
        let options: Vec<&str> = modes.iter().map(|(l, _)| *l).collect();
        // Tag 0x4001 marks the modes in which a robot cleans, 0x4000 the one in which it waits.
        let tagged = |tag: u64| list.iter().find(|m| m["2"].as_array().is_some_and(|t| t.iter().any(|t| t["1"] == tag))).map(|m| m["1"].clone());
        let route = json!({"do": "mode", "cluster": cluster, "modes": Map::from_iter(modes.iter().map(|(l, m)| (l.to_string(), json!(m)))), "clean": tagged(0x4001), "idle": tagged(0x4000)});
        add(Capability::list(id, "enum", &options).writable(), json!(now), route);
    }
    if there(86, 0) {
        let cap = n("target_temperature", "°C").writable().range(num(86, 1).map_or(-30., |v| v / 100.), num(86, 2).map_or(300., |v| v / 100.));
        add(Capability { step: num(86, 3).map(|v| v / 100.), ..cap }, json!(num(86, 0).map(|v| v / 100.)), json!({"do": "setpoint"}));
    }
    if has(153) {
        let word = match num(153, 0).unwrap_or(0.) as u32 {
            0 => "idle",
            3 => "charging",
            6 => "error",
            _ => "ready",
        };
        add(Capability::list("status", "enum", &["idle", "ready", "charging", "error"]), json!(word), Value::Null);
        add(Capability::bool("on").writable(), json!(num(153, 1).is_some_and(|v| v == 1.)), json!({"do": "charge", "max": get(153, 5)}));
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
            // An oven may have two cavities. 0.1.0 has not written down which of them this is about.
            let status = route["status"].as_str().unwrap_or("status");
            if word == "start" && state.get(status).is_some_and(|s| s == "paused") {
                command(cluster, "Resume", json!({}))
            } else if word == "start" && cluster == 97 {
                // A robot starts by going over to a mode in which it cleans.
                let run = config.as_object().into_iter().flatten().find(|(_, r)| r["cluster"] == 84 && r["end"] == *end);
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
            // What the circuit can carry; the limit in force is 0 while it is off.
            let max = route["max"].as_u64().filter(|m| *m >= 6000).unwrap_or(32_000);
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
        Ok(nodes.as_array().context(SERVER)?.iter().flat_map(|n| things(&link.id, n)).collect())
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
            let said = receive(&mut ws).await?;
            let data = said["data"].clone();
            match said["event"].as_str().unwrap_or_default() {
                "attribute_updated" => {
                    let (Some(node), Some(path)) = (nodes.get_mut(&data[0].to_string()), data[1].as_str()) else { continue };
                    let was = things(&link.id, node);
                    let Some(all) = node.get_mut("attributes").and_then(Value::as_object_mut) else { continue };
                    all.insert(path.into(), data[2].clone());
                    // Only what is new: a counter that is said again would have stood still until now.
                    for now in things(&link.id, node) {
                        let was = was.iter().find(|t| t.key == now.key);
                        for change in was.map_or_else(|| vec![Change::Look], |was| news(was, &now)) {
                            tx.send(change).await?;
                        }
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
        // People group the digits of a number; in the text of a QR code the same signs have a meaning.
        let code = if text("code").starts_with("MT:") { text("code").into() } else { text("code").replace([' ', '-'], "") };
        // Without Wi-Fi to hand over, the device must be in the network already, usually shared by another app.
        let node =
            call(&mut ws, "commission_with_code", json!({"code": code, "network_only": text("ssid").is_empty(), "discovery_timeout_s": 90})).await?;
        let mut found = things(&link.id, &node);
        ensure!(found.len() < 2, "This is a bridge, {} devices are connected through it. Search again and choose them.", found.len());
        found.pop().context("The device was added to the Matter server, but it has nothing the hub can show.")
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::link_tests::{add, until},
        *,
    };
    use futures_util::StreamExt;

    fn node(id: u64, attributes: Value) -> Value {
        json!({"node_id": id, "available": true, "attributes": attributes})
    }

    #[test]
    fn a_colour_lamp_a_lock_and_a_blind() {
        let lamp = &things(
            "a",
            &node(
                5,
                json!({
                    "0/40/1": "Nanoleaf", "0/40/3": "Essentials A19", "0/40/5": "", "0/29/0": [{"0": 22, "1": 1}],
                    "1/29/0": [{"0": 269, "1": 1}], "1/6/0": true, "1/8/0": 127, "1/768/0": 0, "1/768/1": 254, "1/768/7": 370, "1/768/16395": 153, "1/768/16396": 500,
                }),
            ),
        )[0];
        assert_eq!((lamp.key.as_str(), lamp.name.as_str(), lamp.kind.as_str()), ("matter:a:5", "Nanoleaf Essentials A19", "light"));
        assert_eq!(Value::Object(lamp.state.clone()), json!({"on": true, "brightness": 50.0, "color_temp": 2703.0, "color": "#ff0000"}));
        for (mode, warmth, color) in [(0, Value::Null, json!("#ff0000")), (2, json!(2703.0), Value::Null)] {
            let lamp = json!({"1/29/0": [{"0": 269}], "1/768/0": 0, "1/768/1": 254, "1/768/7": 370, "1/768/8": mode});
            assert_eq!(Value::Object(things("a", &node(5, lamp))[0].state.clone()), json!({"color_temp": warmth, "color": color}));
        }
        let config = Value::Object(lamp.config.clone());
        let (name, args) = &requests(&config, &Map::new(), "color", &json!("#00ff00")).unwrap()[0];
        assert_eq!((*name, &args["payload"]["hue"], &args["endpoint_id"]), ("device_command", &json!(85), &json!(1)));
        assert_eq!(requests(&config, &Map::new(), "brightness", &json!(100)).unwrap()[0].1["payload"]["level"], 254);
        // Many lamps know a colour only as a point of the CIE diagram.
        let lamp = &things("a", &node(5, json!({"1/29/0": [{"0": 269}], "1/768/3": 45914, "1/768/4": 19615})))[0];
        assert_eq!(lamp.state["color"], "#ff0000");
        let red = &requests(&Value::Object(lamp.config.clone()), &Map::new(), "color", &json!("#ff0000")).unwrap()[0].1;
        assert_eq!((&red["command_name"], &red["payload"]["colorX"]), (&json!("MoveToColor"), &json!(45915)));

        let blind = &things("a", &node(6, json!({"1/29/0": [{"0": 514}], "1/258/14": 2500, "1/258/10": 0})))[0];
        assert_eq!((blind.kind.as_str(), &blind.state["position"], &blind.state["status"]), ("cover", &json!(75.0), &json!("open")));
        let config = Value::Object(blind.config.clone());
        assert_eq!(requests(&config, &Map::new(), "position", &json!(0)).unwrap()[0].1["payload"]["liftPercent100thsValue"], 10000);
        let simple = &things("a", &node(6, json!({"1/29/0": [{"0": 514}], "1/258/10": 0, "1/258/65529": [0, 1, 2]})))[0];
        assert!(simple.caps.iter().all(|c| c.id != "position") && simple.caps.iter().any(|c| c.id == "action"), "it only goes up and down");
        let lost = json!({"1/29/0": [{"0": 514}], "1/258/10": 0, "1/258/14": null, "1/258/65529": [0, 1, 2]});
        assert_eq!(things("a", &node(6, lost))[0].state["position"], Value::Null, "it does not know any more where it is");

        let lock = &things("a", &node(7, json!({"1/29/0": [{"0": 10}], "1/257/0": 1, "1/47/12": 180})))[0];
        assert_eq!((&lock.state["lock"], &lock.state["battery"]), (&json!(true), &json!(90.0)));
        assert_eq!(requests(&Value::Object(lock.config.clone()), &Map::new(), "lock", &json!(false)).unwrap()[0].1["timed_request_timeout_ms"], 1000);
        // Neither open nor closed, and nothing at all: nobody may go on believing in “locked”. Then one with its latch drawn back.
        for (says, shown) in [(json!(0), Value::Null), (Value::Null, Value::Null), (json!(3), json!(false))] {
            let two = json!({"1/29/0": [{"0": 10}], "1/257/0": says, "2/29/0": [{"0": 10}], "2/257/0": says});
            let lock = &things("a", &node(7, two))[0];
            assert_eq!(Value::Object(lock.state.clone()), json!({"lock": shown, "lock_2": shown}));
        }
    }

    #[test]
    fn a_washing_machine_and_a_robot_are_run_by_their_modes() {
        let washer = &things(
            "a",
            &node(
                8,
                json!({
                    "1/29/0": [{"0": 0x73}], "1/96/0": ["Pre-soak", "Wash", "Spin"], "1/96/1": 1, "1/96/2": 1830, "1/96/4": 1,
                    "1/81/0": [{"0": "Cotton", "1": 1, "2": [{"1": 16384}]}, {"0": "Wool", "1": 2, "2": []}], "1/81/1": 2,
                }),
            ),
        )[0];
        // What it can do may come with a reading.
        let bare = Thing { caps: vec![], state: Map::new(), ..washer.clone() };
        assert!(matches!(&news(&bare, washer)[..], [Change::Is(t)] if t.caps == washer.caps) && news(washer, washer).is_empty());
        let want = json!({"status": "running", "phase": "Wash", "remaining": 31.0, "program": "Wool"});
        assert_eq!((washer.kind.as_str(), Value::Object(washer.state.clone())), ("washer", want));
        let config = Value::Object(washer.config.clone());
        assert_eq!(requests(&config, &Map::new(), "action", &json!("pause")).unwrap()[0].1["command_name"], "Pause");
        assert_eq!(requests(&config, &Map::new(), "program", &json!("Cotton")).unwrap()[0].1["payload"]["newMode"], 1);

        let robot = &things(
            "a",
            &node(
                9,
                json!({
                    "1/29/0": [{"0": 0x74}], "1/97/0": null, "1/97/4": 0x42,
                    "1/84/0": [{"0": "Idle", "1": 0, "2": [{"1": 0x4000}]}, {"0": "Cleaning", "1": 1, "2": [{"1": 0x4001}]}], "1/84/1": 0,
                }),
            ),
        )[0];
        assert_eq!((robot.kind.as_str(), &robot.state["status"]), ("vacuum", &json!("docked")));
        let config = Value::Object(robot.config.clone());
        let start = &requests(&config, &Map::new(), "action", &json!("start")).unwrap()[0].1;
        assert_eq!((&start["cluster_id"], &start["payload"]["newMode"]), (&json!(84), &json!(1)));
        assert_eq!(requests(&config, &Map::new(), "action", &json!("dock")).unwrap()[0].1["command_name"], "GoHome");
        let paused = Map::from_iter([("status".to_string(), json!("paused"))]);
        assert_eq!(requests(&config, &paused, "action", &json!("start")).unwrap()[0].1["command_name"], "Resume");

        // Two cavities, one of which waits, and two robots of one bridge.
        let two = json!({"1/29/0": [{"0": 0x7b}], "1/72/4": 0, "2/29/0": [{"0": 0x7b}], "2/72/4": 2});
        let oven = &things("a", &node(10, two))[0];
        let start = |cap: &str| requests(&Value::Object(oven.config.clone()), &oven.state, cap, &json!("start")).unwrap()[0].1.clone();
        assert_eq!(
            [start("action"), start("action_2")].map(|r| (r["command_name"].clone(), r["endpoint_id"].clone())),
            [(json!("Start"), json!(1)), (json!("Resume"), json!(2))]
        );
        let modes = |clean: u32| json!([{"0": "Idle", "1": 0, "2": []}, {"0": "Cleaning", "1": clean, "2": [{"1": 0x4001}]}]);
        let robots = &things("a", &node(11, json!({"1/97/4": 0, "1/84/0": modes(5), "2/97/4": 0, "2/84/0": modes(6)})))[0];
        let mode = |cap: &str| {
            requests(&Value::Object(robots.config.clone()), &robots.state, cap, &json!("start")).unwrap()[0].1["payload"]["newMode"].clone()
        };
        assert_eq!([mode("action"), mode("action_2")], [5, 6]);

        let sun = json!({"1/29/0": [{"0": 23}, {"0": 1296}], "1/144/8": -2_500_000, "1/145/1": {"0": 5}, "1/145/2": {"0": 7_000_000}});
        let sun = &things("a", &node(11, sun))[0];
        assert_eq!((sun.kind.as_str(), Value::Object(sun.state.clone())), ("solar", json!({"power": 2500.0, "energy": 7.0})));

        let gate = &things("a", &node(10, json!({"1/29/0": [{"0": 0x230}], "1/260/1": 1, "1/260/3": {"0": 0}, "1/260/4": {"0": 1}})))[0];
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
            things("a", &node(12, all)).remove(0)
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
        let pump = &things("a", &node(13, zones))[0];
        let state = json!({"temperature": 21.5, "target_temperature": 21.0, "mode": "heat", "power": 900.0});
        assert_eq!((pump.kind.as_str(), Value::Object(pump.state.clone())), ("heat_pump", state));
    }

    /// What the server gets for one change: the command, or the attribute and its value.
    fn sent(t: &Thing, cap: &str, value: Value) -> (String, Value) {
        let (name, a) = requests(&Value::Object(t.config.clone()), &t.state, cap, &value).unwrap().remove(0);
        match name {
            "write_attribute" => (a["attribute_path"].as_str().unwrap().into(), a["value"].clone()),
            _ => (a["command_name"].as_str().unwrap().into(), a["payload"].clone()),
        }
    }
    fn one(attributes: Value) -> Thing {
        things("a", &node(1, attributes)).remove(0)
    }
    fn words(t: &Thing, cap: &str) -> Vec<String> {
        t.caps.iter().find(|c| c.id == cap).unwrap().options.clone()
    }

    #[test]
    fn every_device_type_is_shown_as_what_it_is() {
        for (id, kind) in [
            (0x010d, "light"),
            (0x010a, "plug"),
            (0x0103, "switch"),
            (0x0015, "contact"),
            (0x0107, "motion"),
            (0x002c, "climate_sensor"),
            (0x0076, "smoke"),
            (0x0043, "leak"),
            (0x0044, "weather"),
            (0x0045, "planter"),
            (0x000a, "lock"),
            (0x0202, "cover"),
            (0x0230, "gate"),
            (0x0042, "valve"),
            (0x0301, "thermostat"),
            (0x0309, "heat_pump"),
            (0x0072, "ac"),
            (0x002d, "freshener"),
            (0x0070, "appliance"),
            (0x0073, "washer"),
            (0x0074, "vacuum"),
            (0x0075, "dishwasher"),
            (0x007b, "stove"),
            (0x0079, "microwave"),
            (0x007c, "dryer"),
            (0x050c, "ev_charger"),
            (0x050f, "boiler"),
            (0x0017, "solar"),
            (0x0018, "battery"),
            (0x0514, "meter"),
            (0x0028, "tv"),
            (0x0022, "media"),
            (0xfff1, "other"),
        ] {
            assert_eq!(one(json!({"1/29/0": [{"0": id}], "1/47/12": 100})).kind, kind, "{id:#06x}");
        }
        // Two halves of a roof, both with their yield.
        let roof = json!({"1/29/0": [{"0": 0x17}], "1/144/8": -1000000, "1/145/2": {"0": 5000000}, "2/144/8": -2000000, "2/145/2": {"0": 7000000}});
        let t = one(roof);
        assert_eq!(Value::Object(t.state), json!({"power": 1000.0, "power_2": 2000.0, "energy": 5.0, "energy_2": 7.0}));
        // A plug that measures stays a plug.
        assert_eq!(one(json!({"1/29/0": [{"0": 0x0510}, {"0": 0x010a}], "1/144/8": 5000})).kind, "plug");
    }

    #[test]
    fn heat_and_air() {
        let mut ac = json!({"1/29/0": [{"0": 0x72}], "1/6/0": true, "1/513/0": 2600, "1/513/5": 1600, "1/513/6": 3000, "1/513/17": 2200, "1/513/18": 2000,
            "1/513/28": 3, "1/513/65532": 35, "1/514/0": 5, "1/514/1": 2});
        let t = one(ac.clone());
        let cools = json!({"on": true, "temperature": 26.0, "target_temperature": 22.0, "mode": "cool", "fan_mode": "auto"});
        assert_eq!(Value::Object(t.state.clone()), cools);
        let target = t.caps.iter().find(|c| c.id == "target_temperature").unwrap();
        assert_eq!((target.min, target.max), (Some(16.), Some(30.)));
        assert_eq!((words(&t, "mode"), words(&t, "fan_mode").len()), (["off", "auto", "heat", "cool"].map(String::from).to_vec(), 5));
        assert_eq!(sent(&t, "target_temperature", json!(22.5)), ("1/513/17".into(), json!(2250)));
        assert_eq!(sent(&t, "mode", json!("heat")), ("1/513/28".into(), json!(4)));
        assert_eq!(sent(&t, "fan_mode", json!("low")), ("1/514/0".into(), json!(1)));
        for (cap, word) in [("mode", "party"), ("fan_mode", "storm")] {
            assert!(requests(&Value::Object(t.config.clone()), &t.state, cap, &json!(word)).unwrap_err().to_string().starts_with("Choose a"));
        }
        // When it heats, the other of its two temperatures counts, within what the owner allows at the device.
        ac["1/513/28"] = json!(4);
        for (at, v) in [(3, 500), (4, 3500), (21, 1600), (22, 2400)] {
            ac[format!("1/513/{at}")] = json!(v);
        }
        let t = one(ac);
        let target = t.caps.iter().find(|c| c.id == "target_temperature").unwrap();
        assert_eq!((target.min, target.max), (Some(16.), Some(24.)));
        assert_eq!((&t.state["target_temperature"], sent(&t, "target_temperature", json!(21)).0.as_str()), (&json!(20.0), "1/513/18"));
        let speeds = |sequence: u32| words(&one(json!({"1/514/0": 1, "1/514/1": sequence})), "fan_mode").join(" ");
        let all = ["off low medium high", "off low high", "off low medium high auto", "off low high auto", "off high auto", "off high"];
        assert_eq!([0, 1, 2, 3, 4, 5].map(speeds), all);

        let tank = json!({"1/29/0": [{"0": 0x50f}], "1/148/4": 75, "1/513/0": 4800, "1/513/18": 5500, "1/513/28": 4,
            "1/158/0": [{"0": "Off", "1": 0}, {"0": "By hand", "1": 1}], "1/158/1": 1});
        let t = one(tank);
        let state = json!({"temperature": 48.0, "target_temperature": 55.0, "mode": "heat", "mode_2": "By hand", "tank": 75.0});
        assert_eq!(Value::Object(t.state.clone()), state);
        assert_eq!(sent(&t, "mode_2", json!("Off")), ("ChangeToMode".into(), json!({"newMode": 0})));
    }

    #[test]
    fn what_sensors_measure() {
        let of = |unit: u32| one(json!({"1/29/0": [{"0": 0x2c}], "1/1026/0": 2150, "1/1066/0": 0.05, "1/1066/8": unit})).state.get("pm25").cloned();
        assert_eq!([3, 4, 0].map(of), [Some(json!(50.0)), Some(json!(0.05)), None], "milligrams, micrograms, and what is no weight");
        let air = json!({"1/29/0": [{"0": 0x2c}], "1/1026/0": 2150, "1/1029/0": 4550, "1/1027/0": 1013, "1/1024/0": 30001, "1/1037/0": 850, "1/1066/0": 7,
            "1/1069/0": 12, "1/1070/0": 90});
        let state = json!({"temperature": 21.5, "humidity": 45.5, "pressure": 1013.0, "illuminance": 1000.0, "co2": 850.0, "pm25": 7.0, "pm10": 12.0, "voc": 90.0});
        assert_eq!(Value::Object(one(air).state), state);
        for (attributes, state) in [
            (json!({"1/1024/0": 0}), json!({"illuminance": 0.0})),
            (json!({"1/1030/0": 1}), json!({"occupancy": true})),
            (json!({"1/1072/1": 35}), json!({"soil_moisture": 35.0})),
            (json!({"1/92/1": 0, "1/92/2": 1}), json!({"smoke": false, "gas_leak": true})),
            (json!({"1/92/2": 0}), json!({"gas_leak": false})),
            // Both ways to say a colour, and the one that counts now.
            (json!({"1/768/8": 1, "1/768/0": 0, "1/768/1": 254, "1/768/3": 10_000, "1/768/4": 43_000}), json!({"color": "#00ff63"})),
            (json!({"1/29/0": [{"0": 0x15}], "1/69/0": true}), json!({"contact": false})),
            // A refrigerator whose door was left open.
            (json!({"1/87/2": 1, "2/86/0": 400}), json!({"contact": true, "target_temperature": 4.0})),
            (json!({"1/144/8": 60_500, "1/144/4": 230_100, "1/144/5": 263}), json!({"power": 60.5, "voltage": 230.1, "current": 0.263})),
            (json!({"1/257/0": 1, "1/257/3": 0}), json!({"lock": true, "contact": true})),
            (json!({"1/257/0": 1, "1/257/3": 5}), json!({"lock": true, "contact": true})),
            (json!({"1/257/0": 1, "1/257/3": 4}), json!({"lock": true, "contact": null})),
            (
                json!({"1/80/0": "Light", "1/80/1": null, "1/80/2": [{"0": "Day", "1": 0}, {"0": "Night", "1": 1}], "1/80/3": 1}),
                json!({"mode": "Night"}),
            ),
        ] {
            assert_eq!(Value::Object(one(attributes).state), state);
        }
        assert!(things("a", &node(1, json!({"1/29/0": [{"0": 0x41}], "1/69/0": true}))).is_empty(), "nobody knows yet what to show of frost");
        assert!(things("a", &json!({"node_id": 1})).is_empty());
    }

    #[test]
    fn ovens_chargers_and_blinds_are_told_what_to_do() {
        let oven = json!({"1/29/0": [{"0": 0x7b}], "1/72/2": 601, "1/72/4": 0, "1/72/65529": [1, 2], "1/73/0": [{"0": "Bake", "1": 1}, {"0": "Grill", "1": 2}],
            "1/73/1": 2, "1/86/0": 18000, "1/86/1": 5000, "1/86/2": 25000, "1/86/3": 500});
        let t = one(oven);
        assert_eq!(Value::Object(t.state.clone()), json!({"status": "idle", "remaining": 11.0, "program": "Grill", "target_temperature": 180.0}));
        assert_eq!(words(&t, "action"), ["start", "stop"], "it does not know a pause");
        assert_eq!(sent(&t, "action", json!("start")).0, "Start");
        assert_eq!(sent(&t, "action", json!("stop")).0, "Stop");
        assert_eq!(sent(&t, "target_temperature", json!(200)), ("SetTemperature".into(), json!({"targetTemperature": 20000})));

        let car = one(json!({"1/29/0": [{"0": 0x50c}], "1/153/0": 3, "1/153/1": 1, "1/153/5": 16000, "1/153/7": 0}));
        assert_eq!(Value::Object(car.state.clone()), json!({"status": "charging", "on": true}));
        let allowed = json!({"chargingEnabledUntil": null, "minimumChargeCurrent": 6000, "maximumChargeCurrent": 16000});
        assert_eq!(sent(&car, "on", json!(true)), ("EnableCharging".into(), allowed));
        assert_eq!(sent(&car, "on", json!(false)).0, "Disable");
        let state = |v: u32| one(json!({"1/153/0": v})).state["status"].as_str().unwrap().to_string();
        assert_eq!([0, 2, 6].map(state), ["idle", "ready", "error"]);

        let blind = |moves: u32, closed: u32| one(json!({"1/29/0": [{"0": 0x202}], "1/258/14": closed, "1/258/10": moves}));
        let says = |t: Thing| t.state["status"].as_str().unwrap().to_string();
        assert_eq!([blind(1, 500), blind(2, 500), blind(0, 10000), blind(0, 0)].map(says), ["opening", "closing", "closed", "open"]);
        let t = blind(0, 0);
        assert_eq!(["open", "close", "stop"].map(|w| sent(&t, "action", json!(w)).0), ["UpOrOpen", "DownOrClose", "StopMotion"]);
        let gate = |moves: u32, now: u32, to: u32| one(json!({"1/260/1": moves, "1/260/3": {"0": now}, "1/260/4": {"0": to}}));
        assert_eq!([gate(1, 1, 0), gate(0, 0, 0), gate(0, 1, 1)].map(says), ["closing", "closed", "open"]);
        let t = gate(0, 1, 1);
        assert_eq!(
            [sent(&t, "action", json!("stop")), sent(&t, "action", json!("close"))],
            [("Stop".into(), json!({})), ("MoveTo".into(), json!({"position": 0}))]
        );

        let lamp = one(json!({"1/29/0": [{"0": 0x10c}], "1/6/0": false, "1/768/7": 250}));
        assert_eq!([true, false].map(|on| sent(&lamp, "on", json!(on)).0), ["On", "Off"]);
        assert_eq!(sent(&lamp, "color_temp", json!(2700)).1["colorTemperatureMireds"], 370);
        let config = Value::Object(lamp.config.clone());
        assert_eq!(requests(&config, &Map::new(), "volume", &json!(1)).unwrap_err().to_string(), GONE);
        let robot = one(json!({"1/29/0": [{"0": 0x74}], "1/97/4": 0}));
        let refused = requests(&Value::Object(robot.config.clone()), &robot.state, "action", &json!("start")).unwrap_err();
        assert!(refused.to_string().contains("its own app"), "it did not say which of its modes cleans");
    }

    #[test]
    fn an_oven_that_does_not_know_a_temperature_keeps_its_cavities_apart() {
        let oven = one(json!({"1/86/0": null, "2/86/0": 16000}));
        assert_eq!(Value::Object(oven.state.clone()), json!({"target_temperature": null, "target_temperature_2": 160.0}));
        assert_eq!([&oven.config["target_temperature"]["end"], &oven.config["target_temperature_2"]["end"]], [1, 2]);
    }

    #[test]
    fn a_gate_and_a_blind_that_do_not_know_where_they_are_do_not_say_open() {
        for (attributes, word) in [
            (json!({"1/260/1": 0, "1/260/3": null}), Value::Null),
            (json!({"1/260/1": 0, "1/260/3": {"0": null}}), Value::Null),
            (json!({"1/260/1": 0, "1/260/3": {"0": 1}}), json!("open")),
            (json!({"1/260/1": 0, "1/260/3": {"0": 2}}), json!("stopped")),
            (json!({"1/260/1": 1, "1/260/3": null}), json!("opening")),
            (json!({"1/258/10": 0, "1/258/14": null}), Value::Null),
            (json!({"1/258/10": 2, "1/258/14": null}), json!("closing")),
        ] {
            assert_eq!(one(attributes.clone()).state["status"], word, "{attributes}");
        }
    }

    type Asked = Arc<Mutex<Vec<(String, Value)>>>;
    /// A Matter server with one lamp. What `says` gets goes to whoever listens.
    async fn server(asked: Asked, says: tokio::sync::broadcast::Sender<Value>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap().to_string();
        let lamp = |on: bool| node(5, json!({"0/40/5": "Desk", "1/29/0": [{"0": 0x100}], "1/6/0": on}));
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let (asked, mut news) = (asked.clone(), says.subscribe());
                tokio::spawn(async move {
                    let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
                    let text = |v: Value| Message::Text(v.to_string().into());
                    ws.send(text(json!({"fabric_id": 1, "schema_version": 11}))).await.unwrap();
                    let mut listens = false;
                    loop {
                        let said = tokio::select! {
                            said = ws.next() => said,
                            Ok(event) = news.recv(), if listens => {
                                if event.is_null() {
                                    return;
                                }
                                ws.send(text(event)).await.unwrap();
                                continue;
                            }
                        };
                        let Some(Ok(Message::Text(said))) = said else { return };
                        let said: Value = serde_json::from_str(&said).unwrap();
                        let (name, args) = (said["command"].as_str().unwrap(), said["args"].clone());
                        let mut answer = json!({"message_id": said["message_id"], "result": null});
                        match name {
                            "get_nodes" => answer["result"] = json!([lamp(false)]),
                            "start_listening" => {
                                listens = true;
                                answer["result"] = json!([lamp(false)]);
                            }
                            "commission_with_code" => match args["code"].as_str().unwrap() {
                                "34970112332" => answer["result"] = lamp(true),
                                "bridge" => answer["result"] = node(6, json!({"2/57/5": "A", "2/6/0": true, "3/57/5": "B", "3/6/0": true})),
                                "nothing" => answer["result"] = node(7, json!({})),
                                _ => answer = json!({"message_id": said["message_id"], "error_code": 1, "details": "Commission with code failed"}),
                            },
                            "device_command" if args["node_id"] == 9 => answer["result"] = json!({"status": 1}),
                            "device_command" if args["node_id"] == 8 => answer["result"] = json!({"commandResponseState": {"errorStateID": 2}}),
                            "write_attribute" => answer["result"] = json!([{"Path": {}, "Status": 135}]),
                            _ => {}
                        }
                        asked.lock().unwrap().push((name.into(), args));
                        // Somebody else's answer comes first.
                        ws.send(text(json!({"message_id": "other", "result": 7}))).await.unwrap();
                        ws.send(text(answer)).await.unwrap();
                    }
                });
            }
        });
        at
    }

    #[tokio::test]
    async fn a_lamp_behind_a_matter_server() {
        let (asked, (says, _)) = (Asked::default(), tokio::sync::broadcast::channel(16));
        let at = server(asked.clone(), says.clone()).await;
        let hub = Hub::new(crate::db::Db::memory(), std::env::temp_dir()).unwrap();
        let made = Made::new(&hub, Box::new(Matter)).unwrap();
        hub.add_adapter(made.clone());
        let connected = made.connect(&hub, None, Map::from_iter([("host".into(), json!(at))])).await.unwrap();
        assert_eq!(connected["found"], 1);
        let link = made.all()[0].link();
        let d = add(&hub, "matter", &format!("matter:{}:5", link.id)).await;
        assert_eq!((d.name.as_str(), d.kind.as_str()), ("Desk", "light"));
        until(&hub, &d.id, |d| d.state.get("on") == Some(&json!(false))).await;

        while says.receiver_count() == 0 || !asked.lock().unwrap().iter().any(|(name, _)| name == "start_listening") {
            sleep(Duration::from_millis(10)).await;
        }
        // Somebody presses the switch on the wall, after a few messages that change nothing here.
        for nonsense in [json!([]), json!("busy"), json!(7), json!({"event": "attribute_updated", "data": "busy"})] {
            says.send(nonsense).unwrap();
        }
        for (event, data) in
            [("server_info_updated", json!({})), ("attribute_updated", json!([77, "1/6/0", true])), ("attribute_updated", json!([5, "1/6/0", true]))]
        {
            says.send(json!({"event": event, "data": data})).unwrap();
        }
        until(&hub, &d.id, |d| d.state["on"] == true).await;
        // What it said before is not said once more.
        hub.edit(&d.id, |d| _ = d.state.insert("brightness".into(), json!(7))).unwrap();
        says.send(json!({"event": "attribute_updated", "data": [5, "1/6/0", false]})).unwrap();
        until(&hub, &d.id, |d| d.state["on"] == false).await;
        assert_eq!(hub.device(&d.id).unwrap().state["brightness"], 7);

        hub.command(&d.id, "on", json!(false)).await.unwrap();
        let order = json!({"node_id": 5, "endpoint_id": 1, "cluster_id": 6, "command_name": "Off", "payload": {}});
        assert!(asked.lock().unwrap().contains(&("device_command".into(), order)));

        // A lamp without power is shown as gone, and as there when it is back.
        let mut gone = node(5, json!({"1/6/0": true}));
        gone["available"] = json!(false);
        for (event, data) in [("node_updated", gone), ("node_removed", json!(5))] {
            // What the others tell while it is away is no reason to ask for everything.
            sleep(Duration::from_millis(600)).await;
            let before = asked.lock().unwrap().len();
            if event == "node_removed" {
                says.send(json!({"event": "attribute_updated", "data": [5, "1/8/0", 9]})).unwrap();
                sleep(Duration::from_millis(300)).await;
                assert_eq!(asked.lock().unwrap().len(), before);
            }
            says.send(json!({"event": event, "data": data})).unwrap();
            // The hub asks for the whole list again.
            for _ in 0..100 {
                if asked.lock().unwrap()[before..].iter().any(|(name, _)| name == "get_nodes") {
                    break;
                }
                sleep(Duration::from_millis(50)).await;
            }
            assert!(asked.lock().unwrap()[before..].iter().any(|(name, _)| name == "get_nodes"), "{event}");
        }
    }

    #[tokio::test]
    async fn a_new_device_is_taken_in_with_its_code() {
        let asked = Asked::default();
        let at = server(asked.clone(), tokio::sync::broadcast::channel(1).0).await;
        let link = Link { answers: Map::from_iter([("host".into(), json!(at))]), ..Default::default() };
        let add = async |list: &[(&str, &str)]| {
            let answers = list.iter().map(|(k, v)| (k.to_string(), json!(v))).collect();
            Matter.add(&Client::new(), &link, &answers).await.map_err(|e| e.to_string())
        };
        let lamp = add(&[("code", "3497-011 2332"), ("ssid", "Home"), ("wifi", "p4ss")]).await.unwrap();
        assert_eq!((lamp.name.as_str(), &lamp.state["on"]), ("Desk", &json!(true)));
        let commission = |code: &str, network: bool| json!({"code": code, "network_only": network, "discovery_timeout_s": 90});
        assert_eq!(
            *asked.lock().unwrap(),
            [
                ("set_wifi_credentials".into(), json!({"ssid": "Home", "credentials": "p4ss"})),
                ("commission_with_code".into(), commission("34970112332", false)),
            ]
        );
        assert!(add(&[("code", "bridge")]).await.unwrap_err().contains("2 devices are connected through it"));
        assert_eq!(asked.lock().unwrap().last().unwrap().1, commission("bridge", true), "without a Wi-Fi it must be in the network");
        let _ = add(&[("code", " MT:Y.K9-QAO00KA0648G00 ")]).await;
        assert_eq!(asked.lock().unwrap().last().unwrap().1["code"], "MT:Y.K9-QAO00KA0648G00", "there a hyphen is a digit");
        assert!(add(&[("code", "nothing")]).await.unwrap_err().contains("nothing the hub can show"));
        assert_eq!(add(&[("code", "0")]).await.unwrap_err(), "Matter: Commission with code failed");
        assert!(Matter.adds().iter().any(|n| n.id == "wifi" && n.secret && n.optional));

        // The server has passed the order on, but the device did not obey.
        let thermostat = super::super::tests::added(&one(json!({"1/6/0": true, "1/513/18": 2000})));
        let tell = async |d: &Device, cap: &str, v: Value| Matter.command(&Client::new(), &link, d, cap, &v).await.unwrap_err().to_string();
        assert_eq!(tell(&thermostat, "target_temperature", json!(20)).await, "The device refused, code 135.");
        let mut lost = thermostat.clone();
        lost.config["node"] = json!(9);
        assert_eq!(tell(&lost, "on", json!(true)).await, "The device refused, code 1.");
        lost.config["node"] = json!(8);
        assert_eq!(tell(&lost, "on", json!(true)).await, "The device refused, code 2.", "a programme that cannot start now");
        // Something else answers at that address.
        let other = super::super::tests::served(axum::Router::new()).await;
        let wrong = Link { answers: Map::from_iter([("host".into(), json!(other.trim_start_matches("http://")))]), ..Default::default() };
        assert_eq!(Matter.list(&Client::new(), &wrong).await.unwrap_err().to_string(), SERVER);
    }

    #[test]
    fn a_meter_without_a_reading_keeps_its_name() {
        let strip = |first: Value, half: Value| {
            let meter = json!([{"0": 0x0510}]);
            json!({"1/29/0": meter, "1/145/1": first, "1/144/8": 5000, "1/47/12": half, "2/29/0": meter, "2/145/1": {"0": 2_000_000}, "2/144/8": 7000, "2/47/12": 100})
        };
        let state = |attributes: Value| Value::Object(one(attributes).state);
        let all = json!({"energy": 1.0, "power": 5.0, "battery": 40.0, "energy_2": 2.0, "power_2": 7.0, "battery_2": 50.0});
        assert_eq!(state(strip(json!({"0": 1_000_000}), json!(80))), all);
        let silent = json!({"energy": null, "power": 5.0, "battery": null, "energy_2": 2.0, "power_2": 7.0, "battery_2": 50.0});
        assert_eq!(state(strip(Value::Null, Value::Null)), silent, "the other one does not go on in its place");
    }

    #[test]
    fn a_bridge_shows_every_device_behind_it() {
        let list = things(
            "a",
            &node(
                3,
                json!({
                    "0/40/1": "Hub maker", "1/29/0": [{"0": 14}], "1/29/3": [2, 3, 4],
                    "2/29/0": [{"0": 19}, {"0": 770}], "2/57/5": "Bedroom", "2/57/17": true, "2/1026/0": 2150,
                    "3/29/0": [{"0": 19}, {"0": 21}], "3/57/5": "Front door", "3/57/17": false, "3/69/0": false,
                    "4/29/0": [{"0": 19}, {"0": 67}], "4/57/5": "Sink", "4/69/0": false,
                }),
            ),
        );
        let short: Vec<_> =
            list.iter().map(|t| (t.key.as_str(), t.name.as_str(), t.kind.as_str(), t.online, Value::Object(t.state.clone()))).collect();
        assert_eq!(
            short,
            [
                ("matter:a:3:2", "Bedroom", "climate_sensor", true, json!({"temperature": 21.5})),
                ("matter:a:3:3", "Front door", "contact", false, json!({"contact": true})),
                ("matter:a:3:4", "Sink", "leak", true, json!({"leak": false})),
            ]
        );
    }
}
