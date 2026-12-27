//! Easee charging robots through the maker's cloud: https://developer.easee.com/docs
//! Its rules: the password is sent once and the access renewed with a token afterwards, failures are tried again ever more
//! slowly (the hub does that), the list of chargers is asked at most twice a minute and observations 100 times in 5 minutes.
//! Observations are numbered: https://developer.easee.com/docs/charger-observation-ids
// shortcut: asked every half minute, their SignalR stream would tell at once; add it when that is too slow.
use super::*;
use crate::adapters::mqtt::entities::num;

pub struct Easee {
    api: String,
}
impl Default for Easee {
    fn default() -> Self {
        Self { api: "https://api.easee.com".into() }
    }
}

const ASKED: &str = "47,48,109,120,121,124,250";
const REFUSED: &str = "Easee did not accept the sign-in. Check the phone number or email and the password.";
/// Equalizers are in the same list as the chargers.
const EQUALIZERS: [i64; 6] = [200, 201, 300, 500, 600, 1000];

fn thing(id: &str, name: &str, said: &Value) -> Thing {
    let of = |id: i64| said["observations"].as_array()?.iter().find(|o| o["id"] == id).map(|o| &o["value"]);
    let number = |id: i64| of(id).and_then(num);
    let mode = number(109).map_or(0, |n| n as i64);
    let mut t = Thing::new(id, name, "ev_charger");
    t.online = mode != 0 && of(250).is_none_or(|v| *v != false && v != "false");
    let status = match mode {
        1 => json!("idle"),
        3 => json!("charging"),
        // Waiting for a start or for a card, finished, or waiting for the car.
        2 | 4 | 6..=8 => json!("ready"),
        5 => json!("error"),
        _ => Value::Null,
    };
    t.says(Capability::list("status", "enum", &["idle", "ready", "charging", "error"]), status);
    // To pause is to allow 0 A, until another car comes.
    let (most, now) = (number(47).unwrap_or(32.).clamp(6., 40.), number(48));
    t.says(Capability::bool("on").writable(), json!(now.map(|a| a > 0. && mode != 7)));
    let limit = Capability::number("current_limit", "A").writable().range(6., most);
    let limit = Capability { name: Some("Current limit".into()), step: Some(1.), ..limit };
    t.says(limit, json!(now.filter(|a| *a >= 6.).map(|a| a.min(most))));
    t.says(Capability::number("power", "W"), json!(number(120).map(|kw| (kw * 1000.).round())));
    t.says(Capability::number("energy", "kWh"), json!(number(124).filter(|kwh| *kwh > 0.)));
    t.says(Capability { name: Some("Energy of this charge".into()), ..Capability::number("energy_session", "kWh") }, json!(number(121)));
    t.config.insert("card".into(), json!(mode == 7));
    t
}

fn change(d: &Device, cap: &str, value: &Value) -> Result<(&'static str, Value)> {
    Ok(match cap {
        // Whoever waits for a card has to be let in, whoever was paused has to go on.
        "on" if value == true && d.config["card"] == true => ("start_charging", Value::Null),
        "on" => (if value == true { "resume_charging" } else { "pause_charging" }, Value::Null),
        "current_limit" => {
            ensure!(d.state.get("on") != Some(&json!(false)), "Charging is paused. Turn it on first.");
            ("set_dynamic_charger_current", json!({"amps": value.as_f64().context(GONE)?.round() as i64, "minutes": 0}))
        }
        _ => bail!(GONE),
    })
}

impl Easee {
    async fn account(&self, http: &Client, what: &str, body: Value) -> Result<Map<String, Value>> {
        let (status, body) = answer(http.post(format!("{}/api/accounts/{what}", self.api)).json(&body)).await?;
        ensure!(!matches!(status.as_u16(), 400 | 401 | 403), REFUSED);
        let said: Value = serde_json::from_slice(&good(status, body)?)?;
        let (access, refresh) = (&said["accessToken"], &said["refreshToken"]);
        tokens(&json!({"access_token": access, "refresh_token": refresh, "expires_in": said["expiresIn"]}))
    }
    async fn sign_in(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        self.account(http, "login", json!({"userName": link.get("user"), "password": link.get("password")})).await
    }
    async fn observed(&self, http: &Client, link: &Link, id: &str, name: &str) -> Result<Option<Thing>> {
        ensure!(plain(id), GONE);
        let request = http.get(format!("{}/state/{id}/observations?ids={ASKED}", self.api)).bearer_auth(link.get("access"));
        let (status, body) = answer(request).await?;
        // One that was given away; every other failure has to slow the hub down.
        if status == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        Ok(Some(thing(id, name, &serde_json::from_slice(&good(status, body)?)?)))
    }
}

