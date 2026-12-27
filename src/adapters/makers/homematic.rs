//! Homematic IP Home Control Unit, Connect API 1.0.1 (Apache-2.0): https://github.com/homematicip/connect-api
//! That document leaves out what is inside a device. The names of its fields, and the units, come from Home Assistant's
//! `homematicip_cloud` (Apache-2.0), which reads the same objects from the maker's cloud.
use super::*;
use crate::adapters::{
    driven,
    mqtt::entities::{color, color_command, num, rgb},
};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::{ClientRequestBuilder, Message};

const ME: &str = "org.domochek.hub";
const NOT_ACCEPTED: &str = "The Home Control Unit did not accept the activation key. It works only once and for a short time: make a new one.";

/// A request to the unit and where its answer goes.
type Order = (&'static str, Value, oneshot::Sender<Result<Value>>);

pub struct Homematic {
    schemes: (&'static str, &'static str),
    /// The open connection of each link and the unit it goes to: nothing says that a unit lets one plugin in twice.
    lines: Mutex<HashMap<String, (String, mpsc::Sender<Order>)>>,
}
impl Default for Homematic {
    fn default() -> Self {
        Self { schemes: ("https", "wss"), lines: Mutex::default() }
    }
}

fn message(id: &str, kind: &str, body: Value) -> Message {
    Message::Text(json!({"pluginId": ME, "id": id, "type": kind, "body": body}).to_string().into())
}

impl Homematic {
    /// Passes orders on, and says what changed in the house, until the connection is lost.
    async fn talk(&self, link: &Link, mut orders: mpsc::Receiver<Order>, tx: Option<&Sender<Change>>) -> Result<()> {
        let url = format!("{}://{}", self.schemes.1, link.at(9001)?).parse().ok().context(ADDRESS)?;
        let request = ClientRequestBuilder::new(url)
            .with_header("authtoken", link.get("token"))
            .with_header("plugin-id", ME)
            .with_header("hmip-system-events", "true");
        let mut ws = home_socket(request).await?;
        ws.send(message(&new_id(), "PLUGIN_STATE_RESPONSE", json!({"pluginReadinessStatus": "READY"}))).await?;
        if let Some(tx) = tx {
            // Whatever happened before.
            tx.send(Change::Look).await?;
        }
        let mut asked: HashMap<String, oneshot::Sender<Result<Value>>> = HashMap::new();
        let (mut alive, mut heard) = (tokio::time::interval(Duration::from_secs(60)), tokio::time::Instant::now());
        loop {
            tokio::select! {
                Some((path, body, done)) = orders.recv() => {
                    let id = new_id();
                    ws.send(message(&id, "HMIP_SYSTEM_REQUEST", json!({"path": path, "body": body}))).await?;
                    asked.retain(|_, done| !done.is_closed());
                    asked.insert(id, done);
                }
                _ = alive.tick() => {
                    ensure!(heard.elapsed() < Duration::from_secs(150), SILENT);
                    ws.send(Message::Ping(Default::default())).await?;
                }
                said = ws.next() => {
                    heard = tokio::time::Instant::now();
                    let text = match said.context(SILENT)?.ok().context(SILENT)? {
                        Message::Text(text) => text,
                        Message::Close(_) => bail!(SILENT),
                        _ => continue,
                    };
                    let Ok(said) = serde_json::from_str::<Value>(&text) else { continue };
                    let id = said["id"].as_str().unwrap_or_default().to_string();
                    match said["type"].as_str().unwrap_or_default() {
                        "PLUGIN_STATE_REQUEST" => {
                            ws.send(message(&id, "PLUGIN_STATE_RESPONSE", json!({"pluginReadinessStatus": "READY"}))).await?;
                        }
                        "HMIP_SYSTEM_RESPONSE" => if let Some(done) = asked.remove(&id) {
                            let (code, body) = (said["body"]["code"].as_i64().unwrap_or(0), said["body"]["body"].clone());
                            let why = body["errorCode"].as_str().map_or(code.to_string(), |c| c.chars().take(60).collect());
                            let _ = done.send(if code == 200 { Ok(body) } else { Err(anyhow::anyhow!("The answer was an error: {why}")) });
                        },
                        "HMIP_SYSTEM_EVENT" => if let Some(tx) = tx {
                            for change in happened(&said["body"]["eventTransaction"]["events"]) {
                                tx.send(change).await?;
                            }
                        },
                        _ => {}
                    }
                }
            }
        }
    }

    async fn ask(&self, link: &Link, path: &'static str, body: Value) -> Result<Value> {
        let (done, answer) = oneshot::channel();
        // While the owner connects another unit in its place, the old one must not answer for it.
        let line = self.lines.lock().unwrap().get(&link.id).filter(|(unit, _)| *unit == link.host()).map(|(_, line)| line.clone());
        let answer = async { timeout(Duration::from_secs(10), answer).await.ok().and_then(Result::ok).context(SILENT)? };
        match line {
            Some(line) => {
                line.send((path, body, done)).await.ok().context(SILENT)?;
                answer.await
            }
            // Nobody listens yet: a connection for this one question.
            None => {
                let (line, orders) = mpsc::channel(1);
                line.send((path, body, done)).await.ok().context(SILENT)?;
                tokio::select! {
                    answer = answer => answer,
                    lost = self.talk(link, orders, None) => { lost?; bail!(SILENT) }
                }
            }
        }
    }
}

fn is(v: &Value, yes: &[&str], no: &[&str]) -> Value {
    json!(v.as_str().filter(|v| yes.contains(v) || no.contains(v)).map(|v| yes.contains(&v)))
}
/// Levels go from 0 to 1.
fn percent(v: &Value) -> Option<f64> {
    num(v).map(|v| (v.clamp(0., 1.) * 100.).round())
}

/// What one channel says. `None` if there is nothing in it for the owner, and what kind of device it is otherwise.
fn read(t: &mut Thing, ch: &Value) -> Option<&'static str> {
    let n = |name: &str| json!(num(&ch[name]));
    let (on, share) = (Capability::bool("on").writable(), |id: &str| Capability::number(id, "%").writable().range(0., 100.));
    let climate = |t: &mut Thing| {
        t.says(Capability::number("temperature", "°C"), n("actualTemperature"));
        t.says(Capability::number("humidity", "%"), n("humidity"));
    };
    Some(match ch["functionalChannelType"].as_str()? {
        "SWITCH_CHANNEL" | "SWITCH_MEASURING_CHANNEL" | "MULTI_MODE_INPUT_SWITCH_CHANNEL" => {
            t.can(on.clone());
            t.says(on, ch["on"].clone());
            t.says(Capability::number("power", "W"), n("currentPowerConsumption"));
            t.says(Capability::number("energy", "kWh"), n("energyCounter"));
            if ch["switchVisualization"] == "LIGHT" { "light" } else { "switch" }
        }
        "DIMMER_CHANNEL"
        | "MULTI_MODE_INPUT_DIMMER_CHANNEL"
        | "UNIVERSAL_DIMMING_CHANNEL"
        | "UNIVERSAL_LIGHT_CHANNEL"
        | "UNIVERSAL_LIGHT_GROUP_CHANNEL"
        | "EXTERNAL_UNIVERSAL_LIGHT_CHANNEL" => {
            t.can(on.clone());
            t.says(on, json!(ch["on"].as_bool().or(num(&ch["dimLevel"]).map(|l| l > 0.))));
            t.can(share("brightness"));
            t.says(share("brightness"), json!(percent(&ch["dimLevel"])));
            if ch.get("colorTemperature").is_some() {
                let ends = num(&ch["minimalColorTemperature"]).zip(num(&ch["maximumColorTemperature"])).filter(|(a, b)| a < b);
                let (min, max) = ends.unwrap_or((2000., 6500.));
                let white = Capability::number("color_temp", "K").writable().range(min, max);
                t.can(white.clone());
                t.says(white, n("colorTemperature"));
            }
            if ch.get("hue").is_some() {
                let paint = Capability { kind: "text".into(), ..Capability::number("color", "").writable() };
                let full = num(&ch["saturationLevel"]).map(|s| s.clamp(0., 1.) * 100.);
                t.can(paint.clone());
                t.says(paint, json!(num(&ch["hue"]).zip(full).and_then(|(h, s)| color("hs", &json!([h, s])))));
            }
            // It shines white or in a colour, and what it was before is over.
            for (id, other) in [("color", "colorTemperature"), ("color_temp", "hue")] {
                if num(&ch[other]).is_some() && t.caps.iter().any(|c| c.id == id) {
                    t.state.entry(id).or_insert(Value::Null);
                }
            }
            "light"
        }
        "SHUTTER_CHANNEL" | "BLIND_CHANNEL" | "MULTI_MODE_INPUT_BLIND_CHANNEL" | "SHADING_CHANNEL" => {
            // 1 is closed. While it moves nothing says in which direction.
            let level = if ch.get("primaryShadingLevel").is_some() { "primaryShadingLevel" } else { "shutterLevel" };
            let position = percent(&ch[level]).map(|p| 100. - p);
            let [status, action] = driven(true);
            t.can(action);
            let still = position.filter(|_| ch["processing"] != true);
            t.says(status, json!(still.map(|p| if p > 0. { "open" } else { "closed" })));
            t.can(share("position"));
            t.says(share("position"), json!(position));
            "cover"
        }
        "DOOR_CHANNEL" => {
            let [status, action] = driven(true);
            t.can(action);
            let state = match ch["doorState"].as_str().filter(|_| ch["processing"] != true) {
                Some("OPEN") => "open".into(),
                Some("CLOSED") => "closed".into(),
                // It can still go both ways.
                Some("VENTILATION_POSITION") => "stopped".into(),
                _ => Value::Null,
            };
            t.knows(status, state);
            "gate"
        }
        kind @ ("DOOR_LOCK_CHANNEL" | "DOOR_LOCK_PRO_CHANNEL" | "DOOR_LOCK_SENSOR_CHANNEL") => {
            let lock = Capability { writable: kind != "DOOR_LOCK_SENSOR_CHANNEL", ..Capability::bool("lock") };
            t.can(lock.clone());
            t.says(lock, is(&ch["lockState"], &["LOCKED"], &["UNLOCKED", "OPEN"]));
            "lock"
        }
        // An input that a wall button is wired to says "closed" as well.
        "MULTI_MODE_INPUT_CHANNEL" if ch["multiModeInputMode"] != "BINARY_BEHAVIOR" => return None,
        "SHUTTER_CONTACT_CHANNEL" | "CONTACT_INTERFACE_CHANNEL" | "ROTARY_HANDLE_CHANNEL" | "MULTI_MODE_INPUT_CHANNEL" => {
            t.can(Capability::bool("contact"));
            t.knows(Capability::bool("contact"), is(&ch["windowState"], &["OPEN", "TILTED"], &["CLOSED"]));
            "contact"
        }
        "MOTION_DETECTION_CHANNEL" | "PRESENCE_DETECTION_CHANNEL" => {
            t.says(Capability::bool("motion"), ch["motionDetected"].clone());
            t.says(Capability::bool("occupancy"), ch["presenceDetected"].clone());
            t.says(Capability::number("illuminance", "lx"), n("illumination"));
            "motion"
        }
        "SMOKE_DETECTOR_CHANNEL" => {
            // An intrusion alarm only makes the detector howl.
            let alarm = is(&ch["smokeDetectorAlarmType"], &["PRIMARY_ALARM", "SECONDARY_ALARM"], &["IDLE_OFF", "INTRUSION_ALARM"]);
            t.can(Capability::bool("smoke"));
            t.says(Capability::bool("smoke"), alarm);
            "smoke"
        }
        "WATER_SENSOR_CHANNEL" => {
            let wet = ["waterlevelDetected", "moistureDetected"].iter().filter_map(|k| ch[*k].as_bool()).reduce(|a, b| a || b);
            t.can(Capability::bool("leak"));
            t.says(Capability::bool("leak"), json!(wet));
            "leak"
        }
        "HEATING_THERMOSTAT_CHANNEL" => {
            t.says(Capability::number("temperature", "°C"), n("valveActualTemperature"));
            let valve = Capability { name: Some("Valve opening".into()), ..Capability::number("valve", "%") };
            t.says(valve, json!(percent(&ch["valvePosition"])));
            "climate_sensor"
        }
        "TEMPERATURE_SENSOR_2_EXTERNAL_DELTA_CHANNEL" => {
            t.says(Capability::number("temperature", "°C"), n("temperatureExternalOne"));
            t.says(Capability { name: Some("Second sensor".into()), ..Capability::number("temperature_2", "°C") }, n("temperatureExternalTwo"));
            "climate_sensor"
        }
        "CLIMATE_SENSOR_CHANNEL"
        | "CARBON_DIOXIDE_SENSOR_CHANNEL"
        | "WALL_MOUNTED_THERMOSTAT_PRO_CHANNEL"
        | "WALL_MOUNTED_THERMOSTAT_WITH_CARBON_CHANNEL"
        | "ANALOG_ROOM_CONTROL_CHANNEL"
        | "TEMPERATURE_SENSOR_CHANNEL"
        | "LIGHT_SENSOR_CHANNEL"
        | "PARTICULATE_MATTER_SENSOR_CHANNEL"
        | "SOIL_MOISTURE_SENSOR_INTERFACE_CHANNEL" => {
            climate(t);
            t.says(Capability::number("co2", "ppm"), n("carbonDioxideConcentration"));
            t.says(Capability::number("pm25", "µg/m³"), n("particulateMassConcentrationTwoPointFive"));
            t.says(Capability::number("illuminance", "lx"), n("currentIllumination"));
            t.says(Capability::number("soil_moisture", "%"), n("soilMoisture"));
            t.says(Capability::number("temperature", "°C"), n("soilTemperature"));
            "climate_sensor"
        }
        "WEATHER_SENSOR_CHANNEL" | "WEATHER_SENSOR_PLUS_CHANNEL" | "WEATHER_SENSOR_PRO_CHANNEL" | "RAIN_DETECTION_CHANNEL" => {
            climate(t);
            t.says(Capability::number("illuminance", "lx"), n("illumination"));
            t.says(Capability::number("wind_speed", "m/s"), json!(num(&ch["windSpeed"]).map(|kmh| (kmh / 0.36).round() / 10.)));
            t.says(Capability::number("wind_direction", "°"), n("windDirection"));
            t.says(Capability::number("rain", "mm"), n("todayRainCounter"));
            t.says(Capability { name: Some("It is raining".into()), ..Capability::bool("raining") }, ch["raining"].clone());
            "weather"
        }
        "ENERGY_SENSORS_INTERFACE_CHANNEL" if ch["connectedEnergySensorType"] == "ES_GAS" => {
            t.says(Capability::number("gas", "m³"), n("gasVolume"));
            t.says(Capability::number("flow", "m³/h"), n("currentGasFlow"));
            "gas_meter"
        }
        "ENERGY_SENSORS_INTERFACE_CHANNEL" => {
            t.says(Capability::number("power", "W"), n("currentPowerConsumption"));
            let sum = |of: &[&str]| {
                let counters = ["One", "Two", "Three"].map(|i| (format!("energyCounter{i}Type"), format!("energyCounter{i}")));
                let these = counters.iter().filter(|(kind, _)| ch[kind].as_str().is_some_and(|k| of.contains(&k)));
                // Without one of its parts the sum would jump down, and up again afterwards.
                these.map(|(_, value)| num(&ch[value])).reduce(|a, b| Some(a? + b?)).flatten()
            };
            let used = ["ENERGY_COUNTER_USAGE_HIGH_TARIFF", "ENERGY_COUNTER_USAGE_LOW_TARIFF"];
            t.says(Capability::number("energy", "kWh"), json!(sum(&used)));
            t.says(Capability::number("energy_export", "kWh"), json!(sum(&["ENERGY_COUNTER_INPUT_SINGLE_TARIFF"])));
            "meter"
        }
        "WATERING_ACTUATOR_CHANNEL" => {
            t.can(on.clone());
            t.says(on, ch["wateringActive"].clone());
            // Litres per minute, and litres.
            t.says(Capability::number("flow", "m³/h"), json!(num(&ch["waterFlow"]).map(|l| l * 0.06)));
            t.says(Capability::number("water", "m³"), json!(num(&ch["waterVolume"]).map(|l| l / 1000.)));
            "sprinkler"
        }
        "MAINS_FAILURE_CHANNEL" => {
            t.says(Capability { name: Some("Power failure".into()), ..Capability::bool("power_failure") }, ch["powerMainsFailure"].clone());
            "other"
        }
        "IMPULSE_OUTPUT_CHANNEL" => {
            t.can(Capability::list("action", "action", &["press"]).writable());
            "switch"
        }
        _ => return None,
    })
}

