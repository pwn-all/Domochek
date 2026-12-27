//! Atomberg fans, water purifiers and locks: https://developer.atomberg-iot.com/overview
//! The cloud answers 100 calls a day, but fans say what they do in the home network and take commands there for free.
use super::*;
use crate::adapters::mqtt::entities::num;
use std::net::{IpAddr, SocketAddr};
use tokio::net::UdpSocket;

pub struct Atomberg {
    pub api: String,
    /// Where the fans that were heard in the home network are, and when that was.
    fans: Mutex<HashMap<String, (IpAddr, i64)>>,
    /// What the hub calls them: the cloud may write an id in capitals, a fan does not.
    keys: Mutex<HashMap<String, String>>,
    /// When the cloud was asked last, and about how many devices.
    asked: Mutex<HashMap<String, (i64, usize)>>,
}
impl Default for Atomberg {
    fn default() -> Self {
        Self { api: "https://api.developer.atomberg-iot.com/v2".into(), fans: Mutex::default(), keys: Mutex::default(), asked: Mutex::default() }
    }
}

const LIGHTS: [(&str, &str); 3] = [("warm", "warm_light"), ("cool", "cold_light"), ("daylight", "daylight")];

fn light(word: &str) -> Value {
    json!(LIGHTS.iter().find(|(theirs, _)| *theirs == word).map(|(_, ours)| ours))
}
/// Six speeds as a percentage.
fn percent(speed: f64) -> f64 {
    (speed.clamp(0., 6.) * 100. / 6.).round()
}

/// A device and what the cloud says about it. `can` are the commands it accepts.
fn thing(id: &str, name: &str, of: &str, can: &[&str], s: &Value) -> Thing {
    let kind = match of {
        "fan" => "freshener",
        "lock" => "lock",
        _ => "appliance",
    };
    let mut t = Thing::new(id, name, kind);
    t.online = s["is_online"] != false;
    let mut put = |command: &str, cap: Capability, name: &str, value: Value| {
        let cap = Capability { writable: can.contains(&command), name: (!name.is_empty()).then(|| name.into()), ..cap };
        if cap.writable {
            t.can(cap.clone());
        }
        t.says(cap, value);
    };
    let n = Capability::number;
    if of == "fan" {
        put("power", Capability::bool("on"), "", json!(s["power"].as_bool()));
        put("speed", n("speed", "%").range(1., 100.), "", json!(num(&s["last_recorded_speed"]).map(percent)));
        put("sleep", Capability::bool("sleep"), "Sleep mode", json!(s["sleep_mode"].as_bool()));
        put("led", Capability::bool("light"), "Light", json!(s["led"].as_bool()));
        put("brightness", n("brightness", "%").range(10., 100.), "", json!(num(&s["last_recorded_brightness"])));
        let shades = Capability::list("light_mode", "enum", &LIGHTS.map(|(_, ours)| ours));
        put("light_mode", shades, "Light color", light(s["last_recorded_color"].as_str().unwrap_or_default()));
    }
    put("", n("battery", "%"), "", json!(num(&s["battery"])));
    put("", n("tds_in", "ppm"), "Dissolved solids before", json!(num(&s["input_tds"])));
    put("", n("tds_out", "ppm"), "Dissolved solids after", json!(num(&s["tank_tds"])));
    t.config = Map::from_iter([("type".into(), json!(of)), ("can".into(), json!(can))]);
    t
}

/// A packet of a fan: whose it is, and what it does if the packet says that.
fn heard(packet: &[u8]) -> Option<(String, Option<Map<String, Value>>)> {
    let text = std::str::from_utf8(packet).ok()?.trim();
    // The beacon of every second: twelve characters of the MAC and the series.
    if text.len() <= 16 {
        let id = text.get(..12)?.to_lowercase();
        return id.bytes().all(|b| b.is_ascii_hexdigit()).then_some((id, None));
    }
    let said: Value = serde_json::from_slice(&hex::decode(text).ok()?).ok()?;
    let v: u32 = said["state_string"].as_str()?.split(',').next()?.trim().parse().ok()?;
    let mut state = json!({"on": v & 0x10 != 0, "light": v & 0x20 != 0, "sleep": v & 0x80 != 0, "speed": percent(f64::from(v & 0x07))});
    // Only some have a lamp, the others leave these bits empty.
    if v & 0x7f00 != 0 {
        state["brightness"] = json!((v & 0x7f00) / 256);
    }
    match (v & 0x08 != 0, v & 0x8000 != 0) {
        (true, true) => state["light_mode"] = light("daylight"),
        (true, false) => state["light_mode"] = light("cool"),
        (false, true) => state["light_mode"] = light("warm"),
        _ => {}
    }
    Some((said["device_id"].as_str()?.to_lowercase(), state.as_object().cloned()))
}

