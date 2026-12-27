//! Fibaro Home Center 3 (also Home Center 2 and Yubii Home), the hub's own REST interface. Fibaro shows its reference only on the
//! hub itself (Swagger); the calls and property names here come from pyfibaro (MIT, https://github.com/rappenze/pyfibaro) and Home
//! Assistant's fibaro integration (Apache-2.0), the access settings from the Home Center 3 manual.
use super::*;
use crate::adapters::{
    driven,
    mqtt::entities::{color, num, rgb},
};
use reqwest::Method;

pub struct Fibaro;

fn request(http: &Client, link: &Link, method: Method, path: &str) -> Result<RequestBuilder> {
    let scheme = if link.get("scheme") == "http" { "http" } else { "https" };
    Ok(http.request(method, link.url(scheme, path)?).basic_auth(link.get("user"), Some(link.get("password"))))
}

/// Values come as they are or as text.
fn yes(v: &Value) -> Option<bool> {
    match v.as_str() {
        Some("true") => Some(true),
        Some("false") => Some(false),
        _ => v.as_bool().or_else(|| num(v).map(|n| n != 0.)),
    }
}
/// A Z-Wave level ends at 99.
fn level(v: &Value) -> Option<f64> {
    num(v).map(|n| if n >= 99. { 100. } else { n.max(0.) })
}
fn mode(theirs: &str) -> Option<&'static str> {
    Some(match theirs {
        "Off" => "off",
        "Heat" => "heat",
        "Cool" => "cool",
        "Auto" => "auto",
        "Dry" => "dry",
        "Fan" => "fan_only",
        _ => return None,
    })
}

fn things(serial: &str, all: &[Value], rooms: &Value) -> Vec<Thing> {
    all.iter().take(2000).filter_map(|v| thing(serial, v, all, rooms)).collect()
}

/// What a device is a part of. 0 and 1 are the Home Center itself.
fn parent(v: &Value) -> Option<u64> {
    v["parentId"].as_u64().filter(|p| *p > 1)
}

/// The sensor of the zone of a thermostat: that of its end point or its room. A lone thermostat takes any beside it.
fn thermometer<'a>(v: &Value, all: &'a [Value]) -> Option<&'a Value> {
    let family = parent(v)?;
    let near = || all.iter().filter(|d| parent(d) == Some(family) && d["id"] != v["id"]);
    let sensors = || near().filter(|d| d["type"] == "com.fibaro.temperatureSensor");
    let rivals: Vec<&Value> = near().filter(|d| d["actions"].get("setHeatingThermostatSetpoint").is_some()).collect();
    let end = |d: &Value| d["properties"]["endPointId"].clone();
    // One number for all of them tells nothing.
    let mut same = sensors().filter(|s| !end(s).is_null() && end(s) == end(v));
    let by_end = same.next().filter(|_| same.next().is_none() && rivals.iter().all(|r| end(r) != end(v)));
    let by_room = || sensors().find(|s| s["roomID"] == v["roomID"]).filter(|_| rivals.iter().all(|r| r["roomID"] != v["roomID"]));
    by_end.or_else(by_room).or_else(|| sensors().next().filter(|_| rivals.is_empty()))
}

