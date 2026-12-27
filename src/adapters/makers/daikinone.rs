//! Daikin One thermostats in North America through the maker's cloud: "Daikin One Open API",
//! https://www.daikinone.com/openapi/documentation/index.html (14 January 2026).
//! A question every 3 minutes at most, and 15 seconds of patience after a change.
use super::*;
use tokio::time::Instant;

pub struct DaikinOne {
    api: String,
    /// How long the cloud still tells what was before the last change.
    settles: Duration,
    /// The last change of each thermostat.
    told: Mutex<HashMap<String, (Instant, Value)>>,
}
impl Default for DaikinOne {
    fn default() -> Self {
        Self { api: "https://integrator-api.daikinskyport.com/v1".into(), settles: Duration::from_secs(15), told: Mutex::default() }
    }
}

const MODES: [(i64, &str); 4] = [(0, "off"), (1, "heat"), (2, "cool"), (3, "heat_cool")];

/// What it takes in this mode: heating and cooling keep their distance, and both of them stay between the ends.
fn ends(d: &Value) -> Option<(f64, f64)> {
    let is = |k: &str| d[k].as_f64();
    let (min, max, gap) = (is("setpointMinimum")?, is("setpointMaximum")?, is("setpointDelta").unwrap_or(0.).max(0.));
    Some(match d["mode"].as_i64() {
        Some(1 | 4) => (min, max - gap),
        Some(2) => (min + gap, max),
        _ => (min + gap / 2., max - gap / 2.),
    })
}

fn thing(id: &str, name: &str, d: &Value) -> Thing {
    let mut t = Thing::new(id, name, "thermostat");
    let (n, is) = (Capability::number, |k: &str| d[k].as_f64());
    let round = |v: Option<f64>| v.map(|v| (v * 10.).round() / 10.);
    let modes: &[&str] = match d["modeLimit"].as_i64() {
        Some(2) => &["off", "heat"],
        Some(3) => &["off", "cool"],
        _ => &["off", "heat", "cool", "heat_cool"],
    };
    let mode = d["mode"].as_i64();
    // Emergency heat: the auxiliary heater alone. It is switched on at the thermostat.
    let word = MODES.iter().find(|m| Some(m.0) == mode).map(|m| m.1).or((mode == Some(4)).then_some("emergency_heat"));
    t.says(Capability::list("mode", "enum", modes).writable(), word);
    let (min, max) = (round(ends(d).map(|e| e.0)), round(ends(d).map(|e| e.1)));
    let cap = Capability { min, max, step: Some(0.5), ..n("target_temperature", "°C").writable() };
    let target = is("heatSetpoint").zip(is("coolSetpoint")).map(|(heat, cool)| match mode {
        Some(1 | 4) => heat,
        Some(2) => cool,
        _ => (heat + cool) / 2.,
    });
    t.says(cap, round(target));
    t.says(n("temperature", "°C"), round(is("tempIndoor")));
    t.says(n("humidity", "%"), is("humIndoor"));
    t.says(Capability { name: Some("Outdoor temperature".into()), ..n("outdoor_temperature", "°C") }, round(is("tempOutdoor")));
    t.says(Capability { name: Some("Outdoor humidity".into()), ..n("outdoor_humidity", "%") }, is("humOutdoor"));
    t.says(Capability { name: Some("Follow the schedule".into()), ..Capability::bool("schedule").writable() }, d["scheduleEnabled"].as_bool());
    let known = ["mode", "heatSetpoint", "coolSetpoint", "setpointDelta", "setpointMinimum", "setpointMaximum"];
    t.config.extend(known.map(|k| (k.into(), d[k].clone())));
    t
}

