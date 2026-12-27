//! Tibber: the price of electricity now, and what a Pulse or a Watty measures: https://developer.tibber.com/docs
//! Its rules: 100 requests in 5 minutes, two WebSockets, prices once a day and not at the same moment as everybody else, a
//! User-Agent that names the program. Where `connection_init` wants the token is known from evcc (MIT).
//! Signs: `power` is what comes from the grid and `powerProduction` what goes there, both positive; `lastMeter…` are the
//! registers of the meter. `accumulated…` starts again at midnight and is not used, consumption by the hour comes too late.
use super::*;
use crate::adapters::mqtt::entities::num;
use chrono::DateTime;
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest, http::HeaderValue};

type Dated<T> = Mutex<HashMap<String, (i64, T)>>;

pub struct Tibber {
    api: String,
    /// Homes with their prices, and when to ask for the next ones.
    known: Dated<Value>,
    /// The last measurement of each home and when it came.
    heard: Dated<Map<String, Value>>,
    /// The registers as the hub was last told them, and when.
    told: Dated<Value>,
}
impl Default for Tibber {
    fn default() -> Self {
        Self { api: "https://api.tibber.com/v1-beta/gql".into(), known: Mutex::default(), heard: Mutex::default(), told: Mutex::default() }
    }
}

const AGENT: &str = concat!("Domochek/", env!("CARGO_PKG_VERSION"), " tokio-tungstenite/0.30");
const HOMES: &str = "{viewer{homes{id appNickname address{address1} features{realTimeConsumptionEnabled} currentSubscription{\
    priceInfo(resolution:QUARTER_HOURLY){today{total startsAt currency} tomorrow{total startsAt currency}}}}}}";
const LIVE: &str = "{viewer{websocketSubscriptionUrl homes{id features{realTimeConsumptionEnabled}}}}";
const MINUTE: i64 = 60_000;

fn homes(said: &Value) -> impl Iterator<Item = (&str, &Value)> {
    // It goes into a query.
    said["viewer"]["homes"].as_array().into_iter().flatten().take(10).filter_map(|h| Some((h["id"].as_str().filter(|id| plain(id))?, h)))
}
fn live(home: &Value) -> bool {
    home["features"]["realTimeConsumptionEnabled"] == true
}

/// Each price of a home with the time it begins at.
fn prices(home: &Value) -> impl Iterator<Item = (i64, &Value)> {
    let days = &home["currentSubscription"]["priceInfo"];
    let all = [&days["today"], &days["tomorrow"]].into_iter().filter_map(Value::as_array).flatten();
    all.filter_map(|p| Some((DateTime::parse_from_rfc3339(p["startsAt"].as_str()?).ok()?.timestamp_millis(), p)))
}
fn price(home: &Value, now: i64) -> Option<(f64, &str)> {
    let (_, p) = prices(home).filter(|(at, _)| (now - 60 * MINUTE + 1..=now).contains(at)).max_by_key(|p| p.0)?;
    Some((num(&p["total"])?, p["currency"].as_str().filter(|c| c.len() == 3)?))
}

fn measured(v: &Value) -> Map<String, Value> {
    let total = |field: &str| num(&v[field]).filter(|kwh| *kwh > 0.);
    let watts = num(&v["power"]).map(|from| from - num(&v["powerProduction"]).unwrap_or(0.));
    let all = [("power", watts), ("energy", total("lastMeterConsumption")), ("energy_export", total("lastMeterProduction"))];
    all.into_iter().filter_map(|(k, v)| Some((k.into(), json!(v?)))).collect()
}

