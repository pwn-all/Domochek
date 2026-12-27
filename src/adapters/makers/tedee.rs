//! tedee locks behind a tedee Bridge, Bridge API: https://docs.tedee.com/bridge-api
use super::*;
use sha2::{Digest, Sha256};

/// When the bridge was asked last: it wants one request at a time and one a second.
#[derive(Default)]
pub struct Tedee {
    last: tokio::sync::Mutex<Option<tokio::time::Instant>>,
}

/// Works once: the bridge takes no time stamp a second time.
fn key(token: &str, ms: i64) -> String {
    format!("{}{ms}", hex::encode(Sha256::digest(format!("{token}{ms}"))))
}

impl Tedee {
    async fn ask(&self, link: &Link, request: RequestBuilder) -> Result<(StatusCode, Vec<u8>)> {
        let mut last = self.last.lock().await;
        if let Some(t) = *last {
            tokio::time::sleep_until(t + Duration::from_secs(1)).await;
        }
        let answered = answer(request.header("api_token", key(link.get("token"), now_ms()))).await;
        *last = Some(tokio::time::Instant::now());
        ensure!(answered.as_ref().is_ok_and(|a| a.0 != StatusCode::UNAUTHORIZED) || answered.is_err(), SIGN_IN);
        answered
    }
}

fn thing(v: &Value) -> Option<Thing> {
    let id = v["id"].as_i64()?;
    let state = v["state"].as_u64();
    let mut t = Thing::new(v["serialNumber"].as_str().map_or(id.to_string(), String::from), v["name"].as_str().unwrap_or("tedee"), "lock");
    t.model = Some(
        match v["type"].as_u64() {
            Some(2) => "tedee PRO",
            Some(4) => "tedee GO",
            _ => "tedee",
        }
        .into(),
    );
    t.online = v["isConnected"] != 0;
    t.config = Map::from_iter([("id".into(), json!(id))]);
    t.can(Capability::bool("lock").writable());
    // While the motor turns (4, 5), what was true before stays. Where it is unknown, nothing is claimed.
    if !matches!(state, Some(4 | 5)) {
        let lock = match state {
            Some(6) => Some(true),
            Some(2 | 3 | 7 | 8 | 255) => Some(false),
            _ => None,
        };
        t.state.insert("lock".into(), json!(lock));
    }
    let pull = &v["deviceSettings"]["pullSpringEnabled"];
    if *pull == 1 || *pull == true {
        t.can(Capability::list("action", "action", &["open"]).writable());
    }
    t.says(Capability { name: Some("Jammed".into()), ..Capability::bool("jammed") }, json!(v["jammed"].as_i64().map(|j| j == 1)));
    t.knows(Capability::bool("contact"), json!(v["doorState"].as_u64().filter(|s| matches!(s, 2 | 3)).map(|s| s == 2)));
    t.says(Capability::number("battery", "%"), json!(v["batteryLevel"].as_u64().filter(|b| *b <= 100)));
    Some(t)
}

/// The end of the address. Mode 3 is “without pull”: to unlock is not to open.
fn order(cap: &str, value: &Value) -> Result<&'static str> {
    Ok(match (cap, value) {
        ("lock", Value::Bool(true)) => "lock",
        ("lock", Value::Bool(false)) => "unlock?mode=3",
        ("action", v) if v == "open" => "pull",
        _ => bail!(GONE),
    })
}

/// What went wrong, in words; `None` if nothing did.
fn trouble(status: StatusCode, said: &Value) -> Option<&'static str> {
    Some(match (status.as_u16(), said["error-code"].as_i64()) {
        // 2: it is in that position already.
        (200..=299, _) | (406, Some(2)) => return None,
        (405, _) => "The bridge does not reach the lock. Bring them closer together.",
        (406, Some(3)) | (409, _) => "The lock is busy. Try again in a moment.",
        (406, Some(5)) => "Calibrate the lock in the tedee app first.",
        (406, Some(8)) => "Switch on the pull spring in the tedee app first.",
        (406, Some(9)) => "The lock is not on its mount.",
        _ => "The lock refused. Look at the door before you try again.",
    })
}

#[async_trait]
impl Maker for Tedee {
    fn about(&self) -> About {
        About { id: "tedee", name: "tedee", cloud: false, kind: "lock", needs: vec![host(), secret("token", "API token")], mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let (status, body) = self.ask(link, http.get(format!("http://{}/v1.0/lock", link.at(80)?))).await?;
        let all: Value = serde_json::from_slice(&good(status, body)?).ok().context("The answer makes no sense. Is this the right address?")?;
        Ok(all.as_array().into_iter().flatten().take(100).filter_map(thing).collect())
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let what = order(cap, value)?;
        let id = d.config["id"].as_i64().context(GONE)?;
        let request = http.post(format!("http://{}/v1.0/lock/{id}/{what}", link.at(80)?)).header("content-length", "0");
        let (status, body) = self.ask(link, request).await?;
        trouble(status, &serde_json::from_slice(&body).unwrap_or_default()).map_or(Ok(()), |e| bail!(e))
    }
    /// The bridge could tell changes to a web address of the hub, but asking this often is allowed too.
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(10)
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
        extract::{Path, RawQuery},
        http::HeaderMap,
        routing::{get, post},
    };