/// Mode and both temperatures always go together.
fn order(c: &Value, cap: &str, value: &Value) -> Result<(&'static str, Value)> {
    let is = |k: &str| c[k].as_f64().context(GONE);
    let (mut mode, mut heat, mut cool) = (c["mode"].as_i64().context(GONE)?, is("heatSetpoint")?, is("coolSetpoint")?);
    let (gap, min, max) = (is("setpointDelta")?.max(0.), is("setpointMinimum")?, is("setpointMaximum")?);
    ensure!(min + gap <= max, GONE);
    match cap {
        "schedule" => return Ok(("schedule", json!({"scheduleEnabled": value}))),
        "mode" => mode = MODES.iter().find(|m| value == m.1).context(GONE)?.0,
        "target_temperature" => {
            let to = value.as_f64().context(GONE)?;
            within(cap, to, ends(c).context(GONE)?)?;
            match mode {
                1 | 4 => (heat, cool) = (to, cool.max(to + gap)),
                2 => (heat, cool) = (heat.min(to - gap), to),
                // shortcut: heating and cooling move together and keep their distance, two dials when an owner misses them
                _ => {
                    // Closer together near an end, or the middle would be another one.
                    let half = ((cool - heat) / 2.).min(to - min).min(max - to).max(gap / 2.);
                    (heat, cool) = (to - half, to + half);
                }
            }
        }
        _ => bail!(GONE),
    }
    // 27.77 + 1.67 is a little more than 29.44 here, and 16.02 - 2.22 a little less than 13.8.
    heat = heat.clamp(min, (max - gap).max(min));
    cool = cool.clamp((heat + gap).min(max), max);
    Ok(("msp", json!({"mode": mode, "heatSetpoint": heat, "coolSetpoint": cool})))
}

impl DaikinOne {
    fn with(&self, link: &Link, request: RequestBuilder) -> RequestBuilder {
        request.header("x-api-key", link.get("key")).bearer_auth(link.get("access"))
    }
    async fn one(&self, http: &Client, link: &Link, id: &str, name: &str) -> Result<Thing> {
        ensure!(plain(id), GONE);
        match json(self.with(link, http.get(format!("{}/devices/{id}", self.api)))).await {
            Ok(d) => Ok(thing(id, name, &d)),
            Err(e) if [SILENT, SIGN_IN, BUSY].contains(&e.to_string().as_str()) => Err(e),
            Err(_) => Ok(Thing { online: false, ..Thing::new(id, name, "thermostat") }),
        }
    }
}

