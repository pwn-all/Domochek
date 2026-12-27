//! Sonoff switches in the home network, either in DIY mode (https://help.sonoff.tech/docs/DIY-MODE-API-PROTOCOL) or,
//! the newer ones, by the Device RPC API (https://help.sonoff.tech/docs/API_Welcome).
use super::*;

pub struct Sonoff;

const REFUSED: &str = "The device refused. Try again.";

async fn diy(http: &Client, link: &Link, id: &str, what: &str, data: Value) -> Result<Value> {
    let request = http.post(format!("http://{}/zeroconf/{what}", link.at(8081)?));
    let mut v = json(request.json(&json!({"deviceid": id, "data": data}))).await?;
    // The app's own mode encrypts everything with a key that only the maker's cloud has.
    ensure!(v["error"] != 401, "Switch the device to DIY mode first.");
    ensure!(v["error"] == 0, REFUSED);
    Ok(v["data"].take())
}

async fn rpc(http: &Client, link: &Link, method: &str, params: Value) -> Result<Value> {
    let request = http.post(format!("http://{}/rpc", link.at(80)?));
    let mut v = json(request.json(&json!({"id": 1, "src": "domochek", "method": method, "params": params}))).await?;
    ensure!(v["result"].is_object(), REFUSED);
    Ok(v["result"].take())
}

/// From firmware 3.7.6 on a device wants to hear its own number first, and tells it only by mDNS.
async fn number(link: &Link) -> Result<String> {
    let ip = link.socket(8081).await?.ip().to_string();
    let (tx, mut rx) = tokio::sync::mpsc::channel(16);
    let search = async {
        tokio::select! {
            _ = Sonoff.find(tx) => None,
            id = async {
                loop {
                    let (host, name) = rx.recv().await?;
                    if host == ip && let Some(id) = name.strip_prefix("eWeLink_") {
                        return Some(id.to_string());
                    }
                }
            } => id,
        }
    };
    timeout(Duration::from_secs(8), search).await.ok().flatten().context("The device does not tell its number. Switch it to DIY mode first.")
}

fn channel(i: u64) -> String {
    if i == 1 { "on".into() } else { format!("on_{i}") }
}

