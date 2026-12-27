//! UniFi Protect, integration API of the console: https://developer.ui.com/protect
use super::*;
use crate::adapters::camera::sight::label;
use futures_util::{SinkExt, StreamExt};
use reqwest::Method;
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message,
        handshake::client::generate_key,
        protocol::{Role, WebSocketConfig},
    },
};

pub struct Protect {
    scheme: &'static str,
}
impl Default for Protect {
    fn default() -> Self {
        Self { scheme: "https" }
    }
}

impl Protect {
    fn ask(&self, http: &Client, link: &Link, method: Method, path: &str) -> Result<RequestBuilder> {
        let url = link.url(self.scheme, &format!("/proxy/protect/integration/v1{path}"))?;
        Ok(http.request(method, url).header("x-api-key", link.get("key")))
    }
}

/// Ids become part of an address.
fn plain(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}
fn camera(d: &Device) -> Result<&str> {
    d.config["camera"].as_str().filter(|id| plain(id)).context(GONE)
}

fn things(all: &Value) -> Vec<Thing> {
    let mut out = vec![];
    for c in all.as_array().into_iter().flatten().take(500) {
        let Some(id) = c["id"].as_str().filter(|id| plain(id)) else { continue };
        let name = c["name"].as_str().filter(|n| !n.trim().is_empty()).unwrap_or("UniFi Protect");
        let mut t = Thing::new(format!("protect:{id}"), name, "camera");
        t.online = c["state"].as_str().is_none_or(|s| s == "CONNECTED");
        t.config.insert("camera".into(), json!(id));
        t.can(Capability { kind: "stream".into(), ..Capability::number("stream", "") });
        t.can(Capability::bool("motion"));
        let known = c["featureFlags"]["smartDetectTypes"].as_array();
        known.into_iter().flatten().filter_map(|k| label("", k.as_str()?)).for_each(|l| t.can(Capability::bool(l)));
        out.push(t);
    }
    out
}

/// What a message about an event says about which camera.
fn heard(message: &Value) -> Option<(String, Vec<Seen>)> {
    let (event, new) = (&message["item"], message["type"] == "add");
    let (id, device) = (event["id"].as_str()?, event["device"].as_str()?);
    let over = !event["end"].is_null();
    let labels = match event["type"].as_str()? {
        // Its end is written down at once, and nothing that follows is another press.
        "ring" if new => vec!["doorbell"],
        "motion" => vec!["motion"],
        "smartDetectZone" | "smartDetectLine" | "smartDetectLoiterZone" => {
            let kinds = event["smartDetectTypes"].as_array().into_iter().flatten().filter_map(Value::as_str);
            let mut labels: Vec<_> = kinds.take(20).filter_map(|k| label("motion", k)).collect();
            if labels.is_empty() {
                labels.push("motion");
            }
            labels
        }
        _ => return None,
    };
    // The clock of the console is not that of the hub: whether there is an end counts, not when.
    let seen = labels.into_iter().map(|label| Seen { by: id.into(), label, on: new || !over, brief: over });
    Some((format!("protect:{device}"), seen.collect()))
}

