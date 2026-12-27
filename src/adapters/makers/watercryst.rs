//! WATERCryst BIOCAT, which shuts off the water of a house: “myBIOCAT REST-API”, https://appapi.watercryst.com/api-v1.yaml
//! What the appliance is and how much it has counted is in the maker's own client, https://github.com/WATERCryst/pyocat (MIT).
//! Everything is a GET, the orders too; at most 200 requests within 15 minutes.
use super::*;

pub struct Watercryst {
    api: String,
}
impl Default for Watercryst {
    fn default() -> Self {
        Self { api: "https://appapi.watercryst.com/v1".into() }
    }
}

fn thing(link: &Link, state: &Value, now: &Value) -> Thing {
    let serial = link.get("serial");
    // Where nothing can shut the water off, this is empty.
    let guards = link.keys.get("guards") == Some(&json!(true)) || state["waterProtection"].as_object().is_some_and(|w| !w.is_empty());
    let name = Some(link.get("name")).filter(|n| !n.is_empty()).unwrap_or("BIOCAT");
    let mut t = Thing::new(if serial.is_empty() { &link.id } else { serial }, name, if guards { "valve" } else { "water_meter" });
    t.model = Some(format!("WATERCryst {}", link.get("model")).trim().into());
    t.online = state["online"] != false;
    let n = Capability::number;
    let mode = state["mode"]["id"].as_str();
    if guards {
        let on = Capability::bool("on").writable();
        t.can(on);
        // LS is in the maker's client only. In an error nobody says which way it stands, and what was known before is no answer.
        t.state.insert("on".into(), json!(mode.filter(|m| !matches!(*m, "ER" | "FS")).map(|m| !matches!(m, "WO" | "LS"))));
        t.says(Capability::bool("leak"), mode == Some("LS") || state["mlState"] == "leakage");
    }
    t.says(n("flow", "L/min"), now["flowRate"].clone());
    t.says(n("water", "m³"), json!(now["totalConsumption"].as_f64().map(|l| l / 1000.)));
    t.says(n("water_temperature", "°C"), now["waterTemp"].clone());
    t.says(Capability { name: Some("Water pressure".into()), ..n("water_pressure", "bar") }, now["pressure"].clone());
    let fault = matches!(mode, Some("ER" | "FS")) || state["event"]["category"] == "error";
    t.says(Capability { name: Some("Fault".into()), ..Capability::bool("failure") }, fault);
    t
}

impl Watercryst {
    async fn get(&self, http: &Client, link: &Link, path: &str) -> Result<Value> {
        let (status, body) = answer(http.get(format!("{}/{path}", self.api)).header("X-API-KEY", link.get("key"))).await?;
        ensure!(status != StatusCode::FORBIDDEN, "Switch on the REST API of this appliance on app.watercryst.com first.");
        let body = good(status, body)?;
        Ok(serde_json::from_slice(&body).unwrap_or_default())
    }
}