/// Channels that the owner switches one by one, or that are wired to something of their own, are devices of their own. This
/// decides their keys, so a kind of channel must never change sides.
fn alone(kind: &str) -> bool {
    let end = |s: &str| kind.ends_with(s);
    end("SWITCH_CHANNEL")
        || end("SWITCH_MEASURING_CHANNEL")
        || end("DIMMER_CHANNEL")
        || end("DIMMING_CHANNEL")
        || end("BLIND_CHANNEL")
        || kind.contains("UNIVERSAL_LIGHT")
        || ["SHUTTER_CHANNEL", "SHADING_CHANNEL", "DOOR_CHANNEL", "DOOR_LOCK_CHANNEL", "DOOR_LOCK_PRO_CHANNEL"].contains(&kind)
        || ["MULTI_MODE_INPUT_CHANNEL", "WATERING_ACTUATOR_CHANNEL", "IMPULSE_OUTPUT_CHANNEL"].contains(&kind)
}

fn of_device(d: &Value) -> Vec<Thing> {
    let Some(id) = d["id"].as_str().filter(|id| plain(id)) else { return vec![] };
    let text = |v: &Value| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    let (label, model) = (text(&d["label"]).unwrap_or("Homematic IP".into()), text(&d["modelType"]));
    let mut channels: Vec<(u64, &Value)> =
        d["functionalChannels"].as_object().into_iter().flatten().filter_map(|(i, c)| Some((i.parse().ok()?, c))).collect();
    channels.sort_by_key(|(i, _)| *i);
    let base = channels.first().filter(|(i, _)| *i == 0).map_or(&Value::Null, |(_, c)| c);
    let online = base["unreach"] != true;
    let mut out: Vec<Thing> = vec![];
    for (i, ch) in channels.iter().take(100) {
        let kind = ch["functionalChannelType"].as_str().unwrap_or_default();
        let key = if alone(kind) { format!("homematic:{id}:{i}") } else { format!("homematic:{id}") };
        let mut t = out.iter().find(|t| t.key == key).cloned().unwrap_or_else(|| Thing::new(key.clone(), label.clone(), ""));
        let Some(kind_of) = read(&mut t, ch).filter(|_| !t.caps.is_empty()) else { continue };
        if t.kind.is_empty() {
            // Theirs is written with one G for the switches and with two for the rest.
            let plug = d["type"].as_str().is_some_and(|d| d.starts_with("PLUGABLE") || d.starts_with("PLUGGABLE"));
            t.kind = if kind_of == "switch" && plug { "plug" } else { kind_of }.into();
            t.config = Map::from_iter([("device".into(), json!(id)), ("channel".into(), json!(i)), ("type".into(), json!(kind))]);
        }
        if alone(kind)
            && let Some(own) = text(&ch["label"])
        {
            t.name = own;
        }
        (t.model, t.online) = (model.clone(), online);
        out.retain(|o| o.key != key);
        out.push(t);
    }
    // Several channels without names of their own are told apart by their numbers.
    let same = out.iter().filter(|t| t.name == label && alone(t.config["type"].as_str().unwrap_or_default())).count();
    for t in &mut out {
        if same > 1 && t.name == label && alone(t.config["type"].as_str().unwrap_or_default()) {
            t.name = format!("{label} {}", t.config["channel"]);
        }
        t.says(Capability { name: Some("Battery is low".into()), ..Capability::bool("battery_low") }, base["lowBat"].clone());
    }
    out
}

