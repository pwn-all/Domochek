//! The hub's shared state. Adapters report into it; history, automations and browsers listen to it.

use crate::{
    adapters::{Adapter, makers::answered},
    db::Db,
    footage::{self, Footage},
    journal,
    model::{Candidate, Capability, Device, Need},
    plan::Plan,
    recorder::{self, Recorder, channel},
    settings::{MASK, Settings, Tariff},
};
use anyhow::{Context, Result, bail, ensure};
use futures_util::{StreamExt, stream::FuturesUnordered};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};
use tokio::sync::{broadcast, mpsc, watch};

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn new_id() -> String {
    hex::encode(rand::random::<[u8; 8]>())
}

/// Everything that happens, as sent to browsers and plugins.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum Event {
    Device {
        device: Device,
    },
    DeviceRemoved {
        id: String,
    },
    /// `state` holds only what changed.
    State {
        device_id: String,
        state: Map<String, Value>,
        online: bool,
        ts: i64,
    },
    Home {
        rev: i64,
    },
    Settings,
    Candidate {
        session: String,
        candidate: Candidate,
    },
    DiscoveryDone {
        session: String,
        errors: Vec<String>,
    },
    Notification {
        id: i64,
        t: i64,
        level: String,
        title: String,
        body: String,
        footage: Option<i64>,
        /// What it is about.
        device_id: Option<String>,
    },
    /// A camera noticed something, and its picture or clip is there.
    Footage {
        footage: Footage,
    },
    People,
    /// `first`: there was no earlier signal, so this is not a change. `again`: they were home already, and now their phone has
    /// said so itself. `others`: how many other people are home.
    Presence {
        person_id: String,
        name: String,
        home: bool,
        source: String,
        t: i64,
        first: bool,
        again: bool,
        others: u32,
    },
    Automations,
    Plugins,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StoredHome {
    pub rev: i64,
    pub home: Value,
}

struct Discovery {
    candidates: HashMap<String, Candidate>,
    started: i64,
}

/// A device that has said nothing for longer than this is no longer drawing its last known power.
/// shortcut: an hour suits everything seen so far, make it a device setting if some meter reports less often
const STALE_MS: i64 = 65 * 60_000;
/// How makers say that a washing machine, an oven or a coffee machine is through.
const DONE: [&str; 8] = ["done", "finished", "finish", "end", "ended", "program_ended", "complete", "completed"];

/// A cloud may move a page, but not send the hub, and what it carries, to somebody else or into the home network.
pub fn on_the_same_server() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|a| {
        let same = a.previous().last().is_some_and(|from| from.origin() == a.url().origin());
        if same && a.previous().len() < 5 { a.follow() } else { a.stop() }
    })
}

/// Locks, gates, and the door openers of intercoms.
fn way_in(d: &Device, cap: &str) -> bool {
    let (what, _) = channel(cap);
    what == "lock" || ["lock", "gate"].contains(&d.kind.as_str()) || d.kind == "camera" && what == "action"
}
/// Could this command let somebody in?
pub fn opens(d: &Device, cap: &str, value: &Value) -> bool {
    let shuts = channel(cap).0 == "lock" && value == true || ["close", "lock", "stop"].iter().any(|w| value == w) || value.as_f64() == Some(0.);
    way_in(d, cap) && !shuts
}

/// What a machine that has misheard, or somebody else's program, must not do without being asked: open the house, or heat
/// an oven nobody stands at.
pub fn needs_a_yes(d: &Device, cap: &str, value: &Value) -> bool {
    let cooks = ["stove", "microwave"].contains(&d.kind.as_str()) && ["on", "action"].contains(&channel(cap).0);
    opens(d, cap, value) || cooks && (value == true || value == "start")
}

pub struct Hub {
    pub db: Db,
    pub data_dir: PathBuf,
    pub http: reqwest::Client,
    pub events: broadcast::Sender<Event>,
    settings: watch::Sender<Arc<Settings>>,
    settings_lock: Mutex<()>,
    /// Lock order: devices, then recorder, then db.
    devices: RwLock<HashMap<String, Device>>,
    /// Devices whose state on disk is out of date.
    unsaved: Mutex<HashSet<String>>,
    adapters: RwLock<Vec<Arc<dyn Adapter>>>,
    discoveries: Mutex<HashMap<String, Discovery>>,
    home_lock: Mutex<()>,
    recorder: Recorder,
    stored: Mutex<Allowance>,
}

/// The longest text a device may show, in bytes.
const LONGEST: usize = 1000;
/// How often each may do something, by the minute.
#[derive(Default)]
pub struct Allowance(HashMap<String, (i64, u32)>);
impl Allowance {
    pub fn take(&mut self, who: &str, now: i64, most: u32) -> bool {
        let (minute, used) = self.0.entry(who.into()).or_default();
        if *minute != now / 60_000 {
            (*minute, *used) = (now / 60_000, 0);
        }
        *used += 1;
        *used <= most
    }
}

