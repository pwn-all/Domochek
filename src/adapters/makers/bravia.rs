//! Sony BRAVIA, REST API with a pre-shared key and Simple IP control for the changes:
//! https://pro-bravia.sony.net/remote-display-control/rest-api/reference/
//! Published for the professional displays; TVs for the home speak the same, as Home Assistant's
//! pybravia shows.
use super::*;
use tokio::{io::AsyncReadExt, net::TcpStream};

pub struct Bravia;

const KEY: &str = "The TV does not accept this key. Compare it with the pre-shared key in its IP control settings.";
const ASLEEP: &str = "The TV did not wake up. Switch on “Remote start” in its network settings.";

async fn call(http: &Client, link: &Link, service: &str, method: &str, version: &str, params: Value) -> Result<Value> {
    let params = if params.is_null() { json!([]) } else { json!([params]) };
    let url = link.url(if link.get("scheme") == "https" { "https" } else { "http" }, &format!("/sony/{service}"))?;
    let body = json!({"method": method, "id": 1, "params": params, "version": version});
    let answer = json(http.post(url).header("X-Auth-PSK", link.get("psk")).json(&body)).await?;
    match answer["error"][0].as_i64() {
        Some(401 | 403) => bail!(SIGN_IN),
        Some(code) => bail!("The TV refused ({code})."),
        None => Ok(answer["result"].clone()),
    }
}

fn thing(info: &Value, power: &Value) -> Option<Thing> {
    let info = &info[0];
    let id = ["serial", "macAddr", "cid"].iter().filter_map(|k| info[k].as_str()).find(|v| !v.is_empty())?;
    let model = info["model"].as_str().filter(|m| !m.is_empty());
    let mut t = Thing::new(format!("bravia:{id}"), model.map_or("BRAVIA".into(), |m| format!("BRAVIA {m}")), "tv");
    t.model = model.map(String::from);
    t.config.insert("mac".into(), info["macAddr"].clone());
    t.says(Capability::bool("on").writable(), json!(power[0]["status"].as_str().map(|s| s == "active")));
    Some(t)
}

/// What only a TV that is on can say.
fn picture(t: &mut Thing, volume: &Value, inputs: &Value, now: &Value) {
    let all = volume[0].as_array().map(Vec::as_slice).unwrap_or_default();
    if let Some(v) = all.iter().find(|v| v["target"] == "speaker").or(all.first()) {
        let range = json!([v["minVolume"], v["maxVolume"]]);
        t.says(Capability::number("volume", "%").writable().range(0., 100.), percent(&v["volume"], &range));
        t.says(Capability::bool("mute").writable(), json!(v["mute"].as_bool()));
        t.config.extend([("range".into(), range), ("target".into(), v["target"].clone())]);
    }
    let mut names = Map::new();
    for input in inputs[0].as_array().into_iter().flatten().take(50) {
        let Some(uri) = input["uri"].as_str() else { continue };
        // The owner's own name for it, unless two inputs share it.
        let name = [&input["label"], &input["title"]].into_iter().filter_map(Value::as_str).find(|n| !n.is_empty() && !names.contains_key(*n));
        if let Some(name) = name {
            names.insert(name.into(), json!(uri));
        }
    }
    if !names.is_empty() {
        let options: Vec<&str> = names.keys().map(String::as_str).collect();
        // With an app in front the TV does not say what is on.
        let source = names.iter().find(|(_, uri)| **uri == now[0]["uri"]).map_or("", |(name, _)| name);
        t.says(Capability::list("source", "enum", &options).writable(), source);
        t.config.insert("inputs".into(), Value::Object(names));
    }
}

/// The service, the method and what it is given.
fn order(config: &Value, cap: &str, value: &Value) -> Result<(&'static str, &'static str, Value)> {
    Ok(match cap {
        "on" => ("system", "setPowerStatus", json!({"status": value})),
        "volume" => ("audio", "setAudioVolume", json!({"volume": steps(value, &config["range"]).to_string(), "target": config["target"]})),
        "mute" => ("audio", "setAudioMute", json!({"status": value})),
        "source" => {
            let uri = value.as_str().and_then(|name| config["inputs"][name].as_str()).context("This input is gone. Choose another one.")?;
            ("avContent", "setPlayContent", json!({"uri": uri}))
        }
        _ => bail!(GONE),
    })
}