/// A room with its radiators, floor heating and wall thermostats: temperatures are set for all of them together.
fn of_group(g: &Value) -> Option<Thing> {
    let id = g["id"].as_str().filter(|id| plain(id) && g["type"] == "HEATING")?;
    let mut t = Thing::new(format!("homematic:{id}"), g["label"].as_str().unwrap_or("Homematic IP"), "thermostat");
    t.model = Some("Heating group".into());
    t.online = g["unreach"] != true;
    let (min, max) = num(&g["minTemperature"]).zip(num(&g["maxTemperature"])).filter(|(a, b)| a < b).unwrap_or((5., 30.));
    let target = Capability { step: Some(0.5), ..Capability::number("target_temperature", "°C") }.writable().range(min, max);
    t.can(target.clone());
    t.says(target, json!(num(&g["setPointTemperature"])));
    t.says(Capability::number("temperature", "°C"), json!(num(&g["actualTemperature"])));
    t.says(Capability::number("humidity", "%"), json!(num(&g["humidity"])));
    let by_hand = if g["cooling"] == true { "cool" } else { "heat" };
    let mode = match g["controlMode"].as_str() {
        _ if g["boostMode"] == true => Some("boost"),
        Some("AUTOMATIC") => Some("auto"),
        Some("MANUAL") => Some(by_hand),
        Some("ECO") => Some("eco"),
        _ => None,
    };
    // Eco is what the whole home does while nobody is there: no group can be told to.
    t.says(Capability::list("mode", "enum", &["auto", by_hand, "boost"]).writable(), json!(mode));
    t.config.insert("group".into(), json!(id));
    Some(t)
}