impl Hub {
    pub fn new(db: Db, data_dir: PathBuf) -> Result<Arc<Self>> {
        let settings: Settings = db.get("settings")?.unwrap_or_default();
        let recorder = Recorder::default();
        recorder.load(&db)?;
        let mut devices = HashMap::new();
        {
            let c = db.lock();
            let mut q = c.prepare("SELECT json, key, config, state, last_seen FROM devices")?;
            let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get(4)?)))?;
            for row in rows {
                let (json, key, config, state, last_seen) = row?;
                let mut d: Device = serde_json::from_str(&json)?;
                (d.key, d.config, d.state) = (key, serde_json::from_str(&config)?, serde_json::from_str(&state)?);
                (d.online, d.last_seen) = (false, last_seen);
                devices.insert(d.id.clone(), d);
            }
        }
        Ok(Arc::new(Self {
            db,
            data_dir,
            http: crate::net::client()
                .timeout(Duration::from_secs(10))
                .connect_timeout(Duration::from_secs(4))
                .redirect(on_the_same_server())
                .build()?,
            events: broadcast::channel(1024).0,
            settings: watch::channel(Arc::new(settings)).0,
            settings_lock: Mutex::default(),
            devices: RwLock::new(devices),
            unsaved: Mutex::default(),
            adapters: RwLock::default(),
            discoveries: Mutex::default(),
            home_lock: Mutex::default(),
            recorder,
            stored: Mutex::default(),
        }))
    }

    pub fn emit(&self, e: Event) {
        // An error only means nobody is listening right now.
        let _ = self.events.send(e);
    }

    // ── Settings ──────────────────────────────────────────────────────────────

    pub fn settings(&self) -> Arc<Settings> {
        self.settings.borrow().clone()
    }

    /// Resolves whenever settings change: `rx.changed().await`, then `rx.borrow_and_update()`.
    pub fn settings_changed(&self) -> watch::Receiver<Arc<Settings>> {
        self.settings.subscribe()
    }

    /// Works out the next settings from the current ones. Changes from two browsers never undo each other.
    pub fn change_settings(&self, f: impl FnOnce(&Settings) -> Result<Settings>) -> Result<()> {
        let _one_at_a_time = self.settings_lock.lock().unwrap();
        let next = f(&self.settings())?;
        next.validate()?;
        self.db.set("settings", &next)?;
        self.settings.send_replace(Arc::new(next));
        self.emit(Event::Settings);
        Ok(())
    }

    #[cfg(test)]
    pub fn save_settings(&self, next: Settings) -> Result<()> {
        self.change_settings(|_| Ok(next))
    }

    // ── Adapters ──────────────────────────────────────────────────────────────

    pub fn adapter(&self, id: &str) -> Option<Arc<dyn Adapter>> {
        self.adapters.read().unwrap().iter().find(|a| a.id() == id).cloned()
    }

    /// Starts an adapter and hands it the devices it owns.
    pub fn add_adapter(self: &Arc<Self>, a: Arc<dyn Adapter>) {
        self.adapters.write().unwrap().push(a.clone());
        let hub = self.clone();
        tokio::spawn(async move {
            tokio::spawn(a.clone().run(hub.clone()));
            for d in hub.devices().into_iter().filter(|d| d.adapter == a.id()) {
                if let Err(e) = a.attach(&hub, &d).await {
                    tracing::warn!("{} ({}): {e:#}", d.name, d.adapter);
                }
                if hub.device(&d.id).is_none() {
                    a.detach(&hub, &d).await; // removed while it was being attached
                }
            }
        });
    }

    /// Used when a plugin is disabled. The adapter stops its own work first.
    pub fn remove_adapter(&self, id: &str) {
        self.adapters.write().unwrap().retain(|a| a.id() != id);
        for d in self.devices().iter().filter(|d| d.adapter == id) {
            self.set_online(&d.id, false);
        }
    }

    // ── Devices ───────────────────────────────────────────────────────────────

    pub fn devices(&self) -> Vec<Device> {
        self.devices.read().unwrap().values().cloned().collect()
    }

    pub fn device(&self, id: &str) -> Option<Device> {
        self.devices.read().unwrap().get(id).cloned()
    }

    /// The device an adapter knows under its own `key`.
    pub fn device_by_key(&self, adapter: &str, key: &str) -> Option<Device> {
        self.devices.read().unwrap().values().find(|d| d.adapter == adapter && d.key == key).cloned()
    }

    fn insert(&self, d: &Device) -> Result<()> {
        self.db.lock().execute(
            "INSERT INTO devices(id, adapter, key, json, config, state, last_seen) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![d.id, d.adapter, d.key, definition(d)?, d.config.to_string(), serde_json::to_string(&d.state)?, d.last_seen],
        )?;
        Ok(())
    }

    /// New readings from an adapter. Values equal to the current ones still count as a sign of life.
    /// Keys that are not capabilities of the device are ignored.
    pub fn report(&self, id: &str, values: Map<String, Value>) {
        let now = now_ms();
        let settings = self.settings();
        let mut changed = Map::new();
        let mut was = None;
        let device = {
            let mut all = self.devices.write().unwrap();
            let Some(d) = all.get_mut(id) else { return };
            if values.contains_key("status") {
                was = d.state.get("status").cloned();
            }
            let came_back = !d.online;
            (d.online, d.last_seen) = (true, Some(now));
            for (k, v) in values {
                let Some(cap) = d.capabilities.iter().find(|c| c.id == k) else { continue };
                if v.is_null() {
                    // It does not know any more: a jammed lock must not go on being shown as locked.
                    if d.state.remove(&k).is_some() {
                        changed.insert(k, v);
                    }
                    continue;
                }
                let v = match cap.kind.as_str() {
                    "action" => continue,
                    "number" => match v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())) {
                        Some(n) if n.is_finite() => json!(n),
                        _ => continue,
                    },
                    "bool" if !v.is_boolean() => continue,
                    "enum" | "text" if v.as_str().is_none_or(|s| s.len() > LONGEST) => continue,
                    _ if v.to_string().len() > LONGEST + 2 => continue,
                    _ => v,
                };
                if let Some(n) = v.as_f64() {
                    self.recorder.number(id, &k, n, now, false);
                    match channel(&k).0 {
                        "energy" | "energy_export" => self.recorder.counter(id, &k, n, now, &settings.tariff),
                        "water" | "gas" => {
                            let own = Tariff { price: d.price.unwrap_or(0.0), ..Default::default() };
                            self.recorder.counter(id, &k, n, now, &own)
                        }
                        _ => {}
                    }
                }
                if d.state.get(&k) != Some(&v) {
                    // What changes faster than this is noise, or somebody who wants the disk full.
                    if cap.kind != "number"
                        && self.stored.lock().unwrap().take(id, now, 120)
                        && let Err(e) = recorder::change(&self.db, id, &k, &v, now)
                    {
                        tracing::error!("history: {e:#}");
                    }
                    d.state.insert(k.clone(), v.clone());
                    changed.insert(k, v);
                }
            }
            self.unsaved.lock().unwrap().insert(id.into());
            if changed.is_empty() && !came_back {
                return;
            }
            d.clone()
        };
        self.integrate(&device, now, &settings);
        // Nobody should have to write an automation to hear about these.
        for (cap, title) in [("leak", "Water detected"), ("gas_leak", "Gas detected"), ("smoke", "Smoke detected")] {
            // A sensor that flutters, or a plugin that wants to, must not bury everything else.
            if changed.get(cap) == Some(&Value::Bool(true)) && self.stored.lock().unwrap().take(&format!("{id} {cap}"), now, 5) {
                self.notify_with("alarm", title, &device.name, None, Some(id));
            }
        }
        // The first report after pairing is not news.
        let done = |v: &Value| v.as_str().is_some_and(|s| DONE.contains(&s.to_lowercase().as_str()));
        if was.is_some_and(|v| !done(&v)) && changed.get("status").is_some_and(done) {
            self.notify_with("info", "The programme has finished", &device.name, None, Some(id));
        }
        if device.kind == "camera"
            && let Err(e) = footage::notice(self, id, &changed, now)
        {
            tracing::error!("camera events: {e:#}");
        }
        self.emit(Event::State { device_id: device.id, state: changed, online: true, ts: now });
    }

    /// A camera, or a program that watches its picture, tells what is in front of it. What it can tell apart becomes a reading of its own.
    pub fn noticed(&self, id: &str, label: &str, on: bool) {
        let Some(d) = self.device(id) else { return };
        let lacks = |cap: &str| !d.capabilities.iter().any(|c| c.id == cap);
        let mut caps = d.capabilities.clone();
        caps.extend(
            [label, "motion"].iter().enumerate().filter(|(i, l)| lacks(l) && (*i == 0 || label != "motion")).map(|(_, l)| Capability::bool(l)),
        );
        if caps.len() > d.capabilities.len()
            && let Err(e) = self.redefine(id, Some(caps), None)
        {
            return tracing::warn!("{}: {e:#}", d.name);
        }
        let others = footage::SEEN.iter().any(|l| *l != label && *l != "motion" && d.state.get(*l) == Some(&Value::Bool(true)));
        self.report(id, Map::from_iter([(label.into(), json!(on)), ("motion".into(), json!(on || others))]));
    }

    fn integrate(&self, d: &Device, now: i64, settings: &Settings) {
        for c in &d.capabilities {
            if let ("power", suffix) = channel(&c.id)
                && let Some(w) = d.state.get(&c.id).and_then(Value::as_f64)
            {
                self.recorder.power(d, suffix, w, now, &settings.tariff);
            }
        }
    }

    pub fn set_online(&self, id: &str, online: bool) {
        let now = now_ms();
        {
            let mut all = self.devices.write().unwrap();
            let Some(d) = all.get_mut(id) else { return };
            if d.online == online {
                return;
            }
            d.online = online;
        }
        self.emit(Event::State { device_id: id.into(), state: Map::new(), online, ts: now });
    }

    /// The physical device changed what it can do, or its adapter needs to remember something new.
    pub fn redefine(&self, id: &str, capabilities: Option<Vec<Capability>>, config: Option<Value>) -> Result<()> {
        self.edit(id, |d| {
            if let Some(c) = capabilities {
                d.capabilities = c;
            }
            if let Some(c) = config {
                d.config = c;
            }
        })
        .map(drop)
    }

    /// Its hub or bridge describes it anew. What has become a way into the house is treated like one from now on.
    pub fn describe(&self, id: &str, c: &Candidate) -> Result<()> {
        self.redefine(id, Some(c.capabilities.clone()), Some(c.config.clone()))?;
        if ["lock", "gate"].contains(&c.kind.as_str()) && self.device(id).is_some_and(|d| d.kind != c.kind) {
            self.edit(id, |d| d.kind = c.kind.clone())?;
        }
        Ok(())
    }

    pub fn edit(&self, id: &str, f: impl FnOnce(&mut Device)) -> Result<Device> {
        let d = {
            // Held to the end, so two edits cannot overwrite each other and a removed device stays removed.
            let mut all = self.devices.write().unwrap();
            let live = all.get_mut(id).context("no such device")?;
            let mut next = live.clone();
            f(&mut next);
            let sql = "UPDATE devices SET key=?2, json=?3, config=?4, adapter=?5 WHERE id=?1";
            self.db.lock().execute(sql, params![id, next.key, definition(&next)?, next.config.to_string(), next.adapter])?;
            *live = next;
            live.clone()
        };
        self.emit(Event::Device { device: d.clone() });
        Ok(d)
    }

    /// A command in somebody's name. What can let people into the house is written down. `how`: command | automation | plugin
    pub async fn command_for(self: &Arc<Self>, who: &str, ip: &str, how: &str, id: &str, cap: &str, value: Value) -> Result<()> {
        let door = self.device(id).filter(|d| way_in(d, cap));
        let said = value.to_string();
        let done = self.command(id, cap, value).await;
        if let Some(d) = door {
            journal::note(&self.db, who, ip, how, &format!("{}: {cap} {said}", d.name), done.is_ok());
        }
        done
    }

    pub async fn command(self: &Arc<Self>, id: &str, cap: &str, value: Value) -> Result<()> {
        let d = self.device(id).context("no such device")?;
        let c = d.capabilities.iter().find(|c| c.id == cap).with_context(|| format!("{} has no “{cap}”", d.name))?;
        ensure!(c.writable, "“{cap}” of {} can only be read", d.name);
        match c.kind.as_str() {
            "bool" => ensure!(value.is_boolean(), "“{cap}” must be on or off"),
            "number" => {
                let n = value.as_f64().with_context(|| format!("“{cap}” must be a number"))?;
                ensure!(c.min.is_none_or(|m| n >= m) && c.max.is_none_or(|m| n <= m), "{n} is out of range for “{cap}”");
            }
            "enum" | "action" => ensure!(value.as_str().is_some_and(|v| c.options.iter().any(|o| o == v)), "{value} is not an option of “{cap}”"),
            _ => ensure!(value.is_string(), "“{cap}” must be text"),
        }
        let a = self.adapter(&d.adapter).with_context(|| format!("the integration “{}” is not running", d.adapter))?;
        tokio::time::timeout(Duration::from_secs(10), a.command(self, &d, cap, &value)).await.with_context(|| format!("{} did not answer", d.name))?
    }

    // ── Discovery and pairing ─────────────────────────────────────────────────

    /// The caller names the session, so it can listen for results before the search starts. `transport` may also be one
    /// adapter's id.
    pub fn discover(self: &Arc<Self>, session: String, transport: &str, kind: Option<String>) -> Result<()> {
        ensure!((8..=64).contains(&session.len()), "the search needs an id of 8 to 64 characters");
        let list: Vec<_> = self.adapters.read().unwrap().iter().filter(|a| a.transport() == transport || a.id() == transport).cloned().collect();
        ensure!(!list.is_empty(), "nothing can search over “{transport}” on this hub");
        {
            let mut all = self.discoveries.lock().unwrap();
            all.retain(|_, d| now_ms() - d.started < 30 * 60_000);
            all.insert(session.clone(), Discovery { candidates: HashMap::new(), started: now_ms() });
        }
        let (hub, id) = (self.clone(), session);
        tokio::spawn(async move {
            let (tx, mut rx) = mpsc::channel::<Candidate>(64);
            let mut jobs: FuturesUnordered<_> = list
                .iter()
                .map(|a| {
                    let (tx, hub, kind) = (tx.clone(), hub.clone(), kind.clone());
                    async move {
                        match tokio::time::timeout(Duration::from_secs(12), a.discover(&hub, kind.as_deref(), tx)).await {
                            Ok(Err(e)) => Some(format!("{e:#}")),
                            _ => None,
                        }
                    }
                })
                .collect();
            drop(tx);
            let mut errors = vec![];
            loop {
                tokio::select! {
                    biased;
                    Some(mut c) = rx.recv() => {
                        c.device_id = hub.device_by_key(&c.adapter, &c.key).map(|d| d.id);
                        if let Some(s) = hub.discoveries.lock().unwrap().get_mut(&id) {
                            s.candidates.insert(c.key.clone(), c.clone());
                        }
                        hub.emit(Event::Candidate { session: id.clone(), candidate: c });
                    }
                    Some(e) = jobs.next() => errors.extend(e),
                    else => break,
                }
            }
            hub.emit(Event::DiscoveryDone { session: id, errors });
        });
        Ok(())
    }

    /// Connects to something that a search has found and that is not on the hub yet.
    async fn pair(self: &Arc<Self>, session: &str, key: &str, answers: Map<String, Value>) -> Result<(Arc<dyn Adapter>, Candidate, Pairing)> {
        let found = self.discoveries.lock().unwrap().get(session).and_then(|s| s.candidates.get(key).cloned());
        let mut c = found.context("this search has expired, search again")?;
        for n in c.needs.iter().filter(|n| !n.optional) {
            ensure!(answers.get(&n.id).and_then(Value::as_str).is_some_and(|v| !v.trim().is_empty()), "“{}” is required", n.label);
        }
        let a = self.adapter(&c.adapter).context("the integration is not running")?;
        let asked = Pairing { config: c.config.clone(), candidate: c.clone(), answers: answers.clone() };
        c = tokio::time::timeout(a.patience(), a.pair(self, c, answers)).await.context("the device did not answer in time")??;
        if let Some(d) = self.device_by_key(&c.adapter, &c.key) {
            bail!("already added as “{}”", d.name);
        }
        Ok((a, c, asked))
    }

    pub async fn add_device(
        self: &Arc<Self>,
        session: &str,
        key: &str,
        name: Option<String>,
        kind: Option<String>,
        answers: Map<String, Value>,
    ) -> Result<Device> {
        let (a, c, asked) = self.pair(session, key, answers).await?;
        let d = Device {
            id: new_id(),
            name: name.filter(|n| !n.trim().is_empty()).unwrap_or(c.name),
            kind: kind.unwrap_or(c.kind),
            adapter: c.adapter,
            model: c.model,
            key: c.key,
            config: c.config,
            capabilities: c.capabilities,
            price: None,
            online: true,
            last_seen: Some(now_ms()),
            state: Map::new(),
        };
        self.insert(&d)?;
        // What is behind a maker's link has its address and keys there.
        if !asked.candidate.needs.is_empty() && d.config["link"].is_null() {
            self.db.set(&pairing_key(&d.id), &asked)?;
        }
        self.devices.write().unwrap().insert(d.id.clone(), d.clone());
        self.emit(Event::Device { device: d.clone() });
        let attached = a.attach(self, &d).await;
        if let Err(e) = attached {
            self.remove_device(&d.id).await?;
            return Err(e);
        }
        match self.device(&d.id) {
            Some(d) => Ok(d),
            None => {
                a.detach(self, &d).await;
                bail!("no such device")
            }
        }
    }

    /// Another device takes the place of this one. The name, the room, the automations and the history stay.
    pub async fn replace_device(self: &Arc<Self>, id: &str, session: &str, key: &str, answers: Map<String, Value>) -> Result<Device> {
        let old = self.device(id).context("no such device")?;
        let (a, c, asked) = self.pair(session, key, answers).await?;
        ensure!(c.adapter != "demo" || old.adapter == "demo", "A virtual device cannot take the place of a real one.");
        let new = Device {
            adapter: c.adapter,
            model: c.model,
            key: c.key,
            config: c.config,
            capabilities: c.capabilities,
            online: true,
            last_seen: Some(now_ms()),
            state: Map::new(),
            ..old.clone()
        };
        let before = self.adapter(&old.adapter);
        if let Some(b) = &before {
            b.detach(self, &old).await;
        }
        // Every meter begins at a number of its own: nobody used the jump between two of them.
        let meters: &[&str] = &["counters"];
        // And what a virtual device has made up is not the past of a real one.
        let invented = old.adapter == "demo" && new.adapter != "demo";
        let attached = match self.swap(&new, if invented { &HISTORY } else { meters }) {
            Ok(()) => a.attach(self, &new).await,
            Err(e) => Err(e),
        };
        if let Err(e) = attached {
            // The old one goes on as if nothing had happened.
            a.detach(self, &new).await;
            self.swap(&old, meters)?;
            if let Some(b) = before {
                b.attach(self, &old).await?;
            }
            return Err(e);
        }
        if asked.candidate.needs.is_empty() || !new.config["link"].is_null() {
            self.db.lock().execute("DELETE FROM kv WHERE key=?1", [pairing_key(id)])?;
        } else {
            self.db.set(&pairing_key(id), &asked)?;
        }
        if invented && let Err(e) = footage::sweep(self) {
            tracing::error!("camera events: {e:#}");
        }
        match self.device(id) {
            Some(d) => Ok(d),
            None => {
                a.detach(self, &new).await;
                bail!("no such device")
            }
        }
    }

    /// Changes everything of a device but what its owner has given it, and forgets what these tables hold about it.
    fn swap(&self, to: &Device, tables: &[&str]) -> Result<()> {
        self.edit(&to.id, |d| *d = Device { name: d.name.clone(), kind: d.kind.clone(), price: d.price, ..to.clone() })?;
        self.unsaved.lock().unwrap().insert(to.id.clone());
        self.save_history()?;
        for table in tables {
            self.db.lock().execute(&format!("DELETE FROM {table} WHERE device_id=?1"), [&to.id])?;
        }
        self.recorder.forget(&to.id);
        Ok(())
    }

    fn pairing(&self, d: &Device) -> Result<Option<Pairing>> {
        let Some(mut p) = self.db.get::<Pairing>(&pairing_key(&d.id))? else { return Ok(None) };
        // An address the adapter has followed since then is worth more than the one it was found at.
        for (k, v) in p.config.as_object_mut().into_iter().flatten().chain(p.answers.iter_mut()) {
            if let Some(now) = d.config.get(k).filter(|now| now.is_string()) {
                *v = now.clone();
            }
        }
        p.candidate.config = p.config.clone();
        Ok(Some(p))
    }

    /// The connection form of a device that was asked something when it was added. Secrets stay here.
    pub fn connection(&self, id: &str) -> Result<Vec<Need>> {
        let d = self.device(id).context("no such device")?;
        let Some(p) = self.pairing(&d)? else { return Ok(vec![]) };
        let shown = |mut n: Need| {
            let v = p.answers.get(&n.id).and_then(Value::as_str).unwrap_or_default();
            n.value = (!v.is_empty()).then(|| if n.secret { MASK } else { v }.to_string());
            n
        };
        Ok(p.candidate.needs.into_iter().map(shown).collect())
    }

    /// Pairs a device again with other answers: a new address, a changed password. Its name, place and history stay.
    pub async fn reconnect(self: &Arc<Self>, id: &str, given: &Map<String, Value>) -> Result<()> {
        let old = self.device(id).context("no such device")?;
        let mut p = self.pairing(&old)?.context("this device has no connection settings")?;
        let answers = answered(&p.candidate.needs, &p.answers, given)?;
        let a = self.adapter(&old.adapter).context("the integration is not running")?;
        let again = a.pair(self, p.candidate.clone(), answers.clone());
        let c = tokio::time::timeout(a.patience(), again).await.context("the device did not answer in time")??;
        if let Some(d) = self.device_by_key(&old.adapter, &c.key).filter(|d| d.id != id) {
            bail!("already added as “{}”", d.name);
        }
        let new = self.edit(id, |d| (d.key, d.model, d.config, d.capabilities) = (c.key, c.model, c.config, c.capabilities))?;
        p.answers = answers;
        self.db.set(&pairing_key(id), &p)?;
        a.detach(self, &old).await;
        a.attach(self, &new).await?;
        if self.device(id).is_none() {
            a.detach(self, &new).await;
        }
        Ok(())
    }

    /// The price per cubic metre of a water or gas meter. What was counted while there was none gets it too.
    pub fn set_price(&self, id: &str, price: f64) -> Result<()> {
        ensure!(price.is_finite() && price >= 0.0, "prices must be numbers");
        self.save_history()?;
        self.edit(id, |d| d.price = (price > 0.0).then_some(price))?;
        let sql = "UPDATE energy SET cost=kwh*?2 WHERE device_id=?1 AND cap IN ('water', 'gas') AND cost=0";
        self.db.lock().execute(sql, params![id, price])?;
        Ok(())
    }

    /// Removes the device together with its history and its share of past energy totals.
    pub async fn remove_device(self: &Arc<Self>, id: &str) -> Result<()> {
        let d = {
            let mut all = self.devices.write().unwrap();
            ensure!(all.contains_key(id), "no such device");
            let mut c = self.db.lock();
            let tx = c.transaction()?;
            tx.execute("DELETE FROM devices WHERE id=?1", [id])?;
            tx.execute("DELETE FROM kv WHERE key=?1", [pairing_key(id)])?;
            for table in HISTORY {
                tx.execute(&format!("DELETE FROM {table} WHERE device_id=?1"), [id])?;
            }
            tx.commit()?;
            drop(c);
            // Nothing is forgotten unless the disk agreed to forget it too.
            self.recorder.forget(id);
            all.remove(id).context("no such device")?
        };
        self.emit(Event::DeviceRemoved { id: id.into() });
        // What a camera saw goes with it, at once.
        if let Err(e) = footage::sweep(self) {
            tracing::error!("camera events: {e:#}");
        }
        if let Some(a) = self.adapter(&d.adapter) {
            a.detach(self, &d).await;
        }
        Ok(())
    }

    // ── Home model ────────────────────────────────────────────────────────────

    pub fn home(&self) -> Result<StoredHome> {
        Ok(self.db.get("home")?.unwrap_or(StoredHome { rev: 0, home: Value::Null }))
    }

    /// Returns the new revision, or None when someone else saved after `rev`.
    pub fn save_home(&self, rev: i64, home: Value) -> Result<Option<i64>> {
        let plan = Plan::deserialize(&home).context("the plan is not valid")?;
        ensure!(plan.levels.len() <= 20, "too many levels");
        let _one_at_a_time = self.home_lock.lock().unwrap();
        if self.home()?.rev != rev {
            return Ok(None);
        }
        self.db.set("home", &StoredHome { rev: rev + 1, home })?;
        self.emit(Event::Home { rev: rev + 1 });
        Ok(Some(rev + 1))
    }

    pub fn plan(&self) -> Result<Plan> {
        let home = self.home()?.home;
        Ok(if home.is_null() { Plan::default() } else { Plan::deserialize(&home)? })
    }

    /// Room of every placed device.
    pub fn rooms(&self) -> Result<HashMap<String, Option<String>>> {
        Ok(self.plan()?.levels.into_iter().flat_map(|l| l.placements).filter_map(|p| Some((p.device_id?, p.room_id))).collect())
    }

    // ── Notifications ─────────────────────────────────────────────────────────

    /// `level`: info | warning | alarm
    pub fn notify(&self, level: &str, title: &str, body: &str) {
        self.notify_with(level, title, body, None, None)
    }

    /// With the picture of what a camera has just noticed, and the device it is about.
    pub fn notify_with(&self, level: &str, title: &str, body: &str, footage: Option<i64>, device: Option<&str>) {
        let t = now_ms();
        let id = {
            let c = self.db.lock();
            let sql = "INSERT INTO notifications(t, level, title, body, footage, device_id) VALUES(?1,?2,?3,?4,?5,?6)";
            match c.execute(sql, params![t, level, title, body, footage, device]) {
                Ok(_) => c.last_insert_rowid(),
                Err(e) => return tracing::error!("notification: {e}"),
            }
        };
        let device_id = device.map(String::from);
        self.emit(Event::Notification { id, t, level: level.into(), title: title.into(), body: body.into(), footage, device_id });
    }

    // ── Housekeeping ──────────────────────────────────────────────────────────

    /// Once a minute: sample every numeric value that is still current.
    pub fn sample(&self) {
        let (now, settings) = (now_ms(), self.settings());
        let all = self.devices.read().unwrap();
        for d in all.values().filter(|d| d.online && d.last_seen.is_some_and(|t| now - t < STALE_MS)) {
            for c in d.capabilities.iter().filter(|c| c.kind == "number") {
                if let Some(n) = d.state.get(&c.id).and_then(Value::as_f64) {
                    self.recorder.number(&d.id, &c.id, n, now, true);
                }
            }
            self.integrate(d, now, &settings);
        }
    }

    /// Writes measurements, so that a question about the past sees the latest ones.
    pub fn save_history(&self) -> Result<()> {
        self.recorder.flush(&self.db)
    }

    /// Writes everything that so far is only in memory.
    pub fn flush(&self) -> Result<()> {
        self.save_history()?;
        let ids = std::mem::take(&mut *self.unsaved.lock().unwrap());
        let write = || -> Result<()> {
            let all = self.devices.read().unwrap();
            let mut c = self.db.lock();
            let tx = c.transaction()?;
            for d in ids.iter().filter_map(|id| all.get(id)) {
                tx.execute("UPDATE devices SET state=?2, last_seen=?3 WHERE id=?1", params![d.id, serde_json::to_string(&d.state)?, d.last_seen])?;
            }
            Ok(tx.commit()?)
        };
        write().inspect_err(|_| self.unsaved.lock().unwrap().extend(ids.iter().cloned()))
    }

    #[cfg(test)]
    pub fn insert_for_test(&self, d: Device) {
        self.insert(&d).unwrap();
        self.devices.write().unwrap().insert(d.id.clone(), d);
    }
}

