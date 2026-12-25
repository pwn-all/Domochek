//! Imou cameras, sensors, plugs and locks through the maker's cloud: https://open.imoulife.com/book/05-api (conventions,
//! accessToken, device.detail.page, setDeviceSnapEnhanced) and https://open.imoulife.com/book/04-capabilities
//! (capability.list, property.get and .set, service.invoke, message.list and the pages of the capabilities used here).
//! Live video goes over ONVIF in the home network, for a camera that is also added by its address. Pictures of alarms come encrypted, so a new one is taken instead.
use super::*;
use base64::prelude::*;

const REGIONS: [(&str, &str); 3] = [("europe", "fk"), ("america", "or"), ("asia", "sg")];
const SPENT: &str = "The requests of this Imou application are used up. Look at My Resources in its console.";
const APART: &str = "The device is not connected to the internet right now.";

/// What is read: the maker's name, and ours.
const PROPERTIES: [(&str, &str); 10] = [
    ("control.outlet.enabled", "on"),
    ("power.outlet.power", "power"),
    ("detection.door.contactState", "contact"),
    ("control.lock.status", "lock"),
    ("control.lock.state", "lock"),
    ("detection.environment.temperature", "temperature"),
    ("detection.environment.humidity", "humidity"),
    ("power.battery.level", "battery"),
    ("privacy.cover.enabled", "privacy"),
    ("light.white.enabled", "white_light"),
];
/// What a camera or a sensor notices.
const EVENTS: [(&str, &str); 8] = [
    ("detection.motion.detected", "motion"),
    ("detection.pir.detected", "motion"),
    ("detection.intrusion.detected", "motion"),
    ("detection.trip.detected", "motion"),
    ("detection.person.detected", "person"),
    ("detection.vehicle.detected", "vehicle"),
    ("detection.pet.detected", "animal"),
    ("call.session.called", "doorbell"),
];

#[derive(Default)]
pub struct Imou {
    /// Instead of the region's address, for the test.
    pub api: Option<String>,
    /// What was added, by link: only that is asked for its messages.
    added: Mutex<HashMap<String, Vec<Device>>>,
    /// Each picture costs a request, and several parts of the hub want one at the same time.
    taken: Mutex<HashMap<String, (i64, Vec<u8>)>>,
}

fn sign(secret: &str, time: i64, nonce: &str) -> String {
    let key = hex::encode(Sha256::digest(secret));
    BASE64_STANDARD.encode(hmac_sha256(key.as_bytes(), format!("time:{time},nonce:{nonce},appSecret:{secret}").as_bytes()))
}

fn result(mut answer: Value) -> Result<Value> {
    let r = &mut answer["result"];
    match r["code"].as_str().unwrap_or_default() {
        "0" => Ok(r["data"].take()),
        "TK1002" | "TK1003" => bail!(SIGN_IN),
        "SN1001" | "SN1004" | "OP1008" => bail!("Check the App ID, the App Secret and the region."),
        "SN1002" => bail!("The clock of the hub is wrong."),
        "OP1010" => bail!("Imou has frozen this application. Look at its console."),
        "OP1011" | "OP1013" | "OP1014" | "OP1016" => bail!(SPENT),
        "OP1026" | "DV1009" => bail!(BUSY),
        "OP1009" | "OP1012" | "OP1015" | "DV1012" => {
            bail!("Imou does not let this application use the device. It has to be in the Imou Life app of the same account.")
        }
        "DV1007" | "DV1020" => bail!(APART),
        _ => bail!("Imou refused: {}", r["msg"].as_str().unwrap_or("no reason given").chars().take(200).collect::<String>()),
    }
}