fn things(state: &Value) -> Vec<Thing> {
    let all = |what: &str| state[what].as_object().into_iter().flat_map(|o| o.values()).take(2000);
    all("devices").flat_map(of_device).chain(all("groups").filter_map(of_group)).collect()
}

fn happened(events: &Value) -> Vec<Change> {
    let mut out = vec![];
    for e in events.as_object().into_iter().flat_map(|e| e.values()).take(500) {
        let now = match e["pushEventType"].as_str() {
            Some("DEVICE_CHANGED") => of_device(&e["device"]),
            Some("GROUP_CHANGED") => of_group(&e["group"]).into_iter().collect(),
            _ => continue,
        };
        // A reading would call it reachable. A group that has begun to cool offers other modes and is told so in another way.
        out.extend(now.into_iter().map(|t| match t {
            t if !t.online => Change::Look,
            t if t.config.contains_key("group") => Change::Is(t),
            t => Change::Says { key: t.key, state: t.state },
        }));
    }
    out
}

/// Which paths are asked with what, in this order.
fn orders(link: &Link, d: &Device, cap: &str, value: &Value) -> Result<Vec<(&'static str, Value)>> {
    let number = || value.as_f64().context("a number is needed");
    let word = value.as_str().unwrap_or_default();
    if let Some(group) = d.config["group"].as_str() {
        let boost = |on: bool| ("/hmip/group/heating/setBoost", json!({"groupId": group, "boost": on}));
        let mode = |m: &str| ("/hmip/group/heating/setControlMode", json!({"groupId": group, "controlMode": m}));
        let mut out = match (cap, word) {
            ("target_temperature", _) => {
                let warm = (number()? * 2.).round() / 2.;
                return Ok(vec![("/hmip/group/heating/setSetPointTemperature", json!({"groupId": group, "setPointTemperature": warm}))]);
            }
            ("mode", "boost") => return Ok(vec![boost(true)]),
            ("mode", "auto") => vec![mode("AUTOMATIC")],
            ("mode", "heat" | "cool") => vec![mode("MANUAL")],
            _ => bail!("the device cannot do that"),
        };
        if d.state.get("mode") == Some(&json!("boost")) {
            out.insert(0, boost(false));
        }
        return Ok(out);
    }
    let kind = d.config["type"].as_str().unwrap_or_default();
    let body = |more: Value| {
        let mut all = json!({"deviceId": d.config["device"], "channelIndex": d.config["channel"]});
        all.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap_or_default());
        all
    };
    let bright = d.state.get("brightness").and_then(Value::as_f64).filter(|b| *b >= 1.).unwrap_or(100.) / 100.;
    let closed = |level: f64| match kind {
        "SHADING_CHANNEL" => ("/hmip/device/control/setPrimaryShadingLevel", body(json!({"primaryShadingLevel": level}))),
        _ => ("/hmip/device/control/setShutterLevel", body(json!({"shutterLevel": level}))),
    };
    let dim = |level: f64| ("/hmip/device/control/setDimLevel", body(json!({"dimLevel": level})));
    Ok(vec![match (kind, cap, word) {
        ("WATERING_ACTUATOR_CHANNEL", "on", _) => ("/hmip/device/control/setWateringSwitchState", body(json!({"wateringActive": value == true}))),
        (k, "on", _) if k.contains("SWITCH") => ("/hmip/device/control/setSwitchState", body(json!({"on": value == true}))),
        (_, "on", _) => dim(if value == true { bright } else { 0. }),
        (_, "brightness", _) => dim(number()?.clamp(0., 100.) / 100.),
        (_, "color_temp", _) => {
            let kelvin = number()?.clamp(1000., 10_000.).round() as i64;
            ("/hmip/device/control/setColorTemperatureDimLevel", body(json!({"colorTemperature": kelvin, "dimLevel": bright})))
        }
        (_, "color", _) => {
            let hs = color_command("hs", rgb(value).context("a color is needed")?);
            let (h, s) = (hs["h"].as_f64().unwrap_or(0.).round() as i64 % 360, hs["s"].as_f64().unwrap_or(0.) / 100.);
            ("/hmip/device/control/setHueSaturationDimLevel", body(json!({"hue": h, "saturationLevel": s, "dimLevel": bright})))
        }
        ("DOOR_CHANNEL", "action", "open" | "stop" | "close") => {
            ("/hmip/device/control/sendDoorCommand", body(json!({"doorCommand": word.to_uppercase()})))
        }
        (_, "position", _) => closed(1. - number()?.clamp(0., 100.) / 100.),
        (_, "action", "open") => closed(0.),
        (_, "action", "close") => closed(1.),
        (_, "action", "stop") => ("/hmip/device/control/stop", body(json!({}))),
        (_, "action", "press") => ("/hmip/device/control/startImpulse", body(json!({}))),
        (_, "lock", _) => {
            let state = if value == true { "LOCKED" } else { "UNLOCKED" };
            ("/hmip/device/control/setLockState", body(json!({"targetLockState": state, "authorizationPin": link.get("pin")})))
        }
        _ => bail!("the device cannot do that"),
    }])
}

