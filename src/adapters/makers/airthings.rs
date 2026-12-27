//! Airthings monitors and the Renew purifier through the consumer API, for personal use, with keys the owner makes:
//! https://consumer-api-doc.airthings.com/ and https://consumer-api.airthings.com/openapi.yaml
use super::*;

pub struct Airthings {
    api: String,
    accounts: String,
    /// The sensors may be asked once in two minutes: what they said and when.
    said: tokio::sync::Mutex<HashMap<String, (i64, Vec<Value>)>>,
    /// The last order for a purifier. It gets there a while later, and until then the service answers with the old state.
    told: Mutex<HashMap<String, (i64, Value)>>,
}
impl Default for Airthings {
    fn default() -> Self {
        let (api, accounts) = ("https://consumer-api.airthings.com/v1".into(), "https://accounts-api.airthings.com/v1".into());
        Self { api, accounts, said: Default::default(), told: Default::default() }
    }
}

const PURIFIER: &str = "AP_1";
const MODES: [&str; 5] = ["off", "auto", "sleep", "boost", "manual"];
const REST: i64 = 120_000;

/// A device, what its sensors said last, and what a purifier does.
fn thing(d: &Value, said: &Value, does: &Value, now: i64) -> Option<Thing> {
    // The number becomes a part of addresses.
    let (id, of) = (d["serialNumber"].as_str().filter(|id| plain(id))?, d["type"].as_str().unwrap_or_default());
    let mut t = Thing::new(id, d["name"].as_str().unwrap_or("Airthings"), if of == PURIFIER { "freshener" } else { "climate_sensor" });
    t.model = d["productName"].as_str().map(|p| format!("Airthings {p}"));
    t.config.insert("type".into(), json!(of));
    // Some reach the service only through a phone, so an hour of silence means nothing.
    let at = said["recordedAt"].as_str().and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok());
    t.online = at.is_none_or(|at| now - at.timestamp_millis() < 6 * 3_600_000);
    let n = Capability::number;
    for s in said["sensors"].as_array().into_iter().flatten().take(50) {
        let (value, unit) = (&s["value"], s["unit"].as_str().unwrap_or_default());
        let (cap, value) = match s["sensorType"].as_str().unwrap_or_default() {
            "temp" => (n("temperature", "°C"), json!(celsius(value, if unit == "f" { "F" } else { "C" }))),
            "humidity" => (n("humidity", "%"), json!(value.as_f64())),
            "co2" => (n("co2", "ppm"), json!(value.as_f64())),
            "voc" => (n("voc", "ppb"), json!(value.as_f64())),
            "pm25" => (n("pm25", "µg/m³"), json!(value.as_f64())),
            "pm1" => (Capability { name: Some("PM1".into()), ..n("pm1", "µg/m³") }, json!(value.as_f64())),
            // Only in the units that were asked for: a value in inches of mercury would be a lie.
            "pressure" if unit != "inhg" => (n("pressure", "hPa"), json!(value.as_f64())),
            "radonShortTermAvg" if unit != "pci" => {
                (Capability { name: Some("Radon, 24 hours".into()), ..n("radon", "Bq/m³") }, json!(value.as_f64()))
            }
            "lux" => (n("illuminance", "lx"), json!(value.as_f64())),
            "sla" => (n("noise", "dB"), json!(value.as_f64())),
            _ => continue,
        };
        t.says(cap, value);
    }
    t.says(n("battery", "%"), json!(said["batteryPercentage"].as_f64()));
    if of == PURIFIER {
        let word = does["mode"].as_str().map(str::to_lowercase).filter(|m| MODES.contains(&m.as_str()));
        let mode = Capability::list("mode", "enum", &MODES).writable();
        let speed = Capability { step: Some(20.), ..n("speed", "%").writable().range(20., 100.) };
        t.can(mode.clone());
        t.can(speed.clone());
        t.says(mode, json!(word));
        t.says(speed, json!(does["fanSpeed"].as_f64().map(|s| s.clamp(1., 5.) * 20.)));
    }
    // A hub is on the list as well, but measures nothing.
    (!t.caps.is_empty()).then_some(t)
}