/// A device, or one more camera of a recorder. `first` is the camera that speaks for the whole device.
fn thing(d: &Value, channel: Option<&Value>, first: bool, can: &Value) -> Option<Thing> {
    let id = d["deviceId"].as_str().filter(|id| plain(id))?;
    let ch = channel.and_then(|c| c["channelId"].as_str());
    let key = if first { id.to_string() } else { format!("{id}:{}", ch.filter(|c| plain(c))?) };
    let named = |v: &Value, k: &str| v[k].as_str().filter(|n| !n.is_empty()).map(String::from);
    let name = channel.filter(|_| !first).and_then(|c| named(c, "channelName")).or_else(|| named(d, "deviceName"));
    let mut t = Thing::new(key, name.unwrap_or_else(|| "Imou".into()), "other");
    t.model = named(d, "deviceModel");
    t.online = awake(d, channel);
    let (mut read, mut locks) = (vec![], false);
    let mut events: Vec<&str> = vec![];
    for c in can["capabilities"].as_array().into_iter().flatten().take(500) {
        let of_channel = c["scope"] == "channel";
        if !of_channel && !first {
            continue;
        }
        locks |= c["services"].as_array().into_iter().flatten().any(|s| s["serviceId"] == "control.lock.invoke");
        for e in c["events"].as_array().into_iter().flatten() {
            events.extend(EVENTS.iter().find(|(theirs, _)| e["eventId"] == *theirs).map(|e| e.1));
        }
        for p in c["properties"].as_array().into_iter().flatten() {
            let Some((theirs, ours)) = PROPERTIES.iter().find(|(theirs, _)| p["propertyId"] == *theirs) else { continue };
            let mode = p["accessMode"].as_str().unwrap_or_default();
            if !mode.contains('r') || read.iter().any(|r: &Value| r[1] == *ours) {
                continue;
            }
            read.push(json!([theirs, ours, of_channel]));
            let named = |name: &str| Capability { name: Some(name.into()), ..Capability::bool(ours) };
            let cap = match *ours {
                "power" => Capability::number(ours, "W"),
                "temperature" => Capability::number(ours, "°C"),
                "humidity" | "battery" => Capability::number(ours, "%"),
                "privacy" => named("Privacy mode"),
                "white_light" => named("Light"),
                _ => Capability::bool(ours),
            };
            t.can(Capability { writable: mode.contains('w') && matches!(*ours, "on" | "privacy" | "white_light"), ..cap });
        }
    }
    if let Some(c) = t.caps.iter_mut().find(|c| c.id == "lock") {
        c.writable = locks;
    }
    let has = |id: &str| t.caps.iter().any(|c| c.id == id);
    t.kind = match () {
        _ if has("lock") => "lock",
        _ if has("contact") => "contact",
        _ if has("on") => "plug",
        _ if ch.is_some() => "camera",
        _ if has("temperature") => "climate_sensor",
        _ if !events.is_empty() => "motion",
        _ => "other",
    }
    .into();
    events.sort();
    events.dedup();
    events.iter().for_each(|e| t.can(Capability::bool(e)));
    t.config = Map::from_iter([
        ("device".into(), json!(id)),
        ("channel".into(), json!(ch)),
        ("read".into(), json!(read)),
        ("notices".into(), json!(!events.is_empty())),
    ]);
    (t.kind == "camera" || !t.caps.is_empty()).then_some(t)
}

/// A camera on a battery sleeps between its alarms, and is there all the same.
fn awake(d: &Value, channel: Option<&Value>) -> bool {
    d["deviceStatus"] != "offline" && channel.is_none_or(|c| c["channelStatus"] != "offline")
}

/// A value in the hub's words, `Null` if it says nothing.
fn value(ours: &str, v: &Value) -> Value {
    let bit = || v.as_i64().or_else(|| v.as_str()?.parse().ok());
    match ours {
        "temperature" => json!(celsius(v, "C")),
        "power" | "humidity" => json!(v.as_f64()),
        // Some models count below zero, and nothing says what that means.
        "battery" => json!(v.as_i64().filter(|n| (0..=100).contains(n))),
        "lock" => json!(match bit() {
            Some(0) => Some(true),
            Some(1) => Some(false),
            _ => None,
        }),
        "privacy" => value("", &v["enabled"]),
        _ => json!(match bit() {
            Some(0) => Some(false),
            Some(1) => Some(true),
            _ => None,
        }),
    }
}

