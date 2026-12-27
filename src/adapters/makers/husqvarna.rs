//! Husqvarna robot mowers through the "Automower Connect API": https://developer.husqvarnagroup.cloud/apis/automower-connect-api
//! The page is empty without a browser and an account, so addresses, states and commands come from
//! https://github.com/Thomas55555/aioautomower (MIT), facts only. An application may ask 10000 times a month, owners report.
//! GARDENA has the same sign-in: `token`, `with` and `follow` serve both.
use super::*;
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};

pub struct Husqvarna {
    login: String,
    api: String,
    socket: String,
}
pub const LOGIN: &str = "https://api.authentication.husqvarnagroup.dev/v1";
impl Default for Husqvarna {
    fn default() -> Self {
        Self { login: LOGIN.into(), api: "https://api.amc.husqvarna.dev/v1".into(), socket: "wss://ws.openapi.husqvarna.dev/v1".into() }
    }
}

pub fn needs() -> Vec<Need> {
    vec![ask("client", "Application key"), secret("secret", "Application secret")]
}
/// The key and the secret of the owner's own application are enough for the owner's own devices.
pub async fn token(http: &Client, login: &str, link: &Link) -> Result<Map<String, Value>> {
    let form = [("grant_type", "client_credentials"), ("client_id", link.get("client")), ("client_secret", link.get("secret"))];
    renewed(http.post(format!("{login}/oauth2/token")).form(&form)).await
}
pub fn with(link: &Link, request: RequestBuilder) -> RequestBuilder {
    let request = request.header("Authorization-Provider", "husqvarna").header("X-Api-Key", link.get("client"));
    request.header("Content-Type", "application/vnd.api+json").bearer_auth(link.get("access"))
}
/// Listens until the connection is lost. Whoever does not answer a ping is gone.
pub async fn follow(request: impl IntoClientRequest + Unpin, tx: &Sender<Change>, mut heard: impl FnMut(&Value) -> Option<Change>) -> Result<()> {
    let mut ws = cloud_socket(request).await?;
    let mut asked = false;
    loop {
        let Ok(message) = timeout(Duration::from_secs(60), ws.next()).await else {
            ensure!(!asked, SILENT);
            asked = true;
            ws.send(Message::Ping(Default::default())).await.ok().context(SILENT)?;
            continue;
        };
        asked = false;
        if let Message::Text(text) = message.context(SILENT)?.ok().context(SILENT)?
            && let Some(change) = heard(&serde_json::from_str(&text).unwrap_or_default())
        {
            tx.send(change).await?;
        }
    }
}
pub fn status() -> Capability {
    Capability::list("status", "enum", &["docked", "mowing", "paused", "returning", "charging", "error"])
}
/// Three hours, whatever the timer says; then the timer rules again.
pub const MOW: u64 = 180;

fn doing(mower: &Value) -> Option<&'static str> {
    Some(match (mower["state"].as_str()?, mower["activity"].as_str().unwrap_or_default()) {
        ("ERROR" | "FATAL_ERROR" | "ERROR_AT_POWER_UP", _) => "error",
        ("PAUSED" | "WAIT_UPDATING" | "WAIT_POWER_UP" | "STOPPED", _) | (_, "STOPPED_IN_GARDEN") => "paused",
        (_, "CHARGING") => "charging",
        (_, "GOING_HOME") => "returning",
        ("RESTRICTED", _) | (_, "PARKED_IN_CS") => "docked",
        (_, "MOWING" | "LEAVING") => "mowing",
        _ => return None,
    })
}

/// The whole answer and every message have the same parts.
fn state(attributes: &Value) -> [(Capability, Value); 2] {
    let battery = attributes["battery"]["batteryPercent"].as_f64();
    [(status(), json!(doing(&attributes["mower"]))), (Capability::number("battery", "%"), json!(battery))]
}

fn thing(m: &Value) -> Option<Thing> {
    let (id, a) = (m["id"].as_str().filter(|id| plain(id))?, &m["attributes"]);
    let mut t = Thing::new(id, a["system"]["name"].as_str().unwrap_or("Automower"), "mower");
    t.model = a["system"]["model"].as_str().map(String::from);
    t.online = a["metadata"]["connected"] != false && a["mower"]["state"] != "OFF";
    state(a).into_iter().for_each(|(cap, v)| t.says(cap, v));
    t.can(Capability::list("action", "action", &["start", "pause", "dock"]).writable());
    Some(t)
}

fn heard(message: &Value) -> Option<Change> {
    let new = state(&message["attributes"]).into_iter().filter(|(_, v)| !v.is_null()).map(|(cap, v)| (cap.id, v));
    let state: Map<_, _> = new.collect();
    (!state.is_empty()).then_some(Change::Says { key: message["id"].as_str()?.into(), state })
}

fn order(value: &Value) -> Result<Value> {
    Ok(json!({"data": match value.as_str().unwrap_or_default() {
        "start" => json!({"type": "Start", "attributes": {"duration": MOW}}),
        "pause" => json!({"type": "Pause"}),
        "dock" => json!({"type": "ParkUntilNextSchedule"}),
        _ => bail!(GONE),
    }}))
}

