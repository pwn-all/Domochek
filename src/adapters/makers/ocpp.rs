//! OCPP 1.6J, spoken by almost every wallbox: https://openchargealliance.org/protocols/open-charge-point-protocol/
//! The charger calls the hub (`/ocpp/<its id>` in `api.rs`) and stays connected; the hub answers and gives orders.
use super::*;
use axum::{
    extract::ws::{Message, WebSocket},
    http::{HeaderMap, header},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, VecDeque};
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
    /// How many sockets it says it has.
    sockets: Option<u64>,
    connectors: BTreeMap<u64, Connector>,
    /// Sessions that are over, the last hundred, and the connector of each: what was measured in them may arrive late, even
    /// when the next car is charging.
    ended: VecDeque<(i64, u64)>,
}
#[derive(Default)]
struct Connector {
    status: String,
    transaction: Option<i64>,
    power: Option<f64>,
    /// When it was measured last.
    drew: Option<Instant>,
    energy: Option<f64>,
    /// When its counter spoke last.
    counted: Option<Instant>,
    limit: Option<f64>,
}

impl Connector {
    fn count(&mut self, kwh: Option<f64>) {
        if kwh.is_some() {
            (self.energy, self.counted) = (kwh, Some(Instant::now()));
        }
    }
    /// A session that is over tells it late. The counter goes through all sessions and never back, but some begin anew with each:
    /// then it says nothing about the next one.
    fn count_late(&mut self, kwh: Option<f64>) {
        self.count(kwh.filter(|n| self.transaction.is_none() && self.energy.is_none_or(|had| *n > had)));
    }
}

impl Charger {
    fn connected(&self) -> Option<&Sender<Order>> {
        self.orders.as_ref().filter(|o| !o.is_closed())
    }
    /// Number 0 is the charger as a whole.
    fn connector(&mut self, n: &Value) -> Option<&mut Connector> {
        n.as_u64().filter(|n| (1..=MOST).contains(n)).map(|n| self.connectors.entry(n).or_default())
    }
    fn end(&mut self, transaction: Option<i64>, connector: u64) {
        self.ended.extend(transaction.map(|t| (t, connector)));
        if self.ended.len() > 100 {
            self.ended.pop_front();
        }
    }
}

/// Was it the last session at its connector? One before that says nothing about a counter that has begun anew since.
fn last_of(ended: &VecDeque<(i64, u64)>, id: Option<i64>) -> bool {
    let at = ended.iter().find(|(t, _)| Some(*t) == id).map(|(_, n)| n);
    ended.iter().rev().find(|(_, n)| Some(n) == at).is_some_and(|(t, _)| Some(*t) == id)
}

