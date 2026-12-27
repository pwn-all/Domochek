//! Google Nest thermostats, and what Nest cameras and doorbells notice, through the Smart Device Management API:
//! https://developers.google.com/nest/device-access. Google wants every owner to register once (5 US dollars) and to have a
//! project of their own; its rules for return addresses leave none that a hub at home could use, so the owner pastes the
//! address of the page they end up at. Events come only through Pub/Sub, from a subscription in the owner's project.
//! Google allows 5 lists a minute, and 100 commands an hour to a thermostat.
//!
//! shortcut: no pictures and no live video. They exist for cameras that are still in the old Nest app, and that way ends on
//! 25 January 2027; the others speak WebRTC with an offer (audio, video and data) that the hub does not make yet.
use super::*;
use base64::{Engine, prelude::BASE64_STANDARD};

pub struct Nest {
    /// The interface, the sign-in and Pub/Sub.
    api: String,
    token: String,
    events: String,
    /// By device: the ends of a range it has taken last. Both are sent together, and Google's list may still have the old ones.
    told: Mutex<HashMap<String, Arc<tokio::sync::Mutex<Told>>>>,
    /// The bells that were heard already. What could not be acknowledged comes again over the next connection.
    rung: Mutex<Vec<String>>,
}
/// Which end was set to what, when, and what it and the mode were before.
type Told = HashMap<String, (std::time::Instant, Value, [Value; 2])>;
impl Default for Nest {
    fn default() -> Self {
        Self {
            api: "https://smartdevicemanagement.googleapis.com/v1".into(),
            token: "https://www.googleapis.com/oauth2/v4/token".into(),
            events: "https://pubsub.googleapis.com/v1".into(),
            told: Mutex::default(),
            rung: Mutex::default(),
        }
    }
}

const RETURN: &str = "https://www.google.com";
const SDM: &str = "https://www.googleapis.com/auth/sdm.service";
const PUBSUB: &str = "https://www.googleapis.com/auth/pubsub";
const MODES: [(&str, &str); 4] = [("HEAT", "heat"), ("COOL", "cool"), ("HEATCOOL", "heat_cool"), ("OFF", "off")];
/// Nobody wants to hear of a visitor who rang while the hub was off.
const LATE: i64 = 120_000;

/// Google's ids are longer than those of others.
fn id(name: &str) -> Option<&str> {
    name.rsplit('/').next().filter(|id| !id.is_empty() && id.len() <= 400 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)))
}

/// `projects/<project>/subscriptions/<name>`, if there is one.
fn subscription(link: &Link) -> Result<Option<&str>> {
    let typed = link.get("subscription").trim_matches('/');
    let parts: Vec<&str> = typed.split('/').collect();
    match parts[..] {
        [""] => Ok(None),
        ["projects", project, "subscriptions", name] if plain(project) && plain(name) => Ok(Some(typed)),
        _ => bail!("Copy the whole name of the subscription: projects/…/subscriptions/…"),
    }
}