#[async_trait]
impl Maker for Husqvarna {
    fn about(&self) -> About {
        About { id: "husqvarna", name: "Husqvarna Automower", cloud: true, kind: "mower", needs: needs(), mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        Ok(Step::Done(token(http, &self.login, link).await?))
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        token(http, &self.login, link).await
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = json(with(link, http.get(format!("{}/mowers/", self.api)))).await?;
        Ok(all["data"].as_array().into_iter().flatten().take(50).filter_map(thing).collect())
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, _: &str, value: &Value) -> Result<()> {
        let request = http.post(format!("{}/mowers/{}/actions", self.api, d.key));
        bytes(with(link, request).json(&order(value)?)).await.map(drop)
    }
    async fn listen(&self, _: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let mut request = self.socket.as_str().into_client_request()?;
        request.headers_mut().insert("authorization", format!("Bearer {}", link.get("access")).parse()?);
        follow(request, &tx, heard).await
    }
    /// The socket tells what happens; this only catches what it missed.
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(600)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Json, Router,
        extract::{Path, ws::WebSocketUpgrade},
        http::HeaderMap,
        routing::{get, post},
    };

    fn mower(state: &str, activity: &str) -> Value {
        json!({"type": "mower", "id": "m-1", "attributes": {"system": {"name": "Shaun", "model": "430X"}, "battery": {"batteryPercent": 64},
            "mower": {"state": state, "activity": activity, "errorCode": 0}, "metadata": {"connected": true}}})
    }

    #[test]
    fn what_a_mower_does() {
        let t = thing(&mower("IN_OPERATION", "MOWING")).unwrap();
        assert_eq!((t.name.as_str(), Value::Object(t.state)), ("Shaun", json!({"status": "mowing", "battery": 64.})));
        let of = |state, activity| doing(&json!({"state": state, "activity": activity}));
        assert_eq!(of("RESTRICTED", "PARKED_IN_CS"), Some("docked"));
        assert_eq!(of("IN_OPERATION", "CHARGING"), Some("charging"));
        assert_eq!(of("IN_OPERATION", "GOING_HOME"), Some("returning"));
        assert_eq!(of("STOPPED", "STOPPED_IN_GARDEN"), Some("paused"));
        assert_eq!((of("ERROR", "MOWING"), of("IN_OPERATION", "DANCING")), (Some("error"), None));
        assert!(!thing(&mower("OFF", "NOT_APPLICABLE")).unwrap().online);
    }

    #[tokio::test]
    async fn signs_in_starts_and_listens() {
        let asked = Arc::new(Mutex::new(vec![]));
        let (logins, orders, sockets) = (asked.clone(), asked.clone(), asked.clone());
        let app = Router::new()
            .route(
                "/oauth2/token",
                post(move |body: String| async move {
                    logins.lock().unwrap().push(body);
                    Json(json!({"access_token": "a", "expires_in": 86399}))
                }),
            )
            .route("/mowers/", get(|| async { Json(json!({"data": [mower("RESTRICTED", "PARKED_IN_CS")]})) }))
            .route(
                "/mowers/{id}/actions",
                post(move |Path(id): Path<String>, headers: HeaderMap, body: String| async move {
                    let of = |k: &str| headers[k].to_str().unwrap().to_string();
                    orders.lock().unwrap().push(format!("{id} {} {} {body}", of("x-api-key"), of("content-type")));
                }),
            )
            .route(
                "/ws",
                get(move |headers: HeaderMap, ws: WebSocketUpgrade| async move {
                    sockets.lock().unwrap().push(headers["authorization"].to_str().unwrap().to_string());
                    ws.on_upgrade(|mut s| async move {
                        for m in [
                            json!({"ready": true, "connectionId": "c"}),
                            json!({"id": "m-1", "type": "battery-event-v2", "attributes": {"battery": {"batteryPercent": 63}}}),
                        ] {
                            s.send(m.to_string().into()).await.unwrap();
                        }
                    })
                }),
            );
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = server.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(server, app).await });
        let maker = Husqvarna { login: format!("http://{at}"), api: format!("http://{at}"), socket: format!("ws://{at}/ws") };
        let answers = [("client", "key"), ("secret", "s")].map(|(k, v)| (k.into(), json!(v)));
        let (mut link, http) = (Link { answers: Map::from_iter(answers), ..Default::default() }, Client::new());
        let Step::Done(keys) = maker.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys = keys;
        let device = super::super::tests::added(&maker.list(&http, &link).await.unwrap()[0]);
        maker.command(&http, &link, &device, "action", &json!("start")).await.unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        assert!(maker.listen(&http, &link, tx).await.is_err(), "the server hung up");
        let Some(Change::Says { key, state }) = rx.recv().await else { panic!() };
        assert_eq!((key.as_str(), Value::Object(state)), ("m-1", json!({"battery": 63.})));
        let expected = [
            "grant_type=client_credentials&client_id=key&client_secret=s",
            r#"m-1 key application/vnd.api+json {"data":{"attributes":{"duration":180},"type":"Start"}}"#,
            "Bearer a",
        ];
        assert_eq!(*asked.lock().unwrap(), expected);
    }

    #[tokio::test]
    async fn every_order_and_a_socket_that_fell_silent() {
        for (word, kind) in [("pause", "Pause"), ("dock", "ParkUntilNextSchedule")] {
            assert_eq!(order(&json!(word)).unwrap(), json!({"data": {"type": kind}}));
        }
        assert!(order(&json!("dance")).is_err());
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("ws://{}", server.local_addr().unwrap());
        // It takes the call and says nothing, not even to a ping.
        tokio::spawn(async move {
            let ws = tokio_tungstenite::accept_async(server.accept().await.unwrap().0).await.unwrap();
            tokio::time::pause();
            std::future::pending::<()>().await;
            drop(ws);
        });
        let started = tokio::time::Instant::now();
        assert_eq!(follow(at, &tokio::sync::mpsc::channel(1).0, |_| None).await.unwrap_err().to_string(), SILENT);
        assert_eq!(started.elapsed().as_secs(), 120, "a minute for the news and one for the answer to the ping");
    }
}