fn things(id: &str, c: &mut Charger) -> Vec<Thing> {
    // There from the beginning, so that it can be added before it has called for the first time.
    for n in 1..=c.sockets.unwrap_or(1).clamp(1, MOST) {
        c.connectors.entry(n).or_default();
    }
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
            // Not every one says its status again after a break.
            _ => json!(k.power.filter(|w| k.transaction.is_some() && *w > 0.).map(|_| "charging")),
        };
        // The values of the last minute may follow the end of a session and name it once more.
        let on = k.transaction.is_some() && k.status != "Finishing";
        // A session may have gone on while the hub was restarted: until the charger names it, nobody knows.
        let maybe = matches!(k.status.as_str(), "" | "Charging" | "SuspendedEV" | "SuspendedEVSE") && !c.ended.iter().any(|(_, at)| at == n);
        t.can(Capability::bool("on").writable());
        t.says(Capability::bool("on").writable(), (on || !maybe).then_some(on));
        t.says(Capability::list("status", "enum", &["idle", "ready", "charging", "paused", "error"]), status);
        t.says(Capability::number("power", "W"), json!(k.power));
        // What was measured before a restart does not flow any more. Without the ability, one that measures nothing says nothing.
        if k.power.is_none() {
            t.state.insert("power".into(), json!((!matches!(k.status.as_str(), "" | "Charging")).then_some(0.)));
        }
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
            let mut over = None;
            if let (Some(k), Some(status)) = (c.connector(&p["connectorId"]), p["status"].as_str()) {
                k.status = status.into();
                if status != "Charging" {
                    // The meter falls silent when the car is full.
                    k.power = k.power.map(|_| 0.);
                }
                if status == "Available" {
                    over = k.transaction.take();
                }
            }
            c.end(over, p["connectorId"].as_u64().unwrap_or(0));
            json!({})
        }
        "StartTransaction" => {
            let id = rand::random_range(1..=i32::MAX);
            let mut over = None;
            if let Some(k) = c.connector(&p["connectorId"]) {
                over = k.transaction.replace(id.into());
                k.count(kwh(&p["meterStart"]));
            }
            c.end(over, p["connectorId"].as_u64().unwrap_or(0));
            json!({"idTagInfo": accepted, "transactionId": id})
        }
        "StopTransaction" => {
            let over = p["transactionId"].as_i64();
            let total = kwh(&p["meterStop"]);
            if let Some((n, k)) = c.connectors.iter_mut().find(|(_, k)| k.transaction.is_some() && k.transaction == over) {
                k.transaction = None;
                k.power = k.power.map(|_| 0.);
                k.count(total);
                let n = *n;
                c.end(over, n);
            } else if let Some((_, n)) = c.ended.iter().find(|(id, _)| Some(*id) == over) {
                // The connector was free already before the bill came.
                if let Some(k) = c.connectors.get_mut(n).filter(|_| last_of(&c.ended, over)) {
                    k.count_late(total);
                }
            } else {
                // It began before the hub was restarted. With one cable there is no doubt whose it was.
                let only = c.sockets == Some(1);
                if let Some(k) = c.connectors.get_mut(&1).filter(|_| only) {
                    // Another one may have begun before the charger could tell about this.
                    if k.transaction.is_none() {
                        k.power = k.power.map(|_| 0.);
                    }
                    k.count_late(total);
                }
                c.end(over, only.into());
            }
            json!({"idTagInfo": accepted})
        }
        "MeterValues" => {
            // What flows through the main meter of a charger with one cable flows through the cable.
            let whole = p["connectorId"] == 0 && c.sockets == Some(1);
            let n = if whole { json!(1) } else { p["connectorId"].clone() };
            let id = p["transactionId"].as_i64().filter(|id| *id > 0);
            let (late, latest) = (c.ended.iter().any(|(ended, _)| Some(*ended) == id), last_of(&c.ended, id));
            if let Some(k) = c.connector(&n) {
                // But it counts for itself: two counters that take turns would look like a jump each time.
                let energy = sampled(p, ENERGY).filter(|_| !whole).map(|wh| wh / 1000.);
                if late {
                    k.count_late(energy.filter(|_| latest));
                } else {
                    k.count(energy);
                    if let Some(w) = sampled(p, "Power.Active.Import") {
                        (k.power, k.drew) = (Some(w), Some(Instant::now()));
                    }
                    // After a restart of the hub this is how it learns about a session that goes on.
                    k.transaction = id.or(k.transaction);
                }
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
            // A limit of the other cable with the same number would take the place of this one.
            let profile = json!({"chargingProfileId": n, "stackLevel": 0, "chargingProfilePurpose": "TxDefaultProfile",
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
    /// Said once more every minute, a number from the beginning would put all that follows into the last of them, and what was
    /// measured once would flow for ever.
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let mut all = self.list(http, link).await?;
        let old = |at: Option<Instant>| at.is_none_or(|at| at.elapsed() > Duration::from_secs(30));
        for d in devices {
            let Some((counter, meter)) =
                self.with(link, |c| c.connector(&d.config["connector"]).map(|k| (old(k.counted), old(k.drew) && k.power.is_some_and(|w| w > 0.))))
            else {
                continue;
            };
            for (cap, _) in [("energy", counter), ("power", meter)].iter().filter(|(cap, old)| *old && d.state.contains_key(*cap)) {
                all.iter_mut().filter(|t| t.key == d.key).for_each(|t| drop(t.state.remove(*cap)));
            }
        }
        Ok(all)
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
        self.with(link, |c| {
            c.orders = Some(tx);
            // The sessions that ended meanwhile it still reports, but nobody knows what flows now.
            c.connectors.values_mut().for_each(|k| (k.status, k.power) = Default::default());
        });
        self.changed.send_replace(());
        let spoke = Notify::new();
        let greet = async {
            // After a start it introduces itself and wants to hear the answer first; after a mere break it may be silent.
            let _ = timeout(Duration::from_secs(10), spoke.notified()).await;
            const SOCKETS: &str = "NumberOfConnectors";
            let said = self.call(link, "GetConfiguration", json!({"key": [SOCKETS]})).await.unwrap_or_default();
            let sockets = said["configurationKey"].as_array().into_iter().flatten().find(|k| k["key"] == SOCKETS);
            if let Some(n) = sockets.and_then(|k| k["value"].as_str()?.trim().parse().ok()) {
                self.with(link, |c| c.sockets = Some(n));
            }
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
            say(ws, json!([3, frame[1], accepted(&frame)])).await;
        }
    }
    /// The hub also asks how many sockets there are.
    fn accepted(order: &Value) -> Value {
        match order[2] == "GetConfiguration" {
            true => json!({"configurationKey": [{"key": order[3]["key"][0], "readonly": true, "value": "2"}]}),
            false => json!({"status": "Accepted"}),
        }
    }
    /// The next order of the hub that is not part of its greeting.
    async fn ordered(ws: &mut Socket) -> Value {
        loop {
            let frame = next(ws).await;
            say(ws, json!([3, frame[1], accepted(&frame)])).await;
            if !["GetConfiguration", "ChangeConfiguration", "TriggerMessage"].iter().any(|greeting| frame[2] == *greeting) {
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
        let transaction = call(&mut ws, "StartTransaction", start.clone()).await[2]["transactionId"].clone();
        call(&mut ws, "StatusNotification", status("Charging")).await;
        let values = json!([{"value": "7.36", "measurand": "Power.Active.Import", "unit": "kW"}, {"value": "152300"}]);
        let mut values =
            json!({"connectorId": 1, "transactionId": transaction, "meterValue": [{"timestamp": "2026-12-24T10:07:00Z", "sampledValue": values}]});
        assert_eq!(call(&mut ws, "MeterValues", values.clone()).await[2], json!({}));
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

        // It has said that it has two sockets, and the second waits to be added.
        hub.discover("session-2".into(), "ocpp", None).unwrap();
        while !matches!(events.recv().await.unwrap(), crate::hub::Event::Candidate { ref candidate, .. } if candidate.key == "CP3211:2") {}

        values["transactionId"] = call(&mut ws, "StartTransaction", start).await[2]["transactionId"].clone();
        call(&mut ws, "StatusNotification", status("Charging")).await;
        call(&mut ws, "MeterValues", values).await;
        until(&hub, &d.id, |d| d.state.get("power") == Some(&json!(7360.0))).await;
        // A second connection of the same charger takes the place of the first, and what flowed before the break is not known.
        let mut again = dial(&at, "CP3211", "correct horse", "ocpp1.6").await.unwrap();
        while let Some(Ok(_)) = timeout(Duration::from_secs(5), ws.next()).await.unwrap() {}
        call(&mut again, "Heartbeat", json!({})).await;
        let now = until(&hub, &d.id, |d| !d.state.contains_key("power")).await;
        assert!(now.online && !now.state.contains_key("status") && now.state["energy"].is_number());
        drop(again);
        until(&hub, &d.id, |d| !d.online).await;
        assert_eq!(hub.command(&d.id, "on", json!(true)).await.unwrap_err().to_string(), "The charger is not connected to the hub.");
    }

    #[test]
    fn after_a_restart_only_what_is_certain_is_said() {
        let mut c = Charger::default();
        let main = json!({"connectorId": 0, "meterValue": [{"sampledValue":
            [{"value": "7200", "measurand": "Power.Active.Import"}, {"value": "5000000"}]}]});
        let socket = |c: &mut Charger| (c.connectors[&1].power, c.connectors[&1].energy);
        things("a", &mut c);
        answer(&mut c, "MeterValues", &main).unwrap();
        assert_eq!(socket(&mut c), (None, None), "nobody has said yet that there is only one socket");
        c.sockets = Some(2);
        answer(&mut c, "MeterValues", &main).unwrap();
        assert_eq!((socket(&mut c), things("a", &mut c).len()), ((None, None), 2));

        let mut c = Charger { sockets: Some(1), ..Default::default() };
        let mut says = |action: &str, p: Value| {
            answer(&mut c, action, &p).unwrap();
            let t = things("a", &mut c).remove(0);
            assert!(t.caps.iter().any(|c| c.id == "on"));
            (t.state.get("on").cloned(), t.state.get("power").cloned(), t.caps.iter().any(|c| c.id == "power"))
        };
        let status = |s: &str| json!({"connectorId": 1, "status": s});
        assert_eq!(says("Heartbeat", json!({})), (None, Some(Value::Null), false));
        assert_eq!(says("StatusNotification", status("Charging")), (None, Some(Value::Null), false), "a session goes on, and its power is not known");
        assert_eq!(says("StatusNotification", status("Finishing")), (Some(json!(false)), Some(json!(0.)), false), "no meter, no ability");
        says("StartTransaction", json!({"connectorId": 1, "meterStart": 1000}));
        says("StatusNotification", status("Charging"));
        assert_eq!(says("MeterValues", main), (Some(json!(true)), Some(json!(7200.)), true));
        assert_eq!(c.connectors[&1].energy, Some(1.), "the main meter counts for itself");

        // The bill of a session that began before the restart.
        let bill = json!({"transactionId": 7, "meterStop": 102_000});
        for (sockets, energy) in [(1, Some(102.)), (2, None)] {
            let mut c = Charger { sockets: Some(sockets), ..Default::default() };
            things("a", &mut c);
            answer(&mut c, "StopTransaction", &bill).unwrap();
            assert_eq!(c.connectors[&1].energy, energy, "{sockets} sockets");
        }
        answer(&mut c, "StopTransaction", &bill).unwrap();
        assert!(c.connectors[&1].transaction.is_some() && c.connectors[&1].power == Some(7200.), "the next car goes on charging");
    }

    #[tokio::test(start_paused = true)]
    async fn an_old_number_is_not_told_as_a_new_one() {
        let (ocpp, http) = (Ocpp::default(), Client::new());
        let link = super::super::lifx::tests::link("", &[("charger", "a")]);
        let start = json!({"connectorId": 1, "meterStart": 5000});
        ocpp.with(&link, |c| answer(c, "StartTransaction", &start)).unwrap();
        let mut d = crate::adapters::makers::tests::added(&ocpp.list(&http, &link).await.unwrap()[0]);
        let told = async |d: &Device| ocpp.read(&http, &link, std::slice::from_ref(d)).await.unwrap()[0].state.contains_key("energy");
        assert!(told(&d).await);
        tokio::time::advance(Duration::from_secs(60)).await;
        assert!(!told(&d).await, "nobody has read the meter since");
        d.state.remove("energy");
        assert!(told(&d).await, "one that was just added knows none yet");
        // What was measured once does not flow for ever, but nothing flows until something is measured again.
        let meter = |w: &str| json!({"connectorId": 1, "meterValue": [{"sampledValue": [{"value": w, "measurand": "Power.Active.Import"}]}]});
        d.state.insert("power".into(), json!(7200));
        for (w, after) in [("7200", None), ("0", Some(json!(0.)))] {
            ocpp.with(&link, |c| answer(c, "MeterValues", &meter(w))).unwrap();
            let draws = async || ocpp.read(&http, &link, std::slice::from_ref(&d)).await.unwrap()[0].state.get("power").cloned();
            assert_eq!(draws().await, w.parse().ok().map(|w: f64| json!(w)));
            tokio::time::advance(Duration::from_secs(60)).await;
            assert_eq!(draws().await, after, "{w} W a minute later");
        }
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
        // What comes after the end does not begin it again, but the hub may have missed the beginning of another one.
        let mut c = Charger::default();
        let mut said = |action: &str, p: Value| (answer(&mut c, action, &p).unwrap(), c.connectors[&1].transaction).1;
        assert_eq!(said("MeterValues", json!({"connectorId": 1, "transactionId": 7})), Some(7));
        assert_eq!(said("StopTransaction", json!({"transactionId": 7})), None);
        assert_eq!(said("MeterValues", json!({"connectorId": 1, "transactionId": 7})), None);
        assert_eq!(said("MeterValues", json!({"connectorId": 1, "transactionId": 8})), Some(8));
        assert_eq!(said("StatusNotification", json!({"connectorId": 1, "status": "Available"})), None);
        for id in [7, 8, 7] {
            assert_eq!(said("MeterValues", json!({"connectorId": 1, "transactionId": id})), None, "{id} is over");
        }
        // The hub has not seen this one begin, only end.
        assert_eq!(said("StopTransaction", json!({"transactionId": 9})), None);
        assert_eq!(said("MeterValues", json!({"connectorId": 1, "transactionId": 9})), None);
        // Of two that go on for all it knows, the one that still speaks is the one to stop.
        assert_eq!([10, 11, 11].map(|id| said("MeterValues", json!({"connectorId": 1, "transactionId": id}))), [Some(10), Some(11), Some(11)]);

        let mut c = Charger::default();
        let mut said = |action: &str, p: Value| {
            let id = answer(&mut c, action, &p).unwrap()["transactionId"].take();
            (id, c.connectors[&1].power, c.connectors[&1].energy)
        };
        let meter = |id: &Value, w: &str, wh: &str| {
            let values = json!([{"value": w, "measurand": "Power.Active.Import"}, {"value": wh}]);
            json!({"connectorId": 1, "transactionId": id, "meterValue": [{"sampledValue": values}]})
        };
        let first = said("StartTransaction", json!({"connectorId": 1, "meterStart": 1000})).0;
        assert_eq!(said("MeterValues", meter(&first, "7000", "5000")).1, Some(7000.));
        said("StopTransaction", json!({"transactionId": first, "meterStop": 6000}));
        assert_eq!(said("MeterValues", meter(&first, "7000", "5900")), (Value::Null, Some(0.), Some(6.)), "it charges no longer");
        let second = said("StartTransaction", json!({"connectorId": 1, "meterStart": 6000})).0;
        assert_eq!(said("MeterValues", meter(&first, "7000", "5900")), (Value::Null, Some(0.), Some(6.)), "that was the car before");
        assert_eq!(said("MeterValues", meter(&second, "3600", "6100")), (Value::Null, Some(3600.), Some(6.1)));
        said("StatusNotification", json!({"connectorId": 1, "status": "Available"}));
        assert_eq!(said("MeterValues", meter(&second, "3600", "6200")), (Value::Null, Some(0.), Some(6.2)), "the meter has gone on until then");
        said("StopTransaction", json!({"transactionId": second, "meterStop": 6300}));
        assert_eq!(said("Heartbeat", json!({})).2, Some(6.3), "the bill comes after the cable is free");
        said("StopTransaction", json!({"transactionId": first, "meterStop": 6000}));
        assert_eq!(said("Heartbeat", json!({})).2, Some(6.3), "a meter does not run backwards");
        // One that begins anew with each session.
        let third = said("StartTransaction", json!({"connectorId": 1, "meterStart": 0})).0;
        assert_eq!(said("MeterValues", meter(&second, "3600", "6400")).2, Some(0.), "not the counter of the car before");
        assert_eq!(said("MeterValues", meter(&third, "3600", "100")).2, Some(0.1));
        said("StopTransaction", json!({"transactionId": third, "meterStop": 200}));
        assert_eq!(said("MeterValues", meter(&second, "3600", "6500")).2, Some(0.2), "nor when nothing charges");
        assert_eq!(said("MeterValues", meter(&third, "3600", "250")).2, Some(0.25));
    }
}
