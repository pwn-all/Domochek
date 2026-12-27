//! Nuki locks and door openers behind a Nuki Bridge, Bridge HTTP API 1.13:
//! https://nuki.io/wp-content/uploads/2024/10/20241024NukiBridgeAPI1_13_3.pdf
use super::*;
use sha2::{Digest, Sha256};

/// A bridge answers one request at a time, the others get an error.
#[derive(Default)]
pub struct Nuki {
    // shortcut: one queue for all bridges, a silent bridge holds up a second one, give each its own if anybody has two
    one: tokio::sync::Mutex<()>,
}

/// The token itself never goes through the network, only what proves that it is known.
fn signed(token: &str, ts: &str, rnr: u16) -> [(&'static str, String); 3] {
    [("ts", ts.into()), ("rnr", rnr.to_string()), ("hash", hex::encode(Sha256::digest(format!("{ts},{rnr},{token}"))))]
}

impl Nuki {
    async fn ask(&self, http: &Client, link: &Link, path: &str) -> Result<Value> {
        let _one = self.one.lock().await;
        let ts = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        json(http.get(format!("http://{}{path}", link.at(8080)?)).query(&signed(link.get("token"), &ts, rand::random()))).await
    }
}

pub fn thing(v: &Value) -> Option<Thing> {
    let (id, kind, says) = (v["nukiId"].as_u64()?, v["deviceType"].as_u64()?, &v["lastKnownState"]);
    let opener = kind == 2;
    let state = says["state"].as_u64();
    // A lock and an opener may have the same number.
    let key = if opener { format!("opener-{id}") } else { id.to_string() };
    let name = v["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(if opener { "Nuki Opener" } else { "Nuki Smart Lock" });
    let mut t = Thing::new(key, name, "lock");
    t.model = Some(if opener { "Nuki Opener" } else { "Nuki Smart Lock" }.into());
    t.config = Map::from_iter([("id".into(), json!(id)), ("type".into(), json!(kind))]);
    t.can(Capability::list("action", "action", &["open"]).writable());
    if opener {
        let cap = Capability { name: Some("Ring to open".into()), ..Capability::bool("ring_to_open").writable() };
        t.can(cap.clone());
        t.says(cap, json!(state.filter(|s| matches!(s, 1 | 3)).map(|s| s == 3)));
    } else {
        t.can(Capability::bool("lock").writable());
        // While the motor turns (2, 4), what was true before stays. Where it is unknown, nothing is claimed.
        if !matches!(state, Some(2 | 4)) {
            let lock = match state {
                Some(1) => Some(true),
                Some(3 | 5 | 6 | 7) => Some(false),
                _ => None,
            };
            t.state.insert("lock".into(), json!(lock));
        }
        t.says(Capability { name: Some("Jammed".into()), ..Capability::bool("jammed") }, state == Some(254));
        t.knows(Capability::bool("contact"), json!(says["doorsensorState"].as_u64().filter(|s| matches!(s, 2 | 3)).map(|s| s == 3)));
    }
    t.says(Capability::number("battery", "%"), says["batteryChargeState"].clone());
    if !says["batteryChargeState"].is_number() {
        t.says(Capability { name: Some("Battery is low".into()), ..Capability::bool("battery_low") }, says["batteryCritical"].clone());
    }
    Some(t)
}

/// The number of a lock action. To unlock is not to open: the latch stays where it is.
pub fn action(opener: bool, cap: &str, value: &Value) -> Result<u8> {
    Ok(match (opener, cap, value) {
        (_, "action", v) if v == "open" => 3,
        (false, "lock", Value::Bool(true)) => 2,
        (false, "lock", Value::Bool(false)) => 1,
        (true, "ring_to_open", Value::Bool(true)) => 1,
        (true, "ring_to_open", Value::Bool(false)) => 2,
        _ => bail!(GONE),
    })
}

#[async_trait]
impl Maker for Nuki {
    fn about(&self) -> About {
        let needs = vec![host(), Need { optional: true, ..secret("token", "API token") }];
        About { id: "nuki", name: "Nuki", cloud: false, kind: "lock", needs, mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        if !link.get("token").is_empty() {
            return Ok(Step::Done(Map::new()));
        }
        let _one = self.one.lock().await;
        let started = now_ms();
        // It answers when its button is pressed.
        match json(http.get(format!("http://{}/auth", link.at(8080)?)).timeout(Duration::from_secs(23))).await {
            Ok(v) if v["success"] == true && v["token"].is_string() => Ok(Step::Done(Map::from_iter([("token".into(), v["token"].clone())]))),
            Err(e) if now_ms() - started < 4000 => Err(e),
            _ => bail!("Press the button on the bridge within 20 seconds after you press Connect."),
        }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = self.ask(http, link, "/list").await?;
        Ok(all.as_array().context("The answer makes no sense. Is this the right address?")?.iter().take(100).filter_map(thing).collect())
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let (id, kind) = (d.config["id"].as_u64().context(GONE)?, d.config["type"].as_u64().context(GONE)?);
        let action = action(kind == 2, cap, value)?;
        // `nowait`: the bridge would only answer when the key has been turned.
        let said = self.ask(http, link, &format!("/lockAction?nukiId={id}&deviceType={kind}&action={action}&nowait=1")).await?;
        ensure!(said["success"] == true, "The lock refused. Look at the door before you try again.");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::lifx::tests::{added, connected},
        *,
    };
    use axum::{Json, Router, extract::Query, http::StatusCode, routing::get};

    #[test]
    fn only_a_locked_lock_is_locked() {
        let of = |state: u64, door: u64| {
            let v = json!({"nukiId": 1, "deviceType": 4, "name": "Home", "lastKnownState": {"mode": 2, "state": state, "batteryCritical": false, "batteryChargeState": 85, "doorsensorState": door}});
            Value::Object(thing(&v).unwrap().state)
        };
        assert_eq!(of(1, 2), json!({"lock": true, "jammed": false, "contact": false, "battery": 85}));
        assert_eq!(of(3, 3), json!({"lock": false, "jammed": false, "contact": true, "battery": 85}));
        // Its sensor is off or does not answer: the door may stand open.
        assert_eq!(of(4, 1), json!({"jammed": false, "contact": null, "battery": 85}), "it is not locked before the motor has stopped");
        assert_eq!(of(254, 1), json!({"lock": null, "jammed": true, "contact": null, "battery": 85}));
        let opener = thing(&json!({"nukiId": 1, "deviceType": 2, "name": "", "lastKnownState": {"state": 3, "batteryCritical": true}})).unwrap();
        assert_eq!(
            (opener.key.as_str(), opener.name.as_str(), Value::Object(opener.state)),
            ("opener-1", "Nuki Opener", json!({"ring_to_open": true, "battery_low": true}))
        );
    }

    #[test]
    fn to_unlock_is_not_to_open() {
        let of = |cap, v: Value| action(false, cap, &v).unwrap();
        assert_eq!((of("lock", json!(true)), of("lock", json!(false)), of("action", json!("open"))), (2, 1, 3));
        assert!(action(true, "lock", &json!(false)).is_err() && action(false, "lock", &json!("false")).is_err());
    }

    #[tokio::test]
    async fn the_bridge_gives_a_token_and_never_hears_it_again() {
        let asked = Arc::new(Mutex::new(vec![]));
        let heard = asked.clone();
        let known =
            |q: &HashMap<String, String>| !q.contains_key("token") && signed("token123", &q["ts"], q["rnr"].parse().unwrap())[2].1 == q["hash"];
        let app = Router::new()
            .route("/auth", get(|| async { Json(json!({"token": "token123", "success": true})) }))
            .route(
                "/list",
                get(move |Query(q): Query<HashMap<String, String>>| async move {
                    if !known(&q) {
                        return Err(StatusCode::UNAUTHORIZED);
                    }
                    Ok(Json(json!([{"nukiId": 1, "deviceType": 0, "name": "Home", "lastKnownState": {"state": 1}}])))
                }),
            )
            .route(
                "/lockAction",
                get(move |Query(q): Query<HashMap<String, String>>| async move {
                    heard.lock().unwrap().push([&q["nukiId"], &q["deviceType"], &q["action"], &q["nowait"]].map(String::clone).join(" "));
                    Json(json!({"success": known(&q) && q["action"] != "3", "batteryCritical": false}))
                }),
            );
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = server.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(server, app).await });
        let (maker, http) = (Nuki::default(), Client::new());
        let link = connected(&maker, host).await;
        let d = added(&maker.list(&http, &link).await.unwrap()[0]);
        maker.command(&http, &link, &d, "lock", &json!(false)).await.unwrap();
        assert!(maker.command(&http, &link, &d, "action", &json!("open")).await.is_err());
        assert_eq!(*asked.lock().unwrap(), ["1 0 1 1", "1 0 3 1"], "a refused command is not repeated");
    }
}