    #[test]
    fn the_key_is_the_one_in_the_documentation() {
        assert_eq!(key("BE9xnPnGfVUS", 1691058833000), "e59d9763edc6e59f2faccf9a769e5cf170d68439c3fd67afae5e3e72d0463a711691058833000");
    }

    #[test]
    fn only_a_closed_lock_is_locked() {
        let of = |state: u64| {
            let v = json!({"id": 33819, "type": 2, "name": "Door", "serialNumber": "19420103-000006", "isConnected": 1, "state": state, "jammed": 0, "doorState": 2, "batteryLevel": 255, "deviceSettings": {"pullSpringEnabled": 1}});
            thing(&v).unwrap()
        };
        assert_eq!((of(6).key.as_str(), Value::Object(of(6).state)), ("19420103-000006", json!({"lock": true, "jammed": false, "contact": true})));
        assert_eq!((of(3).state["lock"].clone(), of(9).state["lock"].clone(), of(5).state.get("lock").cloned()), (json!(false), Value::Null, None));
        assert_eq!(order("lock", &json!(false)).unwrap(), "unlock?mode=3");
        assert_eq!((trouble(StatusCode::NOT_ACCEPTABLE, &json!({"error-code": 2})), trouble(StatusCode::NO_CONTENT, &Value::Null)), (None, None));
    }

    #[tokio::test]
    async fn every_request_has_a_key_of_its_own() {
        let asked = Arc::new(Mutex::new(Vec::<String>::new()));
        let (reads, orders) = (asked.clone(), asked.clone());
        let fresh = |all: &mut Vec<String>, h: &HeaderMap| {
            let k = h["api_token"].to_str().unwrap().to_string();
            assert!(k == key("secret", k[64..].parse().unwrap()) && !all.contains(&k));
            all.push(k);
        };
        let app = Router::new()
            .route(
                "/v1.0/lock",
                get(move |h: HeaderMap| async move {
                    fresh(&mut reads.lock().unwrap(), &h);
                    Json(json!([{"id": 1, "name": "Door", "serialNumber": "S", "isConnected": 1, "state": 6}]))
                }),
            )
            .route(
                "/v1.0/lock/{id}/{what}",
                post(move |Path((id, what)): Path<(u32, String)>, RawQuery(query): RawQuery, h: HeaderMap| async move {
                    fresh(&mut orders.lock().unwrap(), &h);
                    assert_eq!((id, what.as_str(), query.as_deref(), &h["content-length"]), (1, "unlock", Some("mode=3"), &"0".parse().unwrap()));
                    (axum::http::StatusCode::NOT_ACCEPTABLE, Json(json!({"error-code": 5, "error-description": "not calibrated"})))
                }),
            );
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let link = link(server.local_addr().unwrap(), &[("token", "secret")]);
        tokio::spawn(async move { axum::serve(server, app).await });
        let (maker, http) = (Tedee::default(), Client::new());
        let d = added(&maker.list(&http, &link).await.unwrap()[0]);
        let said = maker.command(&http, &link, &d, "lock", &json!(false)).await.unwrap_err().to_string();
        assert_eq!((said.as_str(), asked.lock().unwrap().len()), ("Calibrate the lock in the tedee app first.", 2));
    }

    #[test]
    fn every_order_and_every_refusal_in_words() {
        assert_eq!((order("lock", &json!(true)).unwrap(), order("action", &json!("open")).unwrap()), ("lock", "pull"));
        assert!(order("lock", &json!("open")).is_err() && order("action", &json!("lock")).is_err());
        assert_eq!(thing(&json!({"id": 1, "type": 4})).unwrap().model.as_deref(), Some("tedee GO"));
        for (status, code, says) in [
            (405, 0, "The bridge does not reach the lock."),
            (406, 3, "The lock is busy."),
            (409, 0, "The lock is busy."),
            (406, 8, "Switch on the pull spring"),
            (406, 9, "The lock is not on its mount."),
            (500, 0, "The lock refused."),
        ] {
            assert!(trouble(StatusCode::from_u16(status).unwrap(), &json!({"error-code": code})).unwrap().starts_with(says), "{status} {code}");
        }
    }
}