/// The tables that hold the past of a device.
const HISTORY: [&str; 5] = ["samples", "changes", "energy", "counters", "footage"];

/// What was found and answered when a device was added: enough to do it again with other answers.
#[derive(Serialize, Deserialize)]
struct Pairing {
    candidate: Candidate,
    /// Kept apart: a candidate never serializes its own.
    config: Value,
    answers: Map<String, Value>,
}

fn pairing_key(device: &str) -> String {
    format!("pairing:{device}")
}

/// What is saved when the owner edits a device; readings are saved separately by `flush`.
fn definition(d: &Device) -> Result<String> {
    Ok(serde_json::to_string(&Device { state: Map::new(), online: false, last_seen: None, ..d.clone() })?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plug(hub: &Hub, caps: &[&str]) {
        hub.insert_for_test(Device {
            id: "p".into(),
            name: "Plug".into(),
            kind: "plug".into(),
            adapter: "test".into(),
            model: None,
            key: "k".into(),
            config: Value::Null,
            capabilities: caps.iter().map(|c| Capability::number(c, "")).collect(),
            price: None,
            online: true,
            last_seen: Some(now_ms()),
            state: Map::new(),
        });
    }
    fn used(hub: &Hub) -> f64 {
        hub.save_history().unwrap();
        hub.db.lock().query_row("SELECT total(kwh) FROM energy", [], |r| r.get(0)).unwrap()
    }

    #[tokio::test]
    async fn a_silent_plug_stops_counting_and_channels_add_up() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        plug(&hub, &["power", "energy_2"]);
        hub.report("p", json!({ "power": 1000.0, "energy_2": 5.0 }).as_object().unwrap().clone());
        hub.report("p", json!({ "energy_2": 6.0 }).as_object().unwrap().clone());
        let counted = used(&hub);
        assert!((counted - 1.0).abs() < 0.001, "{counted}");
        hub.devices.write().unwrap().get_mut("p").unwrap().last_seen = Some(now_ms() - STALE_MS - 1);
        hub.sample();
        tokio::time::sleep(Duration::from_millis(30)).await;
        hub.sample();
        assert_eq!(used(&hub), counted, "no new reading, no new energy");
    }

    #[tokio::test]
    async fn water_is_counted_apart_from_electricity() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        plug(&hub, &["water", "energy"]);
        for (water, kwh) in [(10.0, 100.0), (10.5, 103.0)] {
            hub.report("p", Map::from_iter([("water".into(), json!(water)), ("energy".into(), json!(kwh))]));
        }
        let today = || crate::stats::report(&hub, "day", None, chrono::Local::now().naive_local()).unwrap();
        let (r, w) = (today(), &today().volumes[0]);
        assert_eq!((r.total.consumption, r.volumes.len(), w.cap, w.total, w.cost), (3.0, 1, "water", 0.5, 0.0));
        assert_eq!(w.buckets.iter().sum::<f64>(), 0.5);
        hub.set_price("p", 4.0).unwrap();
        assert_eq!(today().volumes[0].cost, 2.0, "the first price counts for what came before it");
        assert!(hub.set_price("p", -1.0).is_err());
    }

    #[tokio::test]
    async fn another_device_takes_the_place_of_a_broken_one() {
        struct Shelf(&'static str);
        #[async_trait::async_trait]
        impl Adapter for Shelf {
            fn id(&self) -> &str {
                self.0
            }
            fn transport(&self) -> &str {
                self.0
            }
            async fn discover(&self, _: &Arc<Hub>, _: Option<&str>, _: mpsc::Sender<Candidate>) -> Result<()> {
                Ok(())
            }
            async fn attach(&self, hub: &Arc<Hub>, d: &Device) -> Result<()> {
                let counted = d.config["water"].as_f64().context("it does not answer")?;
                hub.report(&d.id, Map::from_iter([("water".into(), json!(counted))]));
                Ok(())
            }
            async fn command(&self, _: &Arc<Hub>, _: &Device, _: &str, _: &Value) -> Result<()> {
                Ok(())
            }
        }
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        for adapter in ["test", "demo"] {
            hub.add_adapter(Arc::new(Shelf(adapter)));
        }
        plug(&hub, &["water"]);
        hub.edit("p", |d| d.price = Some(4.0)).unwrap();
        let reads = |v: f64| hub.report("p", Map::from_iter([("water".into(), json!(v))]));
        reads(10.0);
        reads(11.0);
        let shelf = [("mute", "test", Value::Null), ("fresh", "test", json!({ "water": 500.0 })), ("toy", "demo", json!({ "water": 1.0 }))];
        let candidates = shelf.map(|(key, adapter, config)| {
            let c = Candidate {
                key: key.into(),
                adapter: adapter.into(),
                name: "New".into(),
                model: None,
                kind: "other".into(),
                detail: None,
                capabilities: vec![Capability::number("water", "")],
                needs: vec![],
                device_id: None,
                config,
            };
            (key.to_string(), c)
        });
        hub.discoveries.lock().unwrap().insert("s".into(), Discovery { candidates: HashMap::from(candidates), started: now_ms() });
        let replace = |key: &'static str| hub.replace_device("p", "s", key, Map::new());

        assert!(replace("mute").await.is_err());
        let kept = hub.device("p").unwrap();
        assert_eq!((kept.key.as_str(), &kept.state["water"]), ("k", &json!(11.0)), "the old one stays when the new one fails");
        assert!(replace("toy").await.is_err(), "nothing real becomes virtual");

        let d = replace("fresh").await.unwrap();
        assert_eq!((d.id.as_str(), d.name.as_str(), d.kind.as_str(), d.price, d.key.as_str()), ("p", "Plug", "plug", Some(4.0), "fresh"));
        reads(502.0);
        assert_eq!(used(&hub), 3.0, "what both have counted, without the jump from 11 to 500");
        assert!(replace("fresh").await.is_err(), "it is on the hub already");

        hub.edit("p", |d| (d.adapter, d.key) = ("demo".into(), "toy".into())).unwrap();
        replace("fresh").await.unwrap();
        assert_eq!(used(&hub), 0.0, "an invented past goes with a virtual device");
        hub.flush().unwrap();
        let stored: (String, String) = hub.db.lock().query_row("SELECT adapter, key FROM devices", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(stored, ("test".into(), "fresh".into()));
    }

    #[tokio::test]
    async fn an_alarm_is_told_once() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        plug(&hub, &["leak"]);
        hub.edit("p", |d| d.capabilities[0].kind = "bool".into()).unwrap();
        for wet in [false, true, true] {
            hub.report("p", Map::from_iter([("leak".into(), json!(wet))]));
        }
        let told: Vec<String> =
            hub.db.lock().prepare("SELECT title FROM notifications").unwrap().query_map([], |r| r.get(0)).unwrap().flatten().collect();
        assert_eq!(told, ["Water detected"]);
    }

    #[tokio::test]
    async fn a_finished_programme_is_told_and_actions_are_checked() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        plug(&hub, &["status", "action"]);
        hub.edit("p", |d| {
            d.capabilities[0].kind = "text".into();
            d.capabilities[1] = Capability { kind: "action".into(), options: vec!["start".into()], ..Capability::number("action", "").writable() };
        })
        .unwrap();
        for status in ["finished", "run", "finished", "Finished"] {
            hub.report("p", Map::from_iter([("status".into(), json!(status)), ("action".into(), json!("start"))]));
        }
        let told: i64 = hub.db.lock().query_row("SELECT count(*) FROM notifications", [], |r| r.get(0)).unwrap();
        assert_eq!((told, hub.device("p").unwrap().state.get("action")), (1, None), "a button has no state");
        assert!(hub.command("p", "action", json!("explode")).await.unwrap_err().to_string().contains("not an option"));
    }

    #[tokio::test]
    async fn a_device_that_talks_nonsense_does_not_fill_the_disk() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        plug(&hub, &["on", "title"]);
        hub.edit("p", |d| (d.capabilities[0].kind, d.capabilities[1].kind) = ("bool".into(), "text".into())).unwrap();
        for wrong in [json!({ "on": "yes" }), json!({ "title": { "a": 1 } }), json!({ "title": "x".repeat(LONGEST + 1) })] {
            hub.report("p", wrong.as_object().unwrap().clone());
        }
        assert!(hub.device("p").unwrap().state.is_empty());
        for i in 0..500 {
            hub.report("p", Map::from_iter([("on".into(), json!(i % 2 == 0))]));
        }
        assert_eq!(hub.device("p").unwrap().state["on"], false, "what it says now still counts");
        hub.report("p", Map::from_iter([("on".into(), Value::Null)]));
        assert_eq!(hub.device("p").unwrap().state.get("on"), None, "it does not know any more");
        let rows: i64 = hub.db.lock().query_row("SELECT count(*) FROM changes", [], |r| r.get(0)).unwrap();
        assert!((120..=240).contains(&rows), "{rows}");
    }

    #[tokio::test]
    async fn a_cloud_cannot_send_the_hub_to_somebody_else() {
        use axum::{Router, response::Redirect, routing::get};
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let victim = crate::adapters::makers::tests::served(Router::new().route("/open", get(|| async { "the door is open" }))).await;
        let there = format!("{victim}/open");
        let cloud = Router::new()
            .route("/moved", get(|| async { Redirect::temporary("/here") }))
            .route("/here", get(|| async { "here" }))
            .route("/away", get(move || async move { Redirect::temporary(&there) }));
        let cloud = crate::adapters::makers::tests::served(cloud).await;
        let ask = async |path: &str| hub.http.get(format!("{cloud}{path}")).send().await.unwrap();
        assert_eq!(ask("/moved").await.text().await.unwrap(), "here");
        assert_eq!(ask("/away").await.status().as_u16(), 307);
    }

    #[tokio::test]
    async fn a_removed_device_stays_removed_and_last_seen_is_kept() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        plug(&hub, &["power"]);
        hub.report("p", json!({ "power": 3.0 }).as_object().unwrap().clone());
        hub.flush().unwrap();
        let seen: i64 = hub.db.lock().query_row("SELECT last_seen FROM devices", [], |r| r.get(0)).unwrap();
        assert_eq!(Some(seen), hub.device("p").unwrap().last_seen);
        hub.remove_device("p").await.unwrap();
        assert!(hub.edit("p", |d| d.name = "Ghost".into()).is_err());
        hub.report("p", json!({ "power": 3.0 }).as_object().unwrap().clone());
        hub.flush().unwrap();
        let rows: i64 = hub.db.lock().query_row("SELECT (SELECT count(*) FROM devices) + (SELECT count(*) FROM samples)", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 0);
    }

    #[test]
    fn an_incomplete_plan_does_not_replace_a_good_one() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let _guard = rt.enter();
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        assert_eq!(hub.save_home(0, crate::plan::sample(&[])).unwrap(), Some(1));
        assert!(hub.save_home(1, json!({ "levels": [{ "id": "a", "placements": [] }] })).is_err());
        assert_eq!(hub.home().unwrap().rev, 1);
    }
}
