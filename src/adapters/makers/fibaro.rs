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
        t.says(cap, json!(degrees(&p[format!("{which}ThermostatSetpoint")])));
        t.config.insert("which".into(), json!(which));
        t.config.insert("cools".into(), json!(can("setCoolingThermostatSetpoint")));
        t.config.insert("unit".into(), p["unit"].clone());
        // The room's temperature is a device of its own beside it.
        let beside = |s: &&Value| s["parentId"] == v["parentId"] && !s["parentId"].is_null() && s["type"] == "com.fibaro.temperatureSensor";
        t.says(
            Capability::number("temperature", "°C"),
            json!(all.iter().find(beside).and_then(|s| {
                let (value, unit) = (num(&s["properties"]["value"])?, s["properties"]["unit"].as_str().unwrap_or("C"));
                celsius(&json!(value), unit)
            })),
        );
    } else if can("open") && can("close") {
        t.kind = if is(&["barrier", "gate"]) { "gate" } else { "cover" }.into();
        let [status, action] = driven(can("stop"));
        t.can(action);
        let position = level(&p["value"]).filter(|_| can("setValue"));
        t.says(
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
            t.says(Capability { kind: "text".into(), ..Capability::number("color", "").writable() }, json!(color("rgb", &p["color"])));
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
}
