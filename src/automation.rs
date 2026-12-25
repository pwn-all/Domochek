//! When (triggers) → only if (conditions) → do (actions). A scene is an automation without triggers.

use crate::{
    hub::{Event, Hub, now_ms},
    presence,
    settings::{in_range, parse_time},
    sun,
};
use anyhow::{Result, ensure};
use chrono::{DateTime, Datelike, Local, TimeZone};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::broadcast::{Receiver, error::RecvError};

/// More runs than this within a minute means automations are triggering each other.
const MAX_RUNS_PER_MINUTE: usize = 10;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Automation {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub enabled: bool,
    #[serde(default)]
    pub triggers: Vec<Trigger>,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    /// true: every condition must hold; false: any one is enough.
    #[serde(default = "yes")]
    pub all: bool,
    pub actions: Vec<Action>,
}
fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub enum Op {
    #[serde(rename = "==")]
    Eq,
    #[serde(rename = "!=")]
    Ne,
    #[serde(rename = ">")]
    Gt,
    #[serde(rename = "<")]
    Lt,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Test {
    pub device_id: String,
    pub cap: String,
    pub op: Op,
    pub value: Value,
}

impl Test {
    fn holds(&self, state: &Map<String, Value>) -> bool {
        let Some(v) = state.get(&self.cap).filter(|v| !v.is_null()) else { return false };
        let numbers = v.as_f64().zip(self.value.as_f64());
        match self.op {
            Op::Eq => numbers.map_or(v == &self.value, |(a, b)| a == b),
            Op::Ne => numbers.map_or(v != &self.value, |(a, b)| a != b),
            Op::Gt => numbers.is_some_and(|(a, b)| a > b),
            Op::Lt => numbers.is_some_and(|(a, b)| a < b),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum Trigger {
    /// Fires when the test becomes true and, with `for_sec`, stays true that long.
    State {
        #[serde(flatten)]
        test: Test,
        #[serde(default)]
        for_sec: u32,
    },
    Time {
        at: String,
        /// 1 = Monday … 7 = Sunday; empty means every day.
        #[serde(default)]
        days: Vec<u8>,
    },
    Sun {
        rise: bool,
        #[serde(default)]
        offset_min: i32,
    },
    /// arrives | leaves | first_arrives | last_leaves
    Presence {
        event: String,
        #[serde(default)]
        person_id: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum Condition {
    State {
        #[serde(flatten)]
        test: Test,
    },
    Time {
        from: String,
        to: String,
        #[serde(default)]
        days: Vec<u8>,
    },
    Presence {
        anyone: bool,
    },
    Dark {
        dark: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum Action {
    Command {
        target: Target,
        cap: String,
        value: Value,
    },
    Delay {
        sec: u32,
    },
    Notify {
        text: String,
        #[serde(default)]
        alarm: bool,
    },
}

/// One device, or every device of a kind in a room, on a level or in the whole home.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "scope", rename_all = "snake_case")]
pub enum Target {
    Device { id: String },
    Room { id: String, kind: String },
    Level { id: String, kind: String },
    Home { kind: String },
}

impl Automation {
    pub fn validate(&self) -> Result<()> {
        ensure!((1..=80).contains(&self.name.trim().chars().count()), "give the automation a name of up to 80 characters");
        ensure!(!self.actions.is_empty(), "add at least one action");
        ensure!(self.triggers.len() + self.conditions.len() + self.actions.len() <= 60, "this automation has too many steps");
        for t in &self.triggers {
            if let Trigger::Time { at, .. } = t {
                ensure!(parse_time(at).is_some(), "the time must look like 07:30");
            }
        }
        for c in &self.conditions {
            if let Condition::Time { from, to, .. } = c {
                ensure!(parse_time(from).is_some() && parse_time(to).is_some(), "times must look like 07:30");
            }
        }
        for a in &self.actions {
            if let Action::Delay { sec } = a {
                ensure!(*sec <= 86_400, "a pause can last a day at most");
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct Watch {
    /// When the test became true.
    since: Option<i64>,
    fired: bool,
}

pub struct Engine {
    hub: Arc<Hub>,
    running: Mutex<HashSet<String>>,
    runs: Mutex<HashMap<String, Vec<i64>>>,
    edits: Mutex<()>,
}

impl Engine {
    pub fn new(hub: Arc<Hub>) -> Arc<Self> {
        Arc::new(Self { hub, running: Mutex::default(), runs: Mutex::default(), edits: Mutex::default() })
    }

    pub fn list(&self) -> Result<Vec<Automation>> {
        self.hub.db.list("automations")
    }

    pub fn save(&self, a: &Automation) -> Result<()> {
        a.validate()?;
        self.hub.db.put("automations", &a.id, a)?;
        self.hub.emit(Event::Automations);
        Ok(())
    }

    /// Saves a person's edit unless the stored rule is no longer the one they were looking at.
    pub fn replace(&self, a: &Automation, base: Option<&Automation>) -> Result<bool> {
        let _one_at_a_time = self.edits.lock().unwrap();
        if self.list()?.iter().find(|x| x.id == a.id) != base {
            return Ok(false);
        }
        self.save(a).map(|()| true)
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        self.hub.db.delete("automations", id)?;
        self.hub.emit(Event::Automations);
        Ok(())
    }

    pub fn log(&self, limit: u32) -> Result<Vec<Value>> {
        let c = self.hub.db.lock();
        let mut q = c.prepare("SELECT automation_id, t, ok, detail FROM automation_log ORDER BY t DESC LIMIT ?1")?;
        let rows = q.query_map([limit.min(1000)], |r| {
            Ok(json!({ "automationId": r.get::<_, String>(0)?, "t": r.get::<_, i64>(1)?, "ok": r.get::<_, bool>(2)?, "detail": r.get::<_, String>(3)? }))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Listens from the moment it is called, not from the first time it is polled: nothing that a device says after that is missed.
    pub fn run(self: Arc<Self>) -> impl Future<Output = ()> + Send {
        let events = self.hub.events.subscribe();
        let (mut list, mut watches) = (vec![], HashMap::new());
        self.reload(&mut list, &mut watches);
        self.resume();
        self.follow(events, list, watches)
    }

    async fn follow(self: Arc<Self>, mut events: Receiver<Event>, mut list: Vec<Automation>, mut watches: HashMap<(String, usize), Watch>) {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        let mut minute = now_ms() / 60_000;
        loop {
            tokio::select! {
                e = events.recv() => match e {
                    Ok(Event::State { device_id, state, .. }) => self.check_states(&list, Some((&device_id, &state)), &mut watches, false),
                    // The first signal about a person says where they are, not that they moved.
                    Ok(Event::Presence { person_id, home, others, first: false, source, again, .. }) => {
                        // Anybody can wear the address of a phone in the Wi-Fi: doors wait for its key.
                        let doors = if again { Some(true) } else { (home && source == "wifi").then_some(false) };
                        self.on_presence(&list, &person_id, home, others, doors)
                    }
                    Ok(Event::Automations) => self.reload(&mut list, &mut watches),
                    Err(RecvError::Closed) => return,
                    Err(RecvError::Lagged(n)) => {
                        tracing::warn!("automations missed {n} events");
                        self.reload(&mut list, &mut watches);
                    }
                    _ => {}
                },
                _ = tick.tick() => {
                    self.check_states(&list, None, &mut watches, false);
                    // Catches up after a stall, but not after the clock was set or the hub slept.
                    let now = now_ms() / 60_000;
                    if (now - minute).abs() > 5 { minute = now - 1; }
                    while minute < now {
                        minute += 1;
                        self.on_minute(&list, minute * 60);
                    }
                }
            }
        }
    }

    /// Rules that did not change keep their running timers. A new or edited one must not fire just because its test already holds.
    fn reload(self: &Arc<Self>, list: &mut Vec<Automation>, watches: &mut HashMap<(String, usize), Watch>) {
        let next = match self.list() {
            Ok(next) => next,
            Err(e) => return tracing::error!("automations: {e:#}"),
        };
        watches.retain(|(id, _), _| next.iter().any(|a| a.id == *id && list.contains(a)));
        let edited: Vec<_> = next.iter().filter(|a| !list.contains(a)).cloned().collect();
        self.check_states(&edited, None, watches, true);
        *list = next;
    }

    /// `event` limits the check to one device and tests the values it carried, so short pulses are not missed.
    fn check_states(
        self: &Arc<Self>,
        list: &[Automation],
        event: Option<(&str, &Map<String, Value>)>,
        watches: &mut HashMap<(String, usize), Watch>,
        quiet: bool,
    ) {
        let now = now_ms();
        for a in list.iter().filter(|a| a.enabled) {
            for (i, t) in a.triggers.iter().enumerate() {
                let Trigger::State { test, for_sec } = t else { continue };
                if event.is_some_and(|(id, s)| id != test.device_id || !s.contains_key(&test.cap)) {
                    continue;
                }
                let (holds, online) = match event {
                    Some((_, s)) => (test.holds(s), true),
                    None => self.hub.device(&test.device_id).map_or((false, true), |d| (test.holds(&d.state), d.online)),
                };
                let w = watches.entry((a.id.clone(), i)).or_default();
                if !holds {
                    *w = Watch::default();
                    continue;
                }
                if !online {
                    // The last known value proves nothing now. What had fired before the device went away stays fired.
                    w.since = None;
                    w.fired |= quiet && *for_sec == 0;
                    continue;
                }
                let since = *w.since.get_or_insert(now);
                if !w.fired && (quiet || now - since >= *for_sec as i64 * 1000) {
                    // "Open for five minutes, at night": a door that was open before the night counts as soon as it is night.
                    if !quiet && *for_sec > 0 && !self.conditions_hold(a) {
                        continue;
                    }
                    // With a duration still to run out, what already holds may fire later.
                    w.fired = !quiet || *for_sec == 0;
                    if !quiet {
                        self.trigger(a.clone());
                    }
                }
            }
        }
    }

    fn on_minute(self: &Arc<Self>, list: &[Automation], t: i64) {
        for a in list.iter().filter(|a| a.enabled) {
            if a.triggers.iter().any(|tr| self.is_due(tr, t)) {
                self.trigger(a.clone());
            }
        }
    }

    /// Does the minute that begins at `t` set this off?
    fn is_due(&self, tr: &Trigger, t: i64) -> bool {
        let at_home = |t| DateTime::from_timestamp(t, 0).unwrap_or_default().with_timezone(&Local);
        let (local, before) = (at_home(t), at_home(t - 60).naive_local());
        // The hour that comes twice in autumn counts once; what falls into the one that is missing in spring comes right after it.
        let again = Local.from_local_datetime(&local.naive_local()).earliest().is_some_and(|first| first != local);
        match tr {
            Trigger::Time { at, days } => {
                let day = local.weekday().number_from_monday() as u8;
                let now = local.naive_local();
                !again
                    && parse_time(at).map(|x| now.date().and_time(x)).is_some_and(|x| before < x && x <= now)
                    && (days.is_empty() || days.contains(&day))
            }
            Trigger::Sun { rise, offset_min } => {
                let place = self.hub.settings().location.clone();
                place.is_some_and(|p| sun::crossing(t - *offset_min as i64 * 60, p.lat, p.lon) == Some(*rise))
            }
            _ => false,
        }
    }

    /// `doors`: only the rules that open a way into the house, or only those that do not.
    fn on_presence(self: &Arc<Self>, list: &[Automation], person: &str, home: bool, others: u32, doors: Option<bool>) {
        for a in list.iter().filter(|a| a.enabled && doors.is_none_or(|d| d == self.opens(a))) {
            let due = a.triggers.iter().any(|t| {
                let Trigger::Presence { event, person_id } = t else { return false };
                match event.as_str() {
                    "arrives" => home && person_id.as_deref().is_none_or(|p| p == person),
                    "leaves" => !home && person_id.as_deref().is_none_or(|p| p == person),
                    "first_arrives" => home && others == 0,
                    "last_leaves" => !home && others == 0,
                    _ => false,
                }
            });
            if due {
                self.trigger(a.clone());
            }
        }
    }

    /// Does it unlock or open something?
    pub fn opens(&self, a: &Automation) -> bool {
        self.does(a, crate::hub::opens)
    }
    /// Or light a fire?
    pub fn needs_a_yes(&self, a: &Automation) -> bool {
        self.does(a, crate::hub::needs_a_yes)
    }
    fn does(&self, a: &Automation, what: fn(&crate::model::Device, &str, &Value) -> bool) -> bool {
        a.actions.iter().any(|action| {
            let Action::Command { target, cap, value } = action else { return false };
            let doors = |ids: Vec<String>| ids.iter().filter_map(|id| self.hub.device(id)).any(|d| what(&d, cap, value));
            self.resolve(target, cap).is_ok_and(doors)
        })
    }

    fn conditions_hold(&self, a: &Automation) -> bool {
        let now = Local::now();
        let holds = |c: &Condition| match c {
            Condition::State { test } => self.hub.device(&test.device_id).is_some_and(|d| d.online && test.holds(&d.state)),
            Condition::Time { from, to, days } => in_range(now, from, to).is_some_and(|day| days.is_empty() || days.contains(&day)),
            Condition::Presence { anyone } => presence::anyone_home(&self.hub).is_ok_and(|h| h == *anyone),
            Condition::Dark { dark } => {
                let place = self.hub.settings().location.clone();
                place.is_some_and(|p| (sun::altitude(now.timestamp(), p.lat, p.lon) < sun::HORIZON) == *dark)
            }
        };
        a.conditions.is_empty() || if a.all { a.conditions.iter().all(holds) } else { a.conditions.iter().any(holds) }
    }

    fn trigger(self: &Arc<Self>, a: Automation) {
        if self.running.lock().unwrap().contains(&a.id) || !self.conditions_hold(&a) {
            return;
        }
        let now = now_ms();
        let count = {
            let mut runs = self.runs.lock().unwrap();
            let r = runs.entry(a.id.clone()).or_default();
            r.retain(|t| now - t < 60_000);
            r.push(now);
            r.len()
        };
        if count > MAX_RUNS_PER_MINUTE {
            let title = format!("Automation “{}” was turned off", a.name);
            let body = "It ran too many times within a minute. Check whether rules trigger each other in a circle.";
            let _ = self.save(&Automation { enabled: false, ..a });
            return self.hub.notify("warning", &title, body);
        }
        let engine = self.clone();
        tokio::spawn(async move { engine.execute(&a).await });
    }

    /// Runs the actions now, whatever the triggers and conditions say. Does nothing while already running.
    pub async fn execute(&self, a: &Automation) -> Vec<String> {
        self.steps(a, 0, 0).await
    }

    /// Runs it because somebody asked for it. Long pauses must not hold up the answer.
    pub async fn run_for(self: &Arc<Self>, a: Automation) -> Vec<String> {
        let engine = self.clone();
        let job = tokio::spawn(async move { engine.execute(&a).await });
        tokio::time::timeout(Duration::from_secs(12), job).await.ok().and_then(Result::ok).unwrap_or_default()
    }

    /// Picks up automations that were pausing when the hub stopped: a lamp that was to go off still does.
    fn resume(self: &Arc<Self>) {
        let paused = || -> Result<Vec<(String, usize, i64)>> {
            let c = self.hub.db.lock();
            let mut q = c.prepare("SELECT json, step, due FROM paused")?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as usize, r.get(2)?)))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        };
        for (json, step, due) in paused().unwrap_or_default() {
            let Ok(a) = serde_json::from_str::<Automation>(&json) else { continue };
            let engine = self.clone();
            // Devices need a moment to come back after a start.
            tokio::spawn(async move { engine.steps(&a, step, due.max(now_ms() + 20_000)).await });
        }
    }

    /// Runs the actions from step `from`, once `due` (unix ms) has come.
    async fn steps(&self, a: &Automation, from: usize, due: i64) -> Vec<String> {
        if !self.running.lock().unwrap().insert(a.id.clone()) {
            return vec![];
        }
        let mut errors = vec![];
        let mut go = self.pause(a, due).await;
        for (i, action) in a.actions.iter().enumerate().skip(from) {
            if !go {
                break;
            }
            match action {
                Action::Delay { sec } => {
                    let due = now_ms() + *sec as i64 * 1000;
                    let sql = "INSERT OR REPLACE INTO paused VALUES(?1,?2,?3,?4)";
                    let json = serde_json::to_string(a).unwrap_or_default();
                    if let Err(e) = self.hub.db.lock().execute(sql, params![a.id, json, i as i64 + 1, due]) {
                        tracing::warn!("automation: {e}");
                    }
                    go = self.pause(a, due).await;
                }
                Action::Notify { text, alarm } => {
                    let tests = || a.triggers.iter().filter_map(|t| if let Trigger::State { test, .. } = t { Some(test) } else { None });
                    let watched: Vec<_> = tests().map(|t| t.device_id.as_str()).collect();
                    let seen = crate::footage::current(&self.hub, &watched);
                    // What has started it: the camera of the picture, the only device it watches, or the one that is still at it.
                    let device = match (&seen, &watched[..]) {
                        (Some(f), _) => Some(f.device_id.as_str()),
                        (None, [one]) => Some(*one),
                        _ => tests().find(|t| self.hub.device(&t.device_id).is_some_and(|d| t.holds(&d.state))).map(|t| t.device_id.as_str()),
                    };
                    let footage = seen.as_ref().map(|f| f.id);
                    self.hub.notify_with(if *alarm { "alarm" } else { "info" }, &a.name, text, footage, device)
                }
                Action::Command { target, cap, value } => match self.resolve(target, cap) {
                    Ok(ids) if ids.is_empty() => errors.push(format!("nothing here has “{cap}”")),
                    Ok(ids) => {
                        let jobs = ids.iter().map(|id| self.hub.command_for(&a.name, "", "automation", id, cap, value.clone()));
                        errors.extend(futures_util::future::join_all(jobs).await.into_iter().filter_map(|r| r.err()).map(|e| format!("{e:#}")));
                    }
                    Err(e) => errors.push(format!("{e:#}")),
                },
            }
        }
        self.running.lock().unwrap().remove(&a.id);
        let c = self.hub.db.lock();
        let _ = c.execute("DELETE FROM paused WHERE automation_id=?1", [&a.id]);
        let _ = c.execute("INSERT INTO automation_log VALUES(?1,?2,?3,?4)", params![a.id, now_ms(), errors.is_empty(), errors.join("; ")]);
        errors
    }

    /// Waits, then tells whether to go on: not if the automation was deleted, switched off or given other actions, and then at once,
    /// so that it can start anew.
    async fn pause(&self, a: &Automation, due: i64) -> bool {
        let mut events = self.hub.events.subscribe();
        let still = || self.list().is_ok_and(|l| l.iter().any(|x| x.id == a.id && x.actions == a.actions && (x.enabled || !a.enabled)));
        loop {
            let wait = due - now_ms();
            if wait <= 0 {
                return true;
            }
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(wait as u64)) => return still(),
                e = events.recv() => if matches!(e, Ok(Event::Automations) | Err(_)) && !still() { return false },
            }
        }
    }

    fn resolve(&self, target: &Target, cap: &str) -> Result<Vec<String>> {
        let (level, room, kind) = match target {
            Target::Device { id } => return Ok(vec![id.clone()]),
            Target::Room { id, kind } => (None, Some(id), kind),
            Target::Level { id, kind } => (Some(id), None, kind),
            Target::Home { kind } => (None, None, kind),
        };
        let placed = self.hub.plan()?.levels.into_iter().filter(|l| level.is_none_or(|x| *x == l.id)).flat_map(|l| l.placements);
        let mut ids: Vec<String> = placed.filter(|p| room.is_none() || p.room_id.as_ref() == room).filter_map(|p| p.device_id).collect();
        if matches!(target, Target::Home { .. }) {
            ids.extend(self.hub.devices().into_iter().filter(|d| d.kind == *kind).map(|d| d.id));
        }
        ids.sort();
        ids.dedup();
        ids.retain(|id| self.hub.device(id).is_some_and(|d| d.kind == *kind && d.capabilities.iter().any(|c| c.id == cap && c.writable)));
        Ok(ids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{adapters::demo::Demo, db::Db, hub::new_id};

    async fn setup() -> (Arc<Hub>, Arc<Engine>, HashMap<&'static str, String>) {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        hub.add_adapter(Arc::new(Demo::default()));
        let mut ids = HashMap::new();
        for kind in ["light", "contact", "plug", "lock"] {
            let mut events = hub.events.subscribe();
            let session = new_id();
            hub.discover(session.clone(), "demo", Some(kind.into())).unwrap();
            let key = loop {
                if let Event::Candidate { candidate, .. } = events.recv().await.unwrap() {
                    break candidate.key;
                }
            };
            ids.insert(kind, hub.add_device(&session, &key, None, None, Map::new()).await.unwrap().id);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        let engine = Engine::new(hub.clone());
        (hub, engine, ids)
    }
    fn parse_trigger(at: &str) -> Trigger {
        Trigger::Time { at: at.into(), days: vec![] }
    }
    fn parse(v: Value) -> Automation {
        serde_json::from_value(v).unwrap()
    }
    async fn wait(hub: &Hub, id: &str, cap: &str, v: Value) -> bool {
        for _ in 0..60 {
            if hub.device(id).unwrap().state.get(cap) == Some(&v) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        false
    }

    #[tokio::test]
    async fn opening_the_door_lights_the_room_once() {
        let (hub, engine, ids) = setup().await;
        let (light, door) = (&ids["light"], &ids["contact"]);
        hub.command(light, "on", json!(false)).await.unwrap();
        hub.save_home(0, crate::plan::sample(&[(light, "light", "hall")])).unwrap();
        let a = parse(json!({ "id": "a", "name": "Welcome", "enabled": true,
            "triggers": [{ "type": "state", "deviceId": door, "cap": "contact", "op": "==", "value": true }],
            "actions": [{ "type": "command", "target": { "scope": "room", "id": "hall", "kind": "light" }, "cap": "on", "value": true }] }));
        engine.save(&a).unwrap();
        tokio::spawn(engine.clone().run());
        tokio::time::sleep(Duration::from_millis(50)).await;
        // Open and shut within a moment: the pulse must still count.
        hub.report(door, Map::from_iter([("contact".into(), json!(true))]));
        hub.report(door, Map::from_iter([("contact".into(), json!(false))]));
        assert!(wait(&hub, light, "on", json!(true)).await);
        assert_eq!(engine.log(10).unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_door_waits_for_the_key_of_the_phone() {
        let (hub, engine, ids) = setup().await;
        let (light, lock) = (&ids["light"], &ids["lock"]);
        hub.command(light, "on", json!(false)).await.unwrap();
        hub.command(lock, "lock", json!(true)).await.unwrap();
        hub.db.put("people", "a", &json!({ "id": "a", "name": "Anna" })).unwrap();
        presence::signal(&hub, "a", false, "manual").unwrap();
        for (id, cap, value) in [(light, "on", true), (lock, "lock", false)] {
            let rule = json!({ "id": id, "name": cap, "enabled": true, "triggers": [{ "type": "presence", "event": "arrives", "personId": "a" }],
                "actions": [{ "type": "command", "target": { "scope": "device", "id": id }, "cap": cap, "value": value }] });
            engine.save(&parse(rule)).unwrap();
        }
        tokio::spawn(engine.clone().run());
        tokio::time::sleep(Duration::from_millis(50)).await;
        // Her address shows up in the Wi-Fi. Anybody could wear it.
        presence::signal(&hub, "a", true, "wifi").unwrap();
        assert!(wait(&hub, light, "on", json!(true)).await);
        assert_eq!(hub.device(lock).unwrap().state["lock"], true);
        // Now the phone says its key: the door opens, and nothing else runs again.
        presence::signal(&hub, "a", true, "phone").unwrap();
        assert!(wait(&hub, lock, "lock", json!(false)).await);
        assert_eq!((engine.log(10).unwrap().len(), presence::log(&hub, 10).unwrap().len()), (2, 2));
        let noted = crate::journal::list(&hub.db, None, 10).unwrap();
        assert_eq!((noted.len(), &noted[0]["who"], &noted[0]["what"]), (1, &json!("lock"), &json!("automation")));
    }

    #[tokio::test]
    async fn a_rule_that_feeds_itself_is_stopped() {
        let (hub, engine, ids) = setup().await;
        let plug = &ids["plug"];
        hub.command(plug, "on", json!(false)).await.unwrap();
        for (id, when, set) in [("on", false, true), ("off", true, false)] {
            engine
                .save(&parse(json!({ "id": id, "name": id, "enabled": true,
                "triggers": [{ "type": "state", "deviceId": plug, "cap": "on", "op": "==", "value": when }],
                "actions": [{ "type": "command", "target": { "scope": "device", "id": plug }, "cap": "on", "value": set }] })))
                .unwrap();
        }
        tokio::spawn(engine.clone().run());
        tokio::time::sleep(Duration::from_millis(50)).await;
        hub.command(plug, "on", json!(true)).await.unwrap();
        for _ in 0..100 {
            if engine.list().unwrap().iter().any(|a| !a.enabled) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        panic!("the loop was not broken");
    }

    #[tokio::test]
    async fn times_days_and_ranges() {
        let (hub, engine, ids) = setup().await;
        let plug = &ids["plug"];
        hub.command(plug, "on", json!(true)).await.unwrap();
        let a = parse(json!({ "id": "t", "name": "t", "enabled": true, "triggers": [{ "type": "time", "at": "07:30", "days": [5] }],
            "actions": [{ "type": "command", "target": { "scope": "home", "kind": "plug" }, "cap": "on", "value": false }] }));
        let at = |d, h, m| Local.with_ymd_and_hms(2026, 12, d, h, m, 0).unwrap().timestamp();
        engine.on_minute(std::slice::from_ref(&a), at(24, 7, 30)); // Thursday
        engine.on_minute(std::slice::from_ref(&a), at(25, 7, 31));
        assert!(!wait(&hub, plug, "on", json!(false)).await);
        engine.on_minute(std::slice::from_ref(&a), at(25, 7, 30));
        assert!(wait(&hub, plug, "on", json!(false)).await);
        // Once a day also when the clocks change. Says nothing where they do not: TZ=Europe/Berlin cargo test
        for (month, day) in [(3, 29), (10, 25)] {
            let from = Local.with_ymd_and_hms(2026, month, day, 0, 0, 0).unwrap().timestamp();
            let runs = (0..23 * 60).filter(|m| engine.is_due(&parse_trigger("02:30"), from + m * 60)).count();
            assert_eq!(runs, 1, "{day}.{month}.");
        }
        // Out-of-range values never reach a device.
        assert!(hub.command(&ids["light"], "brightness", json!(500)).await.is_err());
    }

    #[tokio::test]
    async fn steps_after_a_pause_survive_a_restart_but_not_a_deletion() {
        let (hub, engine, ids) = setup().await;
        let a = |id: &str| {
            parse(json!({ "id": id, "name": id, "enabled": true, "actions": [{ "type": "delay", "sec": 1 }, { "type": "notify", "text": id }] }))
        };
        let told =
            |id: &str| -> bool { hub.db.lock().query_row("SELECT EXISTS(SELECT 1 FROM notifications WHERE body=?1)", [id], |r| r.get(0)).unwrap() };
        let paused = || -> i64 { hub.db.lock().query_row("SELECT count(*) FROM paused", [], |r| r.get(0)).unwrap() };
        let _ = &ids;
        engine.save(&a("kept")).unwrap();
        engine.save(&a("gone")).unwrap();
        engine.save(&a("edited")).unwrap();
        for id in ["kept", "gone", "edited"] {
            let (e, a) = (engine.clone(), a(id));
            tokio::spawn(async move { e.execute(&a).await });
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(paused(), 3, "what a restart would resume");
        engine.remove("gone").unwrap();
        // What was taken out of it must not happen any more, and it can start anew at once.
        engine.save(&Automation { actions: a("other").actions, ..a("edited") }).unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!((paused(), engine.running.lock().unwrap().len()), (1, 1));
        tokio::time::sleep(Duration::from_millis(1000)).await;
        assert!(!told("edited"));
        assert_eq!((told("kept"), told("gone"), paused()), (true, false, 0));
        // A second engine finds the step number that was stored.
        assert_eq!(Engine::new(hub.clone()).steps(&a("kept"), 1, 0).await, Vec::<String>::new());
    }

    #[tokio::test]
    async fn an_offline_device_proves_nothing_and_an_edit_keeps_other_timers() {
        let (hub, engine, ids) = setup().await;
        let plug = &ids["plug"];
        let rule = |id: &str, name: &str| {
            parse(json!({ "id": id, "name": name, "enabled": true, "actions": [{ "type": "notify", "text": id }],
                "triggers": [{ "type": "state", "deviceId": plug, "cap": "on", "op": "==", "value": true, "forSec": 60 }] }))
        };
        let key = ("a".to_string(), 0);
        let (mut list, mut watches) = (vec![], HashMap::new());
        engine.save(&rule("a", "A")).unwrap();
        engine.save(&rule("b", "B")).unwrap();
        engine.reload(&mut list, &mut watches);
        watches.get_mut(&key).unwrap().since = Some(5); // it has been true for ages
        assert!(!engine.replace(&rule("b", "Mine"), Some(&rule("b", "Old"))).unwrap(), "a stale edit is refused");
        assert!(engine.replace(&rule("b", "Renamed"), Some(&rule("b", "B"))).unwrap());
        engine.reload(&mut list, &mut watches);
        assert_eq!(watches[&key].since, Some(5), "editing b must not restart a");

        engine.execute(&rule("a", "A")).await;
        let about: String = hub.db.lock().query_row("SELECT device_id FROM notifications WHERE body='a'", [], |r| r.get(0)).unwrap();
        assert_eq!(&about, plug, "the message leads to what has set it off");

        // What has held long enough waits for its conditions and does not miss its turn.
        let mut later = rule("later", "Later");
        later.conditions = vec![Condition::Presence { anyone: true }];
        let (one, mut seen) = ([later], HashMap::from([(("later".to_string(), 0), Watch { since: Some(5), fired: false })]));
        engine.check_states(&one, None, &mut seen, false);
        assert!(!seen[&("later".to_string(), 0)].fired, "nobody is at home");
        let one = one.map(|a| Automation { conditions: vec![Condition::Presence { anyone: false }], ..a });
        engine.check_states(&one, None, &mut seen, false);
        assert!(seen[&("later".to_string(), 0)].fired);

        hub.set_online(plug, false);
        engine.check_states(&list, None, &mut watches, false);
        assert!(!watches[&key].fired && watches[&key].since.is_none());
        hub.set_online(plug, true);
        engine.check_states(&list, None, &mut watches, false);
        assert!(!watches[&key].fired && watches[&key].since.is_some_and(|t| t > 5), "the timer starts anew");
    }
}