fn thing(serial: &str, v: &Value, all: &[Value], rooms: &Value) -> Option<Thing> {
    let id = v["id"].as_u64()?;
    let class = v["type"].as_str()?;
    let is = |names: &[&str]| names.iter().any(|n| class.ends_with(n) || v["baseType"].as_str().is_some_and(|b| b.ends_with(n)));
    let person = ["HC_user", "VOIP_user", "iOS_device"].contains(&class) || class.ends_with("PrimaryController");
    if person || v["enabled"] == false || v["visible"] == false {
        return None;
    }
    let p = &v["properties"];
    let can = |action: &str| v["actions"].get(action).is_some();
    let degrees = |v: &Value| num(v).and_then(|n| celsius(&json!(n), p["unit"].as_str().unwrap_or("C")));

    let name = v["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Fibaro");
    let room = rooms.as_array().into_iter().flatten().find(|r| r["id"] == v["roomID"] && !r["id"].is_null()).and_then(|r| r["name"].as_str());
    let name = room.filter(|r| !name.contains(r)).map_or_else(|| name.to_string(), |r| format!("{r} {name}"));
    let mut t = Thing::new(format!("{serial}:{id}"), name, "other");
    t.model = Some(class.trim_start_matches("com.fibaro.").to_string());
    t.online = yes(&p["dead"]) != Some(true);
    t.config.insert("id".into(), json!(id));
    let on = Capability::bool("on").writable();

    if can("setThermostatMode") || can("setHeatingThermostatSetpoint") {
        t.kind = "thermostat".into();
        let known = p["supportedThermostatModes"].as_array().into_iter().flatten().filter_map(Value::as_str);
        let known: Vec<(&str, &str)> = known.filter_map(|m| Some((m, mode(m)?))).collect();
        let now = p["thermostatMode"].as_str().and_then(mode);
        if can("setThermostatMode") && !known.is_empty() {
            let options: Vec<&str> = known.iter().map(|(_, ours)| *ours).collect();
            t.config.insert("modes".into(), known.iter().map(|(theirs, ours)| (ours.to_string(), json!(theirs))).collect());
            t.says(Capability::list("mode", "enum", &options).writable(), json!(now));
        }
        let which = if now == Some("cool") && can("setCoolingThermostatSetpoint") { "cooling" } else { "heating" };
        let end = |end: &str, or: f64| degrees(&p[format!("{which}ThermostatSetpointCapabilities{end}")]).unwrap_or(or);
        let cap = Capability::number("target_temperature", "°C").writable().range(end("Min", 5.), end("Max", 35.));
        let cap = Capability { step: (p["unit"] == "F").then_some(ONE_F), ..cap };
        t.says(cap, json!(degrees(&p[format!("{which}ThermostatSetpoint")])));
        t.config.insert("which".into(), json!(which));
        t.config.insert("cools".into(), json!(can("setCoolingThermostatSetpoint")));
        t.config.insert("unit".into(), p["unit"].clone());
        // The room's temperature is a device of its own beside it.
        t.knows(
            Capability::number("temperature", "°C"),
            json!(thermometer(v, all).filter(|s| yes(&s["properties"]["dead"]) != Some(true)).and_then(|s| {
                let (value, unit) = (num(&s["properties"]["value"])?, s["properties"]["unit"].as_str().unwrap_or("C"));
                celsius(&json!(value), unit)
            })),
        );
    } else if can("open") && can("close") {
        t.kind = if is(&["barrier", "gate"]) { "gate" } else { "cover" }.into();
        let [status, action] = driven(can("stop"));
        t.can(action);
        let position = level(&p["value"]).filter(|_| can("setValue"));
        t.knows(
            status,
            match (p["state"].as_str().map(str::to_lowercase).as_deref(), position) {
                (Some(s @ ("opening" | "closing")), _) => json!(s),
                (_, Some(p)) => json!(if p > 0. { "open" } else { "closed" }),
                (Some(s @ ("open" | "closed")), _) => json!(s),
                _ => Value::Null,
            },
        );
        t.says(Capability::number("position", "%").writable().range(0., 100.), json!(position));
    } else if can("secure") && can("unsecure") {
        t.kind = "lock".into();
        t.says(Capability::bool("lock").writable(), json!(yes(&p["value"])));
    } else if can("turnOn") && can("turnOff") {
        let dims = can("setValue") && num(&p["value"]).is_some();
        let light = yes(&p["isLight"]) == Some(true) || can("setColor") || is(&["FGD212", "colorController"]);
        t.kind = if light {
            "light"
        } else if class.contains("FGWP") {
            "plug"
        } else {
            "switch"
        }
        .into();
        t.says(on, json!(yes(&p["value"])));
        if dims {
            t.says(Capability::number("brightness", "%").writable().range(0., 100.), json!(level(&p["value"])));
        }
        if can("setColor") {
            t.says(Capability { kind: "text".into(), ..Capability::number("color", "").writable() }, json!(color("rgbw", &p["color"])));
        }
    } else {
        let flag = [
            ("contact", &["doorSensor", "windowSensor", "doorWindowSensor"][..]),
            ("motion", &["motionSensor", "FGMS001"]),
            ("leak", &["floodSensor"]),
            ("smoke", &["smokeSensor"]),
        ];
        let unit = p["unit"].as_str().unwrap_or_default();
        if let Some((cap, _)) = flag.iter().find(|(_, types)| is(types)) {
            t.kind = cap.to_string();
            t.says(Capability::bool(cap), json!(yes(&p["value"])));
        } else if is(&["temperatureSensor"]) {
            t.kind = "climate_sensor".into();
            t.says(Capability::number("temperature", "°C"), json!(degrees(&p["value"])));
        } else {
            let (kind, cap, unit) = match unit {
                _ if is(&["humiditySensor"]) => ("climate_sensor", "humidity", "%"),
                _ if is(&["lightSensor"]) => ("climate_sensor", "illuminance", "lx"),
                _ if is(&["energyMeter"]) => ("meter", "energy", "kWh"),
                "W" => ("meter", "power", "W"),
                "V" => ("meter", "voltage", "V"),
                "A" => ("meter", "current", "A"),
                _ => return None,
            };
            t.kind = kind.into();
            t.says(Capability::number(cap, unit), json!(num(&p["value"])));
        }
    }
    t.says(Capability::number("power", "W"), json!(num(&p["power"])));
    t.says(Capability::number("energy", "kWh"), json!(num(&p["energy"])));
    // 255 is Z-Wave's word for "nearly empty".
    t.says(Capability::number("battery", "%"), json!(num(&p["batteryLevel"]).map(|b| if b > 100. { 0. } else { b })));
    Some(t)
}