#[async_trait]
impl Maker for Sonoff {
    fn about(&self) -> About {
        About { id: "sonoff", name: "Sonoff", cloud: false, kind: "switch", needs: vec![host()], mdns: Some("_ewelink._tcp.local.") }
    }
    /// The newer ones are asked and told without their number.
    fn tells(&self) -> Option<&'static str> {
        Some("id")
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        if let Ok(info) = rpc(http, link, "Sonoff.GetDeviceInfo", json!({})).await
            && info["id"].is_string()
        {
            // shortcut: only without a password, add HTTP digest (as in shelly.rs) when people ask for it
            ensure!(info["auth_en"] != true, "This device is protected by a password, and the hub cannot use one with it yet.");
            return Ok(Step::Done(Map::from_iter([("id".into(), info["id"].clone()), ("model".into(), info["name"].clone())])));
        }
        let info = match diy(http, link, "", "info", json!({})).await {
            Err(e) if e.to_string() == REFUSED => diy(http, link, &number(link).await?, "info", json!({})).await?,
            r => r?,
        };
        ensure!(info["deviceid"].is_string(), REFUSED);
        Ok(Step::Done(Map::from_iter([("id".into(), info["deviceid"].clone())])))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let (id, model) = (link.get("id"), link.get("model"));
        let mut t = Thing::new(id, if model.is_empty() { format!("Sonoff {id}") } else { format!("Sonoff {model}") }, "switch");
        if model.is_empty() {
            let info = diy(http, link, id, "info", json!({})).await?;
            t.says(Capability::bool("on").writable(), json!(info["switch"].as_str().map(|s| s == "on")));
        } else {
            t.model = Some(t.name.clone());
            // It does not say how many channels it has.
            for i in 1..=4 {
                match rpc(http, link, "Switch.GetStatus", json!({"id": i})).await {
                    Ok(v) if v["on"].is_boolean() => t.says(Capability::bool(&channel(i)).writable(), v["on"].clone()),
                    Err(e) if i == 1 => return Err(e),
                    _ => break,
                }
            }
        }
        ensure!(!t.caps.is_empty(), "This Sonoff device has no switch that the hub can use.");
        Ok(vec![t])
    }
    async fn command(&self, http: &Client, link: &Link, _: &Device, cap: &str, value: &Value) -> Result<()> {
        if link.get("model").is_empty() {
            let data = json!({"switch": if value == true { "on" } else { "off" }});
            return diy(http, link, link.get("id"), "switch", data).await.map(drop);
        }
        let i = (1..=4).find(|i| channel(*i) == cap).context(GONE)?;
        rpc(http, link, "Switch.Set", json!({"id": i, "on": value})).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::lifx::tests::{added, connected},
        *,
    };
    use axum::{Json, Router, routing::post};

    async fn serve(app: Router) -> SocketAddr {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = server.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(server, app).await });
        host
    }

    #[tokio::test]
    async fn a_switch_in_diy_mode() {
        let on = Arc::new(Mutex::new("off".to_string()));
        let set = on.clone();
        let app = Router::new()
            .route("/zeroconf/info", post(|| async move {
                Json(json!({"seq": 2, "error": 0, "data": {"switch": *on.lock().unwrap(), "startup": "off", "pulse": "off", "pulseWidth": 500, "fwVersion": "3.5.0", "deviceid": "100000140e"}}))
            }))
            .route("/zeroconf/switch", post(|Json(v): Json<Value>| async move {
                assert_eq!(v["deviceid"], "100000140e");
                *set.lock().unwrap() = v["data"]["switch"].as_str().unwrap().into();
                Json(json!({"seq": 3, "error": 0}))
            }));
        let (http, link) = (Client::new(), connected(&Sonoff, serve(app).await).await);
        let t = Sonoff.list(&http, &link).await.unwrap().remove(0);
        assert_eq!((t.key.as_str(), &t.state["on"]), ("100000140e", &json!(false)));
        Sonoff.command(&http, &link, &added(&t), "on", &json!(true)).await.unwrap();
        assert_eq!(Sonoff.list(&http, &link).await.unwrap()[0].state["on"], true);
    }

    #[tokio::test]
    async fn a_switch_with_two_channels_by_rpc() {
        let on = Mutex::new([false, true]);
        let on = Arc::new(on);
        let app = Router::new().route("/rpc", post(|Json(v): Json<Value>| async move {
            let i = v["params"]["id"].as_u64().unwrap_or(0) as usize;
            let mut on = on.lock().unwrap();
            let result = match v["method"].as_str().unwrap() {
                "Sonoff.GetDeviceInfo" => json!({"name": "MINI-1GSP", "model": "mini1gsp", "id": "sonoffmini1gsp-acebe61fae74", "auth_en": false, "initial_password": false}),
                "Switch.GetStatus" if i <= 2 => json!({"id": i, "on": on[i - 1]}),
                "Switch.Set" => {
                    on[i - 1] = v["params"]["on"] == true;
                    json!({})
                }
                _ => Value::Null,
            };
            Json(json!({"id": v["id"], "src": "sonoffmini1gsp-acebe61fae74", "dst": v["src"], "result": result}))
        }));
        let (http, link) = (Client::new(), connected(&Sonoff, serve(app).await).await);
        let t = Sonoff.list(&http, &link).await.unwrap().remove(0);
        assert_eq!((t.key.as_str(), Value::Object(t.state.clone())), ("sonoffmini1gsp-acebe61fae74", json!({"on": false, "on_2": true})));
        Sonoff.command(&http, &link, &added(&t), "on_2", &json!(false)).await.unwrap();
        assert_eq!(Sonoff.list(&http, &link).await.unwrap()[0].state["on_2"], false);
    }

    #[tokio::test]
    async fn a_device_that_cannot_be_used_says_why() {
        use super::super::tests::maker;
        let rpc = |result: Value| json!({"result": result});
        for (info, says) in [
            (rpc(json!({"id": "s", "auth_en": true})), "This device is protected by a password"),
            (json!({"error": 401}), "Switch the device to DIY mode first."),
            (json!({"error": 0, "data": {}}), REFUSED),
        ] {
            let (at, _) = maker(move |_, _| info.clone()).await;
            let link = super::super::lifx::tests::link(at.trim_start_matches("http://"), &[]);
            assert!(Sonoff.connect(&Client::new(), &link).await.err().unwrap().to_string().starts_with(says), "{says}");
        }
        let (at, _) = maker(move |_, _| rpc(json!({}))).await;
        let link = super::super::lifx::tests::link(at.trim_start_matches("http://"), &[("id", "s"), ("model", "SENSE")]);
        assert!(Sonoff.list(&Client::new(), &link).await.unwrap_err().to_string().contains("no switch"));
    }
}
