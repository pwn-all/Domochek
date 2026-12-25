//! OCPP 1.6J, spoken by almost every wallbox: https://openchargealliance.org/protocols/open-charge-point-protocol/
//! The charger calls the hub (`/ocpp/<its id>` in `api.rs`) and stays connected; the hub answers and gives orders.
use super::*;
use axum::{
    extract::ws::{Message, WebSocket},
    http::{HeaderMap, header},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::{Instant, interval},
};

/// Sockets on one charger.
const MOST: u64 = 8;
const ENERGY: &str = "Energy.Active.Import.Register";

/// An order for the charger, and where its answer goes.
type Order = (&'static str, Value, oneshot::Sender<Result<Value>>);

#[derive(Default)]
pub struct Ocpp {
    /// By link.
    chargers: Mutex<HashMap<String, Charger>>,
    changed: watch::Sender<()>,
}

#[derive(Default)]
struct Charger {
    /// Closed as soon as the charger hangs up.
    orders: Option<Sender<Order>>,
    model: Option<String>,
    connectors: BTreeMap<u64, Connector>,
}
#[derive(Default)]
struct Connector {
    status: String,
    transaction: Option<i64>,
    power: Option<f64>,
    energy: Option<f64>,
    limit: Option<f64>,
}

impl Charger {
    fn connected(&self) -> Option<&Sender<Order>> {
        self.orders.as_ref().filter(|o| !o.is_closed())
    }
    /// Number 0 is the charger as a whole.
    fn connector(&mut self, n: &Value) -> Option<&mut Connector> {
        n.as_u64().filter(|n| (1..=MOST).contains(n)).map(|n| self.connectors.entry(n).or_default())
    }
}

fn things(id: &str, c: &mut Charger) -> Vec<Thing> {
    // There from the beginning, so that it can be added before it has called for the first time.
    c.connectors.entry(1).or_default();
    let online = c.connected().is_some();
    let name = c.model.clone().unwrap_or_else(|| format!("EV charger {id}"));
    let thing = |(n, k): (&u64, &Connector)| {
        let (key, name) = if *n == 1 { (id.into(), name.clone()) } else { (format!("{id}:{n}"), format!("{name} {n}")) };
        let mut t = Thing::new(key, name, "ev_charger");
        (t.online, t.model) = (online, c.model.clone());
        t.config.insert("connector".into(), json!(n));
        let status = match k.status.as_str() {
            "Available" | "Reserved" | "Unavailable" => json!("idle"),
            "Preparing" | "Finishing" => json!("ready"),
            "Charging" => json!("charging"),
            "SuspendedEV" | "SuspendedEVSE" => json!("paused"),
            "Faulted" => json!("error"),
            _ => Value::Null,
        };
        // The values of the last minute may follow the end of a session and name it once more.
        let on = k.transaction.is_some() && k.status != "Finishing";
        t.says(Capability::bool("on").writable(), on);
        t.says(Capability::list("status", "enum", &["idle", "ready", "charging", "paused", "error"]), status);
        t.says(Capability::number("power", "W"), json!(k.power));
        t.says(Capability::number("energy", "kWh"), json!(k.energy));
        // shortcut: 32 A is the most a home wallbox gives and it keeps its own limit anyway, ask for it when a bigger one is met
        let amps =
            Capability { name: Some("Current limit".into()), step: Some(1.), ..Capability::number("current_limit", "A") }.writable().range(6., 32.);
        t.can(amps.clone());
        t.says(amps, json!(k.limit));
        t
    };
    c.connectors.iter().map(thing).collect()
}

/// The latest value of a measurand in its base unit; without a total its phases are added up.
fn sampled(p: &Value, measurand: &str) -> Option<f64> {
    p["meterValue"].as_array()?.iter().rev().find_map(|m| {
        let of = |s: &Value| {
            // Without a name it is the energy counter.
            let v = s["value"].as_str()?.trim().parse::<f64>().ok().filter(|v| v.is_finite())?;
            let kilo = s["unit"].as_str().is_some_and(|u| u.starts_with('k'));
            (s["measurand"].as_str().unwrap_or(ENERGY) == measurand).then_some((s["phase"].is_string(), if kilo { v * 1000. } else { v }))
        };
        let list: Vec<(bool, f64)> = m["sampledValue"].as_array()?.iter().filter_map(of).collect();
        let total = list.iter().find(|(phase, _)| !phase).map(|(_, v)| *v);
        total.or((!list.is_empty()).then(|| list.iter().map(|(_, v)| v).sum()))
    })
}

/// What the hub answers to a call, or the code of the error.
fn answer(c: &mut Charger, action: &str, p: &Value) -> Result<Value, &'static str> {
    let now = || chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    // shortcut: every card may charge, keep a list of cards when strangers can reach the charger
    let accepted = json!({"status": "Accepted"});
    let kwh = |wh: &Value| wh.as_f64().map(|v| v / 1000.);
    Ok(match action {
        "BootNotification" => {
            let words: Vec<&str> = ["chargePointVendor", "chargePointModel"].iter().filter_map(|k| p[*k].as_str()).collect();
            c.model = Some(words.join(" ").trim().chars().take(60).collect()).filter(|m: &String| !m.is_empty());
            json!({"status": "Accepted", "currentTime": now(), "interval": 300})
        }
        "Heartbeat" => json!({"currentTime": now()}),
        "Authorize" => json!({"idTagInfo": accepted}),
        "StatusNotification" => {
            if let (Some(k), Some(status)) = (c.connector(&p["connectorId"]), p["status"].as_str()) {
                k.status = status.into();
                if status != "Charging" {
                    // The meter falls silent when the car is full.
                    k.power = k.power.map(|_| 0.);
                }
                if status == "Available" {
                    k.transaction = None;
                }
            }
            json!({})
        }
        "StartTransaction" => {
            let id = rand::random_range(1..=i32::MAX);
            if let Some(k) = c.connector(&p["connectorId"]) {
                k.transaction = Some(id.into());
                k.energy = kwh(&p["meterStart"]).or(k.energy);
            }
            json!({"idTagInfo": accepted, "transactionId": id})
        }
        "StopTransaction" => {
            if let Some(k) = c.connectors.values_mut().find(|k| k.transaction.is_some() && k.transaction == p["transactionId"].as_i64()) {
                (k.transaction, k.power) = (None, k.power.map(|_| 0.));
                k.energy = kwh(&p["meterStop"]).or(k.energy);
            }
            json!({"idTagInfo": accepted})
        }
        "MeterValues" => {
            // The main meter of a charger with one cable is that of the cable.
            let whole = p["connectorId"] == 0 && c.connectors.len() < 2;
            let n = if whole { json!(1) } else { p["connectorId"].clone() };
            if let Some(k) = c.connector(&n) {
                k.power = sampled(p, "Power.Active.Import").or(k.power);
                k.energy = sampled(p, ENERGY).map(|wh| wh / 1000.).or(k.energy);
                // After a restart of the hub this is how it learns about a session that goes on.
                k.transaction = p["transactionId"].as_i64().filter(|id| *id > 0).or(k.transaction);
            }
            json!({})
        }
        "DataTransfer" => json!({"status": "UnknownVendorId"}),
        _ => return Err("NotImplemented"),
    })
}