impl Tibber {
    async fn ask(&self, http: &Client, link: &Link, query: &str) -> Result<Value> {
        let request = http.post(&self.api).bearer_auth(link.get("token")).header("User-Agent", AGENT).json(&json!({"query": query}));
        let (status, body) = answer(request).await?;
        let mut said: Value = serde_json::from_slice(&body).unwrap_or_default();
        match said["errors"][0]["extensions"]["code"].as_str() {
            Some("UNAUTHENTICATED") => bail!(SIGN_IN),
            Some("RATE_LIMITED" | "TOO_MANY_REQUESTS") => bail!(BUSY),
            _ => good(status, body)?,
        };
        ensure!(said["data"]["viewer"].is_object(), "The answer makes no sense. Is this the right address?");
        Ok(said["data"].take())
    }
    async fn known(&self, http: &Client, link: &Link) -> Result<Value> {
        let now = now_ms();
        let old = self.known.lock().unwrap().get(link.get("token")).filter(|k| now < k.0).map(|k| k.1.clone());
        if let Some(old) = old {
            return Ok(old);
        }
        let said = self.ask(http, link, HOMES).await?;
        // Tomorrow is known in the afternoon: one question late in the evening is enough, each hub at a time of its own.
        let last = homes(&said).filter_map(|(_, h)| prices(h).map(|p| p.0).max()).min();
        let next = last.map_or(now + 720 * MINUTE, |at| at - rand::random_range(20..150) * MINUTE).max(now + 60 * MINUTE);
        self.known.lock().unwrap().insert(link.get("token").into(), (next, said.clone()));
        Ok(said)
    }
    /// Many meters move their registers only at the full hour. Said again in between, one would claim that nothing was used since, and
    /// the whole hour would count for the next one. After more than an hour it is true.
    fn news(&self, id: &str, state: &mut Map<String, Value>, now: i64) {
        let mut told = self.told.lock().unwrap();
        for cap in ["energy", "energy_export"] {
            let (Some(kwh), key) = (state.get(cap).cloned(), format!("{id}:{cap}")) else { continue };
            if told.get(&key).is_some_and(|(at, was)| *was == kwh && now - at < 62 * MINUTE) {
                state.remove(cap);
            } else {
                told.insert(key, (now, kwh));
            }
        }
    }
    fn things(&self, said: &Value, now: i64) -> Vec<Thing> {
        let mut out = vec![];
        for (id, home) in homes(said) {
            let name = [&home["appNickname"], &home["address"]["address1"]].into_iter().filter_map(Value::as_str).find(|n| !n.is_empty());
            let name = name.unwrap_or("Tibber");
            if live(home) {
                let mut t = Thing::new(format!("{id}:meter"), format!("{name} meter"), "meter");
                t.can(Capability::number("power", "W"));
                let heard = self.heard.lock().unwrap().get(id).cloned().unwrap_or_default();
                for (cap, unit) in [("power", "W"), ("energy", "kWh"), ("energy_export", "kWh")] {
                    t.says(Capability::number(cap, unit), heard.1.get(cap).cloned().unwrap_or_default());
                }
                t.online = now - heard.0 < 10 * MINUTE;
                out.push(t);
            }
            if let Some((total, currency)) = price(home, now) {
                let mut t = Thing::new(format!("{id}:price"), format!("{name} price"), "other");
                t.says(Capability { name: Some("Price now".into()), ..Capability::number("price", &format!("{currency}/kWh")) }, total);
                out.push(t);
            }
        }
        out
    }
}

