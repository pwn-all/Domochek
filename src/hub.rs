//! The hub's shared state. Adapters report into it; history, automations and browsers listen to it.

use crate::{
    adapters::{Adapter, makers::answered, pins},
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
    ops::RangeInclusive,
    path::PathBuf,
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};
use tokio::sync::{broadcast, mpsc, watch};

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// The same, for what is only measured: it goes on evenly when the clock of the hub is set.
pub fn steady_ms() -> i64 {
    static START: std::sync::LazyLock<(i64, std::time::Instant)> = std::sync::LazyLock::new(|| (now_ms(), std::time::Instant::now()));
    START.0 + START.1.elapsed().as_millis() as i64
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
    /// Somebody has read the notifications: they are read on every screen.
    Read,
    /// Somebody has arranged their cards: their other screens show them in the same way.
    Widgets {
        user: String,
        widgets: Vec<String>,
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

/// A device, or its power, that has said nothing for longer than this is no longer drawing its last known power.
/// shortcut: an hour suits everything seen so far, make it a device setting if some meter reports less often
pub const STALE_MS: i64 = 65 * 60_000;
/// What was told in this time still holds. A clock that was set back must not make it hold for longer.
fn fresh(now: i64) -> RangeInclusive<i64> {
    now - STALE_MS..=now + 60_000
}
/// Those who watch a picture repeat or take back within five minutes what they have seen.
const UNSEEN_MS: i64 = 10 * 60_000;
/// It was away. What flowed before that says nothing about now, and the balance of the house would count it: unknown until it is told.
fn forget_power(d: &mut Device) -> impl Iterator<Item = (String, Value)> + use<> {
    let old = d.capabilities.iter().filter(|c| recorder::flow(&d.kind, &c.id).is_some() && !c.setting && !c.writable);
    let old: Vec<String> = old.filter(|c| d.state.contains_key(&c.id)).map(|c| c.id.clone()).collect();
    old.iter().for_each(|k| drop(d.state.remove(k)));
    old.into_iter().map(|k| (k, Value::Null))
}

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
    pub recorder: Recorder,
    stored: Mutex<Allowance>,
    /// What is in front of the cameras: the camera, who says so, what it is, and when that was said last. Locked before the devices.
    seen: Mutex<HashMap<(String, &'static str, &'static str), i64>>,
    /// Held by every command that is under way.
    commands: tokio::sync::RwLock<()>,
    /// Held while a report is taken in and told on: the pages must hear of two of them in the order in which they were stored.
    reports: Mutex<()>,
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
            seen: Mutex::default(),
            commands: Default::default(),
            reports: Default::default(),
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
        let was = self.settings();
        if next.tariff != was.tariff {
            self.recorder.tariff_ended(&self.db, &was.tariff, None, now_ms())?;
        }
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

    /// Is this how things are, or only what was remembered from before a restart or a silence?
    pub fn is_current(&self, d: &Device, cap: &str) -> bool {
        d.online && self.recorder.heard(&d.id, cap) && !d.capabilities.iter().any(|c| c.id == cap && self.is_old(d, c, now_ms()))
    }
    /// Watts that nobody has told for long flow no more, though the voltage beside them is told. Nothing may well stay nothing.
    fn is_old(&self, d: &Device, c: &Capability, now: i64) -> bool {
        let watts = matches!(channel(&c.id).0, "power" | "power_export") && !c.setting && !c.writable;
        watts && d.state.get(&c.id).and_then(Value::as_f64).is_some_and(|w| w != 0.) && !self.recorder.flows(&d.id, &c.id, fresh(now))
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
        self.learn(id, values, true)
    }

    /// `alive`: the device itself has said so, and not the hub.
    pub fn learn(&self, id: &str, mut values: Map<String, Value>, alive: bool) {
        // The detectors of a camera and whoever watches its picture do not deny what the other one still sees.
        let told: Vec<_> = footage::SEEN.into_iter().filter(|l| values.contains_key(*l)).collect();
        // Held to the end, as in `noticed`.
        let mut seen = (!told.is_empty()).then(|| self.seen.lock().unwrap());
        let camera = seen.as_ref().and_then(|_| self.device(id)).filter(|d| d.kind == "camera");
        if let (Some(seen), Some(d)) = (&mut seen, camera) {
            let now = steady_ms();
            for l in &told {
                // It says when it is over, however long that takes.
                let one = (id.to_string(), "itself", *l);
                if values[*l] == true {
                    seen.insert(one, i64::MAX)
                } else {
                    seen.remove(&one)
                };
            }
            let others = |sees: &dyn Fn(&str) -> bool| {
                seen.iter().any(|((d, by, l), at)| d == id && *by != "itself" && sees(l) && now.saturating_sub(*at) < UNSEEN_MS)
            };
            let watched = others(&|l| l != "doorbell");
            for l in told.iter().filter(|l| **l != "doorbell") {
                // Whoever has gone silent denies nothing.
                if values[*l] != true && (others(&|x| x == *l) || *l == "motion" && watched) {
                    values.insert((*l).into(), json!(true));
                }
            }
            // `noticed` left it moving only for what has ended now.
            let on = |l: &str| values.get(l).or(d.state.get(l)).is_some_and(|v| *v == true);
            let still = footage::SEEN.iter().any(|l| !["motion", "doorbell"].contains(l) && on(l));
            let own = seen.contains_key(&(id.to_string(), "itself", "motion"));
            let mut ended = told.iter().filter(|l| **l != "doorbell" && values[**l] != true).peekable();
            if !values.contains_key("motion") && ended.peek().is_some() && on("motion") && !still && !watched && !own {
                // Whoever has gone silent does not know that it is over.
                let over = ended.any(|l| values[*l] == false);
                values.insert("motion".into(), if over { json!(false) } else { Value::Null });
            }
        }
        self.take(id, values, alive)
    }

    fn take(&self, id: &str, values: Map<String, Value>, alive: bool) {
        let _in_turn = self.reports.lock().unwrap();
        let now = now_ms();
        let settings = self.settings();
        let mut changed = Map::new();
        let mut was = None;
        let mut counters: Vec<(String, f64, Option<Tariff>)> = vec![];
        let device = {
            let mut all = self.devices.write().unwrap();
            let Some(d) = all.get_mut(id) else { return };
            if values.contains_key("status") {
                was = d.state.get("status").cloned();
            }
            let came_back = alive && !d.online;
            let mut told = false;
            if came_back {
                changed.extend(forget_power(d));
            }
            if alive {
                (d.online, d.last_seen) = (true, Some(now));
            }
            for (k, v) in values {
                let Some(cap) = d.capabilities.iter().find(|c| c.id == k) else { continue };
                let mut keep = |v: &Value| {
                    // What changes faster than this is noise, or somebody who wants the disk full.
                    if cap.kind != "number" && self.stored.lock().unwrap().take(id, now, 120) {
                        told = true;
                        if let Err(e) = recorder::change(&self.db, id, &k, v, now) {
                            tracing::error!("history: {e:#}");
                        }
                    }
                };
                if v.is_null() {
                    // It does not know any more: a jammed lock must not go on being shown as locked.
                    if d.state.remove(&k).is_some() {
                        keep(&v);
                        told |= cap.kind != "number";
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
                if alive {
                    self.recorder.hear(id, &k, now);
                }
                if let Some(n) = v.as_f64() {
                    self.recorder.number(id, &k, n, now, false);
                    match channel(&k).0 {
                        // What can be set is a wish or a limit, and nothing that was used.
                        _ if cap.setting || cap.writable => {}
                        // If the total goes one day, this one starts anew: until then nothing is missing.
                        "energy" | "energy_export" | "water" | "gas" if self.recorder.counted_in(id, &d.capabilities, cap) => {
                            self.recorder.begin(id, &k)
                        }
                        "energy" | "energy_export" if recorder::in_kwh(cap) => counters.push((k.clone(), n, None)),
                        "water" | "gas" if recorder::in_cubic(cap) => {
                            counters.push((k.clone(), n, Some(Tariff { price: d.price.unwrap_or(0.0), ..Default::default() })))
                        }
                        _ => {}
                    }
                }
                if d.state.get(&k) != Some(&v) {
                    keep(&v);
                    d.state.insert(k.clone(), v.clone());
                    changed.insert(k, v);
                }
            }
            // Numbers wait for a few minutes. A door that has opened must not seem to open anew after a power cut.
            if !told || remember(&self.db.lock(), d).inspect_err(|e| tracing::error!("state: {e:#}")).is_err() {
                self.unsaved.lock().unwrap().insert(id.into());
            }
            (!changed.is_empty() || came_back).then(|| d.clone())
        };
        // First what has flown until now: a counter that is back begins only after it.
        if let Some(d) = &device {
            self.integrate(d, now, &settings);
        }
        for (cap, n, own) in &counters {
            self.recorder.counter(id, cap, *n, now, own.as_ref().unwrap_or(&settings.tariff));
        }
        let Some(device) = device else { return };
        // Nobody should have to write an automation to hear about these.
        for (cap, title) in [("leak", "Water detected"), ("gas_leak", "Gas detected"), ("smoke", "Smoke detected")] {
            // A sensor that flutters, or a plugin that wants to, must not bury everything else.
            if changed.iter().any(|(k, v)| channel(k).0 == cap && *v == true) && self.stored.lock().unwrap().take(&format!("{id} {cap}"), now, 5) {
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
        self.emit(Event::State { device_id: device.id, state: changed, online: device.online, ts: device.last_seen.unwrap_or_default() });
    }

    /// A camera, or a program that watches its picture, tells what is in front of it. What it can tell apart becomes a reading of
    /// its own. One of them (`by`) does not deny what another one still sees.
    pub fn noticed(&self, id: &str, by: &'static str, label: &'static str, on: bool) {
        // Held to the end: of two that speak at once, the last word counts.
        let mut seen = self.seen.lock().unwrap();
        let (one, now) = ((id.to_string(), by, label), steady_ms());
        seen.retain(|other, at| *other != one && now.saturating_sub(*at) < UNSEEN_MS);
        if on {
            seen.insert(one, now);
        }
        let sees = |label: &str| seen.keys().any(|(d, _, l)| d == id && *l == label);
        let (on, moves) = (sees(label), sees("motion"));
        let Some(d) = self.device(id) else { return };
        let lacks = |cap: &str| !d.capabilities.iter().any(|c| c.id == cap);
        let mut caps = d.capabilities.clone();
        // A bell notices nobody: a camera that has only one is still looked at now and then.
        let also = (!["motion", "doorbell"].contains(&label)).then_some("motion");
        caps.extend([label].into_iter().chain(also).filter(|l| lacks(l)).map(Capability::bool));
        if caps.len() > d.capabilities.len()
            && let Err(e) = self.redefine(id, Some(caps), None)
        {
            return tracing::warn!("{}: {e:#}", d.name);
        }
        let others = footage::SEEN.iter().any(|l| ![label, "motion", "doorbell"].contains(l) && d.state.get(*l) == Some(&Value::Bool(true)));
        let moves = moves || others || on && label != "doorbell";
        // That somebody has left a camera which is not there is only the hub's own guess.
        self.take(id, Map::from_iter([(label.into(), json!(on)), ("motion".into(), json!(moves))]), on || d.online);
    }

    fn integrate(&self, d: &Device, now: i64, settings: &Settings) {
        let watts = |c: &Capability| {
            let told = !c.setting && !c.writable && c.unit.as_deref().is_none_or(|u| u == "W") && self.recorder.flows(&d.id, &c.id, fresh(now));
            let (_, way) = recorder::flow(&d.kind, &c.id)?;
            d.state.get(&c.id).and_then(Value::as_f64).filter(|_| told).map(|w| w * way)
        };
        let all: Vec<_> = d.capabilities.iter().filter_map(|c| Some((c, watts(c)?))).collect();
        // What flows through an outlet is in the total already.
        let (inside, own): (Vec<_>, Vec<_>) = all.iter().partition(|(c, _)| recorder::is_inside(c, &all));
        for (c, w) in &own {
            self.recorder.power(d, &c.id[5..], *w, now, &settings.tariff);
        }
        // Nor may a total that comes back count again what its outlets have told meanwhile.
        let silent =
            d.capabilities.iter().filter(|c| recorder::flow(&d.kind, &c.id).is_some() && own.iter().any(|(part, _)| recorder::in_total(c, part)));
        for c in inside.iter().map(|(c, _)| *c).chain(silent) {
            self.recorder.rest(&d.id, &c.id[5..]);
        }
    }

    pub fn set_online(&self, id: &str, online: bool) {
        // What its own detectors have seen they do not see any more, and whoever else watches it may end that.
        if !online {
            self.seen.lock().unwrap().retain(|(d, by, _), _| d != id || *by != "itself");
        }
        let _in_turn = self.reports.lock().unwrap();
        let (ts, state) = {
            let mut all = self.devices.write().unwrap();
            let Some(d) = all.get_mut(id) else { return };
            if online {
                // Not every device has readings: that it answers is a sign of life too.
                d.last_seen = Some(now_ms());
                self.unsaved.lock().unwrap().insert(id.into());
            }
            if d.online == online {
                return;
            }
            d.online = online;
            if !online {
                self.recorder.silence(id);
            }
            let state = if online { forget_power(d).collect() } else { Map::new() };
            // Readings that did not change were not told, so the pages cannot know when the last one came.
            (d.last_seen.unwrap_or_default(), state)
        };
        self.emit(Event::State { device_id: id.into(), state, online, ts });
    }

    /// The physical device changed what it can do, or its adapter needs to remember something new.
    pub fn redefine(&self, id: &str, capabilities: Option<Vec<Capability>>, config: Option<Value>) -> Result<()> {
        // 36 GJ are 10,000 kWh: nobody has used the difference. First the numbers, then the device, as in `swap`.
        let of = |c: &Capability| capabilities.iter().flatten().any(|new| new.id == c.id && new.unit != c.unit);
        // Nor what another counter brings into a sum: `<id>_of` in the config says what that is made of.
        let sums = |was: &Value, c: &Capability| {
            let of = format!("{}_of", c.id);
            config.as_ref().is_some_and(|new| !was[&of].is_null() && !new[&of].is_null() && was[&of] != new[&of])
        };
        // A total that goes leaves its parts to count for themselves: when it comes back it has what they have counted.
        let gone = |c: &Capability| {
            let new = capabilities.as_deref().unwrap_or_default();
            new.iter().all(|n| n.id != c.id) && new.iter().any(|n| recorder::in_total(c, n))
        };
        let measured = self.device(id).map(|d| d.capabilities.into_iter().filter(|c| of(c) || sums(&d.config, c) || gone(c)).collect::<Vec<_>>());
        let measured = measured.unwrap_or_default();
        if !measured.is_empty() {
            measured.iter().for_each(|c| self.recorder.begin(id, &c.id));
            self.save_history()?;
        }
        self.edit(id, |d| {
            if let Some(c) = capabilities {
                still(&mut d.state, &d.capabilities, &c);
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
            let sql = "UPDATE devices SET key=?2, json=?3, config=?4, adapter=?5, state=?6 WHERE id=?1";
            let state = serde_json::to_string(&next.state)?;
            self.db.lock().execute(sql, params![id, next.key, definition(&next)?, next.config.to_string(), next.adapter, state])?;
            *live = next;
            // Before the lock is gone, or a newer reading could be told first and then be taken back by this one.
            self.emit(Event::Device { device: live.clone() });
            live.clone()
        };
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

    /// Whether the device takes this value at all.
    pub fn check(&self, id: &str, cap: &str, value: &Value) -> Result<Device> {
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
        Ok(d)
    }

    pub async fn command(self: &Arc<Self>, id: &str, cap: &str, value: Value) -> Result<()> {
        // First, or a command that had to wait would still go to a device that has been replaced meanwhile.
        let _under_way = self.commands.read().await;
        let d = self.device(id).context("no such device")?;
        let a = self.adapter(&d.adapter);
        let done = async {
            if let Some(a) = &a {
                a.ready(self, &d, cap, &value).await?;
            }
            let d = self.check(id, cap, &value)?;
            a.with_context(|| format!("the integration “{}” is not running", d.adapter))?.command(self, &d, cap, &value).await
        };
        tokio::time::timeout(Duration::from_secs(10), done).await.with_context(|| format!("{} did not answer", d.name))?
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
            all.retain(|_, d| steady_ms() - d.started < 30 * 60_000);
            all.insert(session.clone(), Discovery { candidates: HashMap::new(), started: steady_ms() });
        }
        let (hub, id) = (self.clone(), session);
        tokio::spawn(async move {
            let (tx, mut rx) = mpsc::channel::<Candidate>(64);
            let mut jobs: FuturesUnordered<_> = list
                .iter()
                .map(|a| {
                    let (tx, hub, kind) = (tx.clone(), hub.clone(), kind.clone());
                    async move {
                        match tokio::time::timeout(a.searches(), a.discover(&hub, kind.as_deref(), tx)).await {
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
        let trial = pins::Trial::default();
        let pairing = trial.run(a.pair(self, c, answers));
        c = tokio::time::timeout(a.patience(), pairing).await.context("the device did not answer in time")??;
        if let Some(d) = self.device_by_key(&c.adapter, &c.key) {
            bail!("already added as “{}”", d.name);
        }
        trial.accepted(self, &c.key);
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
        // What a virtual device has made up is not the past of a real one.
        let invented = old.adapter == "demo" && new.adapter != "demo";
        let since = self.change_over(&old, &new, a.as_ref(), true).await?;
        if asked.candidate.needs.is_empty() || !new.config["link"].is_null() {
            self.db.lock().execute("DELETE FROM kv WHERE key=?1", [pairing_key(id)])?;
        } else {
            self.db.set(&pairing_key(id), &asked)?;
        }
        // Only now: until here the virtual one could have come back.
        if invented {
            // What is still in memory is the real one's: the numbers its meters began at above all. So is what it has told since it came.
            self.wipe(id, &["samples", "energy"], i64::MAX)?;
            self.wipe(id, &["changes", "footage"], since)?;
            if let Err(e) = footage::sweep(self) {
                tracing::error!("camera events: {e:#}");
            }
        }
        match self.device(id) {
            Some(d) => Ok(d),
            None => {
                a.detach(self, &new).await;
                bail!("no such device")
            }
        }
    }

    /// One device goes and `new`, of adapter `a`, takes its place. If it does not come, the old one goes on as if nothing had happened.
    /// Tells when it came.
    async fn change_over(self: &Arc<Self>, old: &Device, new: &Device, a: &dyn Adapter, other_meter: bool) -> Result<i64> {
        let before = self.adapter(&old.adapter);
        if let Some(b) = &before {
            b.detach(self, old).await;
        }
        // What the old one still answers to a command must not count as a reading of the new one.
        let quiet = self.commands.write().await;
        let counted = self.recorder.counted(&old.id);
        let (swapped, since) = (self.swap(new, other_meter), now_ms());
        drop(quiet);
        let attached = match swapped {
            Ok(()) => a.attach(self, new).await,
            Err(e) => Err(e),
        };
        let Err(e) = attached else {
            pins::camera_left(self, old);
            return Ok(since);
        };
        a.detach(self, new).await;
        self.swap(old, other_meter)?;
        if other_meter {
            self.recorder.go_on(counted);
        }
        if let Some(b) = before {
            b.attach(self, old).await?;
        }
        Err(e)
    }

    /// Changes everything of a device but what its owner has given it.
    fn swap(&self, to: &Device, other_meter: bool) -> Result<()> {
        // What the detector of the old one saw last, the new one will never take back.
        self.seen.lock().unwrap().retain(|(d, ..), _| *d != to.id);
        // A report of the old one that is still being counted comes to its end first.
        let _in_turn = self.reports.lock().unwrap();
        // Every meter begins at a number of its own: nobody used the jump between two of them. First the numbers, then the device: a
        // power cut in between must not leave a new meter with those of the old one.
        let forget = || self.recorder.forget(&to.id, || self.wipe(&to.id, &["counters"], i64::MAX));
        if other_meter {
            self.save_history()?;
            forget()?;
        }
        self.edit(&to.id, |d| *d = Device { name: d.name.clone(), kind: d.kind.clone(), price: d.price, ..to.clone() })?;
        self.unsaved.lock().unwrap().insert(to.id.clone());
        self.save_history()?;
        // The old one may have spoken once more meanwhile.
        if other_meter { forget() } else { Ok(()) }
    }

    /// Everything in these tables that is older than `before`, by the clock each of them keeps.
    fn wipe(&self, id: &str, tables: &[&str], before: i64) -> Result<()> {
        for table in tables {
            self.db.lock().execute(&format!("DELETE FROM {table} WHERE device_id=?1 AND t < ?2"), params![id, before])?;
        }
        Ok(())
    }

    fn pairing(&self, d: &Device) -> Result<Option<Pairing>> {
        let Some(mut p) = self.db.get::<Pairing>(&pairing_key(&d.id))? else { return Ok(None) };
        // Up to 0.1.1 a Shelly that was found by itself was not asked for its address, and nobody could tell it the new one.
        if d.adapter == "shelly" {
            if !p.candidate.needs.iter().any(|n| n.id == "host") {
                p.candidate.needs.insert(0, Need { id: "host".into(), label: "IP address or hostname".into(), optional: true, ..Default::default() });
            }
            p.answers.entry("host").or_insert(Value::Null);
        }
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
        let trial = pins::Trial::default();
        let again = trial.run(a.pair(self, Candidate { device_id: Some(id.into()), ..p.candidate.clone() }, answers.clone()));
        let c = tokio::time::timeout(a.patience(), again).await.context("the device did not answer in time")??;
        if let Some(d) = self.device_by_key(&old.adapter, &c.key).filter(|d| d.id != id) {
            bail!("already added as “{}”", d.name);
        }
        // As it is now: pairing may have taken half a minute.
        let old = self.device(id).context("no such device")?;
        trial.accepted(self, &old.key);
        let new = Device { key: c.key, model: c.model, config: c.config, capabilities: c.capabilities, ..old.clone() };
        // What answers at the new address may be another meter.
        let other = new.key != old.key;
        let mut new = if other { Device { state: Map::new(), ..new } } else { new };
        still(&mut new.state, &old.capabilities, &new.capabilities);
        self.change_over(&old, &new, a.as_ref(), other).await?;
        if self.device(id).is_none() {
            a.detach(self, &new).await;
            return Ok(());
        }
        p.answers = answers;
        self.db.set(&pairing_key(id), &p)
    }

    /// The price per cubic metre of a water or gas meter. What was counted while there was none gets it too.
    pub fn set_price(&self, id: &str, price: f64) -> Result<()> {
        ensure!(price.is_finite() && price >= 0.0, "prices must be numbers");
        self.save_history()?;
        let mut old = None;
        self.edit(id, |d| old = std::mem::replace(&mut d.price, (price > 0.0).then_some(price)))?;
        if let Some(price) = old.filter(|p| *p != price) {
            self.recorder.tariff_ended(&self.db, &Tariff { price, ..Default::default() }, Some(id), now_ms())?;
        }
        let sql = "UPDATE energy SET cost=kwh*?2 WHERE device_id=?1 AND cap IN ('water', 'gas') AND cost=0";
        self.db.lock().execute(sql, params![id, price])?;
        Ok(())
    }

    /// Removes the device together with its history and its share of past energy totals.
    pub async fn remove_device(self: &Arc<Self>, id: &str) -> Result<()> {
        let d = {
            let mut all = self.devices.write().unwrap();
            ensure!(all.contains_key(id), "no such device");
            self.recorder.forget(id, || {
                let mut c = self.db.lock();
                let tx = c.transaction()?;
                tx.execute("DELETE FROM devices WHERE id=?1", [id])?;
                tx.execute("DELETE FROM kv WHERE key=?1", [pairing_key(id)])?;
                for table in HISTORY {
                    tx.execute(&format!("DELETE FROM {table} WHERE device_id=?1"), [id])?;
                }
                Ok(tx.commit()?)
            })?;
            all.remove(id).context("no such device")?
        };
        self.seen.lock().unwrap().retain(|(d, ..), _| d != id);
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
        // Held until it is told: somebody may be reading them all at this moment.
        let c = self.db.lock();
        let id = {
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
        for d in all.values().filter(|d| d.online && d.last_seen.is_some_and(|t| fresh(now).contains(&t))) {
            for c in d.capabilities.iter().filter(|c| c.kind == "number" && !self.is_old(d, c, now)) {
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
                remember(&tx, d)?;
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

/// The last word of a reading that is gone would count for ever, in sums and in automations, and miles are no kilometres.
fn still(state: &mut Map<String, Value>, was: &[Capability], now: &[Capability]) {
    let same = |a: &Capability| now.iter().any(|b| (&a.id, &a.kind, &a.unit) == (&b.id, &b.kind, &b.unit));
    state.retain(|k, _| was.iter().any(|a| a.id == *k && same(a)));
}

fn remember(c: &rusqlite::Connection, d: &Device) -> Result<()> {
    c.execute("UPDATE devices SET state=?2, last_seen=?3 WHERE id=?1", params![d.id, serde_json::to_string(&d.state)?, d.last_seen])?;
    Ok(())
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

    #[tokio::test]
    async fn watts_nobody_tells_any_more_are_not_drawn_on() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        plug(&hub, &["power", "voltage"]);
        hub.edit("p", |d| d.state = json!({ "power": 900, "voltage": 230 }).as_object().unwrap().clone()).unwrap();
        hub.recorder.hear("p", "power", now_ms() - STALE_MS - 1000);
        hub.recorder.hear("p", "voltage", now_ms());
        hub.sample();
        hub.save_history().unwrap();
        let known = |cap: &str| -> i64 { hub.db.lock().query_row("SELECT count(*) FROM samples WHERE cap=?1", [cap], |r| r.get(0)).unwrap() };
        assert_eq!((known("power"), known("voltage")), (0, 1));
        let d = hub.device("p").unwrap();
        assert_eq!(["power", "voltage"].map(|cap| hub.is_current(&d, cap)), [false, true], "nor does an automation go by them");
        hub.report("p", json!({ "power": 0 }).as_object().unwrap().clone());
        hub.recorder.hear("p", "power", now_ms() - STALE_MS - 1000);
        assert!(hub.is_current(&hub.device("p").unwrap(), "power"), "nothing may well stay nothing");
    }

    #[tokio::test]
    async fn whoever_comes_back_has_to_tell_its_watts_anew() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        plug(&hub, &["power", "voltage"]);
        let says = |v: Value| hub.report("p", v.as_object().unwrap().clone());
        let state = || Value::Object(hub.device("p").unwrap().state);
        says(json!({ "power": 3200, "voltage": 230 }));
        hub.set_online("p", false);
        assert_eq!(state(), json!({ "power": 3200.0, "voltage": 230.0 }), "shown as the last one known");
        says(json!({ "voltage": 231 }));
        assert_eq!(state(), json!({ "voltage": 231.0 }));
        says(json!({ "power": 40 }));
        hub.set_online("p", false);
        hub.set_online("p", true);
        assert_eq!(state(), json!({ "voltage": 231.0 }));
        says(json!({ "power": 40 }));
        hub.set_online("p", false);
        let mut news = hub.events.subscribe();
        says(json!({ "power": null, "voltage": 231 }));
        let told = std::iter::from_fn(|| news.try_recv().ok()).map(|e| serde_json::to_value(&e).unwrap());
        assert!(told.into_iter().any(|e| e["state"].as_object().is_some_and(|s| s.get("power") == Some(&Value::Null))), "every screen hears it");
        hub.set_online("p", false);
        says(json!({ "power": 41 }));
        assert_eq!(state(), json!({ "power": 41.0, "voltage": 231.0 }));
    }

    #[tokio::test]
    async fn a_reading_that_is_gone_stays_gone_and_megajoules_are_no_kilowatt_hours() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        plug(&hub, &["energy", "leak"]);
        hub.edit("p", |d| d.capabilities[0].unit = Some("MJ".into())).unwrap();
        for v in [100.0, 103.6] {
            hub.report("p", Map::from_iter([("energy".into(), json!(v)), ("leak".into(), json!(1))]));
        }
        assert_eq!((used(&hub), &hub.device("p").unwrap().state["energy"]), (0.0, &json!(103.6)), "shown, but not added up");
        // Its power counts all the same.
        hub.redefine("p", Some(vec![Capability::number("energy", "kVAh"), Capability::number("power", "W")]), None).unwrap();
        for _ in 0..2 {
            hub.report("p", Map::from_iter([("energy".into(), json!(7)), ("power".into(), json!(1000))]));
            tokio::time::sleep(Duration::from_millis(30)).await;
            hub.sample();
        }
        assert!(used(&hub) > 0.0);
        hub.redefine("p", Some(vec![Capability::number("volume", "%")]), None).unwrap();
        let stored: String = hub.db.lock().query_row("SELECT state FROM devices", [], |r| r.get(0)).unwrap();
        assert_eq!(stored, "{}", "also after a restart");
    }

    #[tokio::test]
    async fn a_bell_is_no_movement() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        plug(&hub, &["power"]);
        let motion = || hub.device("p").unwrap().state.get("motion").cloned();
        hub.noticed("p", "camera", "doorbell", true);
        assert_eq!((motion(), hub.device("p").unwrap().state["doorbell"].clone()), (None, json!(true)));
        hub.noticed("p", "camera", "motion", false);
        assert_eq!(motion(), Some(json!(false)));
        hub.noticed("p", "camera", "doorbell", true);
        assert_eq!(motion(), Some(json!(false)));
        hub.noticed("p", "camera", "person", true);
        assert_eq!(motion(), Some(json!(true)));
    }

    #[tokio::test]
    async fn motion_ends_with_the_last_that_sees_somebody() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        plug(&hub, &[]);
        hub.edit("p", |d| {
            d.kind = "camera".into();
            d.capabilities = ["motion", "occupancy"].map(Capability::bool).into();
        })
        .unwrap();
        let motion = || hub.device("p").unwrap().state["motion"] == true;
        let says = |cap: &str, on: bool| hub.report("p", Map::from_iter([(cap.into(), json!(on))]));
        hub.noticed("p", "frigate", "person", true);
        says("occupancy", true);
        says("motion", true);
        says("motion", false);
        hub.noticed("p", "frigate", "person", false);
        assert!(motion(), "it still sees somebody itself");
        says("occupancy", false);
        assert!(!motion());
        // Moving only because somebody was there: whether they still are is not known when that detector goes.
        hub.noticed("p", "frigate", "person", true);
        says("occupancy", true);
        hub.noticed("p", "frigate", "person", false);
        assert!(motion());
        hub.report("p", Map::from_iter([("occupancy".into(), Value::Null)]));
        assert_eq!(hub.device("p").unwrap().state.get("motion"), None);
        // Both see the person itself, too, and the one that goes on seeing it is believed.
        let person = || hub.device("p").unwrap().state["person"] == true;
        for (first, last) in [("frigate", "itself"), ("itself", "frigate")] {
            let gone = |who: &str| if who == "itself" { says("person", false) } else { hub.noticed("p", "frigate", "person", false) };
            hub.noticed("p", "frigate", "person", true);
            says("person", true);
            gone(first);
            assert!(person() && motion(), "{last} still sees somebody");
            gone(last);
            assert!(!person() && !motion());
        }
        // One that has gone away itself does not keep it for ever.
        hub.noticed("p", "frigate", "person", true);
        says("person", true);
        hub.set_online("p", false);
        assert!(person() && motion());
        hub.noticed("p", "frigate", "person", false);
        assert!(!person() && !motion());
        // Who else is still watching is not contradicted.
        says("occupancy", true);
        says("motion", true);
        says("occupancy", false);
        assert!(motion());
        hub.noticed("p", "frigate", "person", true);
        says("motion", false);
        says("occupancy", false);
        assert!(motion());
        hub.noticed("p", "frigate", "person", false);
        assert!(!motion());
    }

    #[tokio::test]
    async fn a_sum_of_other_counters_begins_anew() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        plug(&hub, &["energy"]);
        let both = json!({"energy_of": ["heating", "water"]});
        for (config, kwh, counted) in [
            (json!({}), 1000.0, 0.0),
            // Written down for the first time, it is still the same sum.
            (both.clone(), 1001.0, 1.0),
            (json!({"energy_of": ["heating"]}), 801.0, 1.0),
            (json!({"energy_of": ["heating"]}), 802.0, 2.0),
            (both.clone(), 1003.0, 2.0),
            (both, 1004.0, 3.0),
        ] {
            hub.redefine("p", None, Some(config)).unwrap();
            hub.report("p", Map::from_iter([("energy".into(), json!(kwh))]));
            assert!((used(&hub) - counted).abs() < 1e-6, "{} at {kwh}", used(&hub));
        }
    }

    fn used(hub: &Hub) -> f64 {
        hub.save_history().unwrap();
        hub.db.lock().query_row("SELECT total(kwh) FROM energy", [], |r| r.get(0)).unwrap()
    }

    #[tokio::test]
    async fn a_silent_plug_stops_counting_and_channels_add_up() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        plug(&hub, &["power", "energy_2"]);
        // What it drew before the hub was restarted is no reading of today.
        hub.edit("p", |d| drop(d.state.insert("power".into(), json!(1000.0)))).unwrap();
        for _ in 0..2 {
            hub.report("p", Map::from_iter([("energy_2".into(), json!(5.0))]));
            tokio::time::sleep(Duration::from_millis(30)).await;
            hub.sample();
        }
        assert_eq!(used(&hub), 0.0);
        hub.report("p", json!({ "power": 1000.0, "energy_2": 5.0 }).as_object().unwrap().clone());
        hub.report("p", json!({ "energy_2": 6.0 }).as_object().unwrap().clone());
        let counted = used(&hub);
        assert!((counted - 1.0).abs() < 0.001, "{counted}");
        hub.devices.write().unwrap().get_mut("p").unwrap().last_seen = Some(now_ms() - STALE_MS - 1);
        hub.sample();
        tokio::time::sleep(Duration::from_millis(30)).await;
        hub.sample();
        assert_eq!(used(&hub), counted, "no new reading, no new energy");
        // Nor when only its other readings go on.
        hub.report("p", json!({ "power": 1000.0 }).as_object().unwrap().clone());
        let d = hub.device("p").unwrap();
        for minute in [66, 67] {
            hub.integrate(&d, now_ms() + minute * 60_000, &hub.settings());
        }
        assert_eq!(used(&hub), counted, "the power has said nothing for over an hour");
    }

    #[tokio::test]
    async fn what_flowed_until_a_counter_is_back_is_counted() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        plug(&hub, &["power", "energy"]);
        let told = |v: Value| hub.report("p", v.as_object().unwrap().clone());
        told(json!({ "power": 3600.0, "energy": 100.0 }));
        tokio::time::sleep(Duration::from_millis(5)).await;
        told(json!({ "energy": null }));
        let before = used(&hub);
        // 40 s ago, and nothing since.
        let (d, settings) = (hub.device("p").unwrap(), hub.settings());
        hub.recorder.rest("p", "");
        hub.recorder.power(&d, "", 3600.0, now_ms() - 40_000, &settings.tariff);
        told(json!({ "power": 3600.0, "energy": 100.05 }));
        assert!((used(&hub) - before - 0.04).abs() < 0.001, "{}", used(&hub));
    }

    #[test]
    fn a_clock_that_was_set_back_makes_nothing_fresh() {
        let now = now_ms();
        assert!([0, STALE_MS - 1, -1000].iter().all(|ago| fresh(now).contains(&(now - ago))));
        assert!(![STALE_MS + 1, -2 * 3_600_000].iter().any(|ago| fresh(now).contains(&(now - ago))));
    }

    #[tokio::test]
    async fn a_total_that_comes_and_goes_counts_nothing_twice() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        plug(&hub, &["power", "power_2"]);
        let named = |id: &str, name: &str| Capability { name: Some(name.into()), ..Capability::number(id, "W") };
        hub.redefine("p", Some(vec![named("power", "Outlet 1 power"), named("power_2", "Total power")]), None).unwrap();
        hub.report("p", Map::from_iter([("power".into(), json!(1000.0)), ("power_2".into(), json!(1000.0))]));
        hub.recorder.rest("p", "_2");
        let start = now_ms();
        for (minute, total) in [(0, false), (1, true), (5, true), (6, false), (7, false), (8, true), (9, true)] {
            let mut d = hub.device("p").unwrap();
            if !total {
                d.state.remove("power_2");
            }
            hub.integrate(&d, start + minute * 60_000, &hub.settings());
        }
        assert!((used(&hub) - 6.0 / 60.0).abs() < 1e-6, "{}", used(&hub));
    }

    /// A meter may tell both directions apart, each with a sign of its own.
    #[tokio::test]
    async fn what_is_sold_is_not_used() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        plug(&hub, &["power", "power_export"]);
        let of = |kind: &str| {
            hub.edit("p", |d| d.kind = kind.into()).unwrap();
            hub.report("p", Map::from_iter([("power".into(), json!(200.0)), ("power_export".into(), json!(1500.0))]));
            recorder::watts(&hub.device("p").unwrap())
        };
        assert_eq!((of("solar"), of("meter")), (Some(200.0), Some(-1300.0)));
        let start = now_ms();
        for minute in [0, 6] {
            hub.integrate(&hub.device("p").unwrap(), start + minute * 60_000, &hub.settings());
        }
        hub.recorder.flush(&hub.db).unwrap();
        let sum = |cap: &str| hub.db.lock().query_row("SELECT sum(kwh) FROM energy WHERE cap=?1", [cap], |r| r.get::<_, f64>(0)).unwrap();
        // A few milliseconds may have passed since the report.
        assert!((sum("energy") - 0.02).abs() < 1e-4 && (sum("energy_export") - 0.15).abs() < 1e-4);
        // "Total" is what is bought here. One that goes below zero has what is sold in it already.
        let named = |id: &str, name: &str| Capability { name: Some(name.into()), ..Capability::number(id, "W") };
        hub.redefine("p", Some(vec![named("power", "Total power"), named("power_export", "Export power")]), None).unwrap();
        let now = |total: f64| {
            hub.report("p", Map::from_iter([("power".into(), json!(total)), ("power_export".into(), json!(1500.0))]));
            recorder::watts(&hub.device("p").unwrap())
        };
        assert_eq!((now(-1500.0), now(0.0)), (Some(-1500.0), Some(-1500.0)));
        // A counter that was away for a while does not tell the same once more.
        let caps = |counts: bool| {
            [vec![named("power", ""), named("power_export", "")], counts.then(|| Capability::number("energy_export", "kWh")).into_iter().collect()]
                .concat()
        };
        let sold = || {
            hub.recorder.flush(&hub.db).unwrap();
            sum("energy_export")
        };
        hub.redefine("p", Some(caps(true)), None).unwrap();
        hub.report("p", Map::from_iter([("energy_export".into(), json!(100.0))]));
        hub.redefine("p", Some(caps(false)), None).unwrap();
        let before = sold();
        for minute in [20, 26] {
            hub.integrate(&hub.device("p").unwrap(), start + minute * 60_000, &hub.settings());
        }
        hub.redefine("p", Some(caps(true)), None).unwrap();
        hub.report("p", Map::from_iter([("energy_export".into(), json!(100.15))]));
        assert!((sold() - before - 0.15).abs() < 1e-4, "{}", sold() - before);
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
                hub.report(&d.id, Map::from_iter([("water".into(), json!(counted)), ("wet".into(), json!(true))]));
                Ok(())
            }
            /// It answers late, with what it has counted.
            async fn command(&self, hub: &Arc<Hub>, d: &Device, _: &str, _: &Value) -> Result<()> {
                tokio::time::sleep(Duration::from_millis(300)).await;
                hub.report(&d.id, Map::from_iter([("water".into(), d.config["water"].clone())]));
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
                capabilities: vec![Capability::number("water", ""), Capability::bool("wet"), Capability::bool("on").writable()],
                needs: vec![],
                device_id: None,
                config,
            };
            (key.to_string(), c)
        });
        hub.discoveries.lock().unwrap().insert("s".into(), Discovery { candidates: HashMap::from(candidates), started: steady_ms() });
        let replace = |key: &'static str| hub.replace_device("p", "s", key, Map::new());

        assert!(replace("mute").await.is_err());
        let kept = hub.device("p").unwrap();
        assert_eq!((kept.key.as_str(), &kept.state["water"]), ("k", &json!(11.0)), "the old one stays when the new one fails");
        reads(11.5);
        assert!(replace("toy").await.is_err(), "nothing real becomes virtual");

        hub.seen.lock().unwrap().insert(("p".into(), "itself", "motion"), i64::MAX);
        let d = replace("fresh").await.unwrap();
        assert!(hub.seen.lock().unwrap().is_empty(), "what the old one saw is over");
        assert_eq!((d.id.as_str(), d.name.as_str(), d.kind.as_str(), d.price, d.key.as_str()), ("p", "Plug", "plug", Some(4.0), "fresh"));
        reads(502.0);
        assert_eq!(used(&hub), 3.5, "what both have counted, without the jump from 11.5 to 500");
        assert!(replace("fresh").await.is_err(), "it is on the hub already");

        // Another meter at a new address in the connection settings is another meter too.
        let found = hub.discoveries.lock().unwrap()["s"].candidates["fresh"].clone();
        let leads_to = |key: &str, water: Value| {
            let there = Candidate { key: key.into(), config: json!({ "water": water }), ..found.clone() };
            hub.db.set(&pairing_key("p"), &Pairing { config: there.config.clone(), candidate: there, answers: Map::new() }).unwrap();
        };
        let stored = || -> String { hub.db.lock().query_row("SELECT key FROM devices", [], |r| r.get(0)).unwrap() };
        leads_to("nowhere", Value::Null);
        assert!(hub.reconnect("p", &Map::new()).await.is_err());
        reads(503.0);
        assert_eq!((stored(), used(&hub)), ("fresh".into(), 4.5), "the old one goes on from its own number when nobody answers there");
        // The same one with other abilities: what it can no longer tell is not kept.
        let was = [Capability::bool("on"), Capability::number("water", "m³"), Capability::number("power", "W")];
        let mut state = Map::from_iter([("on".into(), json!(true)), ("water".into(), json!(1)), ("power".into(), json!(2))]);
        still(&mut state, &was, &[Capability::bool("on"), Capability::number("water", "L")]);
        assert_eq!(Value::Object(state), json!({ "on": true }));
        leads_to("elsewhere", json!(4000.0));
        let cut = "CREATE TRIGGER cut BEFORE DELETE ON counters BEGIN SELECT RAISE(ABORT, 'the power is gone'); END";
        hub.db.lock().execute_batch(cut).unwrap();
        assert!(hub.reconnect("p", &Map::new()).await.is_err());
        assert_eq!(stored(), "fresh", "a new meter never stands beside the numbers of the old one");
        hub.db.lock().execute_batch("DROP TRIGGER cut").unwrap();
        hub.report("p", Map::from_iter([("on".into(), json!(true))]));
        hub.reconnect("p", &Map::new()).await.unwrap();
        assert!(!hub.device("p").unwrap().state.contains_key("on"), "what the one before was doing says nothing about this one");
        reads(4001.0);
        assert_eq!((stored(), used(&hub)), ("elsewhere".into(), 5.5), "without the jump from 503 to 4000");

        tokio::time::sleep(Duration::from_millis(5)).await;
        hub.edit("p", |d| (d.adapter, d.key) = ("demo".into(), "toy".into())).unwrap();
        assert!(replace("mute").await.is_err());
        assert_eq!(used(&hub), 5.5, "nothing is forgotten for a device that did not come");
        replace("fresh").await.unwrap();
        assert_eq!(used(&hub), 0.0, "an invented past goes with a virtual device");
        let told: i64 = hub.db.lock().query_row("SELECT count(*) FROM changes", [], |r| r.get(0)).unwrap();
        assert_eq!(told, 1, "but not what the real one has said since it came");
        reads(502.0);
        assert_eq!(used(&hub), 2.0, "and the real one counts from its first number on");
        hub.flush().unwrap();
        let stored: (String, String) = hub.db.lock().query_row("SELECT adapter, key FROM devices", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(stored, ("test".into(), "fresh".into()));

        // The old one is still being told something when the new one comes.
        leads_to("next", json!(3.0));
        let order = |after: u64| {
            let hub = hub.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(after)).await;
                hub.command("p", "on", json!(true)).await
            })
        };
        // The second one has to wait until the new one is there, and goes to that.
        let (order, late) = (order(0), order(100));
        tokio::time::sleep(Duration::from_millis(50)).await;
        hub.reconnect("p", &Map::new()).await.unwrap();
        order.await.unwrap().unwrap();
        late.await.unwrap().unwrap();
        let before = used(&hub);
        reads(4.0);
        assert_eq!(
            (hub.device("p").unwrap().key, used(&hub) - before),
            ("next".into(), 1.0),
            "what the old one said last is no reading of the new one"
        );
    }

    #[tokio::test]
    async fn a_door_that_was_open_before_a_power_cut_does_not_open_again() {
        let dir = std::env::temp_dir().join(format!("domochek-cut-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let start = || Hub::new(Db::open(&dir.join("domochek.db")).unwrap(), dir.clone()).unwrap();
        let hub = start();
        plug(&hub, &["contact", "power"]);
        hub.edit("p", |d| d.capabilities[0].kind = "bool".into()).unwrap();
        let says = |open: bool| hub.report("p", Map::from_iter([("contact".into(), json!(open)), ("power".into(), json!(5.0))]));
        says(false);
        hub.flush().unwrap();
        assert_eq!(start().device("p").unwrap().state["contact"], false);
        tokio::time::sleep(Duration::from_millis(3)).await;
        says(true);
        // Nothing is flushed any more.
        let known = start().device("p").unwrap();
        assert_eq!((&known.state["contact"], &known.state["power"], known.online), (&json!(true), &json!(5.0), false));
        // Also when the clock went back in between, and when nobody knows any more.
        hub.edit("p", |d| d.last_seen = Some(now_ms() + 999_999)).unwrap();
        says(false);
        assert_eq!(start().device("p").unwrap().state["contact"], false);
        hub.report("p", Map::from_iter([("contact".into(), Value::Null)]));
        assert!(!start().device("p").unwrap().state.contains_key("contact"));
        // What it cannot do any more is not known either: an old number would count in sums for ever.
        hub.redefine("p", Some(vec![Capability::bool("contact")]), None).unwrap();
        assert!(!hub.device("p").unwrap().state.contains_key("power"));
        hub.report("p", Map::from_iter([("contact".into(), json!(true))]));
        hub.redefine("p", Some(vec![Capability::number("contact", "mi"), Capability::bool("on")]), None).unwrap();
        assert!(hub.device("p").unwrap().state.is_empty(), "the same name, but something else");
        let heat = |unit: &str, n: f64| {
            hub.redefine("p", Some(vec![Capability::number("energy", unit)]), None).unwrap();
            hub.report("p", Map::from_iter([("energy".into(), json!(n))]));
            hub.save_history().unwrap();
            hub.db.lock().query_row("SELECT total(kwh) FROM energy", [], |r| r.get::<_, f64>(0)).unwrap().round()
        };
        // 0.1.0 has counted every number as if it were in kWh.
        hub.recorder.counter("p", "energy", 36.0, now_ms() - 1000, &Tariff::default());
        assert_eq!((heat("GJ", 36.0), heat("kWh", 10_000.0), heat("kWh", 10_002.0)), (0.0, 0.0, 2.0));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_strip_with_a_total_is_counted_once() {
        let of = |names: [&str; 3], ends: [f64; 3]| {
            let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
            plug(&hub, &[]);
            let ids = ["energy", "energy_2", "energy_3"];
            let caps = ids.iter().zip(names).map(|(id, name)| Capability { name: Some(name.into()), ..Capability::number(id, "kWh") });
            hub.redefine("p", Some(caps.collect()), None).unwrap();
            for says in [[10.0, 4.0, 6.0], ends] {
                hub.report("p", ids.into_iter().map(String::from).zip(says.map(|n| json!(n))).collect());
            }
            hub.save_history().unwrap();
            hub.db.lock().query_row("SELECT total(kwh) FROM energy", [], |r| r.get::<_, f64>(0)).unwrap().round()
        };
        assert_eq!(of(["Total energy", "Outlet 1 energy", "Outlet 2 energy"], [13.0, 5.0, 8.0]), 3.0);
        assert_eq!(of(["Outlet 1 energy", "Outlet 2 energy", "Total energy"], [11.0, 6.0, 9.0]), 3.0);
        assert_eq!(of(["Left", "Middle", "Right"], [11.0, 6.0, 9.0]), 6.0, "without a total each one counts");

        // While the total is away its outlets count, and it does not count that again.
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        plug(&hub, &[]);
        let cap = |id: &str, name: &str| Capability { name: Some(name.into()), ..Capability::number(id, "kWh") };
        let (total, one) = (cap("energy", "Total energy"), cap("energy_2", "Outlet 1 energy"));
        for (caps, says) in [
            (vec![total.clone(), one.clone()], json!({"energy": 100, "energy_2": 40})),
            (vec![one.clone()], json!({"energy_2": 41})),
            (vec![one.clone()], json!({"energy_2": 44})),
            (vec![total, one], json!({"energy": 105, "energy_2": 44})),
        ] {
            hub.redefine("p", Some(caps), None).unwrap();
            hub.report("p", says.as_object().unwrap().clone());
        }
        assert_eq!(used(&hub).round(), 4.0);
    }

    #[tokio::test]
    async fn only_a_new_tariff_ends_the_old_one() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let ended = || {
            hub.db
                .get::<Vec<(i64, Tariff, Option<String>)>>("tariffs")
                .unwrap()
                .unwrap_or_default()
                .into_iter()
                .map(|t| t.1.price)
                .collect::<Vec<_>>()
        };
        hub.save_settings(Settings { lang: "ru".into(), ..Default::default() }).unwrap();
        assert!(ended().is_empty(), "another language is no new price");
        hub.save_settings(Settings { tariff: Tariff { price: -0.1, ..Default::default() }, ..Default::default() }).unwrap();
        assert_eq!(ended(), [Tariff::default().price]);
        // The first price of a meter also holds for what it counted before, and every other one from now on.
        plug(&hub, &["water"]);
        [2.0, 2.0, 4.0].into_iter().for_each(|p| hub.set_price("p", p).unwrap());
        assert_eq!(ended(), [Tariff::default().price, 2.0]);
    }

    #[tokio::test]
    async fn the_pages_hear_last_what_is_true() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        plug(&hub, &["power"]);
        let mut events = hub.events.subscribe();
        std::thread::scope(|s| {
            for side in [0, 1] {
                let hub = &hub;
                s.spawn(move || (0..60).for_each(|i| hub.report("p", Map::from_iter([("power".into(), json!(2 * i + side))]))));
            }
        });
        let mut last = Value::Null;
        while let Ok(Event::State { state, .. }) = events.try_recv() {
            last = state["power"].clone();
        }
        assert_eq!(last, hub.device("p").unwrap().state["power"]);
    }

    #[tokio::test]
    async fn an_alarm_is_told_once() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        plug(&hub, &["leak", "leak_2"]);
        hub.edit("p", |d| d.capabilities.iter_mut().for_each(|c| c.kind = "bool".into())).unwrap();
        for wet in [false, true, true] {
            // The second of its probes.
            hub.report("p", Map::from_iter([("leak".into(), json!(false)), ("leak_2".into(), json!(wet))]));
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
        let past = crate::stats::history(&hub, "p", "on", 0, now_ms() + 1000).unwrap();
        assert!(past["changes"].as_array().unwrap().len() >= 120);
        let (id, capabilities) = ("lock".to_string(), vec![Capability::bool("lock")]);
        hub.insert_for_test(Device { key: id.clone(), id, capabilities, state: Map::new(), ..hub.device("p").unwrap() });
        for v in [json!(true), Value::Null, json!(true)] {
            hub.report("lock", Map::from_iter([("lock".into(), v)]));
        }
        let past = crate::stats::history(&hub, "lock", "lock", 0, now_ms() + 1000).unwrap();
        let told: Vec<_> = past["changes"].as_array().unwrap().iter().map(|c| c["value"].clone()).collect();
        assert_eq!(told, [json!(true), Value::Null, json!(true)], "a jammed lock stands in its history");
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
        let mut told = hub.events.subscribe();
        tokio::time::sleep(Duration::from_millis(5)).await;
        hub.set_online("p", false);
        assert!(
            matches!(told.try_recv(), Ok(Event::State { online: false, ts, .. }) if ts == seen),
            "when it was heard last, not when it was missed"
        );
        // A camera may have nothing to tell but that it is there.
        for _ in 0..2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
            let before = hub.device("p").unwrap().last_seen;
            hub.set_online("p", true);
            assert!(hub.device("p").unwrap().last_seen > before);
        }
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