#[async_trait]
impl Maker for Easee {
    fn about(&self) -> About {
        let needs = vec![ask("user", "Phone number (+49…) or email"), secret("password", "Password")];
        About { id: "easee", name: "Easee", cloud: true, kind: "ev_charger", needs, mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        self.sign_in(http, link).await.map(Step::Done)
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        let old = json!({"accessToken": link.get("access"), "refreshToken": link.get("refresh")});
        match self.account(http, "refresh_token", old).await {
            // The token is too old, after a long power cut for example.
            Err(e) if e.to_string() == REFUSED => self.sign_in(http, link).await,
            other => other,
        }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let mut out = vec![];
        let all = json(http.get(format!("{}/api/chargers", self.api)).bearer_auth(link.get("access"))).await?;
        let chargers = all.as_array().into_iter().flatten().filter(|c| c["productCode"].as_i64().is_none_or(|p| !EQUALIZERS.contains(&p)));
        for c in chargers.take(10) {
            let Some(id) = c["id"].as_str() else { continue };
            out.extend(self.observed(http, link, id, c["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Easee")).await?);
        }
        Ok(out)
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let mut out = vec![];
        for d in devices {
            out.extend(self.observed(http, link, &d.key, &d.name).await?);
        }
        Ok(out)
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        ensure!(plain(&d.key), GONE);
        let (what, body) = change(d, cap, value)?;
        let request = http.post(format!("{}/api/chargers/{}/commands/{what}", self.api, d.key)).bearer_auth(link.get("access"));
        bytes(if body.is_null() { request } else { request.json(&body) }).await.map(drop)
    }
    fn every(&self, devices: usize) -> Duration {
        Duration::from_secs(30.max(devices as u64 * 12))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{added, served};
    use super::*;
    use axum::{
        Json, Router,
        extract::Path,
        http::HeaderMap,
        routing::{get, post},
    };

    fn said(values: &[(i64, Value)]) -> Value {
        json!({"observations": values.iter().map(|(id, v)| json!({"id": id, "value": v, "dataType": 4})).collect::<Vec<_>>()})
    }

    #[test]
    fn a_charger() {
        let all =
            [(109, json!(3)), (120, json!(7.36)), (121, json!(4.2)), (124, json!(1234.5)), (47, json!(16)), (48, json!(32)), (250, json!(true))];
        let t = thing("EH123456", "Garage", &said(&all));
        let state = json!({"status": "charging", "on": true, "current_limit": 16.0, "power": 7360.0, "energy": 1234.5, "energy_session": 4.2});
        assert_eq!((t.online, Value::Object(t.state.clone())), (true, state));
        assert_eq!(change(&added(&t), "on", &json!(false)).unwrap(), ("pause_charging", Value::Null));
        assert_eq!(change(&added(&t), "current_limit", &json!(10.0)).unwrap(), ("set_dynamic_charger_current", json!({"amps": 10, "minutes": 0})));
        let t = thing("EH123456", "Garage", &said(&[(109, json!(2)), (48, json!("0"))]));
        assert_eq!(Value::Object(t.state.clone()), json!({"status": "ready", "on": false}));
        assert_eq!(change(&added(&t), "on", &json!(true)).unwrap().0, "resume_charging");
        assert!(change(&added(&t), "current_limit", &json!(10)).is_err());
        let t = thing("EH123456", "Garage", &said(&[(109, json!(7)), (48, json!(16))]));
        assert_eq!((&t.state["on"], change(&added(&t), "on", &json!(true)).unwrap().0), (&json!(false), "start_charging"));
        assert!(!thing("x", "", &said(&[(109, json!(0))])).online && !thing("x", "", &said(&[(109, json!(1)), (250, json!(false))])).online);
    }

    #[tokio::test]
    async fn the_password_is_sent_only_when_nothing_else_helps() {
        let asked = Arc::new(Mutex::new(Vec::<String>::new()));
        let (accounts, commands) = (asked.clone(), asked.clone());
        let app = Router::new()
            .route(
                "/api/accounts/{what}",
                post(move |Path(what): Path<String>, Json(v): Json<Value>| async move {
                    accounts.lock().unwrap().push(what.clone());
                    let fine = v["password"] == "s3cret" || v["refreshToken"] == "r1";
                    let status = if fine { StatusCode::OK } else { StatusCode::BAD_REQUEST };
                    (status, Json(json!({"accessToken": "a1", "expiresIn": 3600, "refreshToken": "r1"})))
                }),
            )
            .route(
                "/api/chargers",
                get(|h: HeaderMap| async move {
                    assert_eq!(h["authorization"], "Bearer a1");
                    Json(json!([{"id": "EH1", "name": "Garage", "productCode": 1}, {"id": "QP1", "name": "Meter", "productCode": 200}]))
                }),
            )
            .route("/state/EH1/observations", get(|| async { Json(said(&[(109, json!(1)), (48, json!(16))])) }))
            .route(
                "/api/chargers/{id}/commands/{what}",
                post(move |Path((id, what)): Path<(String, String)>| async move { commands.lock().unwrap().push(format!("{id} {what}")) }),
            );
        let (easee, http) = (Easee { api: served(app).await }, Client::new());
        let answers = [("user", "+4712345678"), ("password", "s3cret")].map(|(k, v)| (k.into(), json!(v)));
        let mut link = Link { answers: Map::from_iter(answers), ..Default::default() };
        let Step::Done(keys) = easee.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys = keys;
        easee.renew(&http, &link).await.unwrap();
        link.keys["refresh"] = json!("old");
        easee.renew(&http, &link).await.unwrap();
        let list = easee.list(&http, &link).await.unwrap();
        assert_eq!((list.len(), &list[0].state["status"]), (1, &json!("idle")));
        let d = added(&list[0]);
        let gone = Device { key: "EH2".into(), ..d.clone() };
        assert_eq!(easee.read(&http, &link, &[gone, d.clone()]).await.unwrap().len(), 1);
        easee.command(&http, &link, &d, "on", &json!(false)).await.unwrap();
        assert_eq!(*asked.lock().unwrap(), ["login", "refresh_token", "refresh_token", "login", "EH1 pause_charging"]);
        link.answers["password"] = json!("wrong");
        let error = easee.connect(&http, &link).await.err().unwrap().to_string();
        assert_eq!(error, REFUSED);
    }
}
