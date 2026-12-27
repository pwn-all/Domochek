//! Airzone (Webserver, Aidoo Pro), the local interface: https://developers.airzonecloud.com/docs/local-api/
//! It has no password: whoever is in the home network may use it. From the OpenAPI file 1.78 linked there come the
//! `mac` of /webserver and the request for all zones of all systems, 0 and 0 (the notes say system 127, which that file
//! uses only for the systems themselves).
use super::*;

pub struct Airzone;

const MODES: [(u64, &str); 6] = [(2, "cool"), (3, "heat"), (4, "fan_only"), (5, "dry"), (6, "aux_heat"), (7, "auto")];
const SPEEDS: [&str; 8] = ["auto", "low", "medium", "high", "4", "5", "6", "7"];

async fn ask(http: &Client, link: &Link, method: reqwest::Method, path: &str, body: Value) -> Result<Value> {
    json(http.request(method, format!("http://{}/api/v1/{path}", link.at(3000)?)).json(&body)).await
}

/// The zones, wherever they are: how the answer for several systems is nested is not documented.
fn zones<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
    match v {
        Value::Array(list) => list.iter().for_each(|v| zones(v, out)),
        Value::Object(o) if o.contains_key("zoneID") => out.push(v),
        Value::Object(o) => o.values().for_each(|v| zones(v, out)),
        _ => {}
    }
}

fn celsius(v: &Value, fahrenheit: bool) -> Option<f64> {
    v.as_f64().map(|v| if fahrenheit { ((v - 32.) / 0.18).round() / 10. } else { v })
}

fn thing(mac: &str, z: &Value) -> Option<Thing> {
    let (system, zone) = (z["systemID"].as_u64()?, z["zoneID"].as_u64()?);
    let word = |v: &Value| MODES.iter().find(|m| Some(m.0) == v.as_u64()).map(|m| m.1);
    let (f, now) = (z["units"] == 1, word(&z["mode"]));
    let mut modes = vec!["off"];
    modes.extend(z["modes"].as_array().into_iter().flatten().filter_map(word));
    // Only the main zone of a system chooses the mode, the others can be switched off and on again.
    modes.extend(now.filter(|w| !modes.contains(w)));
    let name = z["name"].as_str().filter(|n| !n.is_empty()).map_or_else(|| format!("Airzone {system}.{zone}"), String::from);
    let mut t = Thing::new(format!("{mac}:{system}:{zone}"), name, if modes.contains(&"cool") { "ac" } else { "thermostat" });
    let on = z["on"].as_u64().map(|on| on == 1 && z["mode"] != 1);
    t.says(Capability::list("mode", "enum", &modes).writable(), json!(on.and_then(|on| if on { now } else { Some("off") })));
    // With two temperatures to keep, the one of the current mode counts.
    let (target, min, max) = match z["mode"].as_u64() {
        Some(2) if z["double_sp"] == 1 => ("coolsetpoint", "coolmintemp", "coolmaxtemp"),
        Some(3) if z["double_sp"] == 1 => ("heatsetpoint", "heatmintemp", "heatmaxtemp"),
        _ => ("setpoint", "minTemp", "maxTemp"),
    };
    let (min, max) = (celsius(&z[min], f).or(celsius(&z["minTemp"], f)), celsius(&z[max], f).or(celsius(&z["maxTemp"], f)));
    let step = z["temp_step"].as_f64().filter(|s| *s > 0.).map(|s| if f { s * ONE_F } else { s }).or(f.then_some(ONE_F));
    t.says(Capability { min, max, step, ..Capability::number("target_temperature", "°C").writable() }, json!(celsius(&z[target], f)));
    let speeds: Vec<&str> = z["speed_values"].as_array().into_iter().flatten().filter_map(|v| SPEEDS.get(v.as_u64()? as usize)).copied().collect();
    if !speeds.is_empty() {
        t.says(Capability::list("fan_mode", "enum", &speeds).writable(), json!(z["speed"].as_u64().and_then(|v| SPEEDS.get(v as usize))));
    }
    t.says(Capability::number("temperature", "°C"), json!(celsius(&z["roomTemp"], f).or(celsius(&z["roomtemp"], f))));
    t.says(Capability::number("humidity", "%"), z["humidity"].clone());
    t.config.extend(
        [("system", json!(system)), ("zone", json!(zone)), ("mode", z["mode"].clone()), ("target", json!(target)), ("f", json!(f))]
            .map(|(k, v)| (k.into(), v)),
    );
    Some(t)
}