/// The `command` for one change.
fn request(cap: &str, value: &Value) -> Result<Value> {
    Ok(match cap {
        "on" => json!({"power": value}),
        "sleep" => json!({"sleep": value}),
        "light" => json!({"led": value}),
        "speed" => json!({"power": true, "speed": (value.as_f64().unwrap_or(0.) * 0.06).round().clamp(1., 6.) as u8}),
        "brightness" => json!({"brightness": value.as_f64().unwrap_or(10.).round() as i64}),
        "light_mode" => json!({"light_mode": LIGHTS.iter().find(|(_, ours)| value == ours).context(GONE)?.0}),
        _ => bail!(GONE),
    })
}

impl Atomberg {
    fn says(&self, id: String, state: Map<String, Value>) -> Change {
        Change::Says { key: self.keys.lock().unwrap().get(&id).cloned().unwrap_or(id), state }
    }
    async fn get(&self, http: &Client, link: &Link, path: &str, token: &str) -> Result<Value> {
        self.send(http.get(format!("{}/{path}", self.api)).header("x-api-key", link.get("key")).bearer_auth(token)).await
    }
    async fn send(&self, request: RequestBuilder) -> Result<Value> {
        let mut answer = json(request).await.map_err(|e| match e.to_string().ends_with(": 503") {
            true => anyhow::anyhow!("The device is not connected."),
            false => e,
        })?;
        ensure!(answer["status"] == "Success", "Atomberg refused. Try again later.");
        Ok(answer["message"].take())
    }
    async fn states(&self, http: &Client, link: &Link) -> Result<HashMap<String, Value>> {
        let all = self.get(http, link, "get_device_state?device_id=all", link.get("access")).await?;
        let all = all["device_state"].as_array().into_iter().flatten().take(200);
        Ok(all.filter_map(|s| Some((s["device_id"].as_str()?.to_string(), s.clone()))).collect())
    }
}