/// `events`: whether there is a way to hear what cameras notice.
fn thing(d: &Value, events: bool) -> Option<Thing> {
    let says = |t: &str| &d["traits"][format!("sdm.devices.traits.{t}")];
    let name = [&says("Info")["customName"], &d["parentRelations"][0]["displayName"]];
    let name = name.into_iter().filter_map(Value::as_str).find(|n| !n.is_empty()).unwrap_or("Nest");
    let kind = if d["type"].as_str()?.ends_with(".THERMOSTAT") { "thermostat" } else { "camera" };
    let mut t = Thing::new(id(d["name"].as_str()?)?, name, kind);
    t.model = Some("Google Nest".into());
    t.online = says("Connectivity")["status"] != "OFFLINE";
    if kind == "camera" {
        for (of, label) in [("CameraMotion", "motion"), ("CameraPerson", "person"), ("DoorbellChime", "doorbell")] {
            if says(of).is_object() {
                t.can(Capability::bool(label));
            }
        }
        return (events && !t.caps.is_empty()).then_some(t);
    }
    let tenth = |v: &Value| json!(celsius(v, "C"));
    t.says(Capability::number("temperature", "°C"), tenth(&says("Temperature")["ambientTemperatureCelsius"]));
    t.says(Capability::number("humidity", "%"), says("Humidity")["ambientHumidityPercent"].clone());
    let (has, eco) = (&says("ThermostatMode")["availableModes"], says("ThermostatEco"));
    let has = |word: &str| has.as_array().is_some_and(|all| all.iter().any(|m| m == word));
    let mut words: Vec<&str> = MODES.iter().filter(|(theirs, _)| has(theirs)).map(|(_, ours)| *ours).collect();
    if eco["availableModes"].as_array().is_some_and(|all| all.iter().any(|m| m == "MANUAL_ECO")) {
        words.push("eco");
    }
    let saving = eco["mode"] == "MANUAL_ECO";
    let mode = if saving { Some("eco") } else { MODES.iter().find(|m| says("ThermostatMode")["mode"] == m.0).map(|m| m.1) };
    t.says(Capability::list("mode", "enum", &words).writable(), json!(mode));
    let set = says("ThermostatTemperatureSetpoint");
    let half = |id: &str| Capability { step: Some(0.5), ..Capability::number(id, "°C").writable() };
    t.can(half("target_temperature"));
    let target = tenth(&set[if mode == Some("cool") { "coolCelsius" } else { "heatCelsius" }]);
    t.state.insert("target_temperature".into(), if saving { Value::Null } else { target });
    if has("HEATCOOL") {
        // Between the two it does nothing. While it only cools there is one end, and both controls set it.
        t.can(Capability { name: Some("Cool down to".into()), ..half("target_cool") });
        t.state.insert("target_cool".into(), if matches!(mode, Some("heat_cool" | "cool")) { tenth(&set["coolCelsius"]) } else { Value::Null });
    }
    let doing = match says("ThermostatHvac")["status"].as_str() {
        Some("HEATING") => json!("heating"),
        Some("COOLING") => json!("cooling"),
        Some("OFF") => json!("idle"),
        _ => Value::Null,
    };
    t.says(Capability::list("status", "enum", &["idle", "heating", "cooling"]), doing);
    let fan = says("Fan")["timerMode"].as_str().map(|m| m == "ON");
    t.says(Capability { name: Some("Fan".into()), ..Capability::bool("fan").writable() }, json!(fan));
    Some(t)
}

/// The commands for one change.
fn requests(d: &Device, cap: &str, value: &Value) -> Result<Vec<Value>> {
    let one = |trait_: &str, params: Value| json!({"command": format!("sdm.devices.commands.{trait_}"), "params": params});
    let mode = d.state.get("mode").and_then(Value::as_str).unwrap_or_default();
    let degrees = |id: &str| if id == cap { value } else { d.state.get(id).unwrap_or(&Value::Null) }.as_f64().context(GONE);
    Ok(match (cap, value.as_str().unwrap_or_default()) {
        ("mode", "eco") => vec![one("ThermostatEco.SetMode", json!({"mode": "MANUAL_ECO"}))],
        ("mode", word) => {
            let theirs = MODES.iter().find(|m| m.1 == word).context(GONE)?.0;
            let mut all = vec![one("ThermostatMode.SetMode", json!({"mode": theirs}))];
            if mode == "eco" {
                all.insert(0, one("ThermostatEco.SetMode", json!({"mode": "OFF"})));
            }
            all
        }
        ("target_cool", _) if !["heat_cool", "cool"].contains(&mode) => bail!("Choose heating and cooling first."),
        ("target_temperature" | "target_cool", _) => vec![match mode {
            "heat" => one("ThermostatTemperatureSetpoint.SetHeat", json!({"heatCelsius": degrees(cap)?})),
            "cool" => one("ThermostatTemperatureSetpoint.SetCool", json!({"coolCelsius": degrees(cap)?})),
            "heat_cool" => {
                let (heat, cool) = (degrees("target_temperature")?, degrees("target_cool")?);
                one("ThermostatTemperatureSetpoint.SetRange", json!({"heatCelsius": heat, "coolCelsius": cool}))
            }
            _ => bail!("Choose heating or cooling first."),
        }],
        ("fan", _) => vec![one("Fan.SetTimer", json!({"timerMode": if value == true { "ON" } else { "OFF" }}))],
        _ => bail!(GONE),
    })
}