/// The order that does it.
fn order(k: &Connector, n: u64, cap: &str, value: &Value) -> Result<(&'static str, Value)> {
    Ok(match cap {
        "on" if value == true => ("RemoteStartTransaction", json!({"connectorId": n, "idTag": "hub"})),
        "on" => {
            let id = k.transaction.context("The charger has not said yet what it is charging. Try again in a minute.")?;
            ("RemoteStopTransaction", json!({"transactionId": id}))
        }
        "current_limit" => {
            let schedule = json!({"chargingRateUnit": "A", "chargingSchedulePeriod": [{"startPeriod": 0, "limit": value}]});
            let profile = json!({"chargingProfileId": 1, "stackLevel": 0, "chargingProfilePurpose": "TxDefaultProfile",
                "chargingProfileKind": "Absolute", "chargingSchedule": schedule});
            ("SetChargingProfile", json!({"connectorId": n, "csChargingProfiles": profile}))
        }
        _ => bail!(GONE),
    })
}

impl Ocpp {
    fn with<T>(&self, link: &Link, f: impl FnOnce(&mut Charger) -> T) -> T {
        f(self.chargers.lock().unwrap().entry(link.id.clone()).or_default())
    }

    async fn call(&self, link: &Link, action: &'static str, payload: Value) -> Result<Value> {
        let orders = self.with(link, |c| c.connected().cloned()).context("The charger is not connected to the hub.")?;
        let (tx, rx) = oneshot::channel();
        let said = async {
            orders.send((action, payload, tx)).await.ok().context(SILENT)?;
            rx.await.ok().context(SILENT)?
        };
        // The hub itself waits ten seconds for a command.
        timeout(Duration::from_secs(8), said).await.ok().context(SILENT)?
    }

