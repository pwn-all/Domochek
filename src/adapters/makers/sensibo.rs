//! Sensibo, a remote control for air conditioners, in the maker's cloud: https://support.sensibo.com/api/
//! It sends infrared, so the state is what was sent, not what the air conditioner confirms. Changes come by the event
//! stream; the maker slows down whoever asks often.
//! `result` and `room.name` come from the maker's SDK, https://github.com/Sensibo/sensibo-python-sdk; the shape of
//! `remoteCapabilities` and `connectionStatus` from test data in the maker's fork https://github.com/Sensibo/core.
use super::*;

pub struct Sensibo {
    api: String,
    sent: Sent,
}
impl Default for Sensibo {
    fn default() -> Self {
        Self { api: "https://home.sensibo.com/api/v2".into(), sent: Sent::default() }
    }
}

const MODES: [(&str, &str); 5] = [("auto", "auto"), ("cool", "cool"), ("heat", "heat"), ("dry", "dry"), ("fan", "fan_only")];

fn texts(v: &Value) -> Vec<&str> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}
/// The word for a way to swing; the positions between keep the maker's names.
fn swing(theirs: &str) -> &str {
    match theirs {
        "stopped" => "off",
        s if s.eq_ignore_ascii_case("rangefull") || s.eq_ignore_ascii_case("rangeful") => "on",
        s => s,
    }
}

fn celsius(unit: &str, v: f64) -> f64 {
    if unit == "F" { ((v - 32.) / 0.18).round() / 10. } else { v }
}
/// The lowest and the highest temperature of a mode.
fn ends(can: &Value, unit: &str) -> Option<(f64, f64)> {
    let all = can["temperatures"][unit]["values"].as_array()?.iter().filter_map(Value::as_f64).map(|v| celsius(unit, v));
    all.map(|v| (v, v)).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
}

fn thing(pod: &Value) -> Option<Thing> {
    // The id becomes a part of addresses.
    let id = pod["id"].as_str().filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()))?;
    let (ac, modes) = (&pod["acState"], &pod["remoteCapabilities"]["modes"]);
    let known: Vec<&str> = std::iter::once("off").chain(MODES.iter().filter(|m| modes[m.0].is_object()).map(|m| m.1)).collect();
    let air = known.iter().any(|m| matches!(*m, "cool" | "heat" | "dry" | "auto"));
    let kind = if known.len() < 2 {
        "climate_sensor"
    } else if air {
        "ac"
    } else {
        "freshener"
    };
    let mut t = Thing::new(id, pod["room"]["name"].as_str().unwrap_or("Sensibo"), kind);
    t.model = pod["productModel"].as_str().map(|m| format!("Sensibo {m}"));
    t.online = pod["connectionStatus"]["isAlive"] != false;
    t.says(Capability::number("temperature", "°C"), pod["measurements"]["temperature"].clone());
    t.says(Capability::number("humidity", "%"), pod["measurements"]["humidity"].clone());
    if known.len() < 2 {
        return Some(t);
    }
    let word = MODES.iter().find(|m| ac["mode"] == m.0).map(|m| m.1);
    t.says(Capability::list("mode", "enum", &known).writable(), json!(if ac["on"] == false { Some("off") } else { word }));
    let can = &modes[ac["mode"].as_str().unwrap_or_default()];
    let unit =
        if [&ac["temperatureUnit"], &pod["temperatureUnit"]].into_iter().find(|u| u.is_string()).is_some_and(|u| u == "F") { "F" } else { "C" };
    if let Some((min, max)) = ends(can, unit) {
        let all: Vec<f64> = can["temperatures"][unit]["values"].as_array().into_iter().flatten().filter_map(Value::as_f64).collect();
        let gap = all.windows(2).map(|w| (w[1] - w[0]).abs()).filter(|gap| *gap > 0.).reduce(f64::min).unwrap_or(1.);
        let step = Some(if unit == "F" { gap * ONE_F } else { gap });
        let cap = Capability { step, ..Capability::number("target_temperature", "°C").writable().range(min, max) };
        t.says(cap, json!(ac["targetTemperature"].as_f64().map(|v| celsius(unit, v))));
    } else {
        // It must not go on showing the one for cooling.
        t.state.insert("target_temperature".into(), Value::Null);
    }
    let fans = texts(&can["fanLevels"]);
    if !fans.is_empty() {
        t.says(Capability::list("fan_mode", "enum", &fans).writable(), ac["fanLevel"].clone());
    }
    let swings: Vec<&str> = texts(&can["swing"]).into_iter().map(swing).collect();
    if !swings.is_empty() {
        t.says(Capability::list("swing_mode", "enum", &swings).writable(), json!(ac["swing"].as_str().map(swing)));
    }
    t.config.extend([("ac", ac.clone()), ("modes", modes.clone()), ("unit", json!(unit))].map(|(k, v)| (k.into(), v)));
    Some(t)
}

