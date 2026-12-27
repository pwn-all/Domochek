//! Yamaha MusicCast, Extended Control API (Basic 1.10, Advanced 2.00).
use super::*;

pub struct MusicCast;

const ZONES: [&str; 4] = ["main", "zone2", "zone3", "zone4"];

/// Whether a device found over UPnP speaks this language.
pub fn mine(d: &upnp::Described) -> bool {
    d.maker == "Yamaha Corporation" && d.xml.contains(":X_device>")
}

fn request(http: &Client, link: &Link, path: &str) -> Result<RequestBuilder> {
    Ok(http.get(link.url("http", &format!("/YamahaExtendedControl/v1/{path}"))?))
}
async fn call(request: RequestBuilder) -> Result<Value> {
    let answer = json(request).await?;
    match answer["response_code"].as_i64() {
        Some(0) => Ok(answer),
        Some(99) => bail!("The device is updating itself. Try again later."),
        Some(5) => bail!("The device cannot do that right now."),
        code => bail!("The device refused ({}).", code.unwrap_or(-1)),
    }
}

/// The rooms, each with its inputs and the range of its volume.
fn zones(features: &Value) -> Vec<&Value> {
    let lists = features.as_object().into_iter().flat_map(Map::values).filter_map(Value::as_array).flatten();
    lists.filter(|z| ZONES.iter().any(|name| z["id"] == *name)).take(ZONES.len()).collect()
}

/// One room of the device. `play` is what its network player does, whichever room listens to it.
fn thing(info: &Value, zone: &Value, status: &Value, play: &Value) -> Option<Thing> {
    let (system, id) = (info["system_id"].as_str().filter(|s| !s.is_empty())?, zone["id"].as_str()?);
    let model = info["model_name"].as_str().unwrap_or("MusicCast");
    let main = id == "main";
    let key = if main { format!("musiccast:{system}") } else { format!("musiccast:{system}:{id}") };
    let mut t = Thing::new(key, if main { format!("Yamaha {model}") } else { format!("Yamaha {model} {id}") }, "media");
    t.model = Some(model.into());
    t.config.insert("zone".into(), json!(id));
    let on = status["power"].as_str().map(|p| p == "on");
    t.says(Capability::bool("on").writable(), json!(on));
    let steps = zone["range_step"].as_array().into_iter().flatten().find(|r| r["id"] == "volume");
    let range = steps.map_or(json!([0, status["max_volume"]]), |r| json!([r["min"], r["max"]]));
    t.says(Capability::number("volume", "%").writable().range(0., 100.), percent(&status["volume"], &range));
    t.config.insert("range".into(), range);
    t.says(Capability::bool("mute").writable(), json!(status["mute"].as_bool()));
    let inputs: Vec<&str> = zone["input_list"].as_array().into_iter().flatten().filter_map(Value::as_str).take(100).collect();
    if !inputs.is_empty() {
        t.says(Capability::list("source", "enum", &inputs).writable(), json!(status["input"].as_str()));
    }
    let listens = on == Some(true) && play["input"] == status["input"];
    let word = match play["playback"].as_str() {
        _ if on == Some(false) => "off",
        Some("play" | "fast_forward" | "fast_reverse") if listens => "playing",
        Some("pause") if listens => "paused",
        _ => "idle",
    };
    t.says(Capability::list("status", "enum", &["off", "idle", "playing", "paused"]), word);
    let title = playing(play["artist"].as_str(), play["track"].as_str());
    t.says(Capability { kind: "text".into(), ..Capability::number("title", "") }, if listens { title.as_str() } else { "" });
    t.can(Capability::list("action", "action", &["play", "pause", "stop", "next", "previous"]).writable());
    Some(t)
}

/// The path and its one parameter.
fn order(config: &Value, cap: &str, value: &Value) -> Result<(String, &'static str, String)> {
    let zone = config["zone"].as_str().filter(|z| ZONES.contains(z)).context(GONE)?;
    let text = value.as_str().unwrap_or_default().to_string();
    Ok(match cap {
        "on" => (format!("{zone}/setPower"), "power", if value == true { "on" } else { "standby" }.into()),
        "volume" => (format!("{zone}/setVolume"), "volume", steps(value, &config["range"]).to_string()),
        "mute" => (format!("{zone}/setMute"), "enable", (value == true).to_string()),
        "source" => (format!("{zone}/setInput"), "input", text),
        "action" => ("netusb/setPlayback".into(), "playback", text),
        _ => bail!(GONE),
    })
}

