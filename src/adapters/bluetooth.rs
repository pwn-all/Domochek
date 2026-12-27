//! One BlueZ LE discovery session for all sensors and all active searches.
#[cfg(any(target_os = "android", test))]
mod android;
#[cfg(not(target_os = "android"))]
mod bluez;
mod decode;
mod sensors;
#[cfg(test)]
mod tests;

use super::Adapter;
use crate::{
    hub::{Hub, now_ms},
    model::{Candidate, Device, Need},
};
use anyhow::{Context, Result, bail, ensure};
use async_trait::async_trait;
use decode::{Advert, FORMATS, Reading};
use sensors::{AIRTHINGS, WAVES};
use serde_json::{Map, Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{broadcast, mpsc::Sender, watch},
    time::{Instant, interval, sleep, timeout},
};

/// Hears the devices and connects to them; everything else is the same on every system.
#[cfg(target_os = "android")]
use android as radio;
#[cfg(not(target_os = "android"))]
use bluez as radio;
use radio::RADIO;

const SILENT: &str = "This Airthings model does not share its readings over Bluetooth.";

/// BlueZ keeps what a device said earlier, so the parts of its message may come together here.
#[derive(Clone)]
struct Frame {
    at: Instant,
    mac: [u8; 6],
    heard: Advert,
}

impl Frame {
    /// A device may speak several formats in turn; one that was added keeps to the one it was found by.
    fn read(&self, key: Option<&str>, only: Option<u16>) -> Option<Reading> {
        FORMATS.iter().filter(|(id, _)| only.is_none_or(|o| o == *id)).find_map(|(id, read)| {
            let mut r = read(self.mac, &self.heard, key)?;
            r.format = *id;
            Some(r)
        })
    }

    fn candidate(&self) -> Option<Candidate> {
        let locked = self.heard.locked();
        let (format, model, kind, caps) = if let Some(l) = &locked {
            (l.format, l.model, l.kind, vec![])
        } else {
            let r = self.read(None, None)?;
            (r.format, r.model, r.kind(), r.caps)
        };
        let address = self.mac.map(|b| format!("{b:02X}")).join(":");
        Some(Candidate {
            name: format!("{model} {address}"),
            key: address,
            adapter: "bluetooth".into(),
            model: Some(model.into()),
            kind: kind.into(),
            detail: locked.as_ref().map(|l| l.ask.into()),
            capabilities: caps,
            needs: locked.iter().map(|l| Need { id: "bindKey".into(), label: l.label.into(), secret: true, ..Default::default() }).collect(),
            device_id: None,
            config: json!({"uuid":format}),
        })
    }
}

pub struct Bluetooth {
    radio: watch::Sender<Option<bool>>,
    found: broadcast::Sender<Candidate>,
    recent: Mutex<HashMap<String, Frame>>,
    packets: Mutex<HashMap<String, u8>>,
    /// Those that speak only when something happens.
    quiet: Mutex<HashSet<String>>,
}

impl Default for Bluetooth {
    fn default() -> Self {
        Self {
            radio: watch::channel(None).0,
            found: broadcast::channel(64).0,
            recent: Mutex::default(),
            packets: Mutex::default(),
            quiet: Mutex::default(),
        }
    }
}

impl Bluetooth {
    fn receive(&self, hub: &Hub, frame: Frame) {
        let Some(c) = frame.candidate() else { return };
        if let Some(d) = hub.device_by_key("bluetooth", &c.key) {
            self.report(hub, &d, &frame);
        }
        let mut recent = self.recent.lock().unwrap();
        recent.retain(|_, f| f.at.elapsed() < Duration::from_secs(60));
        if recent.len() >= 256 && !recent.contains_key(&c.key) {
            // Whoever makes up sensors must not hide the real ones.
            let oldest = recent.iter().min_by_key(|(_, f)| f.at).map(|(k, _)| k.clone());
            recent.remove(&oldest.unwrap_or_default());
        }
        recent.insert(c.key.clone(), frame);
        let _ = self.found.send(c);
    }

    fn report(&self, hub: &Hub, d: &Device, frame: &Frame) {
        let Some(r) = d.config["uuid"].as_u64().and_then(|id| frame.read(d.config["bindKey"].as_str(), Some(id as u16))) else { return };
        // Airthings says only that it is there.
        if !r.values.is_empty() {
            self.take(hub, d, r);
        }
    }

    fn take(&self, hub: &Hub, d: &Device, r: Reading) {
        let mut packets = self.packets.lock().unwrap();
        if let Some(counter) = r.counter {
            let key = format!("bthome:{}", d.id);
            let Ok(last) = hub.db.get::<u32>(&key) else { return };
            if last.is_some_and(|prev| prev >= counter) || hub.db.set(&key, &counter).is_err() {
                return;
            }
        }
        if let Some(n) = r.packet
            && packets.insert(d.id.clone(), n) == Some(n)
        {
            return;
        }
        if r.quiet {
            self.quiet.lock().unwrap().insert(d.id.clone());
        }
        let mut caps = d.capabilities.clone();
        caps.extend(r.caps.into_iter().filter(|c| !d.capabilities.iter().any(|old| old.id == c.id)));
        if caps.len() > d.capabilities.len() {
            let _ = hub.redefine(&d.id, Some(caps), None);
        }
        hub.report(&d.id, r.values);
    }