/// The whole new state, because each mode allows other temperatures and speeds.
fn change(config: &Value, cap: &str, value: &Value) -> Result<Value> {
    let (mut ac, word) = (config["ac"].clone(), value.as_str().unwrap_or_default());
    ensure!(ac.is_object(), GONE);
    match cap {
        "mode" if word == "off" => ac["on"] = json!(false),
        "mode" => {
            ac["on"] = json!(true);
            ac["mode"] = json!(MODES.iter().find(|m| m.1 == word).context(GONE)?.0);
        }
        _ => {}
    }
    let can = &config["modes"][ac["mode"].as_str().unwrap_or_default()];
    let unit = config["unit"].as_str().unwrap_or("C");
    // What is asked for has to be there in this mode, and only the rest is made to fit.
    let other = || format!("{value} is not an option of “{cap}”");
    match cap {
        "mode" => {}
        "target_temperature" => {
            let v = value.as_f64().context(GONE)?;
            within(cap, v, ends(can, unit).context(NO_WARMTH)?)?;
            ac["targetTemperature"] = json!(if unit == "F" { v * 1.8 + 32. } else { v });
        }
        "fan_mode" => ac["fanLevel"] = json!(texts(&can["fanLevels"]).into_iter().find(|s| *s == word).with_context(other)?),
        "swing_mode" => ac["swing"] = json!(texts(&can["swing"]).into_iter().find(|s| swing(s) == word).with_context(other)?),
        _ => bail!(GONE),
    }
    let mut new = json!({"on": ac["on"], "mode": ac["mode"]});
    for (field, list) in [("fanLevel", "fanLevels"), ("swing", "swing"), ("horizontalSwing", "horizontalSwing"), ("light", "light")] {
        let allowed = texts(&can[list]);
        let kept = ac[field].as_str().filter(|v| allowed.contains(v)).or(allowed.first().copied());
        if let Some(v) = kept {
            new[field] = json!(v);
        }
    }
    let wanted = ac["targetTemperature"].as_f64().unwrap_or(if unit == "F" { 72. } else { 22. });
    let degrees = can["temperatures"][unit]["values"].as_array().into_iter().flatten().filter_map(|v| Some((v, v.as_f64()?)));
    if let Some((v, _)) = degrees.min_by(|a, b| (a.1 - wanted).abs().total_cmp(&(b.1 - wanted).abs())) {
        new["targetTemperature"] = v.clone();
        new["temperatureUnit"] = json!(unit);
    }
    Ok(json!({"acState": new}))
}

fn heard(said: Said) -> Vec<Change> {
    let data: Value = serde_json::from_str(&said.data).unwrap_or_default();
    match said.event.as_str() {
        "measurements" => {
            let state = ["temperature", "humidity"].into_iter().filter(|k| data["measurements"][k].is_number());
            let state = state.map(|k| (k.into(), data["measurements"][k].clone())).collect();
            data["id"].as_str().map(|id| Change::Says { key: id.into(), state }).into_iter().collect()
        }
        "hello" | "changed" => vec![Change::Look],
        _ => vec![],
    }
}