fn order(d: &Device, cap: &str, value: &Value) -> Result<Value> {
    let gear = |percent: Option<f64>| (percent.unwrap_or(60.) / 20.).round().clamp(1., 5.) as u8;
    Ok(match (cap, value.as_str()) {
        ("mode", Some("manual")) => json!({"mode": "MANUAL", "fanSpeed": gear(d.state.get("speed").and_then(Value::as_f64))}),
        ("mode", Some(mode)) if MODES.contains(&mode) => json!({"mode": mode.to_uppercase()}),
        ("speed", _) => json!({"mode": "MANUAL", "fanSpeed": gear(value.as_f64())}),
        _ => bail!(GONE),
    })
}

impl Airthings {
    fn account(&self, link: &Link, path: &str) -> String {
        format!("{}/accounts/{}{path}", self.api, link.get("account"))
    }
    async fn get(&self, http: &Client, link: &Link, path: &str) -> Result<Value> {
        json(http.get(self.account(link, path)).bearer_auth(link.get("access"))).await
    }
    async fn sensors(&self, http: &Client, link: &Link) -> Result<Vec<Value>> {
        let mut said = self.said.lock().await;
        if let Some((_, all)) = said.get(&link.id).filter(|(at, _)| now_ms() - at < REST) {
            return Ok(all.clone());
        }
        let mut all = vec![];
        for page in 1..=5 {
            let answer = self.get(http, link, &format!("/sensors?pageNumber={page}")).await?;
            all.extend(answer["results"].as_array().into_iter().flatten().cloned());
            if answer["hasNext"] != true {
                break;
            }
        }
        said.insert(link.id.clone(), (now_ms(), all.clone()));
        Ok(all)
    }
    async fn things(&self, http: &Client, link: &Link, devices: &[Value]) -> Result<Vec<Thing>> {
        let sensors = self.sensors(http, link).await?;
        let mut out = vec![];
        for d in devices {
            let id = d["serialNumber"].as_str().unwrap_or_default();
            let mut does = Value::Null;
            if d["type"] == PURIFIER && plain(id) {
                let told = self.told.lock().unwrap().get(id).filter(|(at, _)| now_ms() - at < REST).map(|(_, order)| order.clone());
                does = match told {
                    Some(order) => order,
                    // The sensors have just answered, so a refusal is about this purifier alone.
                    None => self.get(http, link, &format!("/devices/{id}/remote-control")).await.unwrap_or_default(),
                };
            }
            let said = sensors.iter().find(|s| s["serialNumber"] == id).unwrap_or(&Value::Null);
            out.extend(thing(d, said, &does, now_ms()));
        }
        Ok(out)
    }
}