    fn expire(&self, hub: &Hub, now: i64) {
        let quiet = self.quiet.lock().unwrap();
        for d in hub.devices().iter().filter(|d| d.adapter == "bluetooth" && d.online && !quiet.contains(&d.id)) {
            if d.last_seen.is_none_or(|t| now.saturating_sub(t) >= 3_600_000) {
                hub.set_online(&d.id, false);
            }
        }
    }

    /// Airthings answers only when asked. Every connection costs battery, and radon changes slowly.
    async fn ask(&self, hub: &Hub) {
        let mut asked: HashMap<String, Instant> = HashMap::new();
        loop {
            sleep(Duration::from_secs(10)).await;
            for d in hub.devices().iter().filter(|d| d.adapter == "bluetooth" && d.config["uuid"] == AIRTHINGS) {
                if asked.get(&d.id).is_some_and(|t| t.elapsed() < Duration::from_secs(600)) {
                    continue;
                }
                asked.insert(d.id.clone(), Instant::now());
                match wave(&d.key).await {
                    Ok(r) => self.take(hub, d, r),
                    Err(e) => tracing::warn!("{}: {e:#}", d.name),
                }
            }
        }
    }
}

/// The one characteristic of an Airthings monitor that holds its readings; it is open to all.
async fn wave(address: &str) -> Result<Reading> {
    let (id, said) = radio::read(address, &WAVES).await?.context(SILENT)?;
    sensors::wave(id, &said).context(SILENT)
}

#[async_trait]
impl Adapter for Bluetooth {
    fn id(&self) -> &str {
        "bluetooth"
    }
    fn transport(&self) -> &str {
        "bluetooth"
    }

    async fn run(self: Arc<Self>, hub: Arc<Hub>) {
        let mut tick = interval(Duration::from_secs(60));
        let scanner = async {
            loop {
                let _ = radio::scan(&self, &hub).await;
                self.radio.send_replace(Some(false));
                sleep(Duration::from_secs(30)).await;
            }
        };
        let asker = self.ask(&hub);
        tokio::pin!(scanner, asker);
        loop {
            tokio::select! {
                _ = &mut scanner => return,
                _ = &mut asker => return,
                _ = tick.tick() => self.expire(&hub, now_ms())
            }
        }
    }

    async fn discover(&self, _: &Arc<Hub>, kind: Option<&str>, found: Sender<Candidate>) -> Result<()> {
        let mut radio = self.radio.subscribe();
        if radio.borrow().is_none() {
            timeout(Duration::from_secs(5), radio.changed()).await.context(RADIO)??;
        }
        ensure!(*radio.borrow() == Some(true), RADIO);
        let mut rx = self.found.subscribe();
        let mut seen = HashSet::new();
        let cached: Vec<_> =
            self.recent.lock().unwrap().values().filter(|f| f.at.elapsed() < Duration::from_secs(60)).filter_map(Frame::candidate).collect();
        let mut cached = cached.into_iter();
        while seen.len() < 256 {
            let c = if let Some(c) = cached.next() {
                c
            } else {
                tokio::select! {
                    _ = radio.changed() => bail!(RADIO),
                    event = rx.recv() => match event {
                        Ok(c) => c,
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(_) => break,
                    }
                }
            };
            if (kind.is_none_or(|k| k == c.kind) || !c.needs.is_empty()) && seen.insert(c.key.clone()) && found.send(c).await.is_err() {
                break;
            }
        }
        Ok(())
    }

    async fn pair(&self, _: &Arc<Hub>, mut c: Candidate, answers: Map<String, Value>) -> Result<Candidate> {
        if !c.needs.is_empty() {
            let ask = c.detail.clone().unwrap_or_default();
            let key = answers.get("bindKey").and_then(Value::as_str).filter(|s| s.len() == 32).context(ask.clone())?;
            let frame = self.recent.lock().unwrap().get(&c.key).cloned().context("Wake the sensor and search again.")?;
            let r = frame.read(Some(key), c.config["uuid"].as_u64().map(|id| id as u16)).context(ask)?;
            c.config["bindKey"] = key.into();
            c.kind = r.kind().into();
            c.capabilities = r.caps;
        }
        if c.config["uuid"] == AIRTHINGS {
            let r = wave(&c.key).await?;
            (c.kind, c.model, c.capabilities) = (r.kind().into(), Some(r.model.into()), r.caps);
        }
        Ok(c)
    }

    async fn attach(&self, hub: &Arc<Hub>, d: &Device) -> Result<()> {
        if let Some(f) = self.recent.lock().unwrap().get(&d.key).filter(|f| f.at.elapsed() < Duration::from_secs(60)) {
            self.report(hub, d, f);
        }
        Ok(())
    }

    async fn detach(&self, hub: &Arc<Hub>, d: &Device) {
        let _ = hub.db.lock().execute("DELETE FROM kv WHERE key=?1", [format!("bthome:{}", d.id)]);
        self.packets.lock().unwrap().remove(&d.id);
        // Another one may take its place under the same id.
        self.quiet.lock().unwrap().remove(&d.id);
    }

    async fn command(&self, _: &Arc<Hub>, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!("Bluetooth sensors only report readings.")
    }
}