/// What happened just now, out of a list of messages, and how far the clock of the device is from Greenwich.
fn noticed(d: &Device, said: &Value, now: i64, heard: &mut HashSet<String>, apart: &mut Option<i64>) -> Vec<Change> {
    let (mut out, mut ids) = (vec![], HashSet::new());
    for m in said["messages"].as_array().into_iter().flatten().take(100) {
        let Some(at) = m["time"].as_i64() else { continue };
        if let Some(local) = m["localTime"].as_str().and_then(|t| chrono::NaiveDateTime::parse_from_str(t, "%Y%m%dT%H%M%S").ok()) {
            *apart = Some(local.and_utc().timestamp().saturating_sub(at)).filter(|s| s.abs() <= 15 * 3600).or(*apart);
        }
        let Some((_, label)) = EVENTS.iter().find(|(theirs, _)| m["msgType"] == *theirs) else { continue };
        let ours = m["channelId"].is_null() || m["channelId"] == d.config["channel"];
        let Some(id) = m["alarmId"].as_str().filter(|_| ours && now.saturating_sub(at) < 180) else { continue };
        if !heard.contains(id) && ids.insert(id.to_string()) {
            out.push(Change::Saw { key: d.key.clone(), seen: Seen { by: "imou".into(), label, on: true, brief: true } });
        }
    }
    heard.extend(ids);
    out
}

impl Imou {
    async fn send(&self, http: &Client, link: &Link, method: &str, params: Value) -> Result<Value> {
        let typed = link.get("region").to_lowercase();
        let region = REGIONS.iter().find(|r| typed.contains(r.0)).context("Enter one of these regions: Europe, America, Asia.")?;
        let api = self.api.clone().unwrap_or_else(|| format!("https://openapi-{}.easy4ip.com", region.1));
        let (time, nonce) = (now_ms() / 1000, new_id() + &new_id());
        let system = json!({"ver": "1.0", "appId": link.get("app"), "sign": sign(link.get("secret"), time, &nonce), "time": time, "nonce": nonce});
        result(json(http.post(format!("{api}/openapi/{method}")).json(&json!({"id": new_id(), "system": system, "params": params}))).await?)
    }
    /// About one device; the channel goes along only where the capability belongs to it.
    async fn ask(&self, http: &Client, link: &Link, method: &str, d: &Device, channel: bool, more: Value) -> Result<Value> {
        let mut params = json!({"token": link.get("access"), "deviceId": d.config["device"]});
        if channel {
            params["channelId"] = d.config["channel"].clone();
        }
        params.as_object_mut().context(GONE)?.extend(more.as_object().cloned().unwrap_or_default());
        self.send(http, link, method, params).await
    }
    async fn devices(&self, http: &Client, link: &Link) -> Result<Vec<Value>> {
        let mut all = vec![];
        for page in 1..=6 {
            let mut said = self.send(http, link, "v2/device.detail.page", json!({"token": link.get("access"), "page": page, "pageSize": 50})).await?;
            let some = said["deviceList"].as_array_mut().map(std::mem::take).unwrap_or_default();
            let last = some.len() < 50;
            all.extend(some);
            if last {
                break;
            }
        }
        Ok(all)
    }
}

/// Trouble with the account ends the round; trouble with one device leaves the others alone.
fn mild<T: Default>(answer: Result<T>) -> Result<T> {
    match answer {
        Err(e) if [SPENT, BUSY].contains(&e.to_string().as_str()) => Err(e),
        other => lacking(other),
    }
}