    /// Answers the charger and passes on orders, one at a time as the standard wants, until one side hangs up.
    async fn talk(&self, link: &Link, socket: &mut WebSocket, mut orders: mpsc::Receiver<Order>, spoke: &Notify) -> Result<()> {
        let mut asked: Option<(String, oneshot::Sender<Result<Value>>)> = None;
        let (mut ping, mut heard) = (interval(Duration::from_secs(30)), Instant::now());
        loop {
            tokio::select! {
                message = socket.recv() => {
                    let message = message.context(SILENT)??;
                    heard = Instant::now();
                    let Message::Text(text) = message else { continue };
                    let Ok(frame) = serde_json::from_str::<Value>(&text) else { continue };
                    let Some(id) = frame[1].as_str().map(String::from) else { continue };
                    match frame[0].as_u64() {
                        Some(2) => {
                            let said = match frame[2].as_str() {
                                Some(action) if frame[3].is_object() => self.with(link, |c| answer(c, action, &frame[3])),
                                _ => Err("FormationViolation"),
                            };
                            let reply = said.map_or_else(|code| json!([4, id, code, "", {}]), |said| json!([3, id, said]));
                            socket.send(Message::Text(reply.to_string().into())).await?;
                            self.changed.send_replace(());
                            spoke.notify_one();
                        }
                        Some(kind @ (3 | 4)) => if let Some((_, reply)) = asked.take_if(|(open, _)| *open == id) {
                            let _ = reply.send(if kind == 3 { Ok(frame[2].clone()) } else { Err(anyhow::anyhow!("The charger does not know this order.")) });
                        },
                        _ => {}
                    }
                }
                order = orders.recv(), if asked.is_none() => {
                    // Closed when the same charger has called again.
                    let (action, payload, reply) = order.context(SILENT)?;
                    // Whoever gave up waiting must not start a car later.
                    if !reply.is_closed() {
                        let id = new_id();
                        socket.send(Message::Text(json!([2, id, action, payload]).to_string().into())).await?;
                        asked = Some((id, reply));
                    }
                }
                _ = async { if let Some((_, reply)) = &mut asked { reply.closed().await } }, if asked.is_some() => asked = None,
                _ = ping.tick() => {
                    ensure!(heard.elapsed() < Duration::from_secs(100), SILENT);
                    socket.send(Message::Ping(Default::default())).await?;
                }
            }
        }
    }
}

#[async_trait]
impl Maker for Ocpp {
    fn about(&self) -> About {
        let needs = vec![ask("charger", "Charger ID"), secret("password", "Password (at least 12 characters)")];
        About { id: "ocpp", name: "OCPP", cloud: false, kind: "ev_charger", needs, mdns: None }
    }
    async fn connect(&self, _: &Client, link: &Link) -> Result<Step> {
        let id = link.get("charger");
        // It becomes a part of an address, and a colon ends the name in HTTP Basic.
        let fine = id.len() <= 48 && id.chars().all(|c| c.is_ascii_alphanumeric() || "-_.*@+=".contains(c));
        ensure!(fine, "The charger ID may have only Latin letters, digits and the signs - _ . * @ + =");
        ensure!(link.get("password").chars().count() >= 12, "The password needs at least 12 characters.");
        Ok(Step::Done(Map::new()))
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        Ok(self.with(link, |c| things(link.get("charger"), c)))
    }
    async fn command(&self, _: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let n = &d.config["connector"];
        let (action, payload) = self.with(link, |c| order(c.connector(n).context(GONE)?, n.as_u64().unwrap_or(1), cap, value))?;
        let said = self.call(link, action, payload).await?;
        match cap {
            "on" => ensure!(said["status"] == "Accepted", "The charger refused. Is the car plugged in?"),
            _ => ensure!(said["status"] == "Accepted", "The charger does not take a current limit from the hub."),
        }
        if cap == "current_limit" {
            self.with(link, |c| c.connector(n).map(|k| k.limit = value.as_f64()));
        }
        Ok(())
    }
    async fn listen(&self, _: &Client, _: &Link, tx: Sender<Change>) -> Result<()> {
        let mut changed = self.changed.subscribe();
        loop {
            tx.send(Change::Look).await?;
            changed.changed().await?;
        }
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(60)
    }

