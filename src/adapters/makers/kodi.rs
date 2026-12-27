//! Kodi, JSON-RPC API over HTTP, with the notifications over a WebSocket: https://kodi.wiki/view/JSON-RPC_API and the
//! schema in https://github.com/xbmc/xbmc/tree/master/xbmc/interfaces/json-rpc/schema
use super::*;

pub struct Kodi {
    /// Where it sends its notifications.
    news: u16,
}
impl Default for Kodi {
    fn default() -> Self {
        Self { news: 9090 }
    }
}

async fn call(http: &Client, link: &Link, method: &str, params: Value) -> Result<Value> {
    let mut request =
        http.post(format!("http://{}/jsonrpc", link.at(8080)?)).json(&json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}));
    if !link.get("user").is_empty() {
        request = request.basic_auth(link.get("user"), Some(link.get("password")));
    }
    let answer = json(request).await?;
    ensure!(answer["error"].is_null(), "Kodi refused. Try again.");
    Ok(answer["result"].clone())
}

fn off() -> Map<String, Value> {
    Map::from_iter([("status".into(), json!("off")), ("title".into(), json!(""))])
}

/// `player` is what plays, if anything does.
fn thing(key: &str, name: &str, app: &Value, player: Option<(&Value, &Value)>) -> Thing {
    let mut t = Thing::new(key, name, "media");
    t.model = app["version"]["major"].as_i64().map(|v| format!("Kodi {v}"));
    let status = match player {
        None => "idle",
        Some((now, _)) if now["speed"] == 0 => "paused",
        Some(_) => "playing",
    };
    t.says(Capability::list("status", "enum", &["off", "idle", "playing", "paused"]), status);
    t.says(Capability::number("volume", "%").writable().range(0., 100.), json!(app["volume"].as_f64()));
    t.says(Capability::bool("mute").writable(), json!(app["muted"].as_bool()));
    let item = player.map_or(&Value::Null, |(_, item)| &item["item"]);
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(String::from);
    let (who, what) = (text(&item["artist"][0]).or(text(&item["showtitle"])), text(&item["title"]).or(text(&item["label"])));
    t.says(Capability { kind: "text".into(), ..Capability::number("title", "") }, playing(who.as_deref(), what.as_deref()));
    t.can(Capability::list("action", "action", &["play", "pause", "stop", "next", "previous"]).writable());
    t
}

/// What plays right now; the first one, because a picture show may run beside the music.
async fn player(http: &Client, link: &Link) -> Result<Option<i64>> {
    Ok(call(http, link, "Player.GetActivePlayers", json!({})).await?[0]["playerid"].as_i64())
}