/// What a camera noticed, out of one message. `rung` are the sessions whose bell was already heard: one press comes several times.
fn noticed(m: &Value, now: i64, rung: &mut Vec<String>) -> Vec<Change> {
    let at = m["timestamp"].as_str().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).map_or(0, |t| t.timestamp_millis());
    let Some(key) = m["resourceUpdate"]["name"].as_str().and_then(id).filter(|_| now - at < LATE) else { return vec![] };
    let (thread, state) = (m["eventThreadId"].as_str(), m["eventThreadState"].as_str());
    let mut out = vec![];
    for (name, e) in m["resourceUpdate"]["events"].as_object().into_iter().flatten().take(10) {
        let label = match name.trim_start_matches("sdm.devices.events.") {
            "CameraMotion.Motion" => "motion",
            "CameraPerson.Person" => "person",
            "DoorbellChime.Chime" => "doorbell",
            _ => continue,
        };
        let session = e["eventSessionId"].as_str().unwrap_or_default();
        let mut seen = Seen { by: thread.unwrap_or(session).into(), label, on: state != Some("ENDED"), brief: state.is_none() };
        if label == "doorbell" {
            if rung.iter().any(|s| s == session) {
                continue;
            }
            rung.truncate(49);
            rung.insert(0, session.into());
            seen = Seen { by: format!("bell {session}"), on: true, ..seen };
        }
        out.push(Change::Saw { key: key.into(), seen });
    }
    out
}

impl Nest {
    async fn ask_token(&self, http: &Client, link: &Link, form: &[(&str, &str)]) -> Result<Map<String, Value>> {
        let me = [("client_id", link.get("client")), ("client_secret", link.get("secret"))];
        renewed(http.post(&self.token).form(&[&me, form].concat())).await
    }
}