#[async_trait]
impl Maker for Sensibo {
    fn about(&self) -> About {
        About { id: "sensibo", name: "Sensibo", cloud: true, kind: "ac", needs: vec![secret("key", "API key")], mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let said = json(http.get(format!("{}/users/me/pods?fields=*", self.api)).header("X-Api-Key", link.get("key"))).await?;
        Ok(said["result"].as_array().context("Check the API key.")?.iter().take(200).filter_map(thing).collect())
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let request = http.post(format!("{}/pods/{}/acStates", self.api, d.key)).header("X-Api-Key", link.get("key"));
        self.sent
            .after(d, "ac", async |mut d| {
                let new = change(&d.config, cap, value)?;
                bytes(request.json(&new)).await?;
                // What this mode does not know counts again in the next one.
                let mut ac = d.config["ac"].take();
                ac.as_object_mut().context(GONE)?.extend(new["acState"].as_object().cloned().unwrap_or_default());
                Ok(ac)
            })
            .await
    }
    fn remembers(&self) -> bool {
        true
    }
    fn becomes(&self, d: &Device, mode: &Value) -> Option<Thing> {
        let new = change(&d.config, "mode", mode).ok()?;
        thing(
            &json!({"id": d.key, "acState": new["acState"], "temperatureUnit": d.config["unit"], "remoteCapabilities": {"modes": d.config["modes"]}}),
        )
    }
    /// Not everything has an event.
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(900)
    }
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let request = http.get(format!("{}/stream", self.api)).header("X-Api-Key", link.get("key"));
        // A sign of life comes every two minutes; two of them may be missed.
        stream(request, Duration::from_secs(245), &tx, heard).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pod() -> Value {
        json!({"id": "ABC999111", "temperatureUnit": "C", "room": {"name": "Hallway"}, "productModel": "skyv2",
            "connectionStatus": {"isAlive": true}, "measurements": {"temperature": 21.2, "humidity": 32.9, "rssi": -45},
            "acState": {"timestamp": {"secondsAgo": -1}, "on": true, "mode": "heat", "fanLevel": "medium", "targetTemperature": 20, "swing": "stopped", "light": "on"},
            "remoteCapabilities": {"modes": {
                "heat": {"temperatures": {"F": {"values": [63, 64, 66]}, "C": {"values": [10, 16, 17, 18, 19, 20]}}, "fanLevels": ["quiet", "low", "medium"],
                    "swing": ["stopped", "rangeFull", "fixedTop"], "light": ["on", "off"]},
                "cool": {"temperatures": {"C": {"values": [18, 19]}}, "fanLevels": ["low"]},
                "fan": {"temperatures": {}, "fanLevels": ["quiet", "low"]}}}})
    }

    #[test]
    fn a_pod_becomes_an_air_conditioner() {
        let t = thing(&pod()).unwrap();
        assert_eq!((t.name.as_str(), t.kind.as_str()), ("Hallway", "ac"));
        let all =
            json!({"temperature": 21.2, "humidity": 32.9, "mode": "heat", "target_temperature": 20.0, "fan_mode": "medium", "swing_mode": "off"});
        assert_eq!(Value::Object(t.state), all);
        let cap = |id: &str| t.caps.iter().find(|c| c.id == id).unwrap();
        assert_eq!(
            (&cap("mode").options[..], &cap("swing_mode").options[..]),
            (&["off", "cool", "heat", "fan_only"].map(String::from)[..], &["off", "on", "fixedTop"].map(String::from)[..])
        );
        assert_eq!((cap("target_temperature").min, cap("target_temperature").max), (Some(10.), Some(20.)));
        let bare = thing(&json!({"id": "B", "remoteCapabilities": null, "measurements": {"temperature": 20}})).unwrap();
        assert_eq!((bare.kind.as_str(), bare.caps.len()), ("climate_sensor", 1));
        assert!(thing(&json!({"id": "../me"})).is_none());
    }

    #[test]
    fn a_new_state_holds_only_what_the_mode_allows() {
        let config = Value::Object(thing(&pod()).unwrap().config);
        let of = |cap: &str, v: Value| change(&config, cap, &v).unwrap()["acState"].take();
        assert_eq!(
            of("mode", json!("cool")),
            json!({"on": true, "mode": "cool", "fanLevel": "low", "targetTemperature": 19, "temperatureUnit": "C"})
        );
        assert_eq!(of("mode", json!("fan_only")), json!({"on": true, "mode": "fan", "fanLevel": "quiet"}));
        let kept = json!({"on": true, "mode": "heat", "fanLevel": "medium", "swing": "rangeFull", "light": "on", "targetTemperature": 20, "temperatureUnit": "C"});
        assert_eq!(of("swing_mode", json!("on")), kept);
        assert_eq!(of("mode", json!("off"))["on"], false);
        // What somebody asks for is taken or refused, and not bent.
        for (cap, v) in [("target_temperature", json!(25)), ("fan_mode", json!("turbo")), ("swing_mode", json!("both"))] {
            assert!(change(&config, cap, &v).is_err(), "{cap}");
        }
        let cool = Sensibo::default().becomes(&super::super::lifx::tests::added(&thing(&pod()).unwrap()), &json!("cool")).unwrap();
        let ends = cool.caps.iter().find(|c| c.id == "target_temperature").map(|c| (c.min, c.max));
        assert_eq!(ends, Some((Some(18.), Some(19.))));
        let mut fan = pod();
        fan["acState"]["mode"] = json!("fan");
        let fan = thing(&fan).unwrap();
        assert!(fan.state["target_temperature"].is_null(), "it does not show the one for heating");
        assert_eq!(change(&Value::Object(fan.config), "target_temperature", &json!(19)).unwrap_err().to_string(), NO_WARMTH);
    }

