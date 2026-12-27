//! Somfy TaHoma, Developer Mode: https://github.com/Somfy-Developer/Somfy-TaHoma-Developer-Mode
use super::*;
use crate::adapters::driven;

pub struct Somfy {
    scheme: &'static str,
}
impl Default for Somfy {
    fn default() -> Self {
        Self { scheme: "https" }
    }
}

impl Somfy {
    fn request(&self, http: &Client, link: &Link, method: reqwest::Method, path: &str) -> Result<RequestBuilder> {
        let url = format!("{}://{}/enduser-mobile-web/1/enduserAPI{path}", self.scheme, link.at(8443)?);
        Ok(http.request(method, url).bearer_auth(link.get("token")))
    }
}

/// `io://1234-5678-3293/5770898`, `ExteriorScreen` → `Exterior screen 5770898`
fn name(url: &str, class: &str) -> String {
    let words: String = class.chars().flat_map(|c| [c.is_uppercase().then_some(' '), Some(c.to_ascii_lowercase())]).flatten().collect();
    let mut name = format!("{} {}", words.trim(), url.rsplit('/').next().unwrap_or_default());
    name[..1].make_ascii_uppercase();
    name
}

fn thing(v: &Value) -> Option<Thing> {
    let url = v["deviceURL"].as_str()?;
    let class = v["definition"]["uiClass"].as_str().filter(|c| c.is_ascii() && !c.is_empty()).unwrap_or("Somfy");
    let commands: Vec<&str> = v["definition"]["commands"].as_array()?.iter().filter_map(|c| c["commandName"].as_str()).collect();
    let first = |list: &[&str]| list.iter().find(|c| commands.contains(c)).map(|c| c.to_string());
    let state = |name: &str| v["states"].as_array().into_iter().flatten().find(|s| s["name"] == name).map(|s| &s["value"]);
    let number = |name: &str| state(name).and_then(Value::as_f64);
    let label = v["label"].as_str().filter(|l| !l.is_empty()).map(String::from);
    let mut t = Thing::new(url, label.unwrap_or_else(|| name(url, class)), "other");
    t.model = Some(format!("Somfy {class}"));
    // The box itself sometimes says so of a device that answers, whose state then knows better.
    t.online = v["available"] != false || state("core:StatusState").is_some_and(|s| s == "available");

    if let (Some(open), Some(close)) = (first(&["open", "deploy", "up", "openSlats"]), first(&["close", "undeploy", "down", "closeSlats"])) {
        t.kind = if class.contains("Gate") || class.contains("Garage") { "gate" } else { "cover" }.into();
        let stop = first(&["stop"]);
        let [status, action] = driven(stop.is_some());
        t.config = [("open", Some(open)), ("close", Some(close)), ("stop", stop)].into_iter().map(|(k, v)| (k.into(), json!(v))).collect();
        t.can(action);
        // The box counts how far it is closed.
        let position = number("core:ClosureState").map(|c| 100. - c.clamp(0., 100.));
        let cap = Capability::number("position", "%").range(0., 100.);
        t.says(if commands.contains(&"setClosure") { cap.writable() } else { cap }, json!(position));
        let target = number("core:TargetClosureState").map(|c| 100. - c);
        let word = match (state("core:MovingState") == Some(&json!(true)), position, target) {
            (true, Some(now), Some(to)) if to != now => Some(if to > now { "opening" } else { "closing" }),
            (_, Some(p), _) => Some(if p > 0. { "open" } else { "closed" }),
            // Each kind of drive has a name of its own for it.
            _ => match ["", "Unknown", "Pedestrian", "Partial"].iter().find_map(|w| state(&format!("core:OpenClosed{w}State"))?.as_str()) {
                Some("closed") => Some("closed"),
                Some("open" | "pedestrian" | "partial") => Some("open"),
                _ => None,
            },
        };
        t.knows(status, json!(word));
    } else if commands.contains(&"on") && commands.contains(&"off") {
        let dims = commands.contains(&"setIntensity");
        t.kind = if dims || class.contains("Light") { "light" } else { "switch" }.into();
        t.can(Capability::bool("on").writable());
        t.says(Capability::bool("on").writable(), json!(state("core:OnOffState").map(|s| s == "on" || *s == true)));
        if dims {
            let cap = Capability::number("brightness", "%").writable().range(1., 100.);
            t.can(cap.clone());
            t.says(cap, json!(number("core:LightIntensityState")));
        }
    } else {
        return None;
    }
    Some(t)
}

