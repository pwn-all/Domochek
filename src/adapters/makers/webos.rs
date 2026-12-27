//! LG webOS TVs, SSAP over WebSocket. LG has not published this protocol. The evidence is LG's own open-source SDK
//! (https://github.com/ConnectSDK/Connect-SDK-Android-Core) and https://github.com/home-assistant-libs/aiowebostv.
use super::*;
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

pub struct WebOs;

const SEARCHED: &str = "urn:lge-com:service:webos-second-screen:1";
const ACCEPT: &str = "Accept the request on the TV screen, then connect again.";
const REFUSED: &str = "The TV refused the connection. Connect again and accept the request on its screen.";
/// As the library asks for them: which address needs which one is written down nowhere.
const PERMISSIONS: [&str; 27] = [
    "LAUNCH",
    "LAUNCH_WEBAPP",
    "APP_TO_APP",
    "CLOSE",
    "TEST_OPEN",
    "TEST_PROTECTED",
    "CONTROL_AUDIO",
    "CONTROL_DISPLAY",
    "CONTROL_INPUT_JOYSTICK",
    "CONTROL_INPUT_MEDIA_RECORDING",
    "CONTROL_INPUT_MEDIA_PLAYBACK",
    "CONTROL_INPUT_TV",
    "CONTROL_POWER",
    "CONTROL_TV_SCREEN",
    "READ_APP_STATUS",
    "READ_CURRENT_CHANNEL",
    "READ_INPUT_DEVICE_LIST",
    "READ_NETWORK_STATE",
    "READ_RUNNING_APPS",
    "READ_TV_CHANNEL_LIST",
    "WRITE_NOTIFICATION_TOAST",
    "READ_POWER_STATE",
    "READ_COUNTRY_INFO",
    "CONTROL_INPUT_TEXT",
    "CONTROL_MOUSE_AND_KEYBOARD",
    "READ_INSTALLED_APPS",
    "READ_SETTINGS",
];
/// What is asked, by the id under which the answer comes.
const ASKED: [(&str, &str); 4] = [
    ("power", "ssap://com.webos.service.tvpower/power/getPowerState"),
    ("inputs", "ssap://tv/getExternalInputList"),
    ("app", "ssap://com.webos.applicationManager/getForegroundAppInfo"),
    ("volume", "ssap://audio/getVolume"),
];

/// Newer sets speak TLS, older ones do not.
async fn open(link: &Link) -> Result<Socket> {
    match home_socket(&format!("wss://{}", link.at(3001)?)).await {
        Ok(ws) => Ok(ws),
        // One that has spoken TLS before does not stop doing so.
        Err(e) if pins::knows(&link.host()) => Err(e),
        Err(_) => home_socket(&format!("ws://{}", link.at(3000)?)).await,
    }
}
async fn send(ws: &mut Socket, id: &str, kind: &str, uri: &str, payload: Value) -> Result<()> {
    let mut said = json!({"id": id, "type": kind, "payload": payload});
    if !uri.is_empty() {
        said["uri"] = json!(uri);
    }
    ws.send(Message::Text(said.to_string().into())).await.ok().context(SILENT)
}
async fn receive(ws: &mut Socket) -> Result<Value> {
    loop {
        match ws.next().await.context(SILENT)?.ok().context(SILENT)? {
            Message::Text(s) => return serde_json::from_str(&s).ok().context(SILENT),
            Message::Close(_) => bail!(SILENT),
            _ => {}
        }
    }
}

/// Introduces the hub and returns its key. Without one, the TV asks its owner first.
async fn register(ws: &mut Socket, key: &str) -> Result<String> {
    let manifest = json!({"appVersion": "1.1", "manifestVersion": 1, "permissions": PERMISSIONS});
    let mut payload = json!({"forcePairing": false, "pairingType": "PROMPT", "manifest": manifest});
    if !key.is_empty() {
        payload["client-key"] = json!(key);
    }
    send(ws, "hello", "hello", "", json!({})).await?;
    send(ws, "register_0", "register", "", payload).await?;
    loop {
        let said = receive(ws).await?;
        match said["type"].as_str().unwrap_or_default() {
            "registered" => return Ok(said["payload"]["client-key"].as_str().unwrap_or(key).into()),
            "error" => bail!(if key.is_empty() { REFUSED } else { SIGN_IN }),
            // The TV has forgotten the hub and asks again, though nobody sits there waiting for it.
            "response" if !key.is_empty() && said["payload"]["pairingType"].is_string() => bail!(SIGN_IN),
            _ => {}
        }
    }
}
async fn enter(link: &Link) -> Result<Socket> {
    let mut ws = open(link).await?;
    timeout(Duration::from_secs(5), register(&mut ws, link.get("client-key"))).await.ok().context(SILENT)??;
    Ok(ws)
}

