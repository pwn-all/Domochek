//! Anova Precision Cookers and Precision Ovens over the maker's WebSocket: https://developer.anovaculinary.com/docs/devices/wifi
//! (authentication, sous-vide-commands, oven-commands; the name of the cookers' list and the 95 °C are from its example,
//! https://github.com/anova-culinary/developer-project-wifi, MIT). Anova does not document what appliances say of
//! themselves: how an A5 does is from the tests of Home Assistant's Anova integration (Apache-2.0), an oven is asked only
//! for the thermometer that the commands name. So nothing here claims that an oven is off.
use super::*;
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::{connect_async_with_config, tungstenite::Message};

const UNSURE: &str = "Anova did not confirm it. Look at the appliance before you try again.";

pub struct Anova {
    api: String,
    /// The appliances as they were last heard of, with what the owner chose for the next start.
    known: Mutex<HashMap<String, Thing>>,
    /// Links that are listening right now.
    up: Mutex<HashSet<String>>,
}
impl Default for Anova {
    fn default() -> Self {
        Self { api: "wss://devices.anovaculinary.io".into(), known: Mutex::default(), up: Mutex::default() }
    }
}

fn uuid() -> String {
    let mut b: [u8; 16] = rand::random();
    (b[6], b[8]) = (b[6] & 0x0f | 0x40, b[8] & 0x3f | 0x80);
    let h = hex::encode(b);
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

fn thing(v: &Value, oven: bool) -> Option<Thing> {
    let id = v["cookerId"].as_str().filter(|id| !id.is_empty() && id.len() <= 200)?;
    let name = v["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(if oven { "Anova Precision Oven" } else { "Anova Precision Cooker" });
    let mut t = Thing::new(id, name, if oven { "stove" } else { "appliance" });
    t.model = Some(if oven { "Anova Precision Oven" } else { "Anova Precision Cooker" }.into());
    let target = Capability::number("target_temperature", "°C").writable();
    t.can(if oven { target.range(25., 250.) } else { Capability { max: Some(95.), step: Some(0.5), ..target } });
    t.can(Capability::number("duration", "min").writable().range(1., 4320.));
    t.can(Capability::list("action", "action", &["start", "stop"]).writable());
    t.config = Map::from_iter([("type".into(), v["type"].clone()), ("oven".into(), json!(oven))]);
    Some(t)
}

/// The appliances that a message lists, if it is such a message.
fn listed(m: &Value) -> Option<(bool, Vec<Thing>)> {
    let oven = match m["command"].as_str()? {
        "EVENT_APC_WIFI_LIST" => false,
        "EVENT_APO_WIFI_LIST" => true,
        _ => return None,
    };
    Some((oven, m["payload"].as_array().into_iter().flatten().take(50).filter_map(|v| thing(v, oven)).collect()))
}

/// What an appliance says of itself; a form that is not known here says nothing.
fn hears(t: &mut Thing, state: &Value) {
    let n = Capability::number;
    t.says(n("water_temperature", "°C"), json!(celsius(&state["temperature-info"]["water-temperature"], "C")));
    t.says(n("oven_temperature", "°C"), json!(celsius(&state["nodes"]["temperatureBulbs"]["dry"]["current"]["celsius"], "C")));
    let status = match state["job"]["mode"].as_str().unwrap_or_default().to_lowercase().as_str() {
        "idle" => "idle",
        "cook" => "running",
        _ => return,
    };
    t.says(Capability::list("status", "enum", &["idle", "running"]), status);
    let left = state["job-status"]["cook-time-remaining"].as_f64().map(|s| (s / 60.).ceil());
    t.says(n("remaining", "min"), json!(if status == "idle" { Some(0.) } else { left }));
}

/// One message. A start always carries a time: without one it is refused here.
fn order(d: &Device, value: &Value, chosen: &Map<String, Value>) -> Result<Value> {
    let of = |k: &str| chosen.get(k).or_else(|| d.state.get(k)).and_then(Value::as_f64);
    let (oven, kind, id) = (d.config["oven"] == true, &d.config["type"], &d.key);
    if value != "start" {
        return Ok(match oven {
            true => json!({"command": "CMD_APO_STOP", "requestId": uuid(), "payload": {"id": id, "type": "CMD_APO_STOP"}}),
            false => json!({"command": "CMD_APC_STOP", "requestId": uuid(), "payload": {"cookerId": id, "type": kind}}),
        });
    }
    let (heat, time) = of("target_temperature").zip(of("duration")).context("Choose the temperature and the time first.")?;
    let sec = (time * 60.).round() as i64;
    if !oven {
        let payload = json!({"cookerId": id, "type": kind, "targetTemperature": heat, "unit": "C", "timer": sec});
        return Ok(json!({"command": "CMD_APC_START", "requestId": uuid(), "payload": payload}));
    }
    // The maker's own example of roasting: hot air from the rear, dry, everything else off.
    let heating = json!({"top": {"on": false}, "bottom": {"on": false}, "rear": {"on": true}});
    let bulbs = json!({"mode": "dry", "dry": {"setpoint": {"celsius": heat, "fahrenheit": (heat * 180. + 3200.).round() / 100.}}});
    let timer = json!({"initial": sec, "startType": "when-preheated"});
    let payload = if kind == "oven_v1" {
        let stage = |of: &str| {
            json!({"id": uuid(), "title": "", "description": "", "type": of, "userActionRequired": false, "temperatureBulbs": bulbs,
                "heatingElements": heating, "fan": {"speed": 100}, "vent": {"open": false}})
        };
        let mut cook = stage("cook");
        cook["timer"] = timer;
        json!({"cookId": uuid(), "stages": [stage("preheat"), cook]})
    } else {
        let doing = json!({"type": "cook", "fan": {"speed": 100}, "heatingElements": heating, "exhaustVent": {"state": "closed"}, "temperatureBulbs": bulbs, "timer": timer});
        let stage = json!({"id": uuid(), "do": doing, "exit": {"conditions": {"and": {"nodes.timer.mode": {"=": "completed"}}}}, "title": "", "description": "", "rackPosition": 3});
        json!({"stages": [stage], "cookId": uuid(), "cookerId": id, "cookableId": "", "title": "", "type": kind, "originSource": "api", "cookableType": "manual"})
    };
    Ok(json!({"command": "CMD_APO_START", "requestId": uuid(), "payload": {"id": id, "type": "CMD_APO_START", "payload": payload}}))
}

impl Anova {
    /// The address carries the token, so it stays out of every error.
    async fn socket(&self, link: &Link) -> Result<Socket> {
        let query = [("token", link.get("token")), ("supportedAccessories", "APC,APO")];
        let url = reqwest::Url::parse_with_params(&self.api, query)?;
        match timeout(Duration::from_secs(4), connect_async_with_config(url.as_str(), limits(), false)).await.ok().context(SILENT)? {
            Ok((ws, _)) => Ok(ws),
            Err(tokio_tungstenite::tungstenite::Error::Http(r)) if r.status().is_client_error() => bail!(SIGN_IN),
            Err(_) => bail!(SILENT),
        }
    }
}

/// The next message, or `None` when the socket is closed.
async fn next(ws: &mut Socket) -> Option<Value> {
    loop {
        match ws.next().await?.ok()? {
            Message::Text(text) => return Some(serde_json::from_str(&text).unwrap_or_default()),
            Message::Close(_) => return None,
            _ => {}
        }
    }
}

#[async_trait]
impl Maker for Anova {
    fn about(&self) -> About {
        let needs = vec![secret("token", "Personal access token")];
        About { id: "anova", name: "Anova", cloud: true, kind: "appliance", needs, mdns: None }
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        let mut ws = self.socket(link).await?;
        let (mut out, mut lists) = (vec![], 0);
        // It lists cookers and ovens apart, and nothing says whether an empty list is sent. Never the token's fault alone.
        let heard = timeout(Duration::from_secs(5), async {
            while lists < 2 {
                let Some(m) = next(&mut ws).await else { return lists > 0 };
                if let Some((_, some)) = listed(&m) {
                    lists += 1;
                    out.extend(some);
                }
            }
            true
        });
        let heard = heard.await;
        ensure!(heard.is_ok() || lists > 0, SILENT);
        ensure!(heard.unwrap_or(true), "Anova hung up. Check the token in the Anova Oven app.");
        Ok(out)
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        if self.up.lock().unwrap().contains(&link.id) {
            let known = self.known.lock().unwrap();
            return Ok(devices.iter().filter_map(|d| known.get(&d.key).cloned()).collect());
        }
        self.list(http, link).await
    }
    async fn command(&self, _: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let chosen = self.known.lock().unwrap().get(&d.key).map(|t| t.state.clone()).unwrap_or_default();
        if cap != "action" {
            // Nothing is sent before the start: the appliance has no place for it.
            let mut known = self.known.lock().unwrap();
            let again = || Thing {
                caps: d.capabilities.clone(),
                config: d.config.as_object().cloned().unwrap_or_default(),
                ..Thing::new(&d.key, &d.name, &d.kind)
            };
            known.entry(d.key.clone()).or_insert_with(again).state.insert(cap.into(), value.clone());
            return Ok(());
        }
        let order = order(d, value, &chosen)?;
        let mut ws = self.socket(link).await?;
        ws.send(Message::text(order.to_string())).await.ok().context(SILENT)?;
        // Sent once: a second start would begin the cooking anew.
        let answer = timeout(Duration::from_secs(5), async {
            while let Some(m) = next(&mut ws).await {
                if m["requestId"] == order["requestId"] {
                    return Some(m);
                }
            }
            None
        });
        let answer = answer.await.ok().flatten().context(UNSURE)?;
        ensure!(answer["payload"]["status"] == "ok", "Anova refused. Look at the appliance: it may be busy or not connected.");
        Ok(())
    }
    async fn listen(&self, _: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        struct Up<'a>(&'a Anova, &'a str);
        impl Drop for Up<'_> {
            fn drop(&mut self) {
                self.0.up.lock().unwrap().remove(self.1);
            }
        }
        let mut ws = self.socket(link).await?;
        let _up = Up(self, &link.id);
        // It hangs up after half an hour of silence, and is then called again.
        while let Some(m) = timeout(Duration::from_secs(1900), next(&mut ws)).await.ok().flatten() {
            if let Some((oven, some)) = listed(&m) {
                {
                    let mut known = self.known.lock().unwrap();
                    // What the list does not name any more is unplugged or gone. Another account has a list of its own.
                    let ours = |t: &Thing| t.config.get("oven") == Some(&json!(oven)) && t.config.get("link") == Some(&json!(link.id));
                    known.retain(|key, t| !ours(t) || some.iter().any(|s| s.key == *key));
                    for mut t in some {
                        t.config.insert("link".into(), json!(link.id));
                        let was = known.remove(&t.key).unwrap_or_else(|| t.clone());
                        known.insert(t.key.clone(), Thing { name: t.name, config: t.config, ..was });
                    }
                    self.up.lock().unwrap().insert(link.id.clone());
                }
                tx.send(Change::Look).await?;
                continue;
            }
            let news = (|| {
                let t = &mut *self.known.lock().unwrap();
                let t = t.get_mut(m["payload"]["cookerId"].as_str()?)?;
                let was = t.clone();
                hears(t, &m["payload"]["state"]);
                // Only an answer to a question brings new abilities.
                Some(if t.caps == was.caps { news(&was, t) } else { vec![Change::Look] })
            })();
            for change in news.unwrap_or_default() {
                tx.send(change).await?;
            }
        }
        Ok(())
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(600)
    }
}

#[cfg(test)]
mod tests {
    use super::{super::lifx::tests::added, *};
    use axum::{
        Router,
        extract::{Query, WebSocketUpgrade, ws},
        routing::get,
    };

    #[test]
    fn an_oven_is_started_with_a_time_or_not_at_all() {
        let of = |kind: &str| {
            let t = listed(&json!({"command": "EVENT_APO_WIFI_LIST", "payload": [{"cookerId": "o1", "name": "", "type": kind}, {"name": "?"}]}))
                .unwrap()
                .1
                .remove(0);
            added(&t)
        };
        let d = of("oven_v2");
        assert_eq!((d.kind.as_str(), d.key.as_str()), ("stove", "o1"));
        assert!(order(&d, &json!("start"), &Map::new()).is_err());
        let chosen = Map::from_iter([("target_temperature".into(), json!(180)), ("duration".into(), json!(30))]);
        let v2 = order(&d, &json!("start"), &chosen).unwrap();
        let doing = &v2["payload"]["payload"]["stages"][0]["do"];
        assert_eq!((&doing["timer"]["initial"], &doing["temperatureBulbs"]["dry"]["setpoint"]["fahrenheit"]), (&json!(1800), &json!(356.0)));
        let v1 = order(&of("oven_v1"), &json!("start"), &chosen).unwrap();
        let stages = v1["payload"]["payload"]["stages"].as_array().unwrap();
        assert!(stages[0]["type"] == "preheat" && stages[0].get("timer").is_none() && stages[1]["timer"]["initial"] == 1800);
        assert_eq!(order(&d, &json!("stop"), &chosen).unwrap()["payload"], json!({"id": "o1", "type": "CMD_APO_STOP"}));
        let id = uuid();
        assert!(id.len() == 36 && id.as_bytes()[14] == b'4');
    }

    #[tokio::test]
    async fn a_cooker_is_heard_and_started() {
        let app = Router::new().route(
            "/",
            get(|Query(q): Query<HashMap<String, String>>, up: WebSocketUpgrade| async move {
                up.on_upgrade(async move |mut s: ws::WebSocket| {
                    if q["token"] != "anova-1" {
                        return;
                    }
                    let list = json!({"command": "EVENT_APC_WIFI_LIST", "payload": [{"cookerId": "c1", "name": "Kitchen", "type": "a5"}]});
                    let state =
                        json!({"job": {"mode": "COOK"}, "job-status": {"cook-time-remaining": 90}, "temperature-info": {"water-temperature": 55.04}});
                    let state = json!({"command": "EVENT_APC_STATE", "payload": {"cookerId": "c1", "state": state}});
                    for m in [list, json!({"command": "EVENT_APO_WIFI_LIST", "payload": []}), state] {
                        s.send(ws::Message::text(m.to_string())).await.unwrap();
                    }
                    while let Some(Ok(ws::Message::Text(t))) = s.recv().await {
                        let m: Value = serde_json::from_str(&t).unwrap();
                        let right = m["payload"] == json!({"cookerId": "c1", "type": "a5", "targetTemperature": 60.5, "unit": "C", "timer": 5400});
                        let answer =
                            json!({"command": "RESPONSE", "requestId": m["requestId"], "payload": {"status": if right { "ok" } else { "error" }}});
                        s.send(ws::Message::text(answer.to_string())).await.unwrap();
                    }
                })
            }),
        );
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let maker = Arc::new(Anova { api: format!("ws://{}", server.local_addr().unwrap()), ..Default::default() });
        tokio::spawn(async move { axum::serve(server, app).await });
        let (http, link) = (Client::new(), super::super::lifx::tests::link("", &[("token", "anova-1")]));
        let d = added(&maker.list(&http, &link).await.unwrap()[0]);
        let (tx, mut rx) = tokio::sync::mpsc::channel(20);
        let (me, there) = (maker.clone(), link.clone());
        let task = tokio::spawn(async move { me.listen(&Client::new(), &there, tx).await });
        assert!(matches!(rx.recv().await, Some(Change::Look)));
        assert!(maker.command(&http, &link, &d, "action", &json!("start")).await.unwrap_err().to_string().starts_with("Choose the temperature"));
        for (cap, v) in [("target_temperature", 60.5), ("duration", 90.)] {
            maker.command(&http, &link, &d, cap, &json!(v)).await.unwrap();
        }
        let now = maker.read(&http, &link, std::slice::from_ref(&d)).await.unwrap().remove(0);
        assert_eq!(
            Value::Object(now.state),
            json!({"water_temperature": 55.0, "status": "running", "remaining": 2.0, "target_temperature": 60.5, "duration": 90.0})
        );
        maker.command(&http, &link, &d, "action", &json!("start")).await.unwrap();
        task.abort();
        let wrong = super::super::lifx::tests::link("", &[("token", "x")]);
        assert!(maker.list(&http, &wrong).await.unwrap_err().to_string().contains("Check the token"));
    }

    #[tokio::test]
    async fn a_cooker_that_nobody_listens_to_and_a_token_that_is_refused() {
        use super::super::tests::maker;
        let mut t = listed(&json!({"command": "EVENT_APC_WIFI_LIST", "payload": [{"cookerId": "c1", "type": "a5"}]})).unwrap().1.remove(0);
        let d = added(&t);
        hears(&mut t, &json!({"job": {"mode": "DANCE"}}));
        assert!(t.state.is_empty(), "a word that is not known here says nothing");
        hears(&mut t, &json!({"job": {"mode": "IDLE"}, "job-status": {"cook-time-remaining": 90}}));
        assert_eq!(Value::Object(t.state), json!({"status": "idle", "remaining": 0.0}));
        assert_eq!(order(&d, &json!("stop"), &Map::new()).unwrap()["payload"], json!({"cookerId": "c1", "type": "a5"}));

        let app = Router::new().route(
            "/",
            get(|up: WebSocketUpgrade| async move {
                up.on_upgrade(async move |mut s: ws::WebSocket| {
                    let ovens = json!({"command": "EVENT_APO_WIFI_LIST", "payload": [{"cookerId": "o1", "type": "oven_v2"}]}).to_string();
                    for m in [ws::Message::Ping(vec![1].into()), ws::Message::text("<html>"), ws::Message::text(ovens), ws::Message::Close(None)] {
                        s.send(m).await.unwrap();
                    }
                })
            }),
        );
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let anova = Anova { api: format!("ws://{}", server.local_addr().unwrap()), ..Default::default() };
        tokio::spawn(async move { axum::serve(server, app).await });
        let (http, link) = (Client::new(), super::super::lifx::tests::link("", &[("token", "anova-1")]));
        assert_eq!(anova.list(&http, &link).await.unwrap()[0].key, "o1", "one list is enough when it hangs up after it");
        anova.command(&http, &link, &d, "target_temperature", &json!(60)).await.unwrap();
        assert_eq!(anova.known.lock().unwrap()["c1"].state["target_temperature"], 60, "kept for the start");
        assert_eq!(anova.command(&http, &link, &d, "action", &json!("stop")).await.unwrap_err().to_string(), UNSURE);
        for (status, says) in [(401, SIGN_IN), (500, SILENT)] {
            let (at, _) = maker(move |_, _| json!(status)).await;
            let anova = Anova { api: at.replace("http", "ws"), ..Default::default() };
            assert_eq!(anova.list(&http, &link).await.unwrap_err().to_string(), says);
        }
    }
}