/// While something plays, its position arrives every second; everything else is news.
fn news(said: &[u8]) -> bool {
    let said: Value = serde_json::from_slice(said).unwrap_or_default();
    said.as_object().into_iter().flatten().filter_map(|(_, part)| part.as_object()).flat_map(Map::keys).any(|k| k != "play_time")
}

#[async_trait]
impl Maker for MusicCast {
    fn about(&self) -> About {
        About { id: "musiccast", name: "Yamaha MusicCast", cloud: false, kind: "media", needs: vec![host()], mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let info = call(request(http, link, "system/getDeviceInfo")?).await?;
        let features = call(request(http, link, "system/getFeatures")?).await?;
        let play = lacking(call(request(http, link, "netusb/getPlayInfo")?).await)?;
        let mut out = vec![];
        for zone in zones(&features) {
            let path = format!("{}/getStatus", zone["id"].as_str().unwrap_or_default());
            out.extend(thing(&info, zone, &call(request(http, link, &path)?).await?, &play));
        }
        Ok(out)
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let (path, name, value) = order(&d.config, cap, value)?;
        if cap == "action" {
            // There is one network player for all rooms, and this one may be watching a film meanwhile.
            let status = format!("{}/getStatus", d.config["zone"].as_str().unwrap_or_default());
            let (own, play) = (call(request(http, link, &status)?).await?, call(request(http, link, "netusb/getPlayInfo")?).await?);
            ensure!(own["power"] == "on", "Switch it on first.");
            ensure!(own["input"] == play["input"], "This room listens to something else right now.");
        }
        call(request(http, link, &path)?.query(&[(name, value)])).await.map(drop)
    }
    // Not less often: a firewall on the way may swallow what the device sends by itself.
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(20)
    }
    /// The device sends its changes over UDP to whoever has asked it something in the last ten minutes with these headers.
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let ip = link.ip().await?;
        let socket = UdpSocket::bind("0.0.0.0:0").await?;
        let port = socket.local_addr()?.port();
        let (mut renew, mut buffer) = (tokio::time::interval(Duration::from_secs(300)), vec![0; 1 << 16]);
        loop {
            tokio::select! {
                _ = renew.tick() => {
                    let ask = request(http, link, "main/getStatus")?.header("X-AppName", "MusicCast/1.0").header("X-AppPort", port);
                    call(ask).await?;
                }
                got = socket.recv_from(&mut buffer) => {
                    let (n, from) = got?;
                    if from.ip() == ip && news(&buffer[..n]) {
                        tx.send(Change::Look).await?;
                    }
                }
            }
        }
    }
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        upnp::seek(upnp::RENDERER, found, mine).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rooms_of_a_receiver() {
        let info = json!({"response_code": 0, "model_name": "RX-V679", "destination": "UC", "system_id": "ABADCAFE", "system_version": 1.10});
        let zone = json!({"id": "main", "input_list": ["pandora", "hdmi1"], "range_step": [{"id": "volume", "min": 0, "max": 60, "step": 1}]});
        assert_eq!(zones(&json!({"response_code": 0, "system": {"zone_num": 1}, "zone": [zone, {"id": "zone9"}]})), [&zone]);
        let status = json!({"response_code": 0, "power": "on", "sleep": 0, "volume": 30, "mute": false, "max_volume": 100, "input": "pandora"});
        let play =
            json!({"response_code": 0, "input": "pandora", "playback": "play", "artist": "Miles Davis", "album": "Kind of Blue", "track": "So What"});
        let t = thing(&info, &zone, &status, &play).unwrap();
        assert_eq!((t.key.as_str(), t.name.as_str()), ("musiccast:ABADCAFE", "Yamaha RX-V679"));
        assert_eq!(
            Value::Object(t.state),
            json!({"on": true, "volume": 50.0, "mute": false, "source": "pandora", "status": "playing", "title": "Miles Davis – So What"})
        );
        let film = thing(&info, &zone, &json!({"power": "on", "input": "hdmi1"}), &play).unwrap();
        assert_eq!((&film.state["status"], &film.state["title"]), (&json!("idle"), &json!("")));
        let second = thing(&info, &json!({"id": "zone2"}), &json!({"power": "standby"}), &play).unwrap();
        assert_eq!((second.key.as_str(), &second.state["status"]), ("musiccast:ABADCAFE:zone2", &json!("off")));

        let config = Value::Object(t.config);
        assert_eq!(order(&config, "volume", &json!(25)).unwrap(), ("main/setVolume".into(), "volume", "15".into()));
        assert_eq!(order(&config, "on", &json!(false)).unwrap(), ("main/setPower".into(), "power", "standby".into()));
        assert_eq!(order(&config, "action", &json!("next")).unwrap(), ("netusb/setPlayback".into(), "playback", "next".into()));
        assert!(order(&json!({"zone": "../system"}), "on", &json!(true)).is_err());
    }

    #[test]
    fn the_position_of_a_track_is_no_news() {
        assert!(news(br#"{"main":{"power":"on","volume":30},"netusb":{"play_time":50},"device_id":"00A0DED57E83"}"#));
        assert!(news(br#"{"netusb":{"play_info_updated":true}}"#));
        assert!(!news(br#"{"netusb":{"play_time":51},"device_id":"00A0DED57E83"}"#) && !news(b"?"));
    }

    #[tokio::test]
    async fn a_receiver_with_two_rooms() {
        use crate::adapters::makers::tests::{added, maker, since, state};
        let (at, asked) = maker(|h, q| match q.trim_start_matches("GET /YamahaExtendedControl/v1/") {
            "system/getDeviceInfo" => json!({"response_code": 0, "model_name": "RX", "system_id": "AB"}),
            "system/getFeatures" => json!({"response_code": 0, "zone": [{"id": "main", "input_list": ["hdmi1"]}, {"id": "zone2"}]}),
            "netusb/getPlayInfo" => json!({"response_code": 0, "input": "server", "playback": "pause", "track": "So What"}),
            "main/getStatus" => {
                // Whoever names a port is told there what changes.
                if let Some(port) = h.get("x-appport") {
                    let to = format!("127.0.0.1:{}", port.to_str().unwrap());
                    std::net::UdpSocket::bind("127.0.0.1:0").unwrap().send_to(br#"{"main":{"volume":31}}"#, to).unwrap();
                }
                json!({"response_code": 0, "power": "on", "input": "server", "volume": 40, "max_volume": 80})
            }
            "zone2/getStatus" => json!({"response_code": 0, "power": "standby", "input": "tuner"}),
            "main/setMute?enable=true" => json!({"response_code": 5}),
            "zone2/setPower?power=on" => json!({"response_code": 99}),
            "netusb/setPlayback?playback=stop" => json!({}),
            _ => json!({"response_code": 0}),
        })
        .await;
        let (http, link) = (Client::new(), super::super::lifx::tests::link(at.trim_start_matches("http://"), &[]));
        let all = MusicCast.list(&http, &link).await.unwrap();
        assert_eq!(state(&all[0]), json!({"on": true, "volume": 50.0, "source": "server", "status": "paused", "title": "So What"}));
        assert_eq!((all[1].name.as_str(), state(&all[1])), ("Yamaha RX zone2", json!({"on": false, "status": "off", "title": ""})));
        let d: Vec<Device> = all.iter().map(added).collect();
        since(&asked);
        MusicCast.command(&http, &link, &d[0], "source", &json!("hdmi1&power=on")).await.unwrap();
        MusicCast.command(&http, &link, &d[1], "mute", &json!(false)).await.unwrap();
        assert_eq!(
            since(&asked),
            ["GET /YamahaExtendedControl/v1/main/setInput?input=hdmi1%26power%3Don", "GET /YamahaExtendedControl/v1/zone2/setMute?enable=false",]
        );
        for (i, cap, v, says) in [
            (0, "mute", json!(true), "The device cannot do that right now."),
            (1, "on", json!(true), "The device is updating itself. Try again later."),
            (0, "action", json!("stop"), "The device refused (-1)."),
            (1, "action", json!("play"), "Switch it on first."),
        ] {
            assert_eq!(MusicCast.command(&http, &link, &d[i], cap, &v).await.unwrap_err().to_string(), says);
        }
        assert!(MusicCast.command(&http, &link, &d[0], "dance", &json!(1)).await.is_err());
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        tokio::select! {
            r = MusicCast.listen(&http, &link, tx) => panic!("{r:?}"),
            said = rx.recv() => assert!(matches!(said, Some(Change::Look))),
        }
        let of = |maker: &str, xml: &str| {
            let mut d = upnp::Described::default();
            (d.maker, d.xml) = (maker.into(), xml.into());
            mine(&d)
        };
        assert!(of("Yamaha Corporation", "<yamaha:X_device>") && !of("Yamaha Corporation", "") && !of("Sony", "<yamaha:X_device>"));
    }
}