#[async_trait]
impl Maker for Imou {
    fn about(&self) -> About {
        let needs = vec![ask("region", "Region of the account"), ask("app", "App ID"), secret("secret", "App Secret")];
        About { id: "imou", name: "Imou", cloud: true, kind: "camera", needs, mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        self.renew(http, link).await.map(Step::Done)
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        let said = self.send(http, link, "accessToken", json!({})).await?;
        tokens(&json!({"access_token": said["accessToken"], "expires_in": said["expireTime"]}))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let mut out = vec![];
        for d in self.devices(http, link).await? {
            let channels: Vec<Option<&Value>> = d["channelList"].as_array().into_iter().flatten().take(64).map(Some).collect();
            for (i, ch) in if channels.is_empty() { vec![None] } else { channels }.into_iter().enumerate() {
                let mut params = json!({"token": link.get("access"), "deviceId": d["deviceId"]});
                if let Some(ch) = ch {
                    params["channelId"] = ch["channelId"].clone();
                }
                let can = mild(self.send(http, link, "v2/device.capability.list", params).await)?;
                out.extend(thing(&d, ch, i == 0, &can));
            }
        }
        Ok(out)
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        self.added.lock().unwrap().insert(link.id.clone(), devices.to_vec());
        let all = self.devices(http, link).await?;
        let mut out = vec![];
        for d in devices {
            let Some(now) = all.iter().find(|v| v["deviceId"] == d.config["device"]) else { continue };
            let channel = now["channelList"].as_array().and_then(|l| l.iter().find(|c| c["channelId"] == d.config["channel"]));
            let mut t = Thing::new(&d.key, &d.name, &d.kind);
            t.online = awake(now, channel);
            // The two kinds may not be mixed in one question.
            for of_channel in [false, true] {
                let some: Vec<&Value> = d.config["read"].as_array().into_iter().flatten().filter(|r| r[2] == of_channel).collect();
                // Nothing wakes a sleeping camera only to ask how it is.
                if some.is_empty() || !t.online || now["deviceStatus"] == "sleep" {
                    continue;
                }
                let names: Vec<&Value> = some.iter().map(|r| &r[0]).collect();
                let said = mild(self.ask(http, link, "v2/device.property.get", d, of_channel, json!({"properties": names})).await)?;
                for r in some {
                    let (Some(theirs), Some(ours)) = (r[0].as_str(), r[1].as_str()) else { continue };
                    let v = value(ours, &said["properties"][theirs]);
                    if !v.is_null() {
                        t.state.insert(ours.into(), v);
                    }
                }
            }
            out.push(t);
        }
        Ok(out)
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        if cap == "lock" {
            // Sent once: Imou says that a timeout does not mean that nothing was done.
            let status = if value == true { 0 } else { 1 };
            let order = json!({"serviceId": "control.lock.invoke", "inputData": {"status": status}});
            let said = self.ask(http, link, "v2/device.service.invoke", d, false, order).await;
            let said = said.map_err(|e| {
                if e.to_string() == SILENT { anyhow::anyhow!("Imou did not confirm it. Look at the door before you try again.") } else { e }
            })?;
            ensure!(said["outputData"]["code"].as_i64().unwrap_or(0) == 0, "The lock refused. Look at the door before you try again.");
            return Ok(());
        }
        let r = d.config["read"].as_array().and_then(|l| l.iter().find(|r| r[1] == cap)).context(GONE)?;
        let (theirs, of_channel) = (r[0].as_str().context(GONE)?, r[2] == true);
        let mut set = json!((value == true) as u8);
        if cap == "privacy" {
            // It is written together with the owner's timetable, which stays as it is.
            let now = self.ask(http, link, "v2/device.property.get", d, of_channel, json!({"properties": [theirs]})).await?;
            set = json!({"enabled": set, "planEnabled": now["properties"][theirs]["planEnabled"].as_i64().unwrap_or(0)});
        }
        self.ask(http, link, "v2/device.property.set", d, of_channel, json!({"properties": {theirs: set}})).await.map(drop)
    }
    async fn snapshot(&self, http: &Client, link: &Link, d: &Device) -> Result<Vec<u8>> {
        if let Some((_, picture)) = self.taken.lock().unwrap().get(&d.key).filter(|(at, _)| now_ms() - at < 10_000) {
            return Ok(picture.clone());
        }
        let said = self.ask(http, link, "setDeviceSnapEnhanced", d, true, json!({})).await?;
        let url = said["url"].as_str().filter(|u| u.starts_with("https://") || self.api.is_some()).context(SILENT)?;
        // The camera takes it and sends it up only now.
        let mut picture = Err(anyhow::anyhow!(SILENT));
        for _ in 0..4 {
            picture = bytes(http.get(url).timeout(Duration::from_secs(4)))
                .await
                .ok()
                .filter(|p| p.starts_with(&[0xff, 0xd8]))
                .context("The camera has not sent a picture yet. Try again.");
            if picture.is_ok() {
                break;
            }
            sleep(Duration::from_millis(1500)).await;
        }
        let picture = picture?;
        self.taken.lock().unwrap().insert(d.key.clone(), (now_ms(), picture.clone()));
        Ok(picture)
    }
    /// Imou would call an address on the internet, which a home does not have: so every camera is asked once a minute.
    /// shortcut: some 43,000 requests a month for each camera, and Imou publishes no quota; offer the push once the hub has a public address.
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let mut heard: HashMap<String, (HashSet<String>, Option<i64>)> = HashMap::new();
        loop {
            let devices = self.added.lock().unwrap().get(&link.id).cloned().unwrap_or_default();
            for d in devices.iter().filter(|d| d.config["notices"] == true) {
                let (ids, apart) = heard.entry(d.key.clone()).or_default();
                let now = now_ms() / 1000;
                // It counts in the time of the device, which its own messages tell; an hour more on both sides is for the summer.
                let (from, to) = apart.map_or((now - 14 * 3600, now + 15 * 3600), |s| (now + s - 3720, now + s + 3660));
                let local = |t: i64| chrono::DateTime::from_timestamp(t, 0).map(|t| t.format("%Y%m%dT%H%M%S").to_string());
                let window = json!({"beginTime": local(from), "endTime": local(to), "count": 100});
                let said = mild(self.ask(http, link, "v2/device.message.list", d, !d.config["channel"].is_null(), window).await)?;
                if ids.len() > 1000 {
                    ids.clear();
                }
                for change in noticed(d, &said, now, ids, apart) {
                    tx.send(change).await?;
                }
            }
            sleep(Duration::from_secs(60)).await;
        }
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(300)
    }
}