#[async_trait]
impl Maker for Protect {
    fn about(&self) -> About {
        About { id: "protect", name: "UniFi Protect", cloud: false, kind: "camera", needs: vec![host(), secret("key", "API key")], mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        let info = json(self.ask(http, link, Method::GET, "/meta/info")?).await?;
        ensure!(info["applicationVersion"].is_string(), "This console has no UniFi Protect.");
        Ok(Step::Done(Map::new()))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        Ok(things(&json(self.ask(http, link, Method::GET, "/cameras")?).await?))
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!("This camera only supports viewing.")
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(60)
    }

    async fn snapshot(&self, http: &Client, link: &Link, d: &Device) -> Result<Vec<u8>> {
        let path = format!("/cameras/{}/snapshot", camera(d)?);
        match bytes(self.ask(http, link, Method::GET, &format!("{path}?highQuality=true"))?).await {
            Ok(jpeg) => Ok(jpeg),
            // Not every camera can do that.
            Err(_) => bytes(self.ask(http, link, Method::GET, &path)?).await,
        }
    }
    async fn video(&self, http: &Client, link: &Link, d: &Device, small: bool) -> Result<String> {
        let (path, quality) = (format!("/cameras/{}/rtsps-stream", camera(d)?), if small { "medium" } else { "high" });
        let mut streams = json(self.ask(http, link, Method::GET, &path)?).await?;
        // The owner's own streams are used as they are; only a missing one is made.
        if !streams[quality].is_string() {
            streams = json(self.ask(http, link, Method::POST, &path)?.json(&json!({"qualities": [quality]}))).await?;
        }
        let url = streams[quality].as_str().context("live video is not available for this camera")?;
        // The console the owner has connected and no other place, whatever it calls itself.
        let mut url = reqwest::Url::parse(url.split('?').next().unwrap_or_default()).ok().filter(|u| u.scheme() == "rtsps").context(GONE)?;
        url.set_host(Some(&link.host())).ok().context(GONE)?;
        // go2rtc has its own word for the encryption UniFi uses.
        Ok(url.as_str().replacen("rtsps://", "rtspx://", 1))
    }

    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        // Through the same client as everything else, because it accepts the console's own certificate.
        let upgrade = [("connection", "Upgrade"), ("upgrade", "websocket"), ("sec-websocket-version", "13")];
        let request = self.ask(http, link, Method::GET, "/subscribe/events")?.header("sec-websocket-key", generate_key());
        let response = upgrade.into_iter().fold(request, |r, (k, v)| r.header(k, v)).send().await.ok().context(SILENT)?;
        ensure!(response.status() == StatusCode::SWITCHING_PROTOCOLS, "The answer was an error: {}", response.status().as_u16());
        let connection = response.upgrade().await.ok().context(SILENT)?;
        let mut ws =
            WebSocketStream::from_raw_socket(connection, Role::Client, Some(WebSocketConfig::default().max_message_size(Some(1 << 20)))).await;
        let mut pinged = false;
        loop {
            let Ok(message) = timeout(Duration::from_secs(30), ws.next()).await else {
                // A console that lost its power says nothing at all.
                ensure!(!pinged, SILENT);
                pinged = true;
                ws.send(Message::Ping(Default::default())).await.ok().context(SILENT)?;
                continue;
            };
            pinged = false;
            let Message::Text(text) = message.context(SILENT)?.ok().context(SILENT)? else { continue };
            let Some((key, all)) = serde_json::from_str(&text).ok().as_ref().and_then(heard) else { continue };
            for seen in all {
                tx.send(Change::Saw { key: key.clone(), seen }).await?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use axum::{
        Json, Router,
        extract::{Query, WebSocketUpgrade, ws},
        http::HeaderMap,
        routing::{get, post, put},
    };

    const ID: &str = "66d025b301ebc903e80003ea";

    #[test]
    fn cameras_and_events() {
        let all = json!([
            {"id": ID, "modelKey": "camera", "name": "Porch", "state": "DISCONNECTED", "featureFlags": {"smartDetectTypes": ["person", "vehicle", "licensePlate", "animal", "face", "new"]}},
            {"id": "../users", "name": "Odd"}, 5
        ]);
        let list = things(&all);
        assert_eq!((list.len(), list[0].key.as_str(), list[0].online), (1, "protect:66d025b301ebc903e80003ea", false));
        assert_eq!(list[0].caps.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["stream", "motion", "person", "vehicle", "animal"]);

        let event = |how: &str, kind: &str, end: Value, types: Value| {
            let said = json!({"type": how, "item": {"id": "e1", "modelKey": "event", "type": kind, "start": 1445408038748_i64, "end": end, "device": ID, "smartDetectTypes": types}});
            heard(&said).map(|(_, all)| all.iter().map(|s| (s.label, s.on, s.brief)).collect::<Vec<_>>())
        };
        let end = json!(1445408048748_i64);
        assert_eq!(event("add", "ring", end.clone(), Value::Null), Some(vec![("doorbell", true, true)]));
        assert_eq!(event("update", "ring", end.clone(), Value::Null), None);
        assert_eq!(event("add", "smartDetectZone", Value::Null, json!([])), Some(vec![("motion", true, false)]));
        assert_eq!(
            event("update", "smartDetectZone", Value::Null, json!(["person", "package"])),
            Some(vec![("person", true, false), ("package", true, false)])
        );
        assert_eq!(event("update", "smartDetectLine", end.clone(), json!(["licensePlate"])), Some(vec![("vehicle", false, true)]));
        assert_eq!(event("add", "motion", end.clone(), Value::Null), Some(vec![("motion", true, true)]));
        assert_eq!(event("add", "smartAudioDetect", end, Value::Null), None);
    }

    #[tokio::test]
    async fn a_console_shows_its_camera_and_the_bell_rings() {
        const JPEG: &[u8] = b"\xff\xd8\xff\xe0\x00\x10JFIF\xff\xd9";
        const API: &str = "/proxy/protect/integration/v1";
        let sources = Arc::new(Mutex::new(vec![]));
        let known = sources.clone();
        let stream = json!({"high": "rtsps://192.168.1.1:7441/5nPr7RCmueGTKMP7?enableSrtp", "medium": null, "low": null, "package": null});
        let app = Router::new()
            .route(
                &format!("{API}/meta/info"),
                get(|h: HeaderMap| async move { Json(json!({"applicationVersion": (h["x-api-key"] == "sesame").then_some("7.4.119")})) }),
            )
            .route(&format!("{API}/cameras"), get(|| async { Json(json!([{"id": ID, "name": "Porch", "state": "CONNECTED"}])) }))
            .route(&format!("{API}/cameras/{ID}/snapshot"), get(|| async { JPEG }))
            .route(
                &format!("{API}/cameras/{ID}/rtsps-stream"),
                get(move || async move { Json(stream) }).post(|Json(ask): Json<Value>| async move {
                    assert_eq!(ask, json!({"qualities": ["medium"]}), "the owner's stream is not made again");
                    Json(json!({"medium": "rtsps://192.168.1.1:7441/AbUgnDb5IqIEMidk?enableSrtp"}))
                }),
            )
            .route(
                &format!("{API}/subscribe/events"),
                get(|h: HeaderMap, up: WebSocketUpgrade| async move {
                    assert_eq!(h["x-api-key"], "sesame");
                    up.on_upgrade(|mut s| async move {
                        let ring =
                            json!({"type": "add", "item": {"id": "e1", "modelKey": "event", "type": "ring", "start": 1, "end": 2, "device": ID}});
                        s.send(ws::Message::Text(ring.to_string().into())).await.unwrap();
                        while s.recv().await.is_some() {}
                    })
                }),
            )
            // go2rtc
            .route("/api/streams", put(move |q: Query<HashMap<String, String>>| async move { known.lock().unwrap().push(q["src"].clone()) }))
            .route("/api/webrtc", post(|| async { "answer" }))
            .route("/api/stream.mp4", get(|| async { "video" }));
        let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = tcp.local_addr().unwrap().to_string();
        tokio::spawn(async move { axum::serve(tcp, app).await.unwrap() });

        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        hub.save_settings(crate::settings::Settings { go2rtc_url: format!("http://{host}"), ..Default::default() }).unwrap();
        let made = Made::new(&hub, Box::new(Protect { scheme: "http" })).unwrap();
        hub.add_adapter(made.clone());
        let answers = |key: &str| Map::from_iter([("host".into(), json!(host)), ("key".into(), json!(key))]);
        assert!(made.connect(&hub, None, answers("wrong")).await.is_err());
        assert_eq!(made.connect(&hub, None, answers("sesame")).await.unwrap()["found"], 1);
        let mut events = hub.events.subscribe();
        hub.discover("session-1".into(), "protect", None).unwrap();
        while !matches!(events.recv().await.unwrap(), crate::hub::Event::Candidate { .. }) {}
        let d = hub.add_device("session-1", &format!("protect:{ID}"), None, None, Map::new()).await.unwrap();
        let rung = async {
            while hub.device(&d.id).unwrap().state.get("doorbell") != Some(&json!(true)) {
                sleep(Duration::from_millis(20)).await;
            }
        };
        timeout(Duration::from_secs(8), rung).await.expect("the bell is heard");
        assert_eq!(made.snapshot(&hub, &d).await.unwrap(), JPEG);
        assert_eq!(made.webrtc(&hub, &d, "offer".into()).await.unwrap(), "answer");
        assert_eq!(made.clip(&hub, &d, 1).await.unwrap(), b"video");
        assert_eq!(
            *sources.lock().unwrap(),
            ["rtspx://127.0.0.1:7441/5nPr7RCmueGTKMP7", "rtspx://127.0.0.1:7441/AbUgnDb5IqIEMidk"],
            "always the console itself, whatever address it gives"
        );
    }
}