#[async_trait]
impl Maker for Nest {
    fn about(&self) -> About {
        let needs = vec![
            ask("project", "Project ID"),
            ask("client", "Client ID"),
            secret("secret", "Client Secret"),
            Need { optional: true, ..ask("subscription", "Pub/Sub subscription, for cameras") },
        ];
        About { id: "nest", name: "Google Nest", cloud: true, kind: "thermostat", needs, mdns: None }
    }
    async fn connect(&self, _: &Client, link: &Link) -> Result<Step> {
        ensure!(plain(link.get("project")), "Copy the Project ID from the Device Access Console.");
        let scope = if subscription(link)?.is_some() { format!("{SDM} {PUBSUB}") } else { SDM.into() };
        let query = [
            ("redirect_uri", RETURN),
            ("access_type", "offline"),
            ("prompt", "consent"),
            ("client_id", link.get("client")),
            ("response_type", "code"),
            ("scope", &scope),
            ("state", &link.id),
        ];
        let page = format!("https://nestservices.google.com/partnerconnections/{}/auth", link.get("project"));
        Ok(Step::Agree { url: reqwest::Url::parse_with_params(&page, query)?.into(), code: None, keys: Map::new() })
    }
    async fn finish(&self, http: &Client, link: &Link, code: &str) -> Result<Option<Map<String, Value>>> {
        self.ask_token(http, link, &[("grant_type", "authorization_code"), ("code", code), ("redirect_uri", RETURN)]).await.map(Some)
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        self.ask_token(http, link, &[("grant_type", "refresh_token"), ("refresh_token", link.get("refresh"))]).await
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = json(http.get(format!("{}/enterprises/{}/devices", self.api, link.get("project"))).bearer_auth(link.get("access"))).await?;
        let events = subscription(link)?.is_some();
        Ok(all["devices"].as_array().into_iter().flatten().take(200).filter_map(|d| thing(d, events)).collect())
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let url = format!("{}/enterprises/{}/devices/{}:executeCommand", self.api, link.get("project"), id(&d.key).context(GONE)?);
        let told = self.told.lock().unwrap().entry(d.key.clone()).or_default().clone();
        // One after another: a change of the other end that is still under way must not be taken back.
        let mut told = told.lock().await;
        let mut d = d.clone();
        if cap == "mode" {
            told.clear();
        }
        let was = |end: &str| [end, "mode"].map(|k| d.state.get(k).cloned().unwrap_or_default());
        // It counts until the thermostat tells something new, which may be that somebody has turned it.
        told.retain(|end, (at, _, before)| at.elapsed() < Duration::from_secs(60) && *before == was(end));
        let before = was(cap);
        d.state.extend(told.iter().map(|(end, (_, v, _))| (end.clone(), v.clone())));
        for one in requests(&d, cap, value)? {
            json(http.post(&url).bearer_auth(link.get("access")).json(&one)).await?;
        }
        if cap.starts_with("target") {
            told.insert(cap.into(), (std::time::Instant::now(), value.clone(), before));
        }
        Ok(())
    }
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let Some(name) = subscription(link)? else { return std::future::pending().await };
        let ask = |what: &str, body: Value| {
            let request = http.post(format!("{}/{name}:{what}", self.events)).bearer_auth(link.get("access")).json(&body);
            // It answers when there is something to say, or after a while with nothing.
            json(request.timeout(Duration::from_secs(120)))
        };
        loop {
            let said = ask("pull", json!({"maxMessages": 20})).await?;
            let all = said["receivedMessages"].as_array().map(Vec::as_slice).unwrap_or_default();
            if all.is_empty() {
                sleep(Duration::from_secs(1)).await;
                continue;
            }
            for m in all {
                let data = m["message"]["data"].as_str().and_then(|d| BASE64_STANDARD.decode(d).ok()).unwrap_or_default();
                let news = noticed(&serde_json::from_slice(&data).unwrap_or_default(), now_ms(), &mut self.rung.lock().unwrap());
                for change in news {
                    tx.send(change).await?;
                }
            }
            let ids: Vec<&Value> = all.iter().map(|m| &m["ackId"]).filter(|id| id.is_string()).collect();
            ask("acknowledge", json!({"ackIds": ids})).await?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::lifx::tests::added, *};
    use axum::{Json, Router, routing::post};

    fn thermostat(mode: &str, eco: &str, set: Value) -> Value {
        json!({"name": "enterprises/p/devices/AbC-1_2", "type": "sdm.devices.types.THERMOSTAT", "parentRelations": [{"displayName": "Hall"}], "traits": {
            "sdm.devices.traits.Info": {"customName": ""}, "sdm.devices.traits.Connectivity": {"status": "ONLINE"},
            "sdm.devices.traits.Temperature": {"ambientTemperatureCelsius": 20.5399}, "sdm.devices.traits.Humidity": {"ambientHumidityPercent": 41.0},
            "sdm.devices.traits.ThermostatMode": {"mode": mode, "availableModes": ["HEAT", "COOL", "HEATCOOL", "OFF", "NEW"]},
            "sdm.devices.traits.ThermostatEco": {"mode": eco, "availableModes": ["MANUAL_ECO", "OFF"], "heatCelsius": 15.0},
            "sdm.devices.traits.ThermostatHvac": {"status": "HEATING"}, "sdm.devices.traits.Fan": {"timerMode": "OFF"},
            "sdm.devices.traits.ThermostatTemperatureSetpoint": set}})
    }