/// Puts together what the TV has said so far, by the ids in `ASKED`.
fn thing(link: &Link, said: &HashMap<String, Value>) -> Thing {
    let of = |id: &str| said.get(id).unwrap_or(&Value::Null);
    let id = Some(link.get("udn")).filter(|u| !u.is_empty()).unwrap_or(&link.id);
    let name = Some(link.get("name")).filter(|n| !n.is_empty()).unwrap_or("LG TV");
    let mut t = Thing::new(format!("webos:{id}"), name, "tv");
    t.model = Some(link.get("model").to_string()).filter(|m| !m.is_empty());

    let off = |v: &Value| ["Power Off", "Suspend", "Active Standby"].iter().any(|word| v == word);
    // A set that does not know the question is on, or it would not answer at all.
    let on = !of("power").as_object().is_some_and(|p| p.values().any(off));
    t.says(Capability::bool("on").writable(), on);

    let volume = Some(&of("volume")["volumeStatus"]).filter(|v| v.is_object()).unwrap_or(of("volume"));
    t.says(Capability::number("volume", "%").writable().range(0., 100.), json!(volume["volume"].as_f64()));
    // Its name differs from version to version: mute, muted, muteStatus.
    let mute = volume.as_object().and_then(|v| v.iter().find(|(k, v)| k.starts_with("mute") && v.is_boolean()));
    t.says(Capability::bool("mute").writable(), json!(mute.map(|(_, v)| v)));

    let lists = of("inputs").as_object().into_iter().flat_map(|p| p.values());
    let inputs: Vec<&Value> = lists.filter_map(Value::as_array).flatten().filter(|i| i["id"].is_string()).take(50).collect();
    if let Some(app) = of("app")["appId"].as_str().filter(|_| !inputs.is_empty()) {
        // An input is an app as well; its entry names it.
        let input = inputs.iter().find(|i| i.as_object().is_some_and(|i| i.values().any(|v| v == app)));
        let options: Vec<&str> = inputs.iter().filter_map(|i| i["id"].as_str()).collect();
        t.says(Capability::list("source", "enum", &options).writable(), input.map_or(app, |i| i["id"].as_str().unwrap_or(app)));
    }
    t.can(Capability::list("action", "action", &["play", "pause", "stop"]).writable());
    t
}

fn order(cap: &str, value: &Value) -> Result<(&'static str, Value)> {
    Ok(match (cap, value.as_str()) {
        ("on", _) if value == true => bail!("This TV can only be switched off from here. Switch it on with its remote control."),
        ("on", _) => ("ssap://system/turnOff", json!({})),
        ("volume", _) => ("ssap://audio/setVolume", json!({"volume": steps(value, &Value::Null)})),
        ("mute", _) => ("ssap://audio/setMute", json!({"mute": value})),
        ("source", Some(id)) => ("ssap://tv/switchInput", json!({"inputId": id})),
        ("action", Some("play")) => ("ssap://media.controls/play", json!({})),
        ("action", Some("pause")) => ("ssap://media.controls/pause", json!({})),
        ("action", Some("stop")) => ("ssap://media.controls/stop", json!({})),
        _ => bail!(GONE),
    })
}