#[async_trait]
impl Maker for Atomberg {
    fn about(&self) -> About {
        let needs = vec![secret("key", "API key"), secret("refresh", "Refresh token")];
        About { id: "atomberg", name: "Atomberg", cloud: true, kind: "freshener", needs, mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        self.asked.lock().unwrap().remove(&link.id);
        self.renew(http, link).await.map(Step::Done)
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        let v = self.get(http, link, "get_access_token", link.get("refresh")).await?;
        tokens(&json!({"access_token": v["access_token"], "expires_in": 86_400}))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = self.get(http, link, "get_list_of_devices", link.get("access")).await?;
        let states = self.states(http, link).await?;
        let one = |d: &Value| {
            let text = |k: &str| d[k].as_str().unwrap_or_default();
            let id = d["device_id"].as_str()?;
            let can: Vec<&str> = d["supported_commands"].as_array().into_iter().flatten().filter_map(|c| c["command"].as_str()).take(50).collect();
            let mut t = thing(id, text("name"), text("device_type"), &can, states.get(id).unwrap_or(&Value::Null));
            t.model = Some(format!("Atomberg {} {}", text("model"), text("series")).trim().into());
            (!t.caps.is_empty()).then_some(t)
        };
        Ok(all["devices_list"].as_array().into_iter().flatten().take(200).filter_map(one).collect())
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        self.keys.lock().unwrap().extend(devices.iter().map(|d| (d.key.to_lowercase(), d.key.clone())));
        let asked = self.asked.lock().unwrap().get(&link.id).copied();
        if asked.is_some_and(|(at, n)| now_ms() - at < 28 * 60_000 && n == devices.len()) {
            // Fans tell their changes themselves.
            return Ok(devices.iter().map(Thing::skipped).collect());
        }
        let states = self.states(http, link).await?;
        self.asked.lock().unwrap().insert(link.id.clone(), (now_ms(), devices.len()));
        let one = |d: &Device| {
            let can: Vec<&str> = d.config["can"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            Some(thing(&d.key, "", d.config["type"].as_str().unwrap_or_default(), &can, states.get(&d.key)?))
        };
        Ok(devices.iter().filter_map(one).collect())
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let command = request(cap, value)?;
        let near = self.fans.lock().unwrap().get(&d.key.to_lowercase()).filter(|(_, at)| now_ms() - at < 10_000).map(|(ip, _)| *ip);
        if let Some(ip) = near {
            let from = UdpSocket::bind("0.0.0.0:0").await?;
            from.send_to(command.to_string().as_bytes(), SocketAddr::new(ip, 5600)).await.ok().context(SILENT)?;
            return Ok(());
        }
        let body = json!({"device_id": d.key, "command": command});
        self.send(http.post(format!("{}/send_command", self.api)).header("x-api-key", link.get("key")).bearer_auth(link.get("access")).json(&body))
            .await?;
        // Worth one more question: what came of it.
        self.asked.lock().unwrap().remove(&link.id);
        Ok(())
    }
    /// shortcut: one account can listen, a second one hears its fans through the cloud only, share the socket if that happens
    async fn listen(&self, _: &Client, _: &Link, tx: Sender<Change>) -> Result<()> {
        let socket = UdpSocket::bind("0.0.0.0:5625").await?;
        let mut buffer = [0; 4096];
        loop {
            let (n, from) = socket.recv_from(&mut buffer).await?;
            let Some((key, state)) = heard(&buffer[..n]) else { continue };
            {
                let mut fans = self.fans.lock().unwrap();
                fans.retain(|_, (_, at)| now_ms() - *at < 10_000);
                // Somebody else speaks for a fan that is there.
                if fans.get(&key).is_some_and(|(ip, _)| *ip != from.ip()) {
                    continue;
                }
                if fans.len() < 200 {
                    fans.insert(key.clone(), (from.ip(), now_ms()));
                }
            }
            // Whoever only gives a sign of life is there, whatever the cloud thinks.
            tx.send(self.says(key, state.unwrap_or_default())).await?;
        }
    }
    /// 48 of the 100 calls a day, one more for the token; a command through the cloud takes two.
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(1800)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, http::HeaderMap, http::Uri, routing::any};

    #[test]
    fn packets_and_commands() {
        let packet = "7b226465766963655f6964223a22613037363465356165653938222c226d6573736167655f6964223a2241636d42696a6d6f6d666e424a62486341222c2273746174655f737472696e67223a2232302c312c422c352c35302e30302c302c302c52312c323830322c312c34353134322c302c302c302c302c302e30302c302e30302c302c302c302c454e44227d";
        let (id, state) = heard(packet.as_bytes()).unwrap();
        let state = Value::Object(state.unwrap());
        assert_eq!((id.as_str(), &state), ("a0764e5aee98", &json!({"on": true, "light": false, "sleep": false, "speed": 67.0})));
        let lamp = hex::encode(r#"{"device_id":"a0764e5aee98","state_string":"53308,1"}"#);
        let lamp = Value::Object(heard(lamp.as_bytes()).unwrap().1.unwrap());
        assert_eq!(lamp, json!({"on": true, "light": true, "sleep": false, "speed": 67.0, "brightness": 80, "light_mode": "daylight"}));
        assert_eq!(heard(b"A0764E5AEE98_R1"), Some(("a0764e5aee98".into(), None)));
        assert!([&b"hello"[..], b"\xff\xfe", b"7b7d", "сто раз по сто вентиляторов".as_bytes()].iter().all(|p| heard(p).is_none()));
        for speed in 1..=6u8 {
            assert_eq!(request("speed", &json!(percent(f64::from(speed)))).unwrap(), json!({"power": true, "speed": speed}));
        }
        assert_eq!(request("light_mode", &json!("cold_light")).unwrap(), json!({"light_mode": "cool"}));
    }

    #[tokio::test]
    async fn the_cloud_is_asked_rarely() {
        let calls = Arc::new(Mutex::new(vec![]));
        let seen = calls.clone();
        let app = Router::new().fallback(any(move |uri: Uri, headers: HeaderMap, body: String| async move {
            let (path, token) = (uri.to_string(), headers["authorization"].to_str().unwrap().to_string());
            seen.lock().unwrap().push(format!("{path} {body}").trim().to_string());
            assert!(headers["x-api-key"] == "K" && token == if path.contains("token") { "Bearer R" } else { "Bearer A" });
            Json(json!({"status": "Success", "message": match path.as_str() {
                "/get_access_token" => json!({"access_token": "A"}),
                "/get_list_of_devices" => json!({"devices_list": [
                    {"device_id": "6867258b9d78", "name": "Bedroom Fan", "series": "I1", "model": "Aris Starlight", "device_type": "fan",
                     "supported_commands": [{"command": "power", "accepts": "true or false"}, {"command": "speed", "accepts": "an integer from 1 to 6"}]},
                    {"device_id": "a0764ee4210c", "name": "Kitchen Purifier", "series": "W2", "device_type": "water_purifier", "supported_commands": [{"command": "mode"}]}
                ]}),
                "/get_device_state?device_id=all" => json!({"device_state": [
                    {"device_id": "6867258b9d78", "power": true, "last_recorded_speed": 4, "sleep_mode": false, "is_online": true, "last_recorded_brightness": 80, "last_recorded_color": "cool"},
                    {"device_id": "a0764ee4210c", "is_online": true, "mode": 4, "input_tds": 312, "tank_tds": 38}
                ]}),
                _ => json!("Command sent successfully"),
            }}))
        }));
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let maker = Atomberg { api: format!("http://{}", server.local_addr().unwrap()), ..Default::default() };
        tokio::spawn(async move { axum::serve(server, app).await });
        let http = Client::new();
        let answers = Map::from_iter([("key".into(), json!("K")), ("refresh".into(), json!("R"))]);
        let mut link = Link { id: "l".into(), answers, ..Default::default() };
        let Step::Done(keys) = maker.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys = keys;
        let all = maker.list(&http, &link).await.unwrap();
        let fan = json!({"on": true, "speed": 67.0, "sleep": false, "brightness": 80.0, "light_mode": "cold_light"});
        assert_eq!((Value::Object(all[0].state.clone()), all[0].caps[2].writable), (fan, false));
        assert_eq!(Value::Object(all[1].state.clone()), json!({"tds_in": 312.0, "tds_out": 38.0}));
        let d = json!({"id": "d", "name": "", "kind": "freshener", "adapter": "atomberg", "key": all[0].key, "config": all[0].config, "capabilities": [], "online": true});
        let d: Device = serde_json::from_value(d).unwrap();
        let devices = std::slice::from_ref(&d);
        calls.lock().unwrap().clear();
        assert_eq!(maker.read(&http, &link, devices).await.unwrap()[0].state["speed"], 67.0);
        assert!(maker.read(&http, &link, devices).await.unwrap()[0].caps.is_empty());
        maker.command(&http, &link, &d, "speed", &json!(50)).await.unwrap();
        maker.read(&http, &link, devices).await.unwrap();
        // One that the cloud writes in capitals is found by what it says at home.
        let big = Device { key: "A0764E5AEE98".into(), ..d.clone() };
        maker.read(&http, &link, &[big, d.clone()]).await.unwrap();
        for (id, key) in [("a0764e5aee98", "A0764E5AEE98"), ("6867258b9d78", "6867258b9d78")] {
            assert!(matches!(maker.says(id.into(), Map::new()), Change::Says { key: k, .. } if k == key));
        }
        let state = "/get_device_state?device_id=all";
        let sent = r#"/send_command {"command":{"power":true,"speed":3},"device_id":"6867258b9d78"}"#;
        assert_eq!(calls.lock().unwrap()[..], [state, sent, state, state]);
    }

    #[tokio::test]
    async fn every_order_goes_the_shortest_way() {
        use super::super::tests::{added, maker, since, state};
        for (cap, v, sent) in [
            ("on", json!(true), json!({"power": true})),
            ("sleep", json!(false), json!({"sleep": false})),
            ("light", json!(true), json!({"led": true})),
            ("brightness", json!(40.4), json!({"brightness": 40})),
            ("speed", json!(0), json!({"power": true, "speed": 1})),
        ] {
            assert_eq!(request(cap, &v).unwrap(), sent);
        }
        assert!(request("dance", &json!(1)).is_err() && request("light_mode", &json!("pink")).is_err());
        for (bits, shade) in [(0x0008, "cold_light"), (0x8000, "warm_light")] {
            let packet = hex::encode(json!({"device_id": "A0764E5AEE98", "state_string": format!("{},1", 0x3210 | bits)}).to_string());
            assert_eq!(heard(packet.as_bytes()).unwrap().1.unwrap()["light_mode"], shade);
        }
        let lock = thing("l", "Door", "lock", &[], &json!({"is_online": false, "battery": 80}));
        assert_eq!((lock.kind.as_str(), lock.online, state(&lock)), ("lock", false, json!({"battery": 80.0})));

        let (at, asked) = maker(|_, q| {
            if q.contains("true") {
                json!(503)
            } else if q.contains("sleep") {
                json!(500)
            } else {
                json!({"status": "Error"})
            }
        })
        .await;
        let atomberg = Atomberg { api: at, ..Default::default() };
        let (http, link) = (Client::new(), super::super::lifx::tests::link("", &[("key", "K"), ("access", "A")]));
        let fan = added(&thing("A0764E5AEE98", "Fan", "fan", &["power"], &json!({})));
        for (cap, v, says) in [
            ("on", json!(true), "The device is not connected."),
            ("on", json!(false), "Atomberg refused. Try again later."),
            ("sleep", json!(false), "The answer was an error: 500"),
        ] {
            assert_eq!(atomberg.command(&http, &link, &fan, cap, &v).await.unwrap_err().to_string(), says);
        }
        // A fan that was heard a moment ago is told directly, and the cloud is left alone.
        since(&asked);
        atomberg.fans.lock().unwrap().insert("a0764e5aee98".into(), ("127.0.0.1".parse().unwrap(), now_ms()));
        atomberg.command(&http, &link, &fan, "on", &json!(false)).await.unwrap();
        assert!(since(&asked).is_empty());
    }
}