    #[test]
    fn half_degrees_are_set_as_they_are_offered() {
        let mut pod = pod();
        pod["remoteCapabilities"]["modes"]["heat"]["temperatures"]["C"]["values"] = json!([20.0, 20.5, 21.0]);
        let t = thing(&pod).unwrap();
        assert_eq!(t.caps.iter().find(|c| c.id == "target_temperature").unwrap().step, Some(0.5));
        let mut theirs = pod.clone();
        theirs["acState"]["temperatureUnit"] = json!("F");
        theirs["remoteCapabilities"]["modes"]["heat"]["temperatures"]["F"]["values"] = json!([60, 62, 64]);
        let step = thing(&theirs).unwrap().caps.iter().find(|c| c.id == "target_temperature").unwrap().step.unwrap();
        assert!((step - 2. * ONE_F).abs() < 1e-9, "{step}");
        let sent = change(&Value::Object(t.config), "target_temperature", &json!(20.5)).unwrap();
        assert_eq!((&sent["acState"]["targetTemperature"], &sent["acState"]["temperatureUnit"]), (&json!(20.5), &json!("C")));
    }

    #[test]
    fn events_become_readings() {
        let of = |event: &str, data: &str| heard(Said { event: event.into(), data: data.into(), ..Default::default() });
        let data = r#"{"id":"AbCd1234","measurements":{"time":{"secondsAgo":0},"temperature":23.4,"humidity":51.2,"feelsLike":23.4,"rssi":-58}}"#;
        let [Change::Says { key, state }] = &of("measurements", data)[..] else { panic!() };
        assert_eq!((key.as_str(), Value::Object(state.clone())), ("AbCd1234", json!({"temperature": 23.4, "humidity": 51.2})));
        assert!(matches!(of("changed", r#"{"id":"AbCd1234","fields":["acState"]}"#)[..], [Change::Look]) && of("resync", "{}").is_empty());
    }

    #[tokio::test]
    async fn a_key_the_pods_behind_it_and_their_news() {
        use super::super::tests::{added, maker, since};
        let mut fan = pod();
        fan["id"] = json!("FAN1");
        fan["acState"] = json!({"on": true, "mode": "fan", "temperatureUnit": "F", "targetTemperature": 70});
        fan["remoteCapabilities"]["modes"] = json!({"fan": {"temperatures": {"F": {"values": [66, 68, 70]}}}});
        let (at, asked) = maker(move |h, q| match q {
            _ if h["x-api-key"] != "k" => json!({"status": "failed"}),
            "GET /users/me/pods?fields=*" => json!({"result": [pod(), fan, {}]}),
            "GET /stream" => json!("event: hello\ndata: {}\n\nevent: ping\ndata: {}\n\n"),
            _ => json!({"status": "success"}),
        })
        .await;
        let (sensibo, http) = (Sensibo { api: at, sent: Sent::default() }, Client::new());
        let link = |key: &str| super::super::lifx::tests::link("", &[("key", key)]);
        let all = sensibo.list(&http, &link("k")).await.unwrap();
        assert_eq!(all.iter().map(|t| t.kind.as_str()).collect::<Vec<_>>(), ["ac", "freshener"]);
        let target = all[1].caps.iter().find(|c| c.id == "target_temperature").unwrap();
        assert_eq!((target.min, target.max), (Some(18.9), Some(21.1)), "a pod that counts in °F");
        since(&asked);
        sensibo.command(&http, &link("k"), &added(&all[1]), "target_temperature", &json!(20)).await.unwrap();
        // The second one goes out before anybody has read the first one back.
        sensibo.command(&http, &link("k"), &added(&all[0]), "target_temperature", &json!(18)).await.unwrap();
        sensibo.command(&http, &link("k"), &added(&all[0]), "fan_mode", &json!("quiet")).await.unwrap();
        assert_eq!(
            since(&asked),
            [
                r#"POST /pods/FAN1/acStates {"acState":{"mode":"fan","on":true,"targetTemperature":68,"temperatureUnit":"F"}}"#,
                r#"POST /pods/ABC999111/acStates {"acState":{"fanLevel":"medium","light":"on","mode":"heat","on":true,"swing":"stopped","targetTemperature":18,"temperatureUnit":"C"}}"#,
                r#"POST /pods/ABC999111/acStates {"acState":{"fanLevel":"quiet","light":"on","mode":"heat","on":true,"swing":"stopped","targetTemperature":18,"temperatureUnit":"C"}}"#,
            ]
        );
        assert!(sensibo.command(&http, &link("k"), &added(&all[0]), "dance", &json!(1)).await.is_err());
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        sensibo.listen(&http, &link("k"), tx).await.unwrap();
        assert!(matches!(rx.recv().await, Some(Change::Look)) && rx.recv().await.is_none());
        assert_eq!(sensibo.list(&http, &link("no")).await.unwrap_err().to_string(), "Check the API key.");
    }
}