#[async_trait]
impl Maker for Watercryst {
    fn about(&self) -> About {
        About { id: "watercryst", name: "WATERCryst BIOCAT", cloud: true, kind: "valve", needs: vec![secret("key", "API key")], mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        self.get(http, link, "state?format=plain").await?;
        let d = lacking(self.get(http, link, "device").await)?;
        let model = [&d["line"], &d["series"]].into_iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ");
        let keys = [
            ("serial", d["biocatSerial"].clone()),
            ("name", d["name"].clone()),
            ("model", json!(model)),
            ("guards", d["hasLeakageProtectionSystem"].clone()),
        ];
        Ok(Step::Done(Map::from_iter(keys.map(|(k, v)| (k.into(), v)))))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let state = self.get(http, link, "state?format=plain").await?;
        // A page that says something else must not count as “no leak”.
        ensure!(state["mode"].is_object() || state["online"].is_boolean(), "The answer makes no sense. Is this the right address?");
        // Old firmware does not measure at once, and one that is away does not answer.
        let now = lacking(self.get(http, link, "measurements/direct").await)?;
        Ok(vec![thing(link, &state, &now)])
    }
    async fn command(&self, http: &Client, link: &Link, _: &Device, cap: &str, value: &Value) -> Result<()> {
        ensure!(cap == "on", GONE);
        self.get(http, link, if value == true { "watersupply/open" } else { "watersupply/close" }).await.map(drop)
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(30)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::tests::{added, served},
        *,
    };
    use axum::{
        Json, Router,
        extract::State,
        http::{HeaderMap, Uri},
        response::IntoResponse,
    };

    fn state(t: &Thing) -> Value {
        Value::Object(t.state.clone())
    }

    #[test]
    fn open_until_it_says_that_it_is_shut() {
        let link = Link { keys: Map::from_iter([("guards".into(), json!(true))]), id: "l".into(), ..Default::default() };
        let is = |mode: &str, ml: &str, event: Value| {
            let s = thing(&link, &json!({"mode": {"id": mode}, "mlState": ml, "event": event}), &Value::Null).state;
            ["on", "leak", "failure"].map(|k| s[k].clone())
        };
        assert_eq!(is("WT", "success", json!({})), [json!(true), json!(false), json!(false)]);
        assert_eq!(is("LS", "idle", json!({"category": "warning"})), [json!(false), json!(true), json!(false)]);
        assert_eq!(is("WO", "leakage", json!({"category": "error"})), [json!(false), json!(true), json!(true)]);
        assert_eq!(is("ER", "idle", json!({})), [Value::Null, json!(false), json!(true)]);
        // Those that only treat the water have nothing to close.
        let t = thing(&Link::default(), &json!({"mode": {"id": "WT"}, "waterProtection": {}}), &json!({"totalConsumption": 1500}));
        assert_eq!((t.kind.as_str(), state(&t)), ("water_meter", json!({"water": 1.5, "failure": false})));
    }

    #[tokio::test]
    async fn from_the_key_to_a_closed_tap() {
        let asked = Arc::new(Mutex::new(Vec::<String>::new()));
        async fn say(State(asked): State<Arc<Mutex<Vec<String>>>>, uri: Uri, head: HeaderMap) -> axum::response::Response {
            match head["x-api-key"].to_str().unwrap() {
                "right" => {}
                "off" => return StatusCode::FORBIDDEN.into_response(),
                _ => return StatusCode::UNAUTHORIZED.into_response(),
            }
            asked.lock().unwrap().push(uri.path().into());
            // The examples of the document.
            Json(match uri.path() {
                "/device" => json!({"biocatSerial": "KLS-1", "line": "KLS", "series": "3000", "name": "Cellar", "hasLeakageProtectionSystem": true}),
                "/state" => json!({"online": true, "mode": {"id": "WT", "name": "Water Treatment"}, "waterProtection": {"absenceModeEnabled": true}, "mlState": "success"}),
                "/measurements/direct" => json!({"type": "measurement", "waterTemp": 24, "pressure": 3.56, "flowRate": 2.33, "totalConsumption": 1057516}),
                _ => return StatusCode::OK.into_response(),
            })
            .into_response()
        }
        let maker = Watercryst { api: served(Router::new().fallback(say).with_state(asked.clone())).await };
        let http = Client::new();
        let mut link = Link { answers: Map::from_iter([("key".into(), json!("wrong"))]), ..Default::default() };
        assert_eq!(maker.connect(&http, &link).await.err().unwrap().to_string(), SIGN_IN);
        link.answers.insert("key".into(), json!("off"));
        assert!(maker.connect(&http, &link).await.err().unwrap().to_string().contains("app.watercryst.com"));
        link.answers.insert("key".into(), json!("right"));
        let Step::Done(keys) = maker.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys = keys;
        let t = maker.list(&http, &link).await.unwrap().remove(0);
        assert_eq!((t.key.as_str(), t.name.as_str(), t.kind.as_str(), t.model.as_deref()), ("KLS-1", "Cellar", "valve", Some("WATERCryst KLS 3000")));
        let all =
            json!({"on": true, "leak": false, "flow": 2.33, "water": 1057.516, "water_temperature": 24, "water_pressure": 3.56, "failure": false});
        assert_eq!(state(&t), all);
        maker.command(&http, &link, &added(&t), "on", &json!(false)).await.unwrap();
        assert_eq!(asked.lock().unwrap().last().unwrap(), "/watersupply/close");
        assert!(maker.command(&http, &link, &added(&t), "leak", &json!(false)).await.is_err());
    }
}