#[async_trait]
impl Maker for Tibber {
    fn about(&self) -> About {
        About { id: "tibber", name: "Tibber", cloud: true, kind: "meter", needs: vec![secret("token", "Access token")], mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let mut out = self.things(&self.known(http, link).await?, now_ms());
        // Nobody listens yet when it is found.
        out.iter_mut().for_each(|t| t.online = true);
        Ok(out)
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let mut all = self.things(&self.known(http, link).await?, now_ms());
        for t in &mut all {
            // The registers come with the messages.
            if let Some(d) = devices.iter().find(|d| d.key == t.key) {
                t.state.retain(|cap, _| !cap.starts_with("energy") || !d.state.contains_key(cap));
            }
        }
        Ok(all)
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!(GONE)
    }
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        // They want both asked again before every connection.
        let said = self.ask(http, link, LIVE).await?;
        let ids: Vec<&str> = homes(&said).filter(|(_, h)| live(h)).map(|(id, _)| id).collect();
        if ids.is_empty() {
            sleep(Duration::from_secs(6 * 3600)).await;
            return Ok(());
        }
        let url = said["viewer"]["websocketSubscriptionUrl"].as_str().unwrap_or_default();
        let test = self.api.starts_with("http://");
        let mut request = theirs(url, &self.api, &["tibber.com"])?.into_client_request().ok().context(SILENT)?;
        request.headers_mut().insert("User-Agent", HeaderValue::from_static(AGENT));
        request.headers_mut().insert("Sec-WebSocket-Protocol", HeaderValue::from_static("graphql-transport-ws"));
        if !test {
            sleep(Duration::from_millis(rand::random_range(0..10_000))).await;
        }
        let mut ws = cloud_socket(request).await?;
        let say = |v: Value| Message::text(v.to_string());
        ws.send(say(json!({"type": "connection_init", "payload": {"token": link.get("token")}}))).await?;
        let mut last = now_ms();
        loop {
            // A connection that says nothing for minutes is dead even if it answers.
            let left = Duration::from_millis((last + 5 * MINUTE - now_ms()).max(0) as u64);
            let message = timeout(left, ws.next()).await.context(SILENT)?.context(SILENT)??;
            let Message::Text(text) = message else { continue };
            let Ok(said) = serde_json::from_str::<Value>(&text) else { continue };
            match said["type"].as_str().unwrap_or_default() {
                "connection_ack" => {
                    for id in &ids {
                        let query = format!(
                            "subscription{{liveMeasurement(homeId:\"{id}\"){{power powerProduction lastMeterConsumption lastMeterProduction}}}}"
                        );
                        ws.send(say(json!({"id": id, "type": "subscribe", "payload": {"query": query}}))).await?;
                    }
                }
                "ping" => ws.send(say(json!({"type": "pong"}))).await?,
                "next" => {
                    let (Some(id), mut state) = (said["id"].as_str(), measured(&said["payload"]["data"]["liveMeasurement"])) else { continue };
                    if state.is_empty() || !ids.contains(&id) {
                        continue;
                    }
                    last = now_ms();
                    {
                        let mut heard = self.heard.lock().unwrap();
                        let one = heard.entry(id.into()).or_default();
                        one.0 = last;
                        one.1.extend(state.clone());
                    }
                    self.news(id, &mut state, last);
                    tx.send(Change::Says { key: format!("{id}:meter"), state }).await?;
                }
                "error" | "complete" => bail!(SILENT),
                _ => {}
            }
        }
    }
    /// Only looks which quarter of an hour it is.
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(60)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::served;
    use super::*;
    use axum::{
        Json, Router,
        extract::ws::{Message as Said, WebSocketUpgrade},
        http::HeaderMap,
        routing::{any, post},
    };

    #[test]
    fn the_price_of_this_quarter_of_an_hour() {
        let at = |time: &str, total: f64| json!({"total": total, "startsAt": format!("2026-12-24T{time}:00.000+01:00"), "currency": "EUR"});
        let days = json!({"today": [at("10:00", 0.31), at("10:15", 0.29)], "tomorrow": []});
        let said = json!({"viewer": {"homes": [{"id": "h1", "appNickname": "Cabin", "features": {"realTimeConsumptionEnabled": false},
            "currentSubscription": {"priceInfo": days}}, {"id": "a\"b"}, 5]}});
        let now = |time: &str| DateTime::parse_from_rfc3339(&format!("2026-12-24T{time}:00+01:00")).unwrap().timestamp_millis();
        let tibber = Tibber::default();
        let list = tibber.things(&said, now("10:20"));
        assert_eq!((list.len(), list[0].key.as_str(), &list[0].state["price"]), (1, "h1:price", &json!(0.29)));
        assert_eq!((list[0].name.as_str(), list[0].caps[0].unit.as_deref()), ("Cabin price", Some("EUR/kWh")));
        assert_eq!(tibber.things(&said, now("10:14"))[0].state["price"], 0.31);
        assert!(tibber.things(&said, now("11:15")).is_empty() && tibber.things(&Value::Null, 0).is_empty());
        let v = json!({"power": 0, "powerProduction": 1500.0, "lastMeterConsumption": 100.5, "lastMeterProduction": null});
        assert_eq!(Value::Object(measured(&v)), json!({"power": -1500.0, "energy": 100.5}));
    }