#[cfg(test)]
mod tests {
    use super::{super::lifx::tests::added, *};
    use axum::{Json, Router, extract::Path, routing::post};

    fn can(scope: &str, properties: &[(&str, &str)], events: &[&str], services: &[&str]) -> Value {
        let p: Vec<Value> = properties.iter().map(|(id, mode)| json!({"propertyId": id, "accessMode": mode})).collect();
        let e: Vec<Value> = events.iter().map(|id| json!({"eventId": id})).collect();
        let s: Vec<Value> = services.iter().map(|id| json!({"serviceId": id})).collect();
        json!({"scope": scope, "properties": p, "events": e, "services": s})
    }

    #[test]
    fn cameras_locks_and_what_they_notice() {
        // The example of the maker's page on signatures.
        assert_eq!(
            sign("test123456789test123456789", 1706511734, "f5a1ae2d-c09c-4d39-a744-83a5c2c653c2"),
            "xjhCQBoJ9hRDsCjyDcHjtDNzRZ3ZJezcawsfWeiaoxU="
        );
        let d = json!({"deviceId": "AB12", "deviceName": "Yard", "deviceStatus": "sleep"});
        let ch = json!({"channelId": "1", "channelName": "Gate", "channelStatus": "offline"});
        let all = json!({"capabilities": [can("device", &[("power.battery.level", "r")], &[], &[]), can("channel", &[("privacy.cover.enabled", "rw")], &["detection.person.detected", "x"], &[])]});
        let t = thing(&d, Some(&json!({"channelId": "0"})), true, &all).unwrap();
        assert_eq!((t.key.as_str(), t.name.as_str(), t.kind.as_str(), t.online), ("AB12", "Yard", "camera", true));
        assert_eq!(
            t.caps.iter().map(|c| (c.id.as_str(), c.writable)).collect::<Vec<_>>(),
            [("battery", false), ("privacy", true), ("person", false)]
        );
        let second = thing(&d, Some(&ch), false, &all).unwrap();
        assert_eq!((second.key.as_str(), second.name.as_str(), second.online, second.caps.len()), ("AB12:1", "Gate", false, 2));
        let lock =
            |services| thing(&d, None, true, &json!({"capabilities": [can("device", &[("control.lock.status", "r")], &[], services)]})).unwrap();
        assert!(!lock(&[]).caps[0].writable && lock(&["control.lock.invoke"]).caps[0].writable && lock(&[]).kind == "lock");
        assert!(thing(&d, None, true, &Value::Null).is_none());
        assert_eq!(
            [value("lock", &json!(0)), value("lock", &json!(2)), value("battery", &json!(-5)), value("contact", &json!(1))],
            [json!(true), Value::Null, Value::Null, json!(true)]
        );

        let (d, now) = (added(&t), 1_800_000_000);
        let m = |id: &str, kind: &str, ch: &str, ago: i64| json!({"alarmId": id, "msgType": kind, "channelId": ch, "time": now - ago, "localTime": "20270115T105900"});
        let person = "detection.person.detected";
        let said = json!({"messages": [m("1", person, "0", 60), m("1", person, "0", 60), m("2", person, "0", 900), m("3", person, "1", 5), m("4", "new", "0", 5), {"time": "?"}]});
        let (mut heard, mut apart) = (HashSet::new(), None);
        assert_eq!(noticed(&d, &said, now, &mut heard, &mut apart).len(), 1);
        assert!(noticed(&d, &said, now, &mut heard, &mut apart).is_empty());
        assert_eq!(apart.map(|s| s / 3600), Some(2));
    }

