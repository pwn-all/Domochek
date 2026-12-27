//! Nuki locks and openers through Nuki Web, for locks with their own Wi-Fi and no bridge at home:
//! https://api.nuki.io/static/swagger/swagger.json (4.28). It counts states and actions as the bridge does, so what they
//! mean is in `nuki.rs`. An account may ask 1000 times an hour, and not more often than every 30 seconds (Nuki in its
//! developer forum: https://developer.nuki.io/t/rate-limit/15761).
use super::*;

pub struct NukiWeb {
    api: String,
}
impl Default for NukiWeb {
    fn default() -> Self {
        Self { api: "https://api.nuki.io".into() }
    }
}

fn thing(v: &Value) -> Option<Thing> {
    let says = &v["state"];
    let mut t = nuki::thing(&json!({"nukiId": v["smartlockId"], "deviceType": v["type"], "name": v["name"], "lastKnownState": {
        "state": says["state"], "doorsensorState": says["doorState"], "batteryCritical": says["batteryCritical"], "batteryChargeState": says["batteryCharge"]}}))?;
    t.online = v["serverState"].as_u64().unwrap_or(0) == 0;
    Some(t)
}

#[async_trait]
impl Maker for NukiWeb {
    fn about(&self) -> About {
        About { id: "nukiweb", name: "Nuki Web", cloud: true, kind: "lock", needs: vec![secret("token", "API token")], mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = json(http.get(format!("{}/smartlock", self.api)).bearer_auth(link.get("token"))).await?;
        Ok(all.as_array().into_iter().flatten().take(100).filter_map(thing).collect())
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let (id, kind) = (d.config["id"].as_u64().context(GONE)?, d.config["type"].as_u64().context(GONE)?);
        let action = json!({"action": nuki::action(kind == 2, cap, value)?});
        // Sent once: after a silence nobody knows whether the key has turned.
        let (status, body) = answer(http.post(format!("{}/smartlock/{id}/action", self.api)).bearer_auth(link.get("token")).json(&action)).await?;
        match status.as_u16() {
            402 => bail!("Nuki asks for a paid plan for this account. Look at web.nuki.io."),
            403 => bail!("Allow this token to operate the lock in Nuki Web, under API."),
            _ => good(status, body).map(drop),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::lifx::tests::added, *};
    use axum::{Json, Router, extract::Path, http::HeaderMap, http::StatusCode, routing::get, routing::post};

    #[tokio::test]
    async fn a_lock_without_a_bridge() {
        let turned = Arc::new(Mutex::new(vec![]));
        let heard = turned.clone();
        let lock = |id: u64, kind: u8, server: u8, state: Value| json!({"smartlockId": id, "type": kind, "name": "Door", "serverState": server, "state": state});
        let all = json!([
            lock(17179869185, 5, 0, json!({"state": 1, "doorState": 3, "batteryCritical": false, "batteryCharge": 64})),
            lock(2, 0, 4, json!({"state": 3, "batteryCritical": true}))
        ]);
        let app = Router::new().route("/smartlock", get(|| async { Json(all) })).route(
            "/smartlock/{id}/action",
            post(|Path(id): Path<u64>, h: HeaderMap, Json(v): Json<Value>| async move {
                heard.lock().unwrap().push((id, h["authorization"].to_str().unwrap().to_string(), v));
                if id == 2 { StatusCode::PAYMENT_REQUIRED } else { StatusCode::NO_CONTENT }
            }),
        );
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let maker = NukiWeb { api: format!("http://{}", server.local_addr().unwrap()) };
        tokio::spawn(async move { axum::serve(server, app).await });
        let (http, link) = (Client::new(), super::super::lifx::tests::link("", &[("token", "t")]));
        let found = maker.list(&http, &link).await.unwrap();
        assert_eq!(Value::Object(found[0].state.clone()), json!({"lock": true, "jammed": false, "contact": true, "battery": 64}));
        assert!(found[0].online && !found[1].online && found[1].state["battery_low"] == true);
        maker.command(&http, &link, &added(&found[0]), "lock", &json!(false)).await.unwrap();
        assert_eq!(*turned.lock().unwrap(), [(17179869185, "Bearer t".to_string(), json!({"action": 1}))]);
        assert!(maker.command(&http, &link, &added(&found[1]), "action", &json!("open")).await.unwrap_err().to_string().contains("paid"));
    }
}