#[async_trait]
impl Maker for WebOs {
    fn about(&self) -> About {
        About { id: "webos", name: "LG webOS", cloud: false, kind: "tv", needs: vec![host()], mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        let mut ws = open(link).await?;
        let agreed = async { timeout(Duration::from_secs(18), register(&mut ws, "")).await.ok().context(ACCEPT)? };
        // The TV itself does not say who it is, but its answer to a search does.
        let (key, who) = tokio::join!(agreed, upnp::at(http, SEARCHED, link));
        let mut keys = Map::from_iter([("client-key".into(), json!(key?))]);
        // Never runs out; but once the TV refuses it, `renew` stops the hub from asking on its screen again and again.
        keys.insert("until".into(), json!(i64::MAX));
        if let Some(d) = who.ok().and_then(|mut list| list.pop()) {
            keys.extend([("udn".into(), json!(d.udn)), ("name".into(), json!(d.name)), ("model".into(), json!(d.model))]);
        }
        Ok(Step::Done(keys))
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        let mut ws = enter(link).await?;
        for (id, uri) in ASKED {
            send(&mut ws, id, "request", uri, json!({})).await?;
        }
        let mut said = HashMap::new();
        let all = async {
            while said.len() < ASKED.len() {
                let mut one = receive(&mut ws).await?;
                if let Some((id, _)) = ASKED.iter().find(|(id, _)| one["id"] == *id) {
                    said.insert(id.to_string(), one["payload"].take());
                }
            }
            anyhow::Ok(())
        };
        timeout(Duration::from_secs(5), all).await.ok().context(SILENT)??;
        Ok(vec![thing(link, &said)])
    }
    async fn command(&self, _: &Client, link: &Link, _: &Device, cap: &str, value: &Value) -> Result<()> {
        let (uri, payload) = order(cap, value)?;
        let mut ws = enter(link).await?;
        send(&mut ws, "1", "request", uri, payload).await?;
        loop {
            match receive(&mut ws).await {
                Ok(said) if said["id"] == "1" => {
                    ensure!(said["type"] != "error", "The TV refused. Try again.");
                    return Ok(());
                }
                Ok(_) => {}
                // It may be gone before it has answered.
                Err(_) if cap == "on" => return Ok(()),
                Err(e) => return Err(e),
            }
        }
    }
    fn silence(&self) -> Option<Map<String, Value>> {
        Some(Map::from_iter([("on".into(), json!(false))]))
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(15)
    }
    async fn listen(&self, _: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let mut ws = enter(link).await?;
        for (id, uri) in ASKED {
            send(&mut ws, id, if id == "inputs" { "request" } else { "subscribe" }, uri, json!({})).await?;
        }
        let mut said = HashMap::new();
        loop {
            // A TV that fell asleep does not say goodbye.
            let mut one = timeout(Duration::from_secs(900), receive(&mut ws)).await.ok().context(SILENT)??;
            let Some((id, _)) = ASKED.iter().find(|(id, _)| one["id"] == *id) else { continue };
            said.insert(id.to_string(), one["payload"].take());
            if said.len() == ASKED.len() {
                let t = thing(link, &said);
                tx.send(Change::Says { key: t.key, state: t.state }).await?;
            }
        }
    }
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        upnp::seek(SEARCHED, found, |_| true).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Router,
        extract::ws::{Message as Said, WebSocketUpgrade},
        routing::get,
    };