#[async_trait]
impl Maker for Homematic {
    fn about(&self) -> About {
        let pin = Need { optional: true, ..secret("pin", "PIN of the door lock, if you have one") };
        About {
            id: "homematic",
            name: "Homematic IP",
            cloud: false,
            kind: "other",
            needs: vec![host(), secret("key", "Activation key"), pin],
            mdns: None,
        }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        let ask = async |path: &str, body: Value| {
            let url = format!("{}://{}/hmip/auth/{path}", self.schemes.0, link.at(6969)?);
            let (status, body) = answer(http.post(url).header("VERSION", "12").json(&body)).await?;
            ensure!(!status.is_client_error(), NOT_ACCEPTED);
            Ok(serde_json::from_slice::<Value>(&good(status, body)?).unwrap_or_default())
        };
        let key = link.get("key");
        let name = json!({"de": "Domochek", "en": "Domochek"});
        let token = ask("requestConnectApiAuthToken", json!({"activationKey": key, "pluginId": ME, "friendlyName": name})).await?;
        let token = token["authToken"].as_str().context(NOT_ACCEPTED)?;
        ask("confirmConnectApiAuthToken", json!({"activationKey": key, "authToken": token})).await?;
        Ok(Step::Done(Map::from_iter([("token".into(), json!(token))])))
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        Ok(things(&self.ask(link, "/hmip/home/getSystemState", json!({})).await?))
    }
    async fn command(&self, _: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        for (path, body) in orders(link, d, cap, value)? {
            self.ask(link, path, body).await?;
        }
        Ok(())
    }
    async fn listen(&self, _: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let (line, orders) = mpsc::channel(16);
        self.lines.lock().unwrap().insert(link.id.clone(), (link.host(), line.clone()));
        // Also when the hub stops listening in the middle of it, unless somebody else listens already.
        struct Gone<'a>(&'a Homematic, &'a str, mpsc::WeakSender<Order>);
        impl Drop for Gone<'_> {
            fn drop(&mut self) {
                let mut lines = self.0.lines.lock().unwrap();
                if self.2.upgrade().is_some_and(|mine| lines.get(self.1).is_some_and(|(_, l)| l.same_channel(&mine))) {
                    lines.remove(self.1);
                }
            }
        }
        let _gone = Gone(self, &link.id, line.downgrade());
        drop(line);
        self.talk(link, orders, Some(&tx)).await
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(3600)
    }
}

#[cfg(test)]
mod tests {
    use super::{super::lifx::tests::added, *};
    use axum::{
        Json, Router,
        extract::ws,
        http::HeaderMap,
        routing::{get, post},
    };

    fn device(id: &str, label: &str, base: Value, channels: &[(&str, Value)]) -> Value {
        let mut all = Map::from_iter([("0".into(), base)]);
        for (i, (kind, ch)) in channels.iter().enumerate() {
            let mut ch = ch.clone();
            ch["functionalChannelType"] = json!(kind);
            all.insert((i + 1).to_string(), ch);
        }
        json!({"id": id, "label": label, "modelType": "HmIP-X", "type": "FULL_FLUSH_X", "functionalChannels": all})
    }
    fn house() -> Value {
        let base = json!({"functionalChannelType": "DEVICE_BASE", "unreach": false, "lowBat": null});
        let mut plug = device(
            "P1",
            "Lamp",
            base.clone(),
            &[("SWITCH_MEASURING_CHANNEL", json!({"on": true, "currentPowerConsumption": 7.5, "energyCounter": 1.25}))],
        );
        plug["type"] = json!("PLUGABLE_SWITCH_MEASURING");
        let two = [
            ("SWITCH_CHANNEL", json!({"on": false})),
            ("SWITCH_CHANNEL", json!({"on": true, "label": "Fan"})),
            ("SWITCH_CHANNEL", json!({"on": null})),
        ];
        let wall = [
            ("MULTI_MODE_INPUT_CHANNEL", json!({"multiModeInputMode": "KEY_BEHAVIOR", "windowState": "CLOSED"})),
            ("BLIND_CHANNEL", json!({"shutterLevel": 0.3, "slatsLevel": 1.0, "processing": false})),
        ];
        let radiator = [("HEATING_THERMOSTAT_CHANNEL", json!({"valveActualTemperature": 20.4, "valvePosition": 0.35}))];
        let meter = [(
            "ENERGY_SENSORS_INTERFACE_CHANNEL",
            json!({"connectedEnergySensorType": "ES_IEC", "currentPowerConsumption": 410.0,
            "energyCounterOne": 100.5, "energyCounterOneType": "ENERGY_COUNTER_USAGE_HIGH_TARIFF", "energyCounterTwo": 20.0,
            "energyCounterTwoType": "ENERGY_COUNTER_USAGE_LOW_TARIFF", "energyCounterThree": 7.0, "energyCounterThreeType": "ENERGY_COUNTER_INPUT_SINGLE_TARIFF"}),
        )];
        json!({"home": {}, "devices": {
            "P1": plug,
            "S1": device("S1", "Box", base.clone(), &two),
            "B1": device("B1", "Blind", base.clone(), &wall),
            "R1": device("R1", "Radiator", json!({"unreach": true, "lowBat": true}), &radiator),
            "L1": device("L1", "Strip", base.clone(), &[("UNIVERSAL_LIGHT_CHANNEL",
                json!({"on": true, "dimLevel": 0.4, "colorTemperature": null, "hue": 120, "saturationLevel": 1.0}))]),
            "D1": device("D1", "Door", base.clone(), &[("DOOR_LOCK_CHANNEL", json!({"lockState": "LOCKED"}))]),
            "M1": device("M1", "Meter", base, &meter),
            "odd": {"id": "a/b"}, "empty": {"id": "E1", "functionalChannels": {"1": 3, "x": {}}}
        }, "groups": {
            "g1": {"id": "g1", "type": "HEATING", "label": "Bath", "actualTemperature": 21.7, "setPointTemperature": 22.0, "humidity": 48,
                "controlMode": "AUTOMATIC", "boostMode": false},
            "g2": {"id": "g2", "type": "META", "label": "Bath"}
        }})
    }

    #[test]
    fn half_a_tariff_is_no_total() {
        let mut house = house();
        house["devices"]["M1"]["functionalChannels"]["1"]["energyCounterTwo"] = Value::Null;
        let all = things(&house);
        let meter = all.iter().find(|t| t.kind == "meter").unwrap();
        assert_eq!((meter.state.get("energy"), &meter.state["energy_export"]), (None, &json!(7.0)));
    }