/// Wake-on-LAN: six times FF and sixteen times the MAC address.
fn wake_up(mac: &str) -> Option<Vec<u8>> {
    let mac = hex::decode(mac.replace([':', '-'], "")).ok().filter(|m| m.len() == 6)?;
    Some([vec![0xff; 6], mac.repeat(16)].concat())
}
async fn wake(mac: &str) -> Result<()> {
    let Some(packet) = wake_up(mac) else { return Ok(()) };
    let socket = UdpSocket::bind("0.0.0.0:0").await?;
    socket.set_broadcast(true)?;
    for _ in 0..3 {
        socket.send_to(&packet, "255.255.255.255:9").await?;
    }
    Ok(())
}

#[async_trait]
impl Maker for Bravia {
    fn about(&self) -> About {
        About { id: "bravia", name: "Sony BRAVIA", cloud: false, kind: "tv", needs: vec![host(), secret("psk", "Pre-shared key")], mdns: None }
    }
    /// Some sets speak only HTTPS, others only HTTP; the key goes unprotected only where there is no other way.
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        let mut trouble = None;
        for scheme in ["https", "http"] {
            let keys = Map::from_iter([("scheme".into(), json!(scheme))]);
            match call(http, &Link { keys: keys.clone(), ..link.clone() }, "system", "getSystemInformation", "1.0", Value::Null).await {
                Ok(_) => return Ok(Step::Done(keys)),
                Err(e) if e.to_string() == SIGN_IN => bail!(KEY),
                Err(e) => trouble = Some(e),
            }
        }
        Err(trouble.context(SILENT)?)
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let ask = |service, method, version| call(http, link, service, method, version, Value::Null);
        let power = ask("system", "getPowerStatus", "1.0").await?;
        let mut t = thing(&ask("system", "getSystemInformation", "1.0").await?, &power).context("The TV does not say who it is.")?;
        if t.state.get("on") == Some(&json!(true)) {
            let volume = lacking(ask("audio", "getVolumeInformation", "1.0").await)?;
            let inputs = lacking(ask("avContent", "getCurrentExternalInputsStatus", "1.1").await)?;
            let now = lacking(ask("avContent", "getPlayingContentInfo", "1.0").await)?;
            picture(&mut t, &volume, &inputs, &now);
        }
        Ok(vec![t])
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let (service, method, params) = order(&d.config, cap, value)?;
        let tell = || call(http, link, service, method, "1.0", params.clone());
        if (cap, value) != ("on", &json!(true)) {
            return tell().await.map(drop);
        }
        // Asleep it hears nothing but its own MAC address.
        let awake = async {
            loop {
                let _ = wake(d.config["mac"].as_str().unwrap_or_default()).await;
                match tell().await {
                    Err(e) if e.to_string() == SILENT => sleep(Duration::from_secs(1)).await,
                    done => return done,
                }
            }
        };
        timeout(Duration::from_secs(9), awake).await.ok().context(ASLEEP)?.map(drop)
    }
    fn silence(&self) -> Option<Map<String, Value>> {
        Some(Map::from_iter([("on".into(), json!(false))]))
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(10)
    }
    /// Simple IP control, if the owner has switched it on: frames of 24 bytes, `*SN` for a change.
    async fn listen(&self, _: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let mut socket = timeout(Duration::from_secs(3), TcpStream::connect((link.ip().await?, 20060))).await??;
        let mut frame = [0; 24];
        loop {
            // A TV that fell asleep does not say goodbye.
            timeout(Duration::from_secs(900), socket.read_exact(&mut frame)).await??;
            if frame.starts_with(b"*SN") {
                tx.send(Change::Look).await?;
            }
        }
    }
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        upnp::seek("urn:schemas-sony-com:service:ScalarWebAPI:1", found, |d| d.maker.contains("Sony")).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, http::HeaderMap, routing::post};

    /// Answers as in Sony's reference.
    fn answer(method: &str) -> Value {
        json!({"id": 1, "result": match method {
            "getPowerStatus" => json!([{"status": "active"}]),
            "getSystemInformation" => json!([{"product": "TV", "model": "FW-85BZ35P", "serial": "1000001", "macAddr": "12:34:56:78:9A:BC", "name": "BRAVIA", "cid": "0123"}]),
            "getVolumeInformation" => json!([[{"volume": 10, "minVolume": 0, "mute": false, "maxVolume": 100, "target": "headphone"}, {"volume": 20, "minVolume": 0, "mute": false, "maxVolume": 80, "target": "speaker"}]]),
            "getCurrentExternalInputsStatus" => json!([[
                {"icon": "meta:hdmi", "connection": true, "label": "", "title": "HDMI1", "uri": "extInput:hdmi?port=1", "status": "true"},
                {"icon": "meta:hdmi", "connection": true, "label": "Console", "title": "HDMI2", "uri": "extInput:hdmi?port=2", "status": "true"}]]),
            "getPlayingContentInfo" => json!([{"source": "extInput:hdmi", "title": "HDMI 2", "uri": "extInput:hdmi?port=2"}]),
            _ => json!([]),
        }})
    }

    #[tokio::test]
    async fn a_tv_lets_in_whoever_knows_the_key() {
        let app = Router::new().route(
            "/sony/{service}",
            post(|headers: HeaderMap, Json(body): Json<Value>| async move {
                Json(if headers["x-auth-psk"] == "1234" {
                    answer(body["method"].as_str().unwrap())
                } else {
                    json!({"error": [403, "Forbidden"], "id": 1})
                })
            }),
        );
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = server.local_addr().unwrap().to_string();
        tokio::spawn(async move { axum::serve(server, app).await });
        let http = at_home().unwrap();
        let mut link = Link { answers: Map::from_iter([("host".into(), json!(host)), ("psk".into(), json!("0000"))]), ..Default::default() };
        assert_eq!(Bravia.connect(&http, &link).await.err().unwrap().to_string(), KEY);
        link.answers.insert("psk".into(), json!("1234"));
        let Step::Done(keys) = Bravia.connect(&http, &link).await.unwrap() else { panic!() };
        assert_eq!(keys["scheme"], "http");
        link.keys = keys;

        let t = Bravia.list(&http, &link).await.unwrap().remove(0);
        assert_eq!((t.key.as_str(), t.name.as_str()), ("bravia:1000001", "BRAVIA FW-85BZ35P"));
        assert_eq!(Value::Object(t.state), json!({"on": true, "volume": 25.0, "mute": false, "source": "Console"}));
        let config = Value::Object(t.config);
        assert_eq!(order(&config, "volume", &json!(50)).unwrap(), ("audio", "setAudioVolume", json!({"volume": "40", "target": "speaker"})));
        assert_eq!(order(&config, "source", &json!("HDMI1")).unwrap().2, json!({"uri": "extInput:hdmi?port=1"}));
        assert!(order(&config, "source", &json!("HDMI9")).is_err());
    }

    #[test]
    fn asleep_or_in_an_app() {
        let info = answer("getSystemInformation")["result"].clone();
        let mut t = thing(&info, &json!([{"status": "standby"}])).unwrap();
        assert_eq!(Value::Object(t.state.clone()), json!({"on": false}));
        picture(&mut t, &Value::Null, &answer("getCurrentExternalInputsStatus")["result"], &Value::Null);
        assert_eq!(t.state["source"], "");
        let packet = wake_up("12:34:56:78:9A:BC").unwrap();
        assert!(packet.len() == 102 && packet.starts_with(&[0xff; 6]) && packet.ends_with(&[0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc]));
        assert!(wake_up("").is_none());
    }

    #[tokio::test]
    async fn orders_and_refusals_of_a_tv() {
        use crate::adapters::makers::tests::{added, maker, since};
        let (at, asked) =
            maker(|_, q| if q.contains("setAudioMute") { json!({"error": [40005, "Display Is Turned off"]}) } else { json!({"result": []}) }).await;
        let link = Link { answers: Map::from_iter([("host".into(), json!(at.trim_start_matches("http://")))]), ..Default::default() };
        let http = at_home().unwrap();
        // Without an address of its network card there is nobody to wake.
        let info = json!([{"cid": "0123", "macAddr": ""}]);
        let d = added(&thing(&info, &json!([{"status": "active"}])).unwrap());
        assert_eq!(d.name, "BRAVIA");
        for (v, sent) in [(false, "false"), (true, "true")] {
            Bravia.command(&http, &link, &d, "on", &json!(v)).await.unwrap();
            let body = format!(r#"POST /sony/system {{"id":1,"method":"setPowerStatus","params":[{{"status":{sent}}}],"version":"1.0"}}"#);
            assert_eq!(since(&asked), [body]);
        }
        assert_eq!(Bravia.command(&http, &link, &d, "mute", &json!(true)).await.unwrap_err().to_string(), "The TV refused (40005).");
        assert!(Bravia.command(&http, &link, &d, "dance", &json!(true)).await.is_err());
        assert_eq!(Bravia.list(&http, &link).await.err().unwrap().to_string(), "The TV does not say who it is.");
        assert_eq!(Bravia.silence().unwrap()["on"], false);
        let (at, _) = maker(|_, _| json!(["TV"])).await;
        let link = Link { answers: Map::from_iter([("host".into(), json!(at.trim_start_matches("http://")))]), ..Default::default() };
        assert!(Bravia.list(&http, &link).await.is_err(), "an answer that is a list says nothing");
    }
}