/// The action and its arguments.
fn order(d: &Device, cap: &str, value: &Value) -> Result<(&'static str, Value)> {
    let number = value.as_f64().unwrap_or_default().round();
    Ok(match (cap, value.as_str().unwrap_or_default()) {
        ("on", _) => (if value == true { "turnOn" } else { "turnOff" }, json!([])),
        ("lock", _) => (if value == true { "secure" } else { "unsecure" }, json!([])),
        ("action", "open") => ("open", json!([])),
        ("action", "close") => ("close", json!([])),
        ("action", "stop") => ("stop", json!([])),
        ("brightness" | "position", _) => ("setValue", json!([number])),
        // Red, green, blue and white, as text.
        ("color", _) => {
            let [r, g, b] = rgb(value).context(GONE)?;
            ("setColor", json!([r.to_string(), g.to_string(), b.to_string(), "0"]))
        }
        ("mode", word) => ("setThermostatMode", json!([d.config["modes"].get(word).context(GONE)?])),
        ("target_temperature", _) => {
            let degrees = if d.config["unit"] == "F" { json!(fahrenheit(value)) } else { value.clone() };
            // The mode may have changed since the last question.
            let cooling = d.state.get("mode").map_or(d.config["which"] == "cooling", |m| m == "cool" && d.config["cools"] == true);
            (if cooling { "setCoolingThermostatSetpoint" } else { "setHeatingThermostatSetpoint" }, json!([degrees]))
        }
        _ => bail!(GONE),
    })
}

async fn devices(http: &Client, link: &Link) -> Result<Vec<Value>> {
    match json(request(http, link, Method::GET, "/api/devices")?.timeout(Duration::from_secs(20))).await? {
        Value::Array(all) => Ok(all),
        _ => bail!("The answer makes no sense. Is this the right address?"),
    }
}

/// Puts what `refreshStates` says into the devices and returns the devices it was about.
fn heed(all: &mut [Value], said: &Value) -> Vec<Value> {
    let mut ids = vec![];
    for change in said["changes"].as_array().into_iter().flatten() {
        let Some(d) = all.iter_mut().find(|d| d["id"] == change["id"] && change["id"].is_u64()) else { continue };
        if let Some((now, news)) = d["properties"].as_object_mut().zip(change.as_object()) {
            now.extend(news.iter().filter(|(k, _)| *k != "id").map(|(k, v)| (k.clone(), v.clone())));
            ids.push(change["id"].clone());
        }
    }
    // A thermostat shows the temperature of the sensor beside it.
    let warmer = |d: &&Value| ids.contains(&d["id"]) && d["type"] == "com.fibaro.temperatureSensor" && parent(d).is_some();
    let near: Vec<&Value> = all.iter().filter(warmer).map(|d| &d["parentId"]).collect();
    let beside: Vec<Value> = all.iter().filter(|d| near.contains(&&d["parentId"]) && !ids.contains(&d["id"])).map(|d| d["id"].clone()).collect();
    ids.extend(beside);
    ids
}