    #[test]
    fn channels_become_devices() {
        let all = things(&house());
        let is = |key: &str, name: &str, kind: &str, state: Value| {
            let t = all.iter().find(|t| t.key == format!("homematic:{key}")).unwrap_or_else(|| panic!("{key}"));
            assert_eq!((t.name.as_str(), t.kind.as_str(), Value::Object(t.state.clone())), (name, kind, state));
        };
        is("P1:1", "Lamp", "plug", json!({"on": true, "power": 7.5, "energy": 1.25}));
        is("S1:1", "Box 1", "switch", json!({"on": false}));
        is("S1:2", "Fan", "switch", json!({"on": true}));
        is("S1:3", "Box 3", "switch", json!({}));
        is("B1:2", "Blind", "cover", json!({"position": 70.0, "status": "open"}));
        is("R1", "Radiator", "climate_sensor", json!({"temperature": 20.4, "valve": 35.0, "battery_low": true}));
        is("L1:1", "Strip", "light", json!({"on": true, "brightness": 40.0, "color": "#00ff00", "color_temp": null}));
        is("D1:1", "Door", "lock", json!({"lock": true}));
        is("M1", "Meter", "meter", json!({"power": 410.0, "energy": 120.5, "energy_export": 7.0}));
        is("g1", "Bath", "thermostat", json!({"temperature": 21.7, "target_temperature": 22.0, "humidity": 48.0, "mode": "auto"}));
        assert_eq!(all.len(), 10, "a wall button is not a contact");
        assert!(!all.iter().find(|t| t.key == "homematic:R1").unwrap().online);
        let events = json!({"0": {"pushEventType": "DEVICE_CHANGED", "device": house()["devices"]["P1"]},
            "1": {"pushEventType": "DEVICE_CHANGED", "device": house()["devices"]["R1"]}, "2": {"pushEventType": "HOME_CHANGED"}});
        assert!(matches!(&happened(&events)[..], [Change::Says { key, .. }, Change::Look] if key == "homematic:P1:1"));
        // A group that cools now offers that.
        let mut group = house()["groups"]["g1"].clone();
        (group["cooling"], group["controlMode"]) = (json!(true), json!("MANUAL"));
        let events = json!({"0": {"pushEventType": "GROUP_CHANGED", "group": group}});
        assert!(
            matches!(&happened(&events)[..], [Change::Is(t)] if t.state["mode"] == "cool" && t.caps.iter().any(|c| c.options.iter().any(|o| o == "cool")))
        );
        // Green, and then white: the colour does not stay.
        let mut lamp = house()["devices"]["L1"].clone();
        for ch in lamp["functionalChannels"].as_object_mut().unwrap().values_mut().filter(|c| c.get("hue").is_some()) {
            (ch["colorTemperature"], ch["hue"], ch["saturationLevel"]) = (json!(2700), Value::Null, Value::Null);
        }
        let events = json!({"0": {"pushEventType": "DEVICE_CHANGED", "device": lamp}});
        assert!(matches!(&happened(&events)[..], [Change::Says { state, .. }] if state["color"].is_null() && state["color_temp"] == 2700.0));
    }

    #[test]
    fn commands_for_channels_and_rooms() {
        let (all, mut link) = (things(&house()), Link::default());
        link.answers.insert("pin".into(), json!("1234"));
        let say = |key: &str, cap: &str, v: Value| {
            let d = added(all.iter().find(|t| t.key == format!("homematic:{key}")).unwrap());
            let (path, body) = orders(&link, &d, cap, &v).unwrap().remove(0);
            (path.rsplit_once('/').unwrap().1, body)
        };
        let to = |id: &str, ch: u8, more: Value| {
            let mut all = json!({"deviceId": id, "channelIndex": ch});
            all.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            all
        };
        assert_eq!(say("S1:2", "on", json!(false)), ("setSwitchState", to("S1", 2, json!({"on": false}))));
        assert_eq!(say("L1:1", "on", json!(true)), ("setDimLevel", to("L1", 1, json!({"dimLevel": 0.4}))));
        let red = json!({"hue": 0, "saturationLevel": 1.0, "dimLevel": 0.4});
        assert_eq!(say("L1:1", "color", json!("#ff0000")), ("setHueSaturationDimLevel", to("L1", 1, red)));
        assert_eq!(say("B1:2", "position", json!(100)), ("setShutterLevel", to("B1", 2, json!({"shutterLevel": 0.0}))));
        assert_eq!(say("B1:2", "action", json!("stop")), ("stop", to("B1", 2, json!({}))));
        let open = json!({"targetLockState": "UNLOCKED", "authorizationPin": "1234"});
        assert_eq!(say("D1:1", "lock", json!(false)), ("setLockState", to("D1", 1, open)));
        let warm = json!({"groupId": "g1", "setPointTemperature": 21.5});
        assert_eq!(say("g1", "target_temperature", json!(21.4)), ("setSetPointTemperature", warm));
        assert_eq!(say("g1", "mode", json!("heat")), ("setControlMode", json!({"groupId": "g1", "controlMode": "MANUAL"})));
    }