    #[tokio::test]
    async fn a_pulse_is_heard_over_the_socket() {
        let ws = any(|ws: WebSocketUpgrade| async move {
            ws.protocols(["graphql-transport-ws"]).on_upgrade(|mut s| async move {
                let hear = async |s: &mut axum::extract::ws::WebSocket| {
                    let Some(Ok(Said::Text(t))) = s.recv().await else { panic!() };
                    serde_json::from_str::<Value>(&t).unwrap()
                };
                assert_eq!(s.protocol().unwrap(), "graphql-transport-ws");
                assert_eq!(hear(&mut s).await, json!({"type": "connection_init", "payload": {"token": "t0ken"}}));
                for v in [json!({"type": "connection_ack"}), json!({"type": "ping"})] {
                    s.send(Said::text(v.to_string())).await.unwrap();
                }
                let asked = hear(&mut s).await;
                assert_eq!((&asked["type"], &asked["id"]), (&json!("subscribe"), &json!("h1")));
                assert_eq!(hear(&mut s).await, json!({"type": "pong"}));
                let next = json!({"type": "next", "id": "h1", "payload": {"data": {"liveMeasurement": {"power": 420, "lastMeterConsumption": 7}}}});
                s.send(Said::text(next.to_string())).await.unwrap();
                s.send(Said::text(json!({"type": "complete", "id": "h1"}).to_string())).await.unwrap();
            })
        });
        let at = served(Router::new().route("/ws", ws)).await.replace("http", "ws");
        let gql = post(move |h: HeaderMap| async move {
            assert!(h["user-agent"].to_str().unwrap().starts_with("Domochek/"));
            if h["authorization"] != "Bearer t0ken" {
                return Json(json!({"errors": [{"message": "x", "extensions": {"code": "UNAUTHENTICATED"}}], "data": null}));
            }
            let home = json!({"id": "h1", "features": {"realTimeConsumptionEnabled": true}});
            Json(json!({"data": {"viewer": {"websocketSubscriptionUrl": format!("{at}/ws"), "homes": [home]}}}))
        });
        let (tibber, http) = (Tibber { api: format!("{}/gql", served(Router::new().route("/gql", gql)).await), ..Default::default() }, Client::new());
        let mut link = Link { answers: Map::from_iter([("token".into(), json!("t0ken"))]), ..Default::default() };
        assert!(tibber.list(&http, &link).await.unwrap()[0].online && !tibber.read(&http, &link, &[]).await.unwrap()[0].online);
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        assert!(tibber.listen(&http, &link, tx).await.is_err());
        let Some(Change::Says { key, state }) = rx.recv().await else { panic!() };
        assert_eq!((key.as_str(), Value::Object(state)), ("h1:meter", json!({"power": 420.0, "energy": 7.0})));
        let t = tibber.read(&http, &link, &[]).await.unwrap().remove(0);
        assert!(t.online && t.state["energy"] == 7.0 && t.caps.len() == 2);
        // The same register once more is no news, unless an hour has gone by.
        let d = json!({"id": "m", "key": "h1:meter", "name": "", "kind": "meter", "adapter": "tibber", "capabilities": [], "state": {"energy": 7}});
        let again = tibber.read(&http, &link, &[serde_json::from_value(d).unwrap()]).await.unwrap().remove(0);
        assert!(again.state["power"] == 420.0 && !again.state.contains_key("energy") && again.caps.len() == 2);
        let news = |kwh: f64, minutes: i64| {
            let mut state = Map::from_iter([("energy".into(), json!(kwh))]);
            tibber.news("h2", &mut state, minutes * MINUTE);
            !state.is_empty()
        };
        assert_eq!([news(7., 0), news(7., 1), news(8., 60), news(8., 61), news(8., 123)], [true, false, true, false, true]);
        link.answers["token"] = json!("other");
        assert_eq!(tibber.ask(&http, &link, LIVE).await.unwrap_err().to_string(), SIGN_IN);
    }
}