#[async_trait]
impl Maker for DaikinOne {
    fn about(&self) -> About {
        let needs = vec![ask("email", "Email"), secret("token", "Integration token"), secret("key", "API key")];
        About { id: "daikinone", name: "Daikin One", cloud: true, kind: "thermostat", needs, mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        Ok(Step::Done(self.renew(http, link).await?))
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        let me = json!({"email": link.get("email"), "integratorToken": link.get("token")});
        let a = json(http.post(format!("{}/token", self.api)).header("x-api-key", link.get("key")).json(&me)).await?;
        tokens(&json!({"access_token": a["accessToken"], "expires_in": a["accessTokenExpiresIn"]}))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let homes = json(self.with(link, http.get(format!("{}/devices", self.api)))).await?;
        let all = homes.as_array().into_iter().flatten().flat_map(|h| h["devices"].as_array().into_iter().flatten());
        let mut out = vec![];
        for d in all.take(30) {
            let Some(id) = d["id"].as_str() else { continue };
            let model = d["model"].as_str().map(String::from);
            out.push(Thing { model, ..self.one(http, link, id, d["name"].as_str().unwrap_or("Daikin One")).await? });
        }
        Ok(out)
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let told = self.told.lock().unwrap().values().map(|t| t.0).max();
        if let Some(at) = told {
            tokio::time::sleep_until(at + self.settles).await;
        }
        let mut out = vec![];
        for d in devices {
            out.push(self.one(http, link, &d.key, "").await?);
        }
        Ok(out)
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let (mut config, mut told) = (d.config.clone(), Map::new());
        // Two changes in a row: the second must not take back the first, which is not in the readings yet.
        if let Some((_, was)) = self.told.lock().unwrap().get(&d.key).filter(|t| t.0.elapsed() < self.settles * 2)
            && let (Some(c), Some(was)) = (config.as_object_mut(), was.as_object())
        {
            c.extend(was.clone());
            told = was.clone();
        }
        let (what, body) = order(&config, cap, value)?;
        bytes(self.with(link, http.put(format!("{}/devices/{}/{what}", self.api, d.key))).json(&body)).await?;
        told.extend(body.as_object().cloned().unwrap_or_default());
        self.told.lock().unwrap().insert(d.key.clone(), (Instant::now(), told.into()));
        Ok(())
    }
    fn remembers(&self) -> bool {
        true
    }
    fn becomes(&self, d: &Device, mode: &Value) -> Option<Thing> {
        let (mut new, (_, told)) = (d.config.clone(), order(&d.config, "mode", mode).ok()?);
        new.as_object_mut()?.extend(told.as_object()?.clone());
        Some(thing(&d.key, "", &new))
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(180)
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::added, *};
    use axum::{
        Json, Router,
        http::{HeaderMap, StatusCode, Uri},
        routing::{get, post},
    };

    fn hall() -> Value {
        json!({"mode": 3, "modeLimit": 1, "heatSetpoint": 20, "coolSetpoint": 24.4, "setpointDelta": 2.2, "setpointMinimum": 10, "setpointMaximum": 32,
            "tempIndoor": 21.67, "humIndoor": 41, "tempOutdoor": -3.33, "scheduleEnabled": true})
    }

    #[test]
    fn heating_and_cooling_keep_their_distance() {
        let t = thing("t1", "Hall", &hall());
        let state = json!({"mode": "heat_cool", "target_temperature": 22.2, "temperature": 21.7, "humidity": 41., "outdoor_temperature": -3.3, "schedule": true});
        assert_eq!(Value::Object(t.state.clone()), state);
        let c = Value::Object(t.config);
        let of = |c: &Value, cap: &str, v: Value| {
            let (what, body) = order(c, cap, &v).unwrap();
            let at = |k: &str| (body[k].as_f64().unwrap() * 10.).round() / 10.;
            (what, body["mode"].as_i64().unwrap(), at("heatSetpoint"), at("coolSetpoint"))
        };
        assert_eq!(of(&c, "mode", json!("heat")), ("msp", 1, 20., 24.4));
        assert_eq!(of(&c, "target_temperature", json!(23)), ("msp", 3, 20.8, 25.2));
        let mut heat = c.clone();
        heat["mode"] = json!(1);
        assert_eq!(of(&heat, "target_temperature", json!(23.5)), ("msp", 1, 23.5, 25.7));
        assert_eq!(of(&heat, "target_temperature", json!(29.8)), ("msp", 1, 29.8, 32.));
        heat["mode"] = json!(2);
        assert_eq!(of(&heat, "target_temperature", json!(21)), ("msp", 2, 18.8, 21.));
        heat["mode"] = json!(1);
        (heat["setpointMaximum"], heat["setpointDelta"]) = (json!(29.44), json!(1.67));
        assert_eq!(of(&heat, "target_temperature", json!(27.8)), ("msp", 1, 27.8, 29.4));
        (heat["setpointMinimum"], heat["setpointMaximum"], heat["setpointDelta"]) = (json!(13.8), json!(16.02), json!(2.22));
        assert_eq!(of(&heat, "target_temperature", json!(13.8)), ("msp", 1, 13.8, 16.));

        // Both of them have to fit between the ends, and what does not is refused.
        for (mode, least, most) in [(1, 10., 29.8), (2, 12.2, 32.), (3, 11.1, 30.9), (0, 11.1, 30.9)] {
            let mut d = hall();
            d["mode"] = json!(mode);
            let t = thing("t1", "", &d);
            let cap = t.caps.iter().find(|c| c.id == "target_temperature").unwrap();
            assert_eq!((cap.min, cap.max), (Some(least), Some(most)), "{mode}");
            let c = Value::Object(t.config);
            for (v, taken) in [(least - 0.5, false), (least, true), (most, true), (most + 0.5, false)] {
                assert_eq!(order(&c, "target_temperature", &json!(v)).is_ok(), taken, "{mode} {v}");
            }
            let (_, body) = order(&c, "target_temperature", &json!(most)).unwrap();
            let mut new = d.clone();
            new.as_object_mut().unwrap().extend(body.as_object().unwrap().clone());
            assert_eq!(thing("t1", "", &new).state["target_temperature"], most, "{mode}: not another one than asked for");
        }
        assert_eq!(order(&c, "schedule", &json!(true)).unwrap(), ("schedule", json!({"scheduleEnabled": true})));
        assert!(order(&json!({}), "mode", &json!("off")).is_err());
    }

    #[tokio::test]
    async fn a_token_a_key_and_a_thermostat_that_is_away() {
        let asked = Arc::new(Mutex::new(vec![]));
        let puts = asked.clone();
        let told = move |uri: Uri, headers: HeaderMap, body: String| async move {
            puts.lock().unwrap().push(format!(
                "{uri} {} {} {body}",
                headers["x-api-key"].to_str().unwrap(),
                headers["authorization"].to_str().unwrap()
            ))
        };
        let app = Router::new()
            .route("/token", post(|| async { Json(json!({"accessToken": "a", "accessTokenExpiresIn": 900, "tokenType": "Bearer"})) }))
            .route("/devices", get(|| async { Json(json!([{"locationName": "Home", "devices": [{"id": "t1", "name": "Hall"}, {"id": "t2"}]}])) }))
            .route("/devices/t1", get(|| async { Json(hall()) }))
            .route("/devices/t2", get(|| async { (StatusCode::BAD_REQUEST, Json(json!({"message": "DeviceOfflineException"}))) }))
            .route("/devices/t1/msp", axum::routing::put(told));
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api = format!("http://{}", server.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(server, app).await });
        let (one, http) = (DaikinOne { api, settles: Duration::from_millis(100), ..Default::default() }, Client::new());
        let answers = [("email", "me@example.org"), ("token", "t"), ("key", "k")].map(|(k, v)| (k.into(), json!(v)));
        let mut link = Link { answers: Map::from_iter(answers), ..Default::default() };
        let Step::Done(keys) = one.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys = keys;
        let all = one.list(&http, &link).await.unwrap();
        assert_eq!(all.iter().map(|t| (t.key.as_str(), t.online)).collect::<Vec<_>>(), [("t1", true), ("t2", false)]);
        let hall = added(&all[0]);
        one.command(&http, &link, &hall, "mode", &json!("heat")).await.unwrap();
        one.command(&http, &link, &hall, "target_temperature", &json!(21)).await.unwrap();
        let expected = [
            r#"/devices/t1/msp k Bearer a {"coolSetpoint":24.4,"heatSetpoint":20.0,"mode":1}"#,
            r#"/devices/t1/msp k Bearer a {"coolSetpoint":24.4,"heatSetpoint":21.0,"mode":1}"#,
        ];
        assert_eq!(*asked.lock().unwrap(), expected);
        let before = Instant::now();
        one.read(&http, &link, &[hall]).await.unwrap();
        assert!(before.elapsed() > Duration::from_millis(80), "the cloud needs a moment");

        // Mode and temperature in one scene: the readings rest for longer than anybody waits for an order.
        let hub = Hub::new(crate::db::Db::memory(), std::env::temp_dir()).unwrap();
        let made = Made::new(&hub, Box::new(DaikinOne { settles: Duration::from_secs(15), told: Mutex::default(), ..one })).unwrap();
        hub.add_adapter(made.clone());
        made.connect(&hub, None, link.answers.clone()).await.unwrap();
        let id = super::super::link_tests::add(&hub, "daikinone", "t1").await.id;
        asked.lock().unwrap().clear();
        hub.command(&id, "mode", json!("heat")).await.unwrap();
        hub.command(&id, "target_temperature", json!(21)).await.unwrap();
        assert_eq!(*asked.lock().unwrap(), expected);
        // Its new limits count at once.
        hub.command(&id, "target_temperature", json!(10)).await.unwrap();
        hub.command(&id, "mode", json!("cool")).await.unwrap();
        assert!(hub.command(&id, "target_temperature", json!(10)).await.is_err());
        hub.command(&id, "target_temperature", json!(32)).await.unwrap();
    }

    #[test]
    fn a_thermostat_that_only_heats_or_only_cools() {
        for (limit, mode, options, word, target) in [
            (2, 1, &["off", "heat"][..], "heat", 20.0),
            (3, 2, &["off", "cool"], "cool", 24.4),
            (1, 4, &["off", "heat", "cool", "heat_cool"], "emergency_heat", 20.0),
        ] {
            let mut d = hall();
            (d["modeLimit"], d["mode"]) = (json!(limit), json!(mode));
            let t = thing("t1", "Hall", &d);
            assert_eq!((&t.state["mode"], &t.state["target_temperature"]), (&json!(word), &json!(target)));
            assert_eq!(t.caps.iter().find(|c| c.id == "mode").unwrap().options, options);
            assert!(order(&Value::Object(t.config), "dance", &json!(1)).is_err());
        }
    }
}