    #[tokio::test]
    async fn the_hub_is_let_in_asks_and_hears() {
        let serve = |mut s: ws::WebSocket| async move {
            let said = |s: Option<Result<ws::Message, axum::Error>>| match s {
                Some(Ok(ws::Message::Text(t))) => serde_json::from_str::<Value>(&t).ok(),
                Some(Ok(_)) => Some(Value::Null),
                _ => None,
            };
            while let Some(ask) = said(s.recv().await) {
                let answer = match (ask["type"].as_str().unwrap_or_default(), ask["body"]["path"].as_str().unwrap_or_default()) {
                    ("PLUGIN_STATE_RESPONSE", _) => {
                        assert_eq!((&ask["pluginId"], &ask["body"]["pluginReadinessStatus"]), (&json!(ME), &json!("READY")));
                        continue;
                    }
                    ("HMIP_SYSTEM_REQUEST", "/hmip/home/getSystemState") => json!({"code": 200, "body": house()}),
                    ("HMIP_SYSTEM_REQUEST", "/hmip/device/control/setSwitchState") => {
                        let event = json!({"type": "HMIP_SYSTEM_EVENT", "id": "e", "body": {"eventTransaction": {"events": {"0": {
                            "pushEventType": "GROUP_CHANGED", "group": house()["groups"]["g1"]}}}}});
                        s.send(ws::Message::Text(event.to_string().into())).await.unwrap();
                        json!({"code": 200})
                    }
                    ("HMIP_SYSTEM_REQUEST", _) => json!({"code": 400, "body": {"errorCode": "INVALID_REQUEST"}}),
                    _ => continue,
                };
                let answer = json!({"id": ask["id"], "type": "HMIP_SYSTEM_RESPONSE", "body": answer});
                s.send(ws::Message::Text(answer.to_string().into())).await.unwrap();
            }
        };
        let app = Router::new()
            .route(
                "/hmip/auth/requestConnectApiAuthToken",
                post(|h: HeaderMap, Json(v): Json<Value>| async move {
                    assert!(h["version"] == "12" && v["friendlyName"]["de"].is_string());
                    if v["activationKey"] == "k3y" { Ok(Json(json!({"authToken": "t0k"}))) } else { Err(StatusCode::BAD_REQUEST) }
                }),
            )
            .route("/hmip/auth/confirmConnectApiAuthToken", post(|| async { Json(json!({"clientId": "c"})) }))
            .route(
                "/",
                get(move |h: HeaderMap, up: ws::WebSocketUpgrade| async move {
                    if h["authtoken"] == "t0k" && h["plugin-id"] == ME { Ok(up.on_upgrade(serve)) } else { Err(StatusCode::UNAUTHORIZED) }
                }),
            );
        let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut link = super::super::lifx::tests::link(tcp.local_addr().unwrap(), &[("token", "old")]);
        tokio::spawn(async move { axum::serve(tcp, app).await.unwrap() });
        let maker = Arc::new(Homematic { schemes: ("http", "ws"), ..Default::default() });
        let http = Client::new();
        assert_eq!(maker.list(&http, &link).await.unwrap_err().to_string(), SIGN_IN);
        link.answers.insert("key".into(), json!("used"));
        assert_eq!(maker.connect(&http, &link).await.err().unwrap().to_string(), NOT_ACCEPTED);
        link.answers.insert("key".into(), json!("k3y"));
        let Step::Done(keys) = maker.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys = keys;

        // Without and with an open connection.
        assert_eq!(maker.list(&http, &link).await.unwrap().len(), 10);
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let (two, all) = (maker.clone(), link.clone());
        let listening = tokio::spawn(async move { two.listen(&Client::new(), &all, tx).await });
        assert!(matches!(rx.recv().await, Some(Change::Look)));
        let all = maker.list(&http, &link).await.unwrap();
        let fan = added(all.iter().find(|t| t.key == "homematic:S1:2").unwrap());
        maker.command(&http, &link, &fan, "on", &json!(false)).await.unwrap();
        assert!(matches!(rx.recv().await, Some(Change::Is(t)) if t.key == "homematic:g1"));
        let door = added(all.iter().find(|t| t.key == "homematic:D1:1").unwrap());
        let refused = maker.command(&http, &link, &door, "lock", &json!(false)).await.unwrap_err().to_string();
        assert_eq!(refused, "The answer was an error: INVALID_REQUEST");
        let mut other = link.clone();
        other.answers.insert("host".into(), json!("127.0.0.99"));
        assert!(maker.list(&http, &other).await.is_err(), "the old unit answers for no other one");
        listening.abort();
        let _ = listening.await;
        assert!(maker.lines.lock().unwrap().is_empty());
    }

    /// `{type of the channel, what it says, kind, state}`, one device each.
    #[test]
    fn every_other_channel_with_its_units() {
        let room = json!({"actualTemperature": 21.4, "humidity": 48, "carbonDioxideConcentration": 700, "soilMoisture": null});
        for (kind, says, ours, state) in [
            ("DIMMER_CHANNEL", json!({"dimLevel": 0.25}), "light", json!({"on": true, "brightness": 25.0})),
            (
                "UNIVERSAL_LIGHT_CHANNEL",
                json!({"on": false, "dimLevel": 0, "colorTemperature": 3000, "minimalColorTemperature": 2200, "maximumColorTemperature": 5000}),
                "light",
                json!({"on": false, "brightness": 0.0, "color_temp": 3000.0}),
            ),
            ("SHADING_CHANNEL", json!({"primaryShadingLevel": 1.0}), "cover", json!({"position": 0.0, "status": "closed"})),
            ("SHUTTER_CHANNEL", json!({"shutterLevel": 0.5, "processing": true}), "cover", json!({"position": 50.0, "status": null})),
            ("DOOR_CHANNEL", json!({"doorState": "VENTILATION_POSITION"}), "gate", json!({"status": "stopped"})),
            ("DOOR_CHANNEL", json!({"doorState": "CLOSED"}), "gate", json!({"status": "closed"})),
            ("DOOR_CHANNEL", json!({"doorState": "POSITION_UNKNOWN"}), "gate", json!({"status": null})),
            ("SHUTTER_CONTACT_CHANNEL", json!({"windowState": "TILTED"}), "contact", json!({"contact": true})),
            (
                "MULTI_MODE_INPUT_CHANNEL",
                json!({"multiModeInputMode": "BINARY_BEHAVIOR", "windowState": "CLOSED"}),
                "contact",
                json!({"contact": false}),
            ),
            (
                "MOTION_DETECTION_CHANNEL",
                json!({"motionDetected": true, "illumination": 12.5}),
                "motion",
                json!({"motion": true, "illuminance": 12.5}),
            ),
            ("PRESENCE_DETECTION_CHANNEL", json!({"presenceDetected": false}), "motion", json!({"occupancy": false})),
            ("SMOKE_DETECTOR_CHANNEL", json!({"smokeDetectorAlarmType": "SECONDARY_ALARM"}), "smoke", json!({"smoke": true})),
            ("SMOKE_DETECTOR_CHANNEL", json!({"smokeDetectorAlarmType": "INTRUSION_ALARM"}), "smoke", json!({"smoke": false})),
            ("WATER_SENSOR_CHANNEL", json!({"waterlevelDetected": false, "moistureDetected": true}), "leak", json!({"leak": true})),
            ("WATER_SENSOR_CHANNEL", json!({}), "leak", json!({})),
            (
                "TEMPERATURE_SENSOR_2_EXTERNAL_DELTA_CHANNEL",
                json!({"temperatureExternalOne": 55.5, "temperatureExternalTwo": 40}),
                "climate_sensor",
                json!({"temperature": 55.5, "temperature_2": 40.0}),
            ),
            ("WALL_MOUNTED_THERMOSTAT_WITH_CARBON_CHANNEL", room, "climate_sensor", json!({"temperature": 21.4, "humidity": 48.0, "co2": 700.0})),
            (
                "SOIL_MOISTURE_SENSOR_INTERFACE_CHANNEL",
                json!({"soilMoisture": 33, "soilTemperature": 9.5}),
                "climate_sensor",
                json!({"soil_moisture": 33.0, "temperature": 9.5}),
            ),
            (
                "WEATHER_SENSOR_PRO_CHANNEL",
                json!({"actualTemperature": -3.5, "windSpeed": 36.0, "windDirection": 270, "todayRainCounter": 1.8, "raining": true}),
                "weather",
                json!({"temperature": -3.5, "wind_speed": 10.0, "wind_direction": 270.0, "rain": 1.8, "raining": true}),
            ),
            (
                "ENERGY_SENSORS_INTERFACE_CHANNEL",
                json!({"connectedEnergySensorType": "ES_GAS", "gasVolume": 1034.5, "currentGasFlow": 0.4}),
                "gas_meter",
                json!({"gas": 1034.5, "flow": 0.4}),
            ),
            (
                "WATERING_ACTUATOR_CHANNEL",
                json!({"wateringActive": true, "waterFlow": 10, "waterVolume": 250}),
                "sprinkler",
                json!({"on": true, "flow": 0.6, "water": 0.25}),
            ),
            ("MAINS_FAILURE_CHANNEL", json!({"powerMainsFailure": false}), "other", json!({"power_failure": false})),
            ("IMPULSE_OUTPUT_CHANNEL", json!({}), "switch", json!({})),
        ] {
            let all = of_device(&device("X1", "It", json!({}), &[(kind, says.clone())]));
            assert_eq!(all.iter().map(|t| (t.kind.as_str(), Value::Object(t.state.clone()))).collect::<Vec<_>>(), [(ours, state)], "{kind} {says}");
        }
        assert!(
            of_device(&device(
                "X1",
                "It",
                json!({}),
                &[("MOTION_DETECTION_CHANNEL", json!({"motionDetected": "maybe not"})), ("NEW_CHANNEL", json!({}))]
            ))
            .len()
                <= 1
        );
    }