    /// A TV that asks its owner about a stranger, and knows who has the key.
    #[tokio::test]
    async fn from_the_question_on_the_screen_to_a_new_volume() {
        let asked = Arc::new(Mutex::new(vec![]));
        let log = asked.clone();
        let app = Router::new().route("/", get(move |up: WebSocketUpgrade| async move {
            up.on_upgrade(move |mut ws| async move {
                while let Some(Ok(Said::Text(text))) = ws.recv().await {
                    let said: Value = serde_json::from_str(&text).unwrap();
                    let answer = |kind: &str, payload: Value| json!({"id": said["id"], "type": kind, "payload": payload});
                    let answers = match (said["type"].as_str().unwrap(), said["payload"]["client-key"].as_str()) {
                        ("hello", _) => vec![answer("hello", json!({"protocolVersion": 1}))],
                        ("register", Some("k3y")) => vec![answer("registered", json!({"client-key": "k3y"}))],
                        ("register", None) => vec![
                            answer("response", json!({"pairingType": "PROMPT", "returnValue": true})),
                            answer("registered", json!({"client-key": "k3y"})),
                        ],
                        ("register", _) => vec![answer("response", json!({"pairingType": "PROMPT", "returnValue": true}))],
                        _ => vec![match said["uri"].as_str().unwrap() {
                            "ssap://com.webos.service.tvpower/power/getPowerState" => answer("response", json!({"state": "Active", "returnValue": true})),
                            "ssap://tv/getExternalInputList" => answer("response", json!({"devices": [{"id": "HDMI_1", "appId": "com.webos.app.hdmi1"}, {"id": "HDMI_2", "appId": "com.webos.app.hdmi2"}]})),
                            "ssap://com.webos.applicationManager/getForegroundAppInfo" => answer("response", json!({"appId": "com.webos.app.hdmi2"})),
                            "ssap://audio/getVolume" => answer("response", json!({"volumeStatus": {"volume": 12, "muteStatus": false}})),
                            // It is gone before it has answered.
                            "ssap://system/turnOff" => return ws.send(Said::Close(None)).await.unwrap(),
                            "ssap://media.controls/stop" => answer("error", json!({"error": "500 Application error"})),
                            uri => {
                                log.lock().unwrap().push(format!("{uri} {}", said["payload"]));
                                answer("response", json!({"returnValue": true}))
                            }
                        }],
                    };
                    for a in answers {
                        ws.send(Said::Text(a.to_string().into())).await.unwrap();
                    }
                }
            })
        }));
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = server.local_addr().unwrap().to_string();
        tokio::spawn(async move { axum::serve(server, app).await });

        let http = at_home().unwrap();
        let mut link = Link { id: "l1".into(), answers: Map::from_iter([("host".into(), json!(host))]), ..Default::default() };
        let Step::Done(keys) = WebOs.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys = keys;
        assert_eq!(link.get("client-key"), "k3y");
        let t = WebOs.list(&http, &link).await.unwrap().remove(0);
        assert_eq!(
            (t.key.as_str(), Value::Object(t.state.clone())),
            ("webos:l1", json!({"on": true, "volume": 12.0, "mute": false, "source": "HDMI_2"}))
        );
        let d = crate::adapters::makers::tests::added(&t);
        for (cap, v) in [
            ("volume", json!(31)),
            ("mute", json!(true)),
            ("source", json!("HDMI_1")),
            ("action", json!("play")),
            ("action", json!("pause")),
            ("on", json!(false)),
        ] {
            WebOs.command(&http, &link, &d, cap, &v).await.unwrap();
        }
        let sent = [
            r#"audio/setVolume {"volume":31}"#,
            r#"audio/setMute {"mute":true}"#,
            r#"tv/switchInput {"inputId":"HDMI_1"}"#,
            "media.controls/play {}",
            "media.controls/pause {}",
        ];
        assert_eq!(*asked.lock().unwrap(), sent.map(|s| format!("ssap://{s}")));
        assert_eq!(WebOs.command(&http, &link, &d, "action", &json!("stop")).await.unwrap_err().to_string(), "The TV refused. Try again.");
        assert!(WebOs.command(&http, &link, &d, "dance", &json!(1)).await.is_err());
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        tokio::select! {
            r = WebOs.listen(&http, &link, tx) => panic!("{r:?}"),
            said = rx.recv() => assert!(matches!(said, Some(Change::Says { key, state }) if key == "webos:l1" && state["source"] == "HDMI_2")),
        }
        link.keys.insert("client-key".into(), json!("old"));
        assert_eq!(WebOs.list(&http, &link).await.err().unwrap().to_string(), SIGN_IN);
    }

    #[test]
    fn older_and_sleeping_sets() {
        let said = |id: &str, payload: Value| (id.to_string(), payload);
        let link = Link { keys: Map::from_iter([("udn".into(), json!("uuid:1")), ("name".into(), json!("Bedroom"))]), ..Default::default() };
        let old = HashMap::from([
            said("power", Value::Null),
            said("volume", json!({"volume": 7, "mute": true})),
            said("app", json!({"appId": "netflix"})),
            said("inputs", json!({"devices": [{"id": "AV_1"}]})),
        ]);
        let t = thing(&link, &old);
        assert_eq!((t.key.as_str(), t.name.as_str()), ("webos:uuid:1", "Bedroom"));
        assert_eq!(Value::Object(t.state), json!({"on": true, "volume": 7.0, "mute": true, "source": "netflix"}));
        assert_eq!(thing(&link, &HashMap::from([said("power", json!({"state": "Active Standby"}))])).state["on"], false);
        assert!(order("on", &json!(true)).is_err());
        assert_eq!(order("source", &json!("HDMI_1")).unwrap(), ("ssap://tv/switchInput", json!({"inputId": "HDMI_1"})));
    }
}