    #[tokio::test]
    async fn a_lock_is_told_once_and_a_timetable_stays() {
        let sent = Arc::new(Mutex::new(vec![]));
        let log = sent.clone();
        let app = Router::new().route(
            "/openapi/{*method}",
            post(|Path(method): Path<String>, Json(v): Json<Value>| async move {
                let p = &v["params"];
                let good = v["system"]["sign"] == sign("S", v["system"]["time"].as_i64().unwrap(), v["system"]["nonce"].as_str().unwrap());
                let data = match method.as_str() {
                    _ if !good => return Json(json!({"result": {"code": "SN1001"}})),
                    "accessToken" => json!({"accessToken": "At_1", "expireTime": 259_000}),
                    _ if p["token"] != "At_1" => return Json(json!({"result": {"code": "TK1002"}})),
                    "v2/device.detail.page" => json!({"deviceList": [{"deviceId": "L1", "deviceName": "Door", "deviceStatus": "online"},
                        {"deviceId": "C1", "deviceName": "Yard", "deviceStatus": "online", "channelList": [{"channelId": "0", "channelStatus": "online"}]}]}),
                    "v2/device.capability.list" if p["deviceId"] == "L1" => json!({"capabilities": [can("device", &[("control.lock.status", "r")], &[], &["control.lock.invoke"])]}),
                    "v2/device.capability.list" => json!({"capabilities": [can("channel", &[("privacy.cover.enabled", "rw")], &[], &[])]}),
                    "v2/device.property.get" if p["deviceId"] == "L1" && p["channelId"].is_null() => json!({"properties": {"control.lock.status": 0}}),
                    "v2/device.property.get" if p["channelId"] == "0" => json!({"properties": {"privacy.cover.enabled": {"enabled": 0, "planEnabled": 1}}}),
                    _ => {
                        log.lock().unwrap().push(v["params"].clone());
                        json!({"outputData": {"code": 7}})
                    }
                };
                Json(json!({"result": {"code": "0", "data": data}}))
            }),
        );
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let maker = Imou { api: Some(format!("http://{}", server.local_addr().unwrap())), ..Default::default() };
        tokio::spawn(async move { axum::serve(server, app).await });
        let (http, mut link) = (Client::new(), super::super::lifx::tests::link("", &[("region", "Europe"), ("app", "lc1"), ("secret", "S")]));
        let Step::Done(keys) = maker.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys.extend(keys);
        let devices: Vec<Device> = maker.list(&http, &link).await.unwrap().iter().map(added).collect();
        let now = maker.read(&http, &link, &devices).await.unwrap();
        assert_eq!((&now[0].state["lock"], &now[1].state["privacy"]), (&json!(true), &json!(false)));
        assert!(maker.command(&http, &link, &devices[0], "lock", &json!(false)).await.unwrap_err().to_string().starts_with("The lock refused"));
        maker.command(&http, &link, &devices[1], "privacy", &json!(true)).await.unwrap();
        let want = [
            json!({"token": "At_1", "deviceId": "L1", "serviceId": "control.lock.invoke", "inputData": {"status": 1}}),
            json!({"token": "At_1", "deviceId": "C1", "channelId": "0", "properties": {"privacy.cover.enabled": {"enabled": 1, "planEnabled": 1}}}),
        ];
        assert_eq!(*sent.lock().unwrap(), want);
        link.keys.insert("secret".into(), json!("wrong"));
        assert!(maker.connect(&http, &link).await.err().unwrap().to_string().starts_with("Check the App ID"));
    }
}