#[async_trait]
impl Maker for Fibaro {
    fn about(&self) -> About {
        let needs = vec![host(), ask("user", "User"), secret("password", "Password")];
        About { id: "fibaro", name: "Fibaro Home Center", cloud: false, kind: "other", needs, mdns: None }
    }
    /// The owner chooses in the hub's settings whether it speaks HTTPS, HTTP or both.
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        let ask = async |scheme: &str| -> Result<_> {
            let mut link = link.clone();
            link.keys.insert("scheme".into(), json!(scheme));
            Ok((json(request(http, &link, Method::GET, "/api/settings/info")?).await?, scheme.to_string()))
        };
        let said = match ask("https").await {
            Err(e) if e.to_string() == SILENT => ask("http").await,
            other => other,
        };
        let refused =
            |e: anyhow::Error| if e.to_string() == SIGN_IN { anyhow::anyhow!("The hub does not accept this user and password.") } else { e };
        let (info, scheme) = said.map_err(refused)?;
        let serial = info["serialNumber"].as_str().filter(|s| plain(s)).context("The answer makes no sense. Is this the right address?")?;
        Ok(Step::Done(Map::from_iter([("scheme".into(), json!(scheme)), ("serial".into(), json!(serial))])))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let rooms = lacking(json(request(http, link, Method::GET, "/api/rooms")?).await)?;
        Ok(things(link.get("serial"), &devices(http, link).await?, &rooms))
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let (action, args) = order(d, cap, value)?;
        let path = format!("/api/devices/{}/action/{action}", d.config["id"].as_u64().context(GONE)?);
        bytes(request(http, link, Method::POST, &path)?.json(&json!({"args": args}))).await.map(drop)
    }
    /// Changes come as they happen; the whole list is a lot of work for the hub.
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(300)
    }
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let mut last = 0;
        let (mut all, mut loaded): (Option<Vec<Value>>, _) = (None, now_ms());
        loop {
            // It answers when something happened, or empty after half a minute.
            let ask = request(http, link, Method::GET, &format!("/api/refreshStates?last={last}"))?.timeout(Duration::from_secs(45));
            let said = json(ask).await?;
            let now = said["last"].as_i64().context(SILENT)?;
            // Now and then anew, because devices are added to the hub.
            let Some(all) = all.as_mut().filter(|_| now_ms() - loaded < 3_600_000) else {
                (all, loaded) = (Some(devices(http, link).await?), now_ms());
                last = now;
                tx.send(Change::Look).await?;
                continue;
            };
            let was = all.clone();
            for id in heed(all, &said) {
                let one = |all: &[Value]| thing(link.get("serial"), all.iter().find(|d| d["id"] == id)?, all, &Value::Null);
                for change in one(&was).zip(one(all)).map(|(was, now)| news(&was, &now)).unwrap_or_default() {
                    tx.send(change).await?;
                }
            }
            if now == last {
                sleep(Duration::from_secs(1)).await;
            }
            last = now;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::lifx::tests::{added, link},
        *,
    };
    use axum::{
        Json, Router,
        extract::Query,
        http::{HeaderMap, StatusCode},
        routing::get,
    };

    fn device(id: u64, class: &str, actions: &[&str], properties: Value) -> Value {
        let actions: Map<String, Value> = actions.iter().map(|a| (a.to_string(), json!(0))).collect();
        json!({"id": id, "name": format!("Device {id}"), "roomID": 5, "parentId": 60, "type": format!("com.fibaro.{class}"),
               "baseType": "com.fibaro.device", "enabled": true, "visible": true, "actions": actions, "properties": properties})
    }
    fn home() -> Vec<Value> {
        let switch = ["turnOn", "turnOff"];
        vec![
            device(1, "zwavePrimaryController", &switch, json!({"value": 0})),
            device(2, "FGR223", &["open", "close", "stop", "setValue"], json!({"value": 99, "state": "Closing", "power": "4.5"})),
            device(3, "FGWP102", &switch, json!({"value": "true", "energy": 1.25, "power": 40.0, "isLight": false})),
            device(4, "FGRGBW442CC", &["turnOn", "turnOff", "setValue", "setColor"], json!({"value": 0, "color": "255,0,16,0"})),
            device(5, "doorSensor", &[], json!({"value": "true", "batteryLevel": 255, "dead": true})),
            device(6, "temperatureSensor", &[], json!({"value": "68", "unit": "F"})),
            device(7, "multilevelSensor", &[], json!({"value": 3, "unit": "bananas"})),
            device(
                8,
                "hvacSystem",
                &["setThermostatMode", "setHeatingThermostatSetpoint", "setCoolingThermostatSetpoint"],
                json!({"thermostatMode": "Cool", "supportedThermostatModes": ["Off", "Cool", "Moonlight", "Fan"], "coolingThermostatSetpoint": 24.5,
                       "heatingThermostatSetpoint": 20, "coolingThermostatSetpointCapabilitiesMin": 16, "unit": "C"}),
            ),
        ]
    }

    #[test]
    fn every_zone_shows_its_own_room() {
        let shown = |zones: &[(u64, Value, u64)], parent: u64| {
            let of = |id: u64, class: &str, can: &[&str], p: Value, (room, end, _): &(u64, Value, u64)| {
                let mut d = device(id, class, can, p);
                (d["roomID"], d["parentId"], d["properties"]["endPointId"]) = (json!(room), json!(parent), end.clone());
                d
            };
            let two = |(i, z): (usize, &(u64, Value, u64))| {
                let warm = of(i as u64 * 2 + 70, "temperatureSensor", &[], json!({"value": z.2, "unit": "C"}), z);
                [warm, of(i as u64 * 2 + 71, "hvacSystemHeat", &["setHeatingThermostatSetpoint"], json!({"unit": "C"}), z)]
            };
            let all: Vec<Value> = zones.iter().enumerate().flat_map(two).collect();
            let all = things("H", &all, &json!([]));
            json!(all.iter().filter(|t| t.kind == "thermostat").map(|t| t.state.get("temperature")).collect::<Vec<_>>())
        };
        let none = Value::Null;
        assert_eq!(shown(&[(5, none.clone(), 23), (6, none.clone(), 17)], 60), json!([23.0, 17.0]), "by the room");
        assert_eq!(shown(&[(5, json!(1), 23), (5, json!(2), 17)], 60), json!([23.0, 17.0]), "by the end point");
        assert_eq!(shown(&[(5, json!(0), 23), (6, json!(0), 17)], 60), json!([23.0, 17.0]), "one end point for all");
        assert_eq!(shown(&[(5, none.clone(), 23), (5, none.clone(), 17)], 60), json!([null, null]), "nobody can tell");
        let mut two: Vec<Value> = [(75, 6, 0), (74, 5, 0)]
            .map(|(id, room, end)| {
                let mut d = device(id, "temperatureSensor", &[], json!({"value": id, "unit": "C", "endPointId": end}));
                (d["roomID"], d["parentId"]) = (json!(room), json!(60));
                d
            })
            .into();
        for (id, room, end) in [(80, 5, 0), (81, 6, 1)] {
            let mut d = device(id, "hvacSystemHeat", &["setHeatingThermostatSetpoint"], json!({"unit": "C", "endPointId": end}));
            (d["roomID"], d["parentId"]) = (json!(room), json!(60));
            two.push(d);
        }
        assert_eq!(
            [80, 81].map(|id| thermometer(two.iter().find(|d| d["id"] == id).unwrap(), &two).unwrap()["id"].clone()),
            [74, 75],
            "two of one number"
        );
        assert_eq!(shown(&[(5, none, 23)], 0), json!([null]), "without a parent there is nothing beside it");
    }

    #[test]
    fn a_thermostat_forgets_a_thermometer_that_is_gone() {
        let warm = |dead: bool| {
            let all = [
                device(1, "hvacSystemHeat", &["setHeatingThermostatSetpoint"], json!({"heatingThermostatSetpoint": 21, "unit": "C"})),
                device(2, "temperatureSensor", &[], json!({"value": 20.5, "unit": "C", "dead": dead})),
            ];
            things("H", &all, &json!([]))[0].state["temperature"].clone()
        };
        assert_eq!([warm(false), warm(true)], [json!(20.5), Value::Null]);
    }

    #[test]
    fn devices_are_told_apart_by_what_they_can_do() {
        let all = things("HC3-1", &home(), &json!([{"id": 5, "name": "Hall"}]));
        let says: Vec<Value> = all.iter().map(|t| json!([t.key, t.kind, t.online, t.state])).collect();
        assert_eq!(
            json!(says),
            json!([
                ["HC3-1:2", "cover", true, {"status": "closing", "position": 100.0, "power": 4.5}],
                ["HC3-1:3", "plug", true, {"on": true, "power": 40.0, "energy": 1.25}],
                ["HC3-1:4", "light", true, {"on": false, "brightness": 0.0, "color": "#ff0010"}],
                ["HC3-1:5", "contact", false, {"contact": true, "battery": 0.0}],
                ["HC3-1:6", "climate_sensor", true, {"temperature": 20.0}],
                ["HC3-1:8", "thermostat", true, {"mode": "cool", "target_temperature": 24.5, "temperature": 20.0}],
            ])
        );
        assert_eq!((all[0].name.as_str(), &all[5].caps[0].options), ("Hall Device 2", &vec!["off".to_string(), "cool".into(), "fan_only".into()]));
        assert!(things("", &[json!({}), json!({"id": 1, "type": 4}), json!({"id": 1, "type": "x"})], &Value::Null).is_empty());
    }

    #[test]
    fn commands_and_news() {
        let mut all = home();
        let of = |all: &[Value], id: usize| things("s", all, &Value::Null).into_iter().find(|t| t.key == format!("s:{id}")).unwrap();
        let sent = |id, cap, v| order(&added(&of(&all, id)), cap, &v).unwrap();
        assert_eq!(sent(2, "position", json!(30.0)), ("setValue", json!([30.0])));
        assert_eq!(sent(4, "color", json!("#0102ff")), ("setColor", json!(["1", "2", "255", "0"])));
        assert_eq!(sent(8, "mode", json!("fan_only")), ("setThermostatMode", json!(["Fan"])));
        assert_eq!(sent(8, "target_temperature", json!(23.5)), ("setCoolingThermostatSetpoint", json!([23.5])));
        let said = json!({"last": 7, "changes": [{"id": 3, "value": "false"}, {"id": 99, "value": 1}, {}]});
        assert_eq!(heed(&mut all, &said), [json!(3)]);
        assert_eq!(of(&all, 3).state["on"], false);
        let warmer = json!({"changes": [{"id": 6, "value": "86"}]});
        assert!(heed(&mut all, &warmer).contains(&json!(8)), "the thermostat shows what the sensor beside it says");
        assert_eq!(of(&all, 8).state["temperature"], 30.0);
    }

    /// A hub that speaks HTTP only: it is found out, and one lamp goes off while the hub listens.
    #[tokio::test]
    async fn sign_in_and_listen() {
        let known = |h: &HeaderMap| if h["authorization"] == "Basic bWU6cmlnaHQ=" { Ok(()) } else { Err(StatusCode::FORBIDDEN) };
        let info = move |h: HeaderMap| async move { known(&h).map(|_| Json(json!({"serialNumber": "HC3-1"}))) };
        let news = |Query(q): Query<HashMap<String, i64>>| async move {
            Json(match q["last"] {
                0 => json!({"last": 5, "changes": [{"id": 3, "value": "stale"}]}),
                last => json!({"last": last + 1, "changes": [{"id": 3, "value": "false"}]}),
            })
        };
        let api = Router::new().route("/settings/info", get(info)).route("/refreshStates", get(news));
        let api = Router::new().nest("/api", api.route("/devices", get(async || Json(home()))));
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = server.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(server, api).await });
        let http = at_home().unwrap();
        let link = |password: &str| link(host, &[("user", "me"), ("password", password)]);
        assert_eq!(Fibaro.connect(&http, &link("wrong")).await.err().unwrap().to_string(), "The hub does not accept this user and password.");
        let mut link = link("right");
        let Step::Done(keys) = Fibaro.connect(&http, &link).await.unwrap() else { panic!() };
        assert_eq!(Value::Object(keys.clone()), json!({"scheme": "http", "serial": "HC3-1"}));
        link.keys.extend(keys);
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        tokio::select! {
            r = Fibaro.listen(&http, &link, tx) => panic!("{r:?}"),
            said = async { (rx.recv().await, rx.recv().await) } => {
                assert!(matches!(said, (Some(Change::Look), Some(Change::Says { key, state })) if key == "HC3-1:3" && state["on"] == false));
            }
        }
    }

    #[tokio::test]
    async fn every_other_device_and_its_orders() {
        use crate::adapters::makers::tests::{maker, since};
        let moves = ["open", "close", "stop"];
        let all = json!([
            device(1, "barrier", &moves, json!({"state": "Closed"})),
            device(2, "rollerShutter", &["open", "close", "setValue"], json!({"state": "Unknown", "value": 40})),
            device(3, "rollerShutter", &moves, json!({"state": "Unknown"})),
            device(4, "doorLock", &["secure", "unsecure"], json!({"value": true})),
            device(5, "FGS223", &["turnOn", "turnOff"], json!({"value": 1})),
            device(6, "motionSensor", &[], json!({"value": false})),
            device(7, "floodSensor", &[], json!({"value": 255})),
            device(8, "smokeSensor", &[], json!({"value": "false"})),
            device(9, "humiditySensor", &[], json!({"value": 45, "unit": "%"})),
            device(10, "lightSensor", &[], json!({"value": 120, "unit": "lux"})),
            device(11, "energyMeter", &[], json!({"value": 12.5, "unit": "kWh"})),
            device(12, "powerSensor", &[], json!({"value": 60, "unit": "W"})),
            device(13, "electricitySensor", &[], json!({"value": 230, "unit": "V"})),
            device(14, "electricitySensor", &[], json!({"value": 0.5, "unit": "A"})),
            device(
                15,
                "thermostatDanfoss",
                &["setThermostatMode", "setHeatingThermostatSetpoint"],
                json!({"thermostatMode": "Heat", "supportedThermostatModes": ["Heat", "Auto", "Dry"], "heatingThermostatSetpoint": 68, "unit": "F"})
            ),
            device(16, "com.example.new", &["turnOn", "turnOff"], json!({})),
            json!({"id": 17, "type": "com.fibaro.binarySwitch", "enabled": false}),
        ]);
        let (at, asked) = maker(move |h, q| match q {
            _ if h["authorization"] != "Basic bWU6cmlnaHQ=" => json!(403),
            "GET /api/rooms" => json!([{"id": 5, "name": "Hall"}]),
            "GET /api/devices" => all.clone(),
            _ => json!(202),
        })
        .await;
        let http = at_home().unwrap();
        let mut link = link(at.trim_start_matches("http://"), &[("user", "me"), ("password", "right"), ("scheme", "http"), ("serial", "s")]);
        let found = Fibaro.list(&http, &link).await.unwrap();
        let says: Vec<Value> = found.iter().map(|t| json!([t.kind, t.state])).collect();
        assert_eq!(
            json!(says),
            json!([
                ["gate", {"status": "closed", "position": null}], ["cover", {"status": "open", "position": 40.0}], ["cover", {"status": null, "position": null}], ["lock", {"lock": true}], ["switch", {"on": true}],
                ["motion", {"motion": false}], ["leak", {"leak": true}], ["smoke", {"smoke": false}], ["climate_sensor", {"humidity": 45.0}], ["climate_sensor", {"illuminance": 120.0}],
                ["meter", {"energy": 12.5}], ["meter", {"power": 60.0}], ["meter", {"voltage": 230.0}], ["meter", {"current": 0.5}], ["thermostat", {"mode": "heat", "target_temperature": 20.0, "temperature": null}], ["switch", {}],
            ])
        );
        assert_eq!(found[14].caps[0].options, ["heat", "auto", "dry"]);
        since(&asked);
        for (i, cap, v, id, action, args) in [
            (0, "action", json!("open"), 1, "open", "[]"),
            (0, "action", json!("close"), 1, "close", "[]"),
            (0, "action", json!("stop"), 1, "stop", "[]"),
            (3, "lock", json!(false), 4, "unsecure", "[]"),
            (3, "lock", json!(true), 4, "secure", "[]"),
            (4, "on", json!(true), 5, "turnOn", "[]"),
            (4, "on", json!(false), 5, "turnOff", "[]"),
            (14, "target_temperature", json!(21), 15, "setHeatingThermostatSetpoint", "[70]"),
        ] {
            Fibaro.command(&http, &link, &added(&found[i]), cap, &v).await.unwrap();
            assert_eq!(since(&asked), [format!(r#"POST /api/devices/{id}/action/{action} {{"args":{args}}}"#)]);
        }
        assert!(Fibaro.command(&http, &link, &added(&found[0]), "dance", &json!(1)).await.is_err());
        link.keys.insert("password".into(), json!("old"));
        assert_eq!(Fibaro.list(&http, &link).await.unwrap_err().to_string(), SIGN_IN);
        let (at, _) = maker(|_, _| json!({"message": "hello"})).await;
        let other = super::super::lifx::tests::link(at.trim_start_matches("http://"), &[("scheme", "http")]);
        assert!(Fibaro.list(&http, &other).await.is_err() && Fibaro.listen(&http, &other, tokio::sync::mpsc::channel(1).0).await.is_err());
    }
}
