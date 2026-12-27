//! Denon and Marantz, HEOS CLI Protocol Specification 1.10 and later: lines of text over TCP, port 1255. One device speaks
//! for all players in the home.
use super::*;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
};

pub struct Heos;

type Line = BufReader<TcpStream>;

async fn open(link: &Link) -> Result<Line> {
    let connected = timeout(Duration::from_secs(3), TcpStream::connect(link.at(1255)?)).await;
    Ok(BufReader::new(connected.ok().and_then(Result::ok).context(SILENT)?))
}
async fn send(line: &mut Line, command: &str) -> Result<()> {
    line.write_all(format!("heos://{command}\r\n").as_bytes()).await.ok().context(SILENT)
}
async fn receive(line: &mut Line) -> Result<Value> {
    let mut said = vec![];
    line.take(4 << 20).read_until(b'\n', &mut said).await.ok().context(SILENT)?;
    ensure!(!said.is_empty(), SILENT);
    serde_json::from_slice(&said).ok().context("The answer makes no sense. Is this the right address?")
}
async fn call(line: &mut Line, command: &str) -> Result<Value> {
    send(line, command).await?;
    let name = command.split('?').next().unwrap_or_default();
    let answer = async {
        loop {
            let said = receive(line).await?;
            let heos = &said["heos"];
            // A slow command says first that it is being worked on.
            if heos["command"] == name && !heos["message"].as_str().is_some_and(|m| m.starts_with("command under process")) {
                ensure!(heos["result"] == "success", "The speaker refused. Try again.");
                return Ok(said);
            }
        }
    };
    timeout(Duration::from_secs(5), answer).await.ok().context(SILENT)?
}

/// One value out of "pid=1&level=30".
fn field(said: &Value, key: &str) -> Option<String> {
    let mut all = said["heos"]["message"].as_str()?.split('&').filter_map(|p| p.split_once('='));
    let value = all.find(|(k, _)| *k == key)?.1;
    Some(value.replace("%26", "&").replace("%3D", "=").replace("%25", "%"))
}

fn thing(player: &Value, state: &Value, volume: &Value, mute: &Value, now: &Value) -> Option<Thing> {
    let pid = player["pid"].as_i64()?;
    let serial = player["serial"].as_str().filter(|s| !s.is_empty()).map_or_else(|| pid.to_string(), String::from);
    let mut t = Thing::new(format!("heos:{serial}"), player["name"].as_str().unwrap_or("HEOS"), "media");
    t.model = player["model"].as_str().map(String::from);
    t.config.insert("pid".into(), json!(pid));
    let status = field(state, "state").and_then(|s| match s.as_str() {
        "play" => Some("playing"),
        "pause" => Some("paused"),
        "stop" => Some("idle"),
        _ => None,
    });
    t.says(Capability::list("status", "enum", &["idle", "playing", "paused"]), json!(status));
    // 2: the line out has a fixed level.
    if player["lineout"] != 2 {
        let level = field(volume, "level").and_then(|v| v.parse::<f64>().ok());
        t.says(Capability::number("volume", "%").writable().range(0., 100.), json!(level));
    }
    t.says(Capability::bool("mute").writable(), json!(field(mute, "state").map(|m| m == "on")));
    let on = &now["payload"];
    let what = [&on["song"], &on["station"]].into_iter().filter_map(Value::as_str).find(|s| !s.is_empty());
    t.says(Capability { kind: "text".into(), ..Capability::number("title", "") }, playing(on["artist"].as_str(), what));
    t.can(Capability::list("action", "action", &["play", "pause", "stop", "next", "previous"]).writable());
    Some(t)
}

fn order(pid: i64, cap: &str, value: &Value) -> Result<String> {
    Ok(match (cap, value.as_str()) {
        ("volume", _) => format!("player/set_volume?pid={pid}&level={}", steps(value, &json!([0, 100]))),
        ("mute", _) => format!("player/set_mute?pid={pid}&state={}", if value == true { "on" } else { "off" }),
        ("action", Some("next")) => format!("player/play_next?pid={pid}"),
        ("action", Some("previous")) => format!("player/play_previous?pid={pid}"),
        ("action", Some(state @ ("play" | "pause" | "stop"))) => format!("player/set_play_state?pid={pid}&state={state}"),
        _ => bail!(GONE),
    })
}