    #[test]
    fn every_other_command() {
        let link = Link::default();
        let say = |kind: &str, says: Value, cap: &str, v: Value| {
            let d = added(&of_device(&device("X1", "It", json!({}), &[(kind, says)]))[0]);
            orders(&link, &d, cap, &v)
                .map(|mut all| all.remove(0))
                .map(|(path, body)| (path.trim_start_matches("/hmip/device/control/").to_string(), body))
        };
        for (kind, says, cap, v, path, more) in [
            ("WATERING_ACTUATOR_CHANNEL", json!({}), "on", json!(true), "setWateringSwitchState", json!({"wateringActive": true})),
            ("DIMMER_CHANNEL", json!({"dimLevel": 0.5}), "on", json!(false), "setDimLevel", json!({"dimLevel": 0.0})),
            ("DIMMER_CHANNEL", json!({"dimLevel": 0.5}), "brightness", json!(30), "setDimLevel", json!({"dimLevel": 0.3})),
            (
                "UNIVERSAL_LIGHT_CHANNEL",
                json!({"dimLevel": 0.5, "colorTemperature": 2700}),
                "color_temp",
                json!(4000.4),
                "setColorTemperatureDimLevel",
                json!({"colorTemperature": 4000, "dimLevel": 0.5}),
            ),
            (
                "SHADING_CHANNEL",
                json!({"primaryShadingLevel": 0}),
                "action",
                json!("close"),
                "setPrimaryShadingLevel",
                json!({"primaryShadingLevel": 1.0}),
            ),
            ("BLIND_CHANNEL", json!({"shutterLevel": 0}), "action", json!("open"), "setShutterLevel", json!({"shutterLevel": 0.0})),
            ("DOOR_CHANNEL", json!({}), "action", json!("close"), "sendDoorCommand", json!({"doorCommand": "CLOSE"})),
            ("IMPULSE_OUTPUT_CHANNEL", json!({}), "action", json!("press"), "startImpulse", json!({})),
            ("DOOR_LOCK_CHANNEL", json!({}), "lock", json!(true), "setLockState", json!({"targetLockState": "LOCKED", "authorizationPin": ""})),
        ] {
            let mut body = json!({"deviceId": "X1", "channelIndex": 1});
            body.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            assert_eq!(say(kind, says, cap, v.clone()).unwrap(), (path.to_string(), body), "{kind} {cap} {v}");
        }
        assert!(
            say("DIMMER_CHANNEL", json!({}), "dance", json!(1)).is_err() && say("DIMMER_CHANNEL", json!({}), "brightness", json!("full")).is_err()
        );

        let room = |more: Value| {
            let mut g = json!({"id": "g1", "type": "HEATING"});
            g.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            of_group(&g).unwrap()
        };
        let mode = |more: Value| room(more).state.get("mode").cloned();
        assert_eq!(
            [
                mode(json!({"controlMode": "MANUAL"})),
                mode(json!({"controlMode": "MANUAL", "cooling": true})),
                mode(json!({"controlMode": "ECO"})),
                mode(json!({"controlMode": "?"}))
            ],
            [Some(json!("heat")), Some(json!("cool")), Some(json!("eco")), None]
        );
        let offered = room(json!({"controlMode": "ECO"})).caps.into_iter().find(|c| c.id == "mode").unwrap().options;
        assert_eq!(offered, ["auto", "heat", "boost"], "only what it can be told");
        let say = |more: Value, to: &str| {
            orders(&link, &added(&room(more)), "mode", &json!(to))
                .map(|all| all.into_iter().map(|(p, b)| format!("{} {b}", p.rsplit_once('/').unwrap().1)).collect::<Vec<_>>())
        };
        assert_eq!(say(json!({}), "boost").unwrap(), [r#"setBoost {"boost":true,"groupId":"g1"}"#]);
        let both = [r#"setBoost {"boost":false,"groupId":"g1"}"#, r#"setControlMode {"controlMode":"AUTOMATIC","groupId":"g1"}"#];
        assert_eq!(say(json!({"boostMode": true}), "auto").unwrap(), both);
        assert!(say(json!({}), "dance").is_err());
    }

    /// The unit asks how the hub is, sends what makes no sense, and goes: the hub answers, goes on, and says so.
    #[tokio::test]
    async fn a_unit_that_asks_back_and_hangs_up() {
        let app = Router::new().route(
            "/",
            get(|up: ws::WebSocketUpgrade| async {
                up.on_upgrade(|mut s| async move {
                    let mut say = async |v: Value| s.send(ws::Message::Text(v.to_string().into())).await.unwrap();
                    say(json!({"type": "PLUGIN_STATE_REQUEST", "id": "q1"})).await;
                    say(json!([1])).await;
                    say(json!({"type": "HMIP_SYSTEM_RESPONSE", "id": "nobody", "body": "odd"})).await;
                    loop {
                        let Some(Ok(ws::Message::Text(t))) = s.recv().await else { continue };
                        let ask: Value = serde_json::from_str(&t).unwrap();
                        if ask["type"] == "HMIP_SYSTEM_REQUEST" {
                            // An answer without a body in it.
                            let odd = json!({"id": ask["id"], "type": "HMIP_SYSTEM_RESPONSE", "body": "odd"});
                            s.send(ws::Message::Text(odd.to_string().into())).await.unwrap();
                        } else if ask["id"] == "q1" {
                            assert_eq!(ask["body"]["pluginReadinessStatus"], "READY");
                            break s.send(ws::Message::Close(None)).await.unwrap();
                        }
                    }
                })
            }),
        );
        let at = crate::adapters::makers::tests::served(app).await.replace("http://", "");
        let unit = Homematic { schemes: ("http", "ws"), ..Default::default() };
        let link = super::super::lifx::tests::link(at, &[("token", "t0k")]);
        let lost = unit.list(&Client::new(), &link).await.unwrap_err().to_string();
        assert!([SILENT, "The answer was an error: 0"].contains(&lost.as_str()), "{lost}");
    }
}