    #[test]
    fn a_thermostat_and_what_it_is_told() {
        let t = thing(&thermostat("HEATCOOL", "OFF", json!({"heatCelsius": 19.9999, "coolCelsius": 24.0})), false).unwrap();
        assert_eq!((t.key.as_str(), t.name.as_str()), ("AbC-1_2", "Hall"));
        assert_eq!(
            Value::Object(t.state.clone()),
            json!({"temperature": 20.5, "humidity": 41.0, "mode": "heat_cool", "target_temperature": 20.0, "target_cool": 24.0, "status": "heating", "fan": false})
        );
        let of = |t: &Thing, cap: &str, v: Value| {
            let all = requests(&added(t), cap, &v).unwrap();
            all.iter().map(|r| format!("{} {}", r["command"].as_str().unwrap().replace("sdm.devices.commands.", ""), r["params"])).collect::<Vec<_>>()
        };
        assert_eq!(of(&t, "target_cool", json!(25)), [r#"ThermostatTemperatureSetpoint.SetRange {"coolCelsius":25.0,"heatCelsius":20.0}"#]);
        let cool = thing(&thermostat("COOL", "OFF", json!({"coolCelsius": 24.0})), false).unwrap();
        assert_eq!((&cool.state["target_temperature"], &cool.state["target_cool"]), (&json!(24.0), &json!(24.0)));
        assert_eq!(of(&cool, "target_cool", json!(23)), [r#"ThermostatTemperatureSetpoint.SetCool {"coolCelsius":23.0}"#]);
        let heat = thing(&thermostat("HEAT", "OFF", json!({"heatCelsius": 20.0})), false).unwrap();
        assert!(requests(&added(&heat), "target_cool", &json!(25)).is_err(), "it would heat to 25°");
        let eco = thing(&thermostat("HEAT", "MANUAL_ECO", json!({})), false).unwrap();
        assert_eq!((&eco.state["mode"], &eco.state["target_temperature"]), (&json!("eco"), &Value::Null));
        assert_eq!(of(&eco, "mode", json!("heat")), [r#"ThermostatEco.SetMode {"mode":"OFF"}"#, r#"ThermostatMode.SetMode {"mode":"HEAT"}"#]);
        assert!(requests(&added(&eco), "target_temperature", &json!(20)).unwrap_err().to_string().starts_with("Choose heating"));
        assert!(thing(&json!({"name": "enterprises/p/devices/a?b", "type": "x.THERMOSTAT"}), false).is_none());
    }

    /// An account with one thermostat that keeps to a range. Google's list is behind, and it takes its time over an order.
    #[tokio::test]
    async fn both_ends_of_a_range_reach_the_thermostat() {
        let told = Arc::new(Mutex::new(vec![]));
        let seen = told.clone();
        let order = |axum::extract::Path(at): axum::extract::Path<String>, Json(v): Json<Value>| async move {
            assert_eq!(at, "AbC-1_2:executeCommand");
            seen.lock().unwrap().push(v["params"].clone());
            sleep(Duration::from_millis(100)).await;
            Json(json!({}))
        };
        let list = || async { Json(json!({"devices": [thermostat("HEATCOOL", "OFF", json!({"heatCelsius": 20.0, "coolCelsius": 24.0}))]})) };
        let token = |body: String| async move {
            assert!(body.starts_with("client_id=me&client_secret=s3cret&grant_type="), "{body}");
            Json(json!({"access_token": if body.contains("refresh_token=r") { "new" } else { "old" }, "refresh_token": "r", "expires_in": 3600}))
        };
        let app = Router::new()
            .route("/enterprises/p/devices", axum::routing::get(list))
            .route("/enterprises/p/devices/{at}", post(order))
            .route("/token", post(token));
        let at = super::super::tests::served(app).await;
        let maker = Nest { api: at.clone(), token: format!("{at}/token"), ..Default::default() };
        let answers = [("project", "p"), ("client", "me"), ("secret", "s3cret"), ("subscription", "projects/p/subscriptions/nest")];
        let (http, mut link) = (Client::new(), Link { answers: super::super::link_tests::given(&answers), ..Default::default() });
        let Step::Agree { url, .. } = maker.connect(&http, &link).await.unwrap() else { panic!() };
        assert!(url.starts_with("https://nestservices.google.com/partnerconnections/p/auth?") && url.contains("pubsub"), "{url}");
        link.keys = maker.finish(&http, &link, "c0de").await.unwrap().unwrap();
        assert_eq!((link.get("access"), maker.renew(&http, &link).await.unwrap()["access"].as_str()), ("old", Some("new")));

        let d = added(&maker.list(&http, &link).await.unwrap()[0]);
        let set = async |cap: &str, v: Value| maker.command(&http, &link, &d, cap, &v).await.unwrap();
        // One scene sets both. Each order has both ends, so the second must know the first.
        tokio::join!(set("target_temperature", json!(18)), set("target_cool", json!(26)));
        assert_eq!(told.lock().unwrap().last().unwrap(), &json!({"heatCelsius": 18.0, "coolCelsius": 26.0}));
        set("fan", json!(true)).await;
        set("mode", json!("heat")).await;
        assert_eq!(told.lock().unwrap()[2..], [json!({"timerMode": "ON"}), json!({"mode": "HEAT"})]);
        // In another mode the ends that were told before count no more.
        set("target_cool", json!(25)).await;
        assert_eq!(told.lock().unwrap().last().unwrap(), &json!({"heatCelsius": 20.0, "coolCelsius": 25.0}));
        // The end that was not touched here may have been turned at the thermostat since.
        set("mode", json!("heat_cool")).await;
        set("target_temperature", json!(18)).await;
        let mut turned = d.clone();
        turned.state.insert("target_cool".into(), json!(22));
        maker.command(&http, &link, &turned, "target_temperature", &json!(19)).await.unwrap();
        assert_eq!(told.lock().unwrap().last().unwrap(), &json!({"heatCelsius": 19.0, "coolCelsius": 22.0}));
        // What was asked for while it only cooled is no wish for the heating.
        turned.state.insert("mode".into(), json!("cool"));
        maker.command(&http, &link, &turned, "target_temperature", &json!(23)).await.unwrap();
        turned.state.extend([("mode".into(), json!("heat_cool")), ("target_temperature".into(), json!(19))]);
        maker.command(&http, &link, &turned, "target_cool", &json!(26)).await.unwrap();
        assert_eq!(told.lock().unwrap().last().unwrap(), &json!({"heatCelsius": 19.0, "coolCelsius": 26.0}));
        // Somebody has turned it up again after it was set here.
        maker.command(&http, &link, &turned, "target_temperature", &json!(18)).await.unwrap();
        turned.state.insert("target_temperature".into(), json!(21));
        maker.command(&http, &link, &turned, "target_cool", &json!(25)).await.unwrap();
        assert_eq!(told.lock().unwrap().last().unwrap(), &json!({"heatCelsius": 21.0, "coolCelsius": 25.0}));
    }

    #[test]
    fn what_a_thermostat_is_doing() {
        let mut v = thermostat("COOL", "OFF", json!({"coolCelsius": 24.0}));
        for (word, ours) in [("COOLING", json!("cooling")), ("OFF", json!("idle")), ("NEW", Value::Null)] {
            v["traits"]["sdm.devices.traits.ThermostatHvac"]["status"] = json!(word);
            assert_eq!(thing(&v, false).unwrap().state.get("status").cloned().unwrap_or_default(), ours);
        }
        let t = added(&thing(&v, false).unwrap());
        let sent = |cap: &str, v: Value| requests(&t, cap, &v).map(|all| all[0]["params"].clone());
        assert_eq!(sent("target_temperature", json!(23)).unwrap(), json!({"coolCelsius": 23.0}));
        assert_eq!(sent("mode", json!("eco")).unwrap(), json!({"mode": "MANUAL_ECO"}));
        assert!(sent("mode", json!("party")).is_err() && sent("volume", json!(1)).is_err());
    }

    #[tokio::test]
    async fn a_visitor_rings_once() {
        let doorbell = json!({"name": "enterprises/p/devices/bell", "type": "sdm.devices.types.DOORBELL", "traits": {
            "sdm.devices.traits.CameraMotion": {}, "sdm.devices.traits.DoorbellChime": {}}});
        assert!(thing(&doorbell, false).is_none() && thing(&doorbell, true).unwrap().caps.len() == 2);
        let message = |state: &str, ago: i64, events: Value| {
            let time = chrono::DateTime::from_timestamp_millis(now_ms() - ago).unwrap().to_rfc3339();
            let m = json!({"timestamp": time, "eventThreadId": "t", "eventThreadState": state, "resourceUpdate": {"name": "enterprises/p/devices/bell", "events": events}});
            json!({"ackId": state, "message": {"data": BASE64_STANDARD.encode(m.to_string())}})
        };
        let motion = json!({"sdm.devices.events.CameraMotion.Motion": {"eventSessionId": "s", "eventId": "e"}});
        let both = json!({"sdm.devices.events.CameraMotion.Motion": {"eventSessionId": "s"}, "sdm.devices.events.DoorbellChime.Chime": {"eventSessionId": "s"}});
        let all = vec![
            Some(json!({"receivedMessages": [message("STARTED", 500_000, both.clone()), message("STARTED", 0, motion)]})),
            Some(
                json!({"receivedMessages": [message("UPDATED", 0, both.clone()), {"ackId": "x", "message": {"data": "!"}}, message("ENDED", 0, both.clone())]}),
            ),
            // The key ran out, and the message comes once more with the next one.
            None,
            Some(json!({"receivedMessages": [message("UPDATED", 0, both)]})),
        ];
        let (all, acked) = (Arc::new(Mutex::new(all.into_iter())), Arc::new(Mutex::new(vec![])));
        let heard = acked.clone();
        let app = Router::new().route(
            "/projects/p/subscriptions/{what}",
            post(|axum::extract::Path(what): axum::extract::Path<String>, Json(v): Json<Value>| async move {
                match what.as_str() {
                    "nest:pull" => match all.lock().unwrap().next().flatten() {
                        Some(v) => Ok(Json(v)),
                        None => Err(axum::http::StatusCode::UNAUTHORIZED),
                    },
                    _ => {
                        heard.lock().unwrap().push(v["ackIds"].as_array().unwrap().len());
                        Ok(Json(json!({})))
                    }
                }
            }),
        );
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let maker = Nest { events: format!("http://{}", server.local_addr().unwrap()), ..Default::default() };
        tokio::spawn(async move { axum::serve(server, app).await });
        let link = super::super::lifx::tests::link("", &[("subscription", "projects/p/subscriptions/nest"), ("access", "a")]);
        let (tx, mut rx) = tokio::sync::mpsc::channel(20);
        for tx in [tx.clone(), tx] {
            assert_eq!(maker.listen(&Client::new(), &link, tx).await.unwrap_err().to_string(), SIGN_IN);
        }
        let mut seen = vec![];
        while let Some(Change::Saw { key, seen: s }) = rx.recv().await {
            assert_eq!(key, "bell");
            seen.push(format!("{} {}", s.label, s.on));
        }
        assert_eq!(seen, ["motion true", "motion true", "doorbell true", "motion false", "motion true"]);
        assert_eq!(*acked.lock().unwrap(), [2, 3, 1]);
        let wrong = super::super::lifx::tests::link("", &[("project", "p"), ("subscription", "nest")]);
        assert!(maker.connect(&Client::new(), &wrong).await.is_err());
    }
}