    async fn serve(&self, link: &Link, mut socket: WebSocket) {
        let (tx, orders) = mpsc::channel(8);
        // The place of an earlier connection is taken: a charger that lost its network may leave a dead one behind.
        self.with(link, |c| c.orders = Some(tx));
        self.changed.send_replace(());
        let spoke = Notify::new();
        let greet = async {
            // After a start it introduces itself and wants to hear the answer first; after a mere break it may be silent.
            let _ = timeout(Duration::from_secs(10), spoke.notified()).await;
            let set = |key, value| ("ChangeConfiguration", json!({"key": key, "value": value}));
            for (action, payload) in [
                ("TriggerMessage", json!({"requestedMessage": "StatusNotification"})),
                set("MeterValueSampleInterval", "30".to_string()),
                set("MeterValuesSampledData", format!("{ENERGY},Power.Active.Import")),
            ] {
                // Not every charger lets itself be configured.
                let _ = self.call(link, action, payload).await;
            }
            std::future::pending::<()>().await
        };
        tokio::select! {
            _ = self.talk(link, &mut socket, orders, &spoke) => {}
            _ = greet => {}
        }
        self.changed.send_replace(());
    }
}

impl Made {
    /// The link of the charger that calls with this id and HTTP Basic `id:password`.
    pub fn charger(&self, id: &str, headers: &HeaderMap) -> Option<Link> {
        let (scheme, sent) = headers.get(header::AUTHORIZATION)?.to_str().ok()?.split_once(' ')?;
        // Hashes, so that the time it takes to compare says nothing about the password.
        let sent = Sha256::digest(sent.trim());
        let right = |l: &Link| l.get("charger") == id && Sha256::digest(STANDARD.encode(format!("{id}:{}", l.get("password")))) == sent;
        scheme.eq_ignore_ascii_case("basic").then(|| self.all().iter().map(|l| l.link()).find(right))?
    }
    /// Talks to a device that has called, until the owner removes its link or changes the answers.
    pub async fn serve(&self, link: Link, socket: WebSocket) {
        let over = async {
            while self.all().iter().map(|l| l.link()).any(|l| l.id == link.id && l.answers == link.answers) {
                sleep(Duration::from_secs(5)).await;
            }
        };
        tokio::select! {
            _ = self.maker.serve(&link, socket) => {}
            _ = over => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::{
        connect_async,
        tungstenite::{self, client::IntoClientRequest},
    };

    type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

    async fn dial(at: &str, id: &str, password: &str, protocol: &'static str) -> tungstenite::Result<Socket> {
        let mut request = format!("ws://{at}/ocpp/{id}").into_client_request().unwrap();
        let basic = format!("Basic {}", STANDARD.encode(format!("{id}:{password}")));
        request.headers_mut().insert("authorization", basic.parse().unwrap());
        request.headers_mut().insert("sec-websocket-protocol", protocol.parse().unwrap());
        let (socket, answer) = connect_async(request).await?;
        assert_eq!(answer.headers()["sec-websocket-protocol"], "ocpp1.6");
        Ok(socket)
    }
    async fn next(ws: &mut Socket) -> Value {
        loop {
            let message = timeout(Duration::from_secs(5), ws.next()).await.unwrap().unwrap().unwrap();
            if let tungstenite::Message::Text(text) = message {
                return serde_json::from_str(&text).unwrap();
            }
        }
    }
    async fn say(ws: &mut Socket, frame: Value) {
        ws.send(tungstenite::Message::Text(frame.to_string().into())).await.unwrap();
    }
    /// Sends a call and returns the answer. Meanwhile it accepts what the hub sets after a start.
    async fn call(ws: &mut Socket, action: &str, payload: Value) -> Value {
        say(ws, json!([2, "c1", action, payload])).await;
        loop {
            let frame = next(ws).await;
            if frame[0] != 2 {
                assert_eq!(frame[1], "c1");
                return frame;
            }
            say(ws, json!([3, frame[1], {"status": "Accepted"}])).await;
        }
    }
    /// The next order of the hub that is not part of its greeting.
    async fn ordered(ws: &mut Socket) -> Value {
        loop {
            let frame = next(ws).await;
            say(ws, json!([3, frame[1], {"status": "Accepted"}])).await;
            if frame[2] != "ChangeConfiguration" && frame[2] != "TriggerMessage" {
                return frame;
            }
        }
    }
    async fn until(hub: &Hub, id: &str, what: impl Fn(&Device) -> bool) -> Device {
        for _ in 0..100 {
            let d = hub.device(id).unwrap();
            if what(&d) {
                return d;
            }
            sleep(Duration::from_millis(50)).await;
        }
        panic!("{:?}", hub.device(id));
    }

    #[tokio::test]
    async fn a_charger_calls_and_is_told_to_start() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let makers = all(&hub).unwrap();
        makers.iter().for_each(|m| hub.add_adapter(m.clone()));
        let ocpp = makers.iter().find(|m| m.id == "ocpp").unwrap().clone();
        let (_, at) = crate::api::serve(hub.clone(), makers).await;

        let given = |password: &str| Map::from_iter([("charger".into(), json!("CP3211")), ("password".into(), json!(password))]);
        assert!(ocpp.connect(&hub, None, given("short")).await.unwrap_err().to_string().contains("12 characters"));
        let link = ocpp.connect(&hub, None, given("correct horse")).await.unwrap();
        assert_eq!(link["found"], 1, "it can be added before it has called");

        for (id, password, protocol, status) in
            [("CP3211", "wrong horse!", "ocpp1.6", 401), ("CP9999", "correct horse", "ocpp1.6", 401), ("CP3211", "correct horse", "ocpp2.0.1", 400)]
        {
            let Err(tungstenite::Error::Http(refused)) = dial(&at, id, password, protocol).await else { panic!("{id} {password} {protocol}") };
            assert_eq!(refused.status(), status);
        }
        assert_eq!(hub.devices().len(), 0);

        let mut ws = dial(&at, "CP3211", "correct horse", "ocpp1.6, ocpp1.5").await.unwrap();
        let boot = json!({"chargePointVendor": "go-e", "chargePointModel": "go-eCharger_V4", "chargePointSerialNumber": "237512"});
        let said = call(&mut ws, "BootNotification", boot).await;
        assert_eq!((&said[0], &said[2]["status"], &said[2]["interval"]), (&json!(3), &json!("Accepted"), &json!(300)));
        assert!(said[2]["currentTime"].as_str().unwrap().ends_with('Z'));
        let status = |s| json!({"connectorId": 1, "errorCode": "NoError", "status": s});
        assert_eq!(call(&mut ws, "StatusNotification", status("Preparing")).await[2], json!({}));
        assert_eq!(call(&mut ws, "Reticulate", json!({})).await, json!([4, "c1", "NotImplemented", "", {}]));
        say(&mut ws, json!({"not": "a frame"})).await;

        let mut events = hub.events.subscribe();
        hub.discover("session-1".into(), "ocpp", None).unwrap();
        while !matches!(events.recv().await.unwrap(), crate::hub::Event::Candidate { ref candidate, .. } if candidate.key == "CP3211") {}
        let d = hub.add_device("session-1", "CP3211", None, None, Map::new()).await.unwrap();
        assert_eq!(d.model.as_deref(), Some("go-e go-eCharger_V4"));
        until(&hub, &d.id, |d| d.state.get("status") == Some(&json!("ready")) && d.state["on"] == false).await;

        // The answer to the order decides whether the command has worked.
        let (done, order) = tokio::join!(hub.command(&d.id, "on", json!(true)), ordered(&mut ws));
        done.unwrap();
        assert_eq!(order.as_array().unwrap()[2..], [json!("RemoteStartTransaction"), json!({"connectorId": 1, "idTag": "hub"})]);
        let start = json!({"connectorId": 1, "idTag": "hub", "meterStart": 152_000, "timestamp": "2026-12-24T10:00:00Z"});
        let transaction = call(&mut ws, "StartTransaction", start).await[2]["transactionId"].clone();
        call(&mut ws, "StatusNotification", status("Charging")).await;
        let values = json!([{"value": "7.36", "measurand": "Power.Active.Import", "unit": "kW"}, {"value": "152300"}]);
        let values =
            json!({"connectorId": 1, "transactionId": transaction, "meterValue": [{"timestamp": "2026-12-24T10:07:00Z", "sampledValue": values}]});
        assert_eq!(call(&mut ws, "MeterValues", values).await[2], json!({}));
        let now = until(&hub, &d.id, |d| d.state.get("energy") == Some(&json!(152.3))).await.state;
        assert_eq!((&now["on"], &now["status"], &now["power"]), (&json!(true), &json!("charging"), &json!(7360.0)));

        let (done, order) = tokio::join!(hub.command(&d.id, "current_limit", json!(10)), ordered(&mut ws));
        done.unwrap();
        assert_eq!(order[3]["csChargingProfiles"]["chargingSchedule"]["chargingSchedulePeriod"][0]["limit"], 10);
        // An answer that is cut short is not a yes, and nothing breaks.
        let cut = async {
            let frame = next(&mut ws).await;
            say(&mut ws, json!([3, frame[1]])).await;
        };
        let (done, _) = tokio::join!(hub.command(&d.id, "current_limit", json!(12)), cut);
        assert!(done.unwrap_err().to_string().contains("does not take a current limit"));
        let (done, order) = tokio::join!(hub.command(&d.id, "on", json!(false)), ordered(&mut ws));
        done.unwrap();
        assert_eq!(order.as_array().unwrap()[2..], [json!("RemoteStopTransaction"), json!({"transactionId": transaction})]);
        call(&mut ws, "StopTransaction", json!({"transactionId": transaction, "meterStop": 153_000, "timestamp": "2026-12-24T11:00:00Z"})).await;
        let now = until(&hub, &d.id, |d| d.state["on"] == false).await.state;
        assert_eq!((&now["power"], &now["energy"], &now["current_limit"]), (&json!(0.0), &json!(153.0), &json!(10.0)));

        // A second connection of the same charger takes the place of the first.
        let mut again = dial(&at, "CP3211", "correct horse", "ocpp1.6").await.unwrap();
        while let Some(Ok(_)) = timeout(Duration::from_secs(5), ws.next()).await.unwrap() {}
        call(&mut again, "Heartbeat", json!({})).await;
        assert!(hub.device(&d.id).unwrap().online);
        drop(again);
        until(&hub, &d.id, |d| !d.online).await;
        assert_eq!(hub.command(&d.id, "on", json!(true)).await.unwrap_err().to_string(), "The charger is not connected to the hub.");
    }

    #[test]
    fn meter_values_by_phase() {
        let w = |value: &str, phase: &str| json!({"value": value, "phase": phase, "measurand": "Power.Active.Import", "unit": "W"});
        let p = json!({"meterValue": [
            {"sampledValue": [{"value": "1", "measurand": "Power.Active.Import"}]},
            {"sampledValue": [w("2300", "L1"), w("2310", "L2"), w("odd", "L3"), {"value": "9.5", "unit": "kWh"}]},
        ]});
        assert_eq!((sampled(&p, "Power.Active.Import"), sampled(&p, ENERGY)), (Some(4610.), Some(9500.)));
        assert_eq!(sampled(&json!({"meterValue": 5}), ENERGY), None);
    }
}