#[async_trait]
impl Maker for Kodi {
    fn about(&self) -> About {
        let needs = vec![
            host(),
            Need { optional: true, ..ask("user", "User name (if Kodi asks for one)") },
            Need { optional: true, ..secret("password", "Password (if Kodi asks for one)") },
        ];
        About { id: "kodi", name: "Kodi", cloud: false, kind: "media", needs, mdns: Some("_xbmc-jsonrpc-h._tcp.local.") }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        const LABELS: [&str; 2] = ["Network.MacAddress", "System.FriendlyName"];
        let mut keys = Map::new();
        // The first answer may be that it is still looking.
        for _ in 0..3 {
            let said = call(http, link, "XBMC.GetInfoLabels", json!({"labels": LABELS})).await.map_err(|e| match e.to_string().as_str() {
                SIGN_IN => anyhow::anyhow!("Kodi does not accept this user name and password. They are in its settings under Services, Control."),
                _ => e,
            })?;
            if let Some(name) = said[LABELS[1]].as_str().filter(|n| !n.is_empty()) {
                keys.insert("name".into(), json!(name));
            }
            let mac = said[LABELS[0]].as_str().unwrap_or_default().to_uppercase();
            if mac.split(':').filter(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit())).count() == 6 && mac != "00:00:00:00:00:00" {
                keys.insert("mac".into(), json!(mac));
                break;
            }
            sleep(Duration::from_millis(300)).await;
        }
        Ok(Step::Done(keys))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let app = call(http, link, "Application.GetProperties", json!({"properties": ["volume", "muted", "version"]})).await?;
        // Without this an answer of somebody else would be a player that rests.
        ensure!(app["volume"].is_number(), "The answer makes no sense. Is this the right address?");
        let mut now = None;
        if let Some(id) = player(http, link).await? {
            // It may end between two questions.
            let speed = lacking(call(http, link, "Player.GetProperties", json!({"playerid": id, "properties": ["speed"]})).await)?;
            let item = lacking(call(http, link, "Player.GetItem", json!({"playerid": id, "properties": ["title", "artist", "showtitle"]})).await)?;
            now = Some((speed, item));
        }
        let key = Some(link.get("mac")).filter(|m| !m.is_empty()).unwrap_or(&link.id);
        let name = Some(link.get("name")).filter(|n| !n.is_empty()).unwrap_or("Kodi");
        Ok(vec![thing(key, name, &app, now.as_ref().map(|(speed, item)| (speed, item)))])
    }
    async fn command(&self, http: &Client, link: &Link, _: &Device, cap: &str, value: &Value) -> Result<()> {
        let (method, params) = match (cap, value.as_str()) {
            ("volume", _) => ("Application.SetVolume", json!({"volume": steps(value, &json!([0, 100]))})),
            ("mute", _) => ("Application.SetMute", json!({"mute": value})),
            ("action", Some(action)) => {
                let id = player(http, link).await?.context("Nothing is playing. Start something in Kodi first.")?;
                match action {
                    "play" | "pause" => ("Player.PlayPause", json!({"playerid": id, "play": action == "play"})),
                    "stop" => ("Player.Stop", json!({"playerid": id})),
                    "next" | "previous" => ("Player.GoTo", json!({"playerid": id, "to": action})),
                    _ => bail!(GONE),
                }
            }
            _ => bail!(GONE),
        };
        call(http, link, method, params).await.map(drop)
    }
    fn silence(&self) -> Option<Map<String, Value>> {
        Some(off())
    }
    /// Its notifications come only if the owner allows other systems to control it.
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(15)
    }
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let key = self.list(http, link).await?.remove(0).key;
        let mut ws = home_socket(&format!("ws://{}:{}/jsonrpc", link.ip().await?, self.news)).await?;
        loop {
            let said: Value = serde_json::from_str(&message(&mut ws).await?).unwrap_or_default();
            match said["method"].as_str().unwrap_or_default() {
                "System.OnQuit" | "System.OnSleep" => tx.send(Change::Says { key: key.clone(), state: off() }).await?,
                m if m.starts_with("Player.") || m == "Application.OnVolumeChanged" || m == "System.OnWake" => tx.send(Change::Look).await?,
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::added, *};
    use axum::{Json, Router, extract::ws::WebSocketUpgrade, http::HeaderMap, routing::get};

    #[tokio::test]
    async fn from_the_password_to_the_news() {
        let told = Arc::new(Mutex::new(vec![]));
        let log = told.clone();
        let speak = |up: WebSocketUpgrade| async {
            up.on_upgrade(|mut ws| async move {
                for method in ["GUI.OnScreensaverActivated", "Player.OnPause", "System.OnQuit"] {
                    let _ = ws.send(axum::extract::ws::Message::Text(json!({"jsonrpc": "2.0", "method": method}).to_string().into())).await;
                }
                std::future::pending::<()>().await
            })
        };
        let serve = move |headers: HeaderMap, Json(b): Json<Value>| async move {
            // "u:p"
            if headers.get("authorization").is_none_or(|a| a != "Basic dTpw") {
                return Err(StatusCode::UNAUTHORIZED);
            }
            let method = b["method"].as_str().unwrap().to_string();
            let result = match method.as_str() {
                "XBMC.GetInfoLabels" => json!({"Network.MacAddress": "02:00:00:00:00:0a", "System.FriendlyName": "Kodi (attic)"}),
                "Application.GetProperties" => json!({"volume": 40, "muted": false, "version": {"major": 21}}),
                "Player.GetActivePlayers" => json!([{"playerid": 1, "type": "video"}]),
                "Player.GetProperties" => json!({"speed": 0}),
                "Player.GetItem" => json!({"item": {"label": "x", "title": "Pilot", "showtitle": "A Show", "artist": []}}),
                _ => {
                    log.lock().unwrap().push(format!("{method} {}", b["params"]));
                    json!("OK")
                }
            };
            Ok(Json(json!({"id": 1, "jsonrpc": "2.0", "result": result})))
        };
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = server.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(server, Router::new().route("/jsonrpc", get(speak).post(serve))).await.unwrap() });

        let (maker, http) = (Kodi { news: address.port() }, at_home().unwrap());
        let mut link = Link { answers: Map::from_iter([("host".into(), json!(address.to_string()))]), ..Default::default() };
        assert!(maker.connect(&http, &link).await.err().unwrap().to_string().starts_with("Kodi does not accept"));
        link.answers.extend([("user".into(), json!("u")), ("password".into(), json!("p"))]);
        let Step::Done(keys) = maker.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys = keys;
        let t = maker.list(&http, &link).await.unwrap().remove(0);
        assert_eq!((t.key.as_str(), t.name.as_str()), ("02:00:00:00:00:0A", "Kodi (attic)"));
        assert_eq!(Value::Object(t.state.clone()), json!({"status": "paused", "volume": 40.0, "mute": false, "title": "A Show – Pilot"}));
        for (cap, value) in [("volume", json!(55)), ("action", json!("play")), ("action", json!("next"))] {
            maker.command(&http, &link, &added(&t), cap, &value).await.unwrap();
        }
        assert_eq!(
            *told.lock().unwrap(),
            [r#"Application.SetVolume {"volume":55}"#, r#"Player.PlayPause {"play":true,"playerid":1}"#, r#"Player.GoTo {"playerid":1,"to":"next"}"#]
        );
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        tokio::select! {
            r = maker.listen(&http, &link, tx) => panic!("the connection was lost: {r:?}"),
            _ = async {
                assert!(matches!(rx.recv().await, Some(Change::Look)));
                assert!(matches!(rx.recv().await, Some(Change::Says { state, .. }) if state["status"] == "off"));
            } => {}
        }
    }

    #[tokio::test]
    async fn one_that_plays_nothing_or_makes_no_sense() {
        use super::super::tests::{maker, state};
        let link = |at: &str| super::super::lifx::tests::link(at.trim_start_matches("http://"), &[]);
        let (at, _) = maker(|_, q| match q {
            q if q.contains("GetInfoLabels") => json!({"error": {"code": -32601}}),
            q if q.contains("GetActivePlayers") => json!({"result": []}),
            _ => json!({"result": {"volume": 10}}),
        })
        .await;
        let (kodi, http) = (Kodi::default(), Client::new());
        let t = kodi.list(&http, &link(&at)).await.unwrap().remove(0);
        assert_eq!(state(&t), json!({"status": "idle", "volume": 10.0, "title": ""}));
        for (cap, v, says) in [("action", json!("play"), "Nothing is playing. Start something in Kodi first."), ("dance", json!(1), GONE)] {
            assert_eq!(kodi.command(&http, &link(&at), &added(&t), cap, &v).await.unwrap_err().to_string(), says);
        }
        assert_eq!(kodi.connect(&http, &link(&at)).await.err().unwrap().to_string(), "Kodi refused. Try again.");
        let (at, _) = maker(|_, _| json!([[]])).await;
        assert!(kodi.list(&http, &link(&at)).await.unwrap_err().to_string().starts_with("The answer makes no sense."), "it is no player that rests");
        assert_eq!(Value::Object(kodi.silence().unwrap()), json!({"status": "off", "title": ""}));
    }
}