fn order(d: &Device, cap: &str, value: &Value) -> Result<Value> {
    let number = value.as_f64().unwrap_or_default().round() as i64;
    let (name, parameters) = match cap {
        "action" => (d.config[value.as_str().unwrap_or_default()].as_str().context(GONE)?, vec![]),
        "position" => ("setClosure", vec![100 - number]),
        "on" => (if value == true { "on" } else { "off" }, vec![]),
        "brightness" => ("setIntensity", vec![number]),
        _ => bail!(GONE),
    };
    Ok(json!({"label": "Domochek", "actions": [{"deviceURL": d.key, "commands": [{"name": name, "parameters": parameters}]}]}))
}

#[async_trait]
impl Maker for Somfy {
    fn about(&self) -> About {
        let needs = vec![host(), secret("token", "Token")];
        About { id: "somfy", name: "Somfy TaHoma", cloud: false, kind: "cover", needs, mdns: Some("_kizboxdev._tcp.local.") }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = json(self.request(http, link, reqwest::Method::GET, "/setup/devices")?).await?;
        Ok(all.as_array().context("The answer makes no sense. Is this the right address?")?.iter().take(500).filter_map(thing).collect())
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let said = json(self.request(http, link, reqwest::Method::POST, "/exec/apply")?.json(&order(d, cap, value)?)).await?;
        ensure!(said["execId"].is_string(), "The box refused. Try again.");
        Ok(())
    }
    /// Changes come from the queue below; the whole list is a lot of work for the box.
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(60)
    }
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let post = |path: &str| self.request(http, link, reqwest::Method::POST, path);
        let said = json(post("/events/register")?).await?;
        let id = said["id"].as_str().filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')).context(SILENT)?;
        // Once a second at most is allowed. After a restart the box does not know the queue any more, and this ends.
        loop {
            sleep(Duration::from_secs(2)).await;
            let events = json(post(&format!("/events/{id}/fetch"))?).await?;
            if events.as_array().is_some_and(|e| !e.is_empty()) {
                tx.send(Change::Look).await?;
            }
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
        http::{HeaderMap, StatusCode},
        routing::{get, post},
    };

    fn device(class: &str, commands: &[&str], states: Value) -> Value {
        let commands: Vec<Value> = commands.iter().map(|c| json!({"commandName": c, "nparams": 0})).collect();
        let states: Vec<Value> =
            states.as_object().unwrap().iter().map(|(k, v)| json!({"name": format!("core:{k}State"), "type": 1, "value": v})).collect();
        json!({"deviceURL": "io://1234-5678-3293/5770898", "definition": {"uiClass": class, "commands": commands}, "states": states})
    }

    #[test]
    fn a_screen_counts_from_closed_to_open() {
        let all = ["open", "close", "stop", "my", "up", "down", "setClosure", "setPosition", "deploy", "undeploy"];
        let of = |states| thing(&device("ExteriorScreen", &all, states)).unwrap();
        let t = of(json!({"Closure": 30, "TargetClosure": 100, "Moving": true, "OpenClosed": "open"}));
        assert_eq!((t.kind.as_str(), t.name.as_str()), ("cover", "Exterior screen 5770898"));
        assert_eq!(Value::Object(t.state.clone()), json!({"position": 70.0, "status": "closing"}));
        assert_eq!(of(json!({"Closure": 100, "TargetClosure": 100, "Moving": false})).state["status"], "closed");
        let sent = |cap, v| order(&added(&t), cap, &v).unwrap()["actions"][0]["commands"][0].clone();
        assert_eq!(sent("position", json!(80.0)), json!({"name": "setClosure", "parameters": [20]}));
        assert_eq!(sent("action", json!("stop")), json!({"name": "stop", "parameters": []}));
    }

    #[test]
    fn gates_awnings_lights_and_the_rest() {
        let gate = thing(&device("GarageDoor", &["open", "close"], json!({"OpenClosed": "closed"}))).unwrap();
        assert_eq!((gate.kind.as_str(), &gate.state["status"], gate.caps[0].options.len()), ("gate", &json!("closed"), 2));
        for (name, said, status) in
            [("Unknown", "closed", json!("closed")), ("Pedestrian", "pedestrian", json!("open")), ("Partial", "unknown", Value::Null)]
        {
            let t = thing(&device("Gate", &["open", "close"], json!({format!("OpenClosed{name}"): said}))).unwrap();
            assert_eq!(t.state["status"], status, "{name}");
        }
        for (states, online) in [(json!({}), false), (json!({"Status": "available"}), true), (json!({"Status": "unavailable"}), false)] {
            let mut gate = device("Gate", &["open", "close"], states);
            assert!(thing(&gate).unwrap().online);
            gate["available"] = json!(false);
            assert_eq!(thing(&gate).unwrap().online, online, "{gate}");
        }
        let awning = thing(&device("Awning", &["deploy", "undeploy", "stop"], json!({}))).unwrap();
        assert_eq!((awning.config["open"].as_str(), Value::Object(awning.state)), (Some("deploy"), json!({"status": null, "position": null})));
        let light = thing(&device("Light", &["on", "off", "setIntensity"], json!({"OnOff": "on", "LightIntensity": 40}))).unwrap();
        assert_eq!((light.kind.as_str(), Value::Object(light.state)), ("light", json!({"on": true, "brightness": 40.0})));
        assert!(thing(&device("ProtocolGateway", &["identify"], json!({}))).is_none() && thing(&json!({"deviceURL": 1})).is_none());
    }

    #[tokio::test]
    async fn an_event_in_the_queue_makes_the_hub_look() {
        let known = |h: &HeaderMap| if h["authorization"] == "Bearer t0ken" { Ok(()) } else { Err(StatusCode::UNAUTHORIZED) };
        let api = Router::new()
            .route(
                "/setup/devices",
                get(move |h: HeaderMap| async move { known(&h).map(|_| Json(json!([device("Light", &["on", "off"], json!({}))]))) }),
            )
            .route(
                "/exec/apply",
                post(|Json(v): Json<Value>| async move {
                    assert_eq!(v["actions"][0]["deviceURL"], "io://1234-5678-3293/5770898");
                    Json(json!({"execId": "e7a2"}))
                }),
            )
            .route("/events/register", post(|| async { Json(json!({"id": "c0de-1"})) }))
            .route(
                "/events/c0de-1/fetch",
                post(|| async { Json(json!([{"deviceURL": "io://1234-5678-3293/5770898", "name": "DeviceStateChangedEvent"}])) }),
            );
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = server.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(server, Router::new().nest("/enduser-mobile-web/1/enduserAPI", api)).await });
        let (maker, http) = (Somfy { scheme: "http" }, Client::new());
        assert_eq!(maker.list(&http, &link(host, &[("token", "wrong")])).await.unwrap_err().to_string(), SIGN_IN);
        let link = link(host, &[("token", "t0ken")]);
        let d = added(&maker.list(&http, &link).await.unwrap()[0]);
        maker.command(&http, &link, &d, "on", &json!(true)).await.unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        tokio::select! {
            r = maker.listen(&http, &link, tx) => panic!("{r:?}"),
            change = rx.recv() => assert!(matches!(change, Some(Change::Look))),
        }
    }
}