#[async_trait]
impl Maker for Airthings {
    fn about(&self) -> About {
        let needs = vec![ask("client", "Client ID"), secret("secret", "Client Secret")];
        About { id: "airthings", name: "Airthings", cloud: true, kind: "climate_sensor", needs, mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        self.said.lock().await.remove(&link.id);
        let mut keys = self.renew(http, link).await.map_err(|e| match e.to_string().as_str() {
            SIGN_IN => anyhow::anyhow!("Airthings does not accept this Client ID and Client Secret. Copy both again."),
            _ => e,
        })?;
        let access = keys["access"].as_str().unwrap_or_default();
        let all = json(http.get(format!("{}/accounts", self.api)).bearer_auth(access)).await?;
        let account = all["accounts"][0]["id"].as_str().filter(|id| plain(id)).context("There is no Airthings account behind these keys.")?;
        keys.insert("account".into(), json!(account));
        Ok(Step::Done(keys))
    }
    /// There is no refresh token: the two keys get a new one each time.
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        let body = json!({"grant_type": "client_credentials", "client_id": link.get("client"), "client_secret": link.get("secret"),
            "scope": ["read:device:current_values"]});
        renewed(http.post(format!("{}/token", self.accounts)).json(&body)).await
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = self.get(http, link, "/devices").await?;
        let all: Vec<Value> = all["devices"].as_array().into_iter().flatten().take(200).cloned().collect();
        self.things(http, link, &all).await
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let all: Vec<Value> = devices.iter().map(|d| json!({"serialNumber": d.key, "type": d.config["type"]})).collect();
        self.things(http, link, &all).await
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let order = order(d, cap, value)?;
        let url = self.account(link, &format!("/devices/{}/remote-control", d.key));
        let (status, body) = answer(http.put(url).bearer_auth(link.get("access")).json(&order)).await?;
        let refused = matches!(status.as_u16(), 400 | 403 | 404);
        ensure!(!refused, "Airthings refused. Check in its app that the purifier is online.");
        good(status, body)?;
        self.told.lock().unwrap().insert(d.key.clone(), (now_ms(), order));
        Ok(())
    }
    /// All calls together count towards an hourly limit.
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(300)
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::added, *};
    use axum::{Json, Router, routing::get, routing::post};

    #[test]
    fn a_monitor_says_what_it_measures() {
        let d = json!({"serialNumber": "2900000001", "name": "Bedroom", "type": "WAVE_PLUS", "productName": "Wave Plus"});
        let said = json!({"recordedAt": "2026-01-02T03:00:00Z", "batteryPercentage": 80, "sensors": [
            {"sensorType": "temp", "value": 20.44, "unit": "c"}, {"sensorType": "radonShortTermAvg", "value": 35, "unit": "bq"},
            {"sensorType": "pressure", "value": 29.9, "unit": "inhg"}, {"sensorType": "mold", "value": 1}, null]});
        let now = 1_767_322_800_000; // 2026-01-02T03:00:00Z
        let t = thing(&d, &said, &Value::Null, now).unwrap();
        assert_eq!((t.key.as_str(), t.name.as_str(), t.online), ("2900000001", "Bedroom", true));
        assert_eq!(Value::Object(t.state), json!({"temperature": 20.4, "radon": 35.0, "battery": 80.0}));
        assert!(!thing(&d, &said, &Value::Null, now + 7 * 3_600_000).unwrap().online);
        assert!(thing(&json!({"serialNumber": "../1"}), &said, &Value::Null, now).is_none());
        assert!(thing(&d, &Value::Null, &Value::Null, now).is_none());
    }

    #[tokio::test]
    async fn a_purifier_is_connected_and_told() {
        let asked = Arc::new(Mutex::new(vec![]));
        let (log, count) = (asked.clone(), asked.clone());
        let device = json!({"serialNumber": "3100000001", "name": "Renew", "type": "AP_1"});
        let sensors =
            json!({"results": [{"serialNumber": "3100000001", "sensors": [{"sensorType": "pm25", "value": 4, "unit": "mgpc"}]}], "hasNext": false});
        let app = Router::new()
            .route(
                "/token",
                post(|Json(b): Json<Value>| async move {
                    match b["client_secret"] == "s" {
                        true => Json(json!({"access_token": "a", "expires_in": 3600})),
                        false => Json(json!({"error": "invalid_client"})),
                    }
                }),
            )
            .route("/accounts", get(|| async { Json(json!({"accounts": [{"id": "acc-1"}]})) }))
            .route("/accounts/acc-1/devices", get(move || async move { Json(json!({"devices": [device]})) }))
            .route(
                "/accounts/acc-1/sensors",
                get(move || async move {
                    count.lock().unwrap().push("sensors".to_string());
                    Json(sensors)
                }),
            )
            .route(
                "/accounts/acc-1/devices/3100000001/remote-control",
                get(|| async { Json(json!({"mode": "AUTO"})) }).put(|body: String| async move { log.lock().unwrap().push(body) }),
            );
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api = format!("http://{}", server.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(server, app).await.unwrap() });

        let (maker, http) = (Airthings { api: api.clone(), accounts: api, ..Default::default() }, Client::new());
        let mut link = Link { answers: Map::from_iter([("client".into(), json!("c")), ("secret".into(), json!("wrong"))]), ..Default::default() };
        assert!(maker.connect(&http, &link).await.err().unwrap().to_string().starts_with("Airthings does not accept"));
        link.answers.insert("secret".into(), json!("s"));
        let Step::Done(keys) = maker.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys = keys;
        let t = maker.list(&http, &link).await.unwrap().remove(0);
        assert_eq!(Value::Object(t.state.clone()), json!({"pm25": 4.0, "mode": "auto"}));

        maker.command(&http, &link, &added(&t), "speed", &json!(80)).await.unwrap();
        // The service still says "auto", and the sensors are not asked again so soon.
        let t = maker.read(&http, &link, &[added(&t)]).await.unwrap().remove(0);
        assert_eq!(Value::Object(t.state), json!({"pm25": 4.0, "mode": "manual", "speed": 80.0}));
        assert_eq!(*asked.lock().unwrap(), ["sensors", r#"{"fanSpeed":4,"mode":"MANUAL"}"#]);
    }

    #[tokio::test]
    async fn everything_a_view_measures_and_the_modes_of_a_purifier() {
        use super::super::tests::{maker, state};
        let one = |kind: &str, value: f64, unit: &str| json!({"sensorType": kind, "value": value, "unit": unit});
        let all = [
            one("humidity", 41., "pct"),
            one("co2", 612., "ppm"),
            one("voc", 90., "ppb"),
            one("pm1", 3., "mgpc"),
            one("lux", 12., "lux"),
            one("sla", 38., "spl"),
            one("temp", 68., "f"),
        ];
        let (at, _) = maker(move |_, q| match q {
            "GET /accounts/a/devices" => json!({"devices": [{"serialNumber": "1", "type": "VIEW_PLUS"}, {"serialNumber": "2", "type": "HUB"}]}),
            "GET /accounts/a/sensors?pageNumber=1" => json!({"results": [{"serialNumber": "2", "sensors": []}], "hasNext": true}),
            "GET /accounts/a/sensors?pageNumber=2" => json!({"results": [{"serialNumber": "1", "sensors": all}]}),
            _ => json!(404),
        })
        .await;
        let (maker, http) = (Airthings { api: at.clone(), accounts: at, ..Default::default() }, Client::new());
        let link = super::super::lifx::tests::link("", &[("account", "a")]);
        let all = maker.list(&http, &link).await.unwrap();
        assert_eq!(all.len(), 1, "a hub measures nothing");
        assert_eq!(
            state(&all[0]),
            json!({"humidity": 41.0, "co2": 612.0, "voc": 90.0, "pm1": 3.0, "illuminance": 12.0, "noise": 38.0, "temperature": 20.0})
        );
        let mut d = added(&all[0]);
        assert_eq!(order(&d, "mode", &json!("manual")).unwrap(), json!({"mode": "MANUAL", "fanSpeed": 3}));
        d.state.insert("speed".into(), json!(100));
        assert_eq!(order(&d, "mode", &json!("manual")).unwrap(), json!({"mode": "MANUAL", "fanSpeed": 5}));
        assert_eq!(order(&d, "mode", &json!("boost")).unwrap(), json!({"mode": "BOOST"}));
        assert!(order(&d, "mode", &json!("dance")).is_err() && order(&d, "on", &json!(true)).is_err());
        assert_eq!(
            maker.command(&http, &link, &d, "mode", &json!("off")).await.unwrap_err().to_string(),
            "Airthings refused. Check in its app that the purifier is online."
        );
        assert!(maker.connect(&http, &link).await.err().unwrap().to_string() != SIGN_IN);
    }
}