fn change(config: &Value, cap: &str, value: &Value) -> Result<Value> {
    let word = value.as_str().unwrap_or_default();
    let mut body = json!({"systemID": config["system"], "zoneID": config["zone"]});
    match cap {
        "mode" if word == "off" => body["on"] = json!(0),
        "mode" => {
            let mode = MODES.iter().find(|m| m.1 == word).context(GONE)?.0;
            body["on"] = json!(1);
            // Only the main zone may set it, so it is left out where it is right.
            if config["mode"] != mode || config["changing"].as_str().is_some_and(|other| other != "off") {
                body["mode"] = json!(mode);
            }
        }
        "target_temperature" => {
            let v = value.as_f64().context(GONE)?;
            body[config["target"].as_str().context(GONE)?] = if config["f"] == true { json!((v * 1.8 + 32.).round()) } else { json!(v) };
        }
        "fan_mode" => body["speed"] = json!(SPEEDS.iter().position(|s| *s == word).context(GONE)?),
        _ => bail!(GONE),
    }
    Ok(body)
}

#[async_trait]
impl Maker for Airzone {
    fn about(&self) -> About {
        About { id: "airzone", name: "Airzone", cloud: false, kind: "ac", needs: vec![host()], mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        let said = ask(http, link, reqwest::Method::POST, "webserver", json!({})).await?;
        ensure!(said["mac"].is_string(), "The answer makes no sense. Is this the right address?");
        Ok(Step::Done(Map::from_iter([("mac".into(), said["mac"].clone())])))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let said = ask(http, link, reqwest::Method::POST, "hvac", json!({"systemID": 0, "zoneID": 0})).await?;
        let mut all = vec![];
        zones(&said, &mut all);
        Ok(all.into_iter().take(200).filter_map(|z| thing(link.get("mac"), z)).collect())
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let sent = change(&d.config, cap, value)?;
        let said = ask(http, link, reqwest::Method::PUT, "hvac", sent.clone()).await?;
        // What it did not accept is named there; alarms of the zone may stand beside it.
        let names = |e: &Value| sent.as_object().is_some_and(|s| s.keys().any(|k| !k.ends_with("ID") && e.get(k).is_some()));
        let errors = &said["errors"];
        let refused = names(errors) || errors.as_array().is_some_and(|all| all.iter().any(names));
        ensure!(!refused, "The air conditioner refused. The mode may be set only in the main zone.");
        Ok(())
    }
    fn tells(&self) -> Option<&'static str> {
        Some("mac")
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(15)
    }
    /// It announces itself as a web page, like many others, so its name decides.
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        let (tx, mut pages) = tokio::sync::mpsc::channel::<(String, String)>(16);
        let pick = async {
            while let Some((host, name)) = pages.recv().await {
                if ["AZWS", "AZP", "AZW5GR"].iter().any(|start| name.to_uppercase().starts_with(start)) {
                    let _ = found.send((host, name)).await;
                }
            }
        };
        tokio::join!(browse("_http._tcp.local.", tx), pick).0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, routing::post};

    #[test]
    fn a_zone_is_an_air_conditioner() {
        let z = json!({"systemID": 1, "zoneID": 1, "name": "Zone 01", "on": 0, "double_sp": 1, "coolsetpoint": 26, "heatsetpoint": 21, "heatmaxtemp": 28,
            "maxTemp": 30, "minTemp": 15, "setpoint": 24.5, "roomTemp": 23.6, "temp_step": 1, "modes": [4, 3, 7], "mode": 3,
            "speed_values": [0, 1, 2], "speeds": 2, "speed_type": 0, "speed": 1, "units": 0, "errors": []});
        let t = thing("AA", &z).unwrap();
        assert_eq!((t.key.as_str(), t.kind.as_str()), ("AA:1:1", "thermostat"));
        assert_eq!(Value::Object(t.state), json!({"mode": "off", "target_temperature": 21.0, "fan_mode": "low", "temperature": 23.6}));
        assert_eq!(t.caps[0].options, ["off", "fan_only", "heat", "auto"]);
        assert_eq!((t.caps[1].min, t.caps[1].max), (Some(15.), Some(28.)));
        let mut config = Value::Object(t.config);
        for (changing, with) in [("off", false), ("auto", true)] {
            config["changing"] = json!(changing);
            assert_eq!(change(&config, "mode", &json!("heat")).unwrap().get("mode").is_some(), with, "{changing}");
        }
        config["changing"].take();
        assert_eq!(change(&config, "mode", &json!("heat")).unwrap(), json!({"systemID": 1, "zoneID": 1, "on": 1}));
        assert_eq!(change(&config, "mode", &json!("auto")).unwrap(), json!({"systemID": 1, "zoneID": 1, "on": 1, "mode": 7}));
        assert_eq!(change(&config, "target_temperature", &json!(22)).unwrap(), json!({"systemID": 1, "zoneID": 1, "heatsetpoint": 22.0}));

        // A zone that has no say in the mode, in °F.
        let t = thing("AA", &json!({"systemID": 2, "zoneID": 3, "on": 1, "mode": 2, "setpoint": 77, "roomtemp": 80.6, "units": 1})).unwrap();
        assert!(t.caps.iter().any(|c| c.id == "target_temperature" && c.step == Some(ONE_F)), "it takes whole degrees of theirs");
        assert_eq!(Value::Object(t.state), json!({"mode": "cool", "target_temperature": 25.0, "temperature": 27.0}));
        assert_eq!(change(&Value::Object(t.config), "target_temperature", &json!(20)).unwrap()["setpoint"], 68.0);
    }

    #[tokio::test]
    async fn all_zones_come_with_one_request() {
        let app = Router::new().route("/api/v1/webserver", post(|| async { Json(json!({"mac": "AA:BB"})) })).route(
            "/api/v1/hvac",
            post(|body: String| async move {
                assert_eq!(body, r#"{"systemID":0,"zoneID":0}"#);
                Json(json!({"systems": [{"data": [{"systemID": 1, "zoneID": 1}, {"systemID": 1, "zoneID": 2}]}, {"data": [{"systemID": 2, "zoneID": 1}]}]}))
            })
            .put(|body: String| async move {
                let refused = json!({"systemID": 1, "zone ID": 1, "mode": "not allowed"});
                let errors = if body.contains("mode") { refused } else { json!([{}, {"Zone": "Window alarm"}]) };
                Json(json!({"data": {"systemID": 1, "zoneID": 1}, "errors": errors}))
            }),
        );
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut link = Link { answers: Map::from_iter([("host".into(), json!(server.local_addr().unwrap().to_string()))]), ..Default::default() };
        tokio::spawn(async move { axum::serve(server, app).await });
        let http = Client::new();
        let Step::Done(keys) = Airzone.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys = keys;
        let list = Airzone.list(&http, &link).await.unwrap();
        assert_eq!(list.iter().map(|t| t.key.as_str()).collect::<Vec<_>>(), ["AA:BB:1:1", "AA:BB:1:2", "AA:BB:2:1"]);
        let device: Device =
            serde_json::from_value(json!({"id": "d", "name": "", "kind": "ac", "adapter": "airzone", "config": list[0].config, "capabilities": []}))
                .unwrap();
        let refused = Airzone.command(&http, &link, &device, "mode", &json!("heat")).await.unwrap_err().to_string();
        assert!(refused.starts_with("The air conditioner refused."));
        Airzone.command(&http, &link, &device, "mode", &json!("off")).await.unwrap();
    }

    #[tokio::test]
    async fn the_speed_of_the_air_and_answers_of_other_forms() {
        use super::super::tests::{added, maker, since};
        let t = thing("AA", &json!({"systemID": 1, "zoneID": 2, "speeds": 3, "speed": 0})).unwrap();
        let config = Value::Object(t.config.clone());
        assert_eq!(change(&config, "fan_mode", &json!("medium")).unwrap(), json!({"systemID": 1, "zoneID": 2, "speed": 2}));
        assert!(
            change(&config, "fan_mode", &json!("storm")).is_err()
                && change(&config, "dance", &json!(1)).is_err()
                && change(&config, "mode", &json!("dance")).is_err()
        );
        let (at, asked) = maker(|_, _| json!({"systems": ["?", 7], "data": {"systemID": 1, "zoneID": 2, "speeds": 3}})).await;
        let link = super::super::lifx::tests::link(at.trim_start_matches("http://"), &[("mac", "AA")]);
        assert_eq!(Airzone.list(&Client::new(), &link).await.unwrap()[0].key, "AA:1:2");
        since(&asked);
        Airzone.command(&Client::new(), &link, &added(&t), "fan_mode", &json!("auto")).await.unwrap();
        assert_eq!(since(&asked), [r#"PUT /api/v1/hvac {"speed":0,"systemID":1,"zoneID":2}"#]);
    }
}