#[async_trait]
impl Maker for Heos {
    fn about(&self) -> About {
        About { id: "heos", name: "Denon / Marantz (HEOS)", cloud: false, kind: "media", needs: vec![host()], mdns: None }
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        let mut line = open(link).await?;
        let players = call(&mut line, "player/get_players").await?;
        let mut out = vec![];
        for player in players["payload"].as_array().into_iter().flatten().take(64) {
            let Some(pid) = player["pid"].as_i64() else { continue };
            let mut said = vec![];
            for what in ["get_play_state", "get_volume", "get_mute", "get_now_playing_media"] {
                said.push(lacking(call(&mut line, &format!("player/{what}?pid={pid}")).await)?);
            }
            out.extend(thing(player, &said[0], &said[1], &said[2], &said[3]));
        }
        Ok(out)
    }
    async fn command(&self, _: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let order = order(d.config["pid"].as_i64().context(GONE)?, cap, value)?;
        call(&mut open(link).await?, &order).await.map(drop)
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(60)
    }
    async fn listen(&self, _: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let mut line = open(link).await?;
        send(&mut line, "system/register_for_change_events?enable=on").await?;
        let mut asked = false;
        loop {
            match timeout(Duration::from_secs(60), receive(&mut line)).await {
                Ok(said) => {
                    let said = said?;
                    let event = said["heos"]["command"].as_str().unwrap_or_default();
                    // The progress of a track comes every few seconds and changes nothing we show.
                    if event.starts_with("event/") && event != "event/player_now_playing_progress" {
                        tx.send(Change::Look).await?;
                    }
                    asked = false;
                }
                Err(_) if !asked => {
                    send(&mut line, "system/heart_beat").await?;
                    asked = true;
                }
                Err(_) => bail!(SILENT),
            }
        }
    }
    /// Every player answers, but any one of them speaks for all: one address is enough, always under the same name, so
    /// that the link can move on to another player.
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        let (tx, mut rx) = tokio::sync::mpsc::channel(16);
        tokio::select! {
            r = ssdp("urn:schemas-denon-com:device:ACT-Denon:1", tx) => r,
            Some(one) = rx.recv() => Ok(found.send((one.ip, "HEOS".into())).await?),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One speaker, as in the specification: events in between, and a command that takes its time.
    #[tokio::test]
    async fn players_are_listed_and_told() {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = server.local_addr().unwrap().to_string();
        let asked = Arc::new(Mutex::new(vec![]));
        let log = asked.clone();
        tokio::spawn(async move {
            loop {
                let (socket, _) = server.accept().await.unwrap();
                let mut line = BufReader::new(socket);
                let mut command = String::new();
                while line.read_line(&mut command).await.unwrap_or(0) > 0 {
                    let full = command.trim_end().trim_start_matches("heos://").to_string();
                    let name = full.split('?').next().unwrap();
                    let (message, payload) = match name {
                        "player/get_players" => (
                            "",
                            json!([{"name": "Kitchen", "pid": 1, "model": "HEOS 1", "version": "1.0", "network": "wifi", "lineout": 1, "serial": "ACNG9180110887"}]),
                        ),
                        "player/get_play_state" => ("pid=1&state=play", Value::Null),
                        "player/get_volume" => ("pid=1&level=30", Value::Null),
                        "player/get_mute" => ("pid=1&state=off", Value::Null),
                        "player/get_now_playing_media" => {
                            ("pid=1", json!({"type": "song", "song": "So What", "album": "Kind of Blue", "artist": "Miles Davis"}))
                        }
                        _ => ("pid=1", Value::Null),
                    };
                    let answer = |message: &str, payload: &Value| json!({"heos": {"command": name, "result": "success", "message": message}, "payload": payload});
                    let event = json!({"heos": {"command": "event/player_volume_changed", "message": "pid=1&level=30&mute=off"}});
                    for said in [event, answer("command under process", &Value::Null), answer(message, &payload)] {
                        line.write_all(format!("{said}\r\n").as_bytes()).await.unwrap();
                    }
                    log.lock().unwrap().push(full);
                    command.clear();
                }
            }
        });
        let link = Link { answers: Map::from_iter([("host".into(), json!(host))]), ..Default::default() };
        let http = at_home().unwrap();
        let t = Heos.list(&http, &link).await.unwrap().remove(0);
        assert_eq!((t.key.as_str(), t.name.as_str(), &t.config["pid"]), ("heos:ACNG9180110887", "Kitchen", &json!(1)));
        assert_eq!(Value::Object(t.state), json!({"status": "playing", "volume": 30.0, "mute": false, "title": "Miles Davis – So What"}));

        call(&mut open(&link).await.unwrap(), &order(1, "action", &json!("pause")).unwrap()).await.unwrap();
        assert_eq!(asked.lock().unwrap().last().unwrap(), "player/set_play_state?pid=1&state=pause");
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        tokio::select! {
            _ = Heos.listen(&http, &link, tx) => panic!("the connection was lost"),
            change = rx.recv() => assert!(matches!(change, Some(Change::Look))),
        }
    }

    #[test]
    fn values_are_unescaped() {
        let said = json!({"heos": {"message": "pid=1&name=R%26B %3D 100%25"}});
        assert_eq!(field(&said, "name").as_deref(), Some("R&B = 100%"));
        assert_eq!(order(-7, "volume", &json!(31.6)).unwrap(), "player/set_volume?pid=-7&level=32");
    }

    #[tokio::test]
    async fn every_order_and_a_speaker_that_refuses() {
        for (cap, value, sent) in [
            ("mute", json!(true), "player/set_mute?pid=1&state=on"),
            ("mute", json!(false), "player/set_mute?pid=1&state=off"),
            ("action", json!("next"), "player/play_next?pid=1"),
            ("action", json!("previous"), "player/play_previous?pid=1"),
            ("action", json!("play"), "player/set_play_state?pid=1&state=play"),
        ] {
            assert_eq!(order(1, cap, &value).unwrap(), sent);
        }
        assert!(order(1, "action", &json!("dance")).is_err() && order(1, "bass", &json!(1)).is_err());
        let said = |message: &str| json!({"heos": {"message": message}});
        for (theirs, ours) in [("pause", Some("paused")), ("stop", Some("idle")), ("dance", None)] {
            let t = thing(
                &json!({"pid": 1, "lineout": 2}),
                &said(&format!("pid=1&state={theirs}")),
                &said("level=30"),
                &Value::Null,
                &json!({"payload": {"station": "Radio 1"}}),
            )
            .unwrap();
            assert_eq!((t.key.as_str(), t.state.get("status").and_then(Value::as_str), &t.state["title"]), ("heos:1", ours, &json!("Radio 1")));
            assert!(!t.caps.iter().any(|c| c.id == "volume"), "the line out has a fixed level");
        }
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let link = super::super::lifx::tests::link(server.local_addr().unwrap(), &[]);
        tokio::spawn(async move {
            for say in [r#"{"heos":{"command":"player/set_mute","result":"fail","message":"eid=2"}}"#, "<html>"] {
                let (mut socket, _) = server.accept().await.unwrap();
                socket.write_all(format!("{say}\r\n").as_bytes()).await.unwrap();
                let _ = socket.read(&mut [0; 100]).await;
            }
        });
        let d = super::super::tests::added(&thing(&json!({"pid": 1}), &Value::Null, &Value::Null, &Value::Null, &Value::Null).unwrap());
        for says in ["The speaker refused. Try again.", "The answer makes no sense. Is this the right address?", SILENT] {
            assert_eq!(Heos.command(&Client::new(), &link, &d, "mute", &json!(true)).await.unwrap_err().to_string(), says);
        }
    }
}
