//! When (triggers) → only if (conditions) → do (actions). A scene is an automation without triggers.

use crate::{
    hub::{Event, Hub, now_ms, steady_ms},
    model::Capability,
    presence,
    recorder::channel,
    settings::{in_range, parse_time},
    sun,
};
use anyhow::{Result, ensure};
use chrono::{DateTime, Datelike, Local, TimeZone};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::broadcast::{Receiver, error::RecvError};

/// More runs than this within a minute means automations are triggering each other.
const MAX_RUNS_PER_MINUTE: usize = 10;
const CHANGED: &str = "It was changed or switched off while it waited, and the rest was left out.";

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
    /// `d` tells in what it measures; without it only what is the same is the same.
    fn holds(&self, state: &Map<String, Value>, d: Option<&crate::model::Device>) -> bool {
        let Some(v) = state.get(&self.cap).filter(|v| !v.is_null()) else { return false };
        let numbers = v.as_f64().zip(self.value.as_f64());
        // 73.4 °F are 23 °C, and not a hair more.
        let same = |a: f64, b: f64| (a - b).abs() <= 1e-9 * a.abs().max(1.);
        let degrees = d.is_some_and(|d| d.capabilities.iter().any(|c| c.id == self.cap && c.unit.as_deref() == Some("°C")));
        // And 70 °F are the 21.11 °C that are to be read; anything else counts to the sixth place. A meter that says 123.451 means it.
        let converted = |a: f64| ((a * 1e6).round() - a * 1e6).abs() > 1e-4;
        let equal = |a: f64, b: f64| {
            same(a, b) || converted(a) && [100., 1e6].iter().any(|n| (*n > 100. || degrees && b.abs() >= 1.) && same((a * n).round(), b * n))
        };
        match self.op {
            Op::Eq => numbers.map_or(v == &self.value, |(a, b)| equal(a, b)),
            Op::Ne => numbers.map_or(v != &self.value, |(a, b)| !equal(a, b)),
            Op::Gt => numbers.is_some_and(|(a, b)| a > b && !equal(a, b)),
            Op::Lt => numbers.is_some_and(|(a, b)| a < b && !equal(a, b)),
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
    /// It waits for a duration.
    long: bool,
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
        let _one_at_a_time = self.edits.lock().unwrap();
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
        // "Open for five minutes" was told before the hub stopped, and the door is still open.
        for key in self.hub.db.get::<Vec<(String, usize)>>("fired").ok().flatten().unwrap_or_default() {
            watches.entry(key).and_modify(|w| w.fired |= w.long);
        }
        self.resume();
        self.follow(events, list, watches)
    }

    async fn follow(self: Arc<Self>, mut events: Receiver<Event>, mut list: Vec<Automation>, mut watches: HashMap<(String, usize), Watch>) {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        let (mut minute, mut done, mut kept) = (now_ms() / 60_000, vec![], None);
        loop {
            tokio::select! {
                // What has been said is heard before the clock strikes: "open for a minute" does not count over a moment in which it was shut.
                biased;
                e = events.recv() => match e {
                    Ok(Event::State { device_id, state, online, .. }) => {
                        self.check_states(&list, Some((&device_id, &state, online)), &mut watches, false)
                    }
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
                    // Set back a little, it comes by minutes that have something new to do; what has run is remembered.
                    if now < minute || now - minute > 5 { minute = now - 1; }
                    while minute < now {
                        minute += 1;
                        self.on_minute(&list, minute * 60, &mut done);
                    }
                }
            }
            // At once: a door that was shut just before the hub stops may be open again when it starts.
            let mut fired: Vec<_> = watches.iter().filter(|(_, w)| w.long && w.fired).map(|(key, _)| key.clone()).collect();
            fired.sort();
            if kept.as_ref() != Some(&fired) {
                if let Err(e) = self.hub.db.set("fired", &fired) {
                    tracing::warn!("automations: {e:#}");
                }
                kept = Some(fired);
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
        event: Option<(&str, &Map<String, Value>, bool)>,
        watches: &mut HashMap<(String, usize), Watch>,
        quiet: bool,
    ) {
        let now = steady_ms();
        for a in list.iter().filter(|a| a.enabled) {
            // One report may fulfil several of its triggers, and is still one reason to run.
            let mut due = None;
            for (i, t) in a.triggers.iter().enumerate() {
                let Trigger::State { test, for_sec } = t else { continue };
                if event.is_some_and(|(id, s, _)| id != test.device_id || !s.contains_key(&test.cap)) {
                    // Gone, if only for a moment: nobody knows whether it has held all the time.
                    if let (Some((id, _, false)), Some(w)) = (event, watches.get_mut(&(a.id.clone(), i)))
                        && id == test.device_id
                    {
                        w.since = None;
                    }
                    continue;
                }
                let device = self.hub.device(&test.device_id);
                let (holds, online) = match event {
                    // What the hub has only guessed about a device that is away proves nothing either.
                    Some((_, s, online)) => (test.holds(s, device.as_ref()), online),
                    None => device.as_ref().map_or((false, true), |d| (test.holds(&d.state, Some(d)), self.hub.is_current(d, &test.cap))),
                };
                let w = watches.entry((a.id.clone(), i)).or_default();
                let unknown = match event {
                    Some((_, s, _)) => s.get(&test.cap).is_none_or(Value::is_null),
                    None => device.is_some_and(|d| !d.state.contains_key(&test.cap)),
                };
                w.long = *for_sec > 0;
                if unknown {
                    // A reading that is gone for a moment is no other reading: what has fired has not become true anew.
                    w.since = None;
                    continue;
                }
                if !holds {
                    // What was remembered at the start may be older than what has fired.
                    if !online {
                        w.since = None;
                        continue;
                    }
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
                    if !quiet && *for_sec > 0 && !self.conditions_hold(a, Local::now()) {
                        continue;
                    }
                    // With a duration still to run out, what already holds may fire later.
                    w.fired = !quiet || *for_sec == 0;
                    if !quiet {
                        due.get_or_insert(&test.device_id);
                    }
                }
            }
            if let Some(by) = due {
                self.trigger(a.clone(), Some(by.clone()));
            }
        }
    }

    fn on_minute(self: &Arc<Self>, list: &[Automation], t: i64, done: &mut Vec<(String, i64)>) {
        done.retain(|(_, at)| (t - at).abs() < 86_400);
        for a in list.iter().filter(|a| a.enabled) {
            let this = (a.id.clone(), t);
            // A clock that was set back comes by the same minute again.
            if a.triggers.iter().any(|tr| self.is_due(tr, t)) && !done.contains(&this) {
                done.push(this);
                // A minute that is caught up on is judged by what the clock said then.
                let (now, then) = (Local::now(), DateTime::from_timestamp(t, 0).unwrap_or_default().with_timezone(&Local));
                self.trigger_at(a.clone(), None, if (0..60).contains(&(now - then).num_seconds()) { now } else { then });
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
                self.trigger(a.clone(), None);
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
            self.resolve(target, cap, value)
                .is_ok_and(|all| all.iter().any(|(id, cap, value)| self.hub.device(id).is_some_and(|d| what(&d, cap, value))))
        })
    }

    fn conditions_hold(&self, a: &Automation, now: DateTime<Local>) -> bool {
        let holds = |c: &Condition| match c {
            Condition::State { test } => {
                self.hub.device(&test.device_id).is_some_and(|d| self.hub.is_current(&d, &test.cap) && test.holds(&d.state, Some(&d)))
            }
            Condition::Time { from, to, days } => in_range(now, from, to).is_some_and(|day| days.is_empty() || days.contains(&day)),
            Condition::Presence { anyone } => presence::anyone_home(&self.hub).is_ok_and(|h| h == *anyone),
            Condition::Dark { dark } => {
                let place = self.hub.settings().location.clone();
                place.is_some_and(|p| (sun::altitude(now.timestamp(), p.lat, p.lon) < sun::HORIZON) == *dark)
            }
        };
        a.conditions.is_empty() || if a.all { a.conditions.iter().all(holds) } else { a.conditions.iter().any(holds) }
    }

    /// `by`: the device that has set it off.
    fn trigger(self: &Arc<Self>, a: Automation, by: Option<String>) {
        self.trigger_at(a, by, Local::now())
    }
    fn trigger_at(self: &Arc<Self>, a: Automation, by: Option<String>, now: DateTime<Local>) {
        if self.running.lock().unwrap().contains(&a.id) || !self.conditions_hold(&a, now) {
            return;
        }
        let now = steady_ms();
        let count = {
            let mut runs = self.runs.lock().unwrap();
            let r = runs.entry(a.id.clone()).or_default();
            r.retain(|t| now - t < 60_000);
            r.push(now);
            r.len()
        };
        if count > MAX_RUNS_PER_MINUTE {
            // Not if somebody has just changed or deleted it: this is what it looked like a moment ago.
            if self.replace(&Automation { enabled: false, ..a.clone() }, Some(&a)).unwrap_or(false) {
                let title = format!("Automation “{}” was turned off", a.name);
                let body = "It ran too many times within a minute. Check whether rules trigger each other in a circle.";
                self.hub.notify("warning", &title, body);
            }
            return;
        }
        // At once: what else sets it off before it gets its turn is no further run.
        if self.running.lock().unwrap().insert(a.id.clone()) {
            let engine = self.clone();
            tokio::spawn(async move { engine.steps(&a, 0, 0, by.as_deref()).await });
        }
    }

    /// Runs the actions now, whatever the triggers and conditions say. Does nothing while already running.
    pub async fn execute(&self, a: &Automation) -> Vec<String> {
        if self.running.lock().unwrap().insert(a.id.clone()) { self.steps(a, 0, 0, None).await } else { vec![] }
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
            // At once, or what a device says first after the start would begin it anew.
            self.running.lock().unwrap().insert(a.id.clone());
            let engine = self.clone();
            tokio::spawn(async move { engine.steps(&a, step, due, None).await });
        }
    }

    /// Runs the actions from step `from`. `due`: when a pause that a restart has interrupted was to end (unix ms), otherwise 0. The
    /// caller has marked it as running.
    async fn steps(&self, a: &Automation, from: usize, due: i64, by: Option<&str>) -> Vec<String> {
        let mut errors = vec![];
        let mut paused = due > 0;
        let mut go = true;
        if paused {
            let whole = a.actions.iter().take(from).rev().find_map(|x| if let Action::Delay { sec } = x { Some(*sec as i64 * 1000) } else { None });
            // Never longer than it was meant to be, in case the clock is behind after the start.
            go = self.wait_until(a, due, (due - now_ms()).min(whole.unwrap_or(0))).await;
        }
        for (i, action) in a.actions.iter().enumerate().skip(from) {
            if !go {
                errors.push(CHANGED.into());
                break;
            }
            match action {
                Action::Delay { sec } => {
                    paused = true;
                    let due = now_ms() + *sec as i64 * 1000;
                    let sql = "INSERT OR REPLACE INTO paused VALUES(?1,?2,?3,?4)";
                    let json = serde_json::to_string(a).unwrap_or_default();
                    if let Err(e) = self.hub.db.for_sure(sql, params![a.id, json, i as i64 + 1, due]) {
                        tracing::warn!("automation: {e}");
                    }
                    go = self.pause(a, *sec as i64 * 1000).await;
                }
                Action::Notify { text, alarm } => {
                    let tests = || a.triggers.iter().filter_map(|t| if let Trigger::State { test, .. } = t { Some(test) } else { None });
                    let watched: Vec<_> = by.map_or_else(|| tests().map(|t| t.device_id.as_str()).collect(), |by| vec![by]);
                    let seen = crate::footage::current(&self.hub, &watched);
                    // What has started it, if that is still known: otherwise the camera of the picture, the only device it watches, or the one that
                    // is still at it.
                    let device = match (&seen, &watched[..]) {
                        (Some(f), _) => Some(f.device_id.as_str()),
                        (None, [one]) => Some(*one),
                        _ => {
                            tests().find(|t| self.hub.device(&t.device_id).is_some_and(|d| t.holds(&d.state, Some(&d)))).map(|t| t.device_id.as_str())
                        }
                    };
                    let footage = seen.as_ref().map(|f| f.id);
                    self.hub.notify_with(if *alarm { "alarm" } else { "info" }, &a.name, text, footage, device)
                }
                Action::Command { target, cap, value } => match self.resolve(target, cap, value) {
                    Ok(all) if all.is_empty() => errors.push(format!("nothing here has “{cap}”")),
                    Ok(all) => {
                        let jobs = all.iter().map(|(id, cap, value)| self.hub.command_for(&a.name, "", "automation", id, cap, value.clone()));
                        errors.extend(futures_util::future::join_all(jobs).await.into_iter().filter_map(|r| r.err()).map(|e| format!("{e:#}")));
                    }
                    Err(e) => errors.push(format!("{e:#}")),
                },
            }
            // After a pause this is where a restart goes on: what is done, such as a portion of food, is not done again.
            if paused && let Err(e) = self.hub.db.for_sure("UPDATE paused SET step=?2 WHERE automation_id=?1", params![a.id, i as i64 + 1]) {
                tracing::warn!("automation: {e}");
            }
        }
        {
            let c = self.hub.db.lock();
            let _ = c.execute("DELETE FROM paused WHERE automation_id=?1", [&a.id]);
            let _ = c.execute("INSERT INTO automation_log VALUES(?1,?2,?3,?4)", params![a.id, now_ms(), errors.is_empty(), errors.join("; ")]);
        }
        // Last: the next run has a pause of its own.
        self.running.lock().unwrap().remove(&a.id);
        errors
    }

    /// The rest of a pause after a restart, `most` ms of it.
    async fn wait_until(&self, a: &Automation, due: i64, most: i64) -> bool {
        let began = tokio::time::Instant::now();
        let left = || most - began.elapsed().as_millis() as i64;
        // Devices need a moment to come back after a start.
        let mut go = self.pause(a, 20_000).await;
        // The clock may be set right in the meantime.
        while go && now_ms() < due && left() > 0 {
            go = self.pause(a, left().min(10_000)).await;
        }
        go
    }

    /// Waits, then tells whether to go on: not if the automation was deleted, switched off or given other actions, and then at once,
    /// so that it can start anew.
    async fn pause(&self, a: &Automation, ms: i64) -> bool {
        let mut events = self.hub.events.subscribe();
        // Not by the clock, which may be set in the meantime: water that runs for a minute must not run for an hour.
        let end = tokio::time::Instant::now() + Duration::from_millis(ms.max(0) as u64);
        let still = || self.list().is_ok_and(|l| l.iter().any(|x| x.id == a.id && x.actions == a.actions && (x.enabled || !a.enabled)));
        // It may have been changed while the step before the pause was waiting for a device.
        if !still() {
            return false;
        }
        loop {
            tokio::select! {
                _ = tokio::time::sleep_until(end) => return still(),
                e = events.recv() => if matches!(e, Ok(Event::Automations) | Err(_)) && !still() { return false },
            }
        }
    }

    /// Devices, and what is set there: all lamps of a room are off only when both of a double switch are, and all blinds are shut only
    /// when those are too that know no position, or nothing else.
    fn resolve(&self, target: &Target, cap: &str, value: &Value) -> Result<Vec<(String, String, Value)>> {
        let (level, room, kind) = match target {
            Target::Device { id } => return Ok(vec![(id.clone(), cap.into(), value.clone())]),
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
        let mut all = vec![];
        for d in ids.iter().filter_map(|id| self.hub.device(id)).filter(|d| d.kind == *kind) {
            if cap == "on" {
                all.extend(d.switches().map(|c| (d.id.clone(), c.id.clone(), value.clone())));
                continue;
            }
            let (ways, drives) = (["action", "position"], ["cover", "gate"].contains(&d.kind.as_str()));
            // Two blinds on one controller are "action" and "action_2".
            let each: BTreeSet<&str> = if drives && ways.contains(&cap) {
                d.capabilities.iter().filter(|c| c.writable).map(|c| channel(&c.id)).filter(|c| ways.contains(&c.0)).map(|c| c.1).collect()
            } else {
                BTreeSet::from([""])
            };
            for n in each {
                let can = |id: &str| d.capabilities.iter().find(|c| c.writable && c.id.strip_suffix(n) == Some(id));
                // A drive that can only be stopped by a button is opened by its place.
                let takes = |c: &&Capability| cap != "action" || c.options.is_empty() || c.options.iter().any(|o| value == o.as_str());
                let presses = |way: &str| can("action").filter(|c| c.options.iter().any(|o| o == way)).map(|_| ("action", json!(way)));
                let order = match (cap, value.as_f64(), value.as_str()) {
                    _ if can(cap).filter(takes).is_some() => Some((cap, value.clone())),
                    _ if !drives => None,
                    ("position", Some(0.), _) => presses("close"),
                    ("position", Some(100.), _) => presses("open"),
                    ("action", _, Some("close")) => can("position").map(|c| ("position", json!(c.min.unwrap_or(0.)))),
                    ("action", _, Some("open")) => can("position").map(|c| ("position", json!(c.max.unwrap_or(100.)))),
                    _ => None,
                };
                all.extend(order.map(|(cap, value)| (d.id.clone(), format!("{cap}{n}"), value)));
            }
        }
        Ok(all)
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
        // A switch for two lamps.
        hub.edit(light, |d| d.capabilities.push(Capability::bool("on_2").writable())).unwrap();
        let all = engine.resolve(&Target::Room { id: "hall".into(), kind: "light".into() }, "on", &json!(true)).unwrap();
        assert_eq!(all, [(light.clone(), "on".to_string(), json!(true)), (light.clone(), "on_2".to_string(), json!(true))]);
        // Two blinds: one knows its position, the other only its ends.
        let [by_place, by_word] = [Capability::number("position", "%").range(0., 100.), Capability::list("action", "action", &["open", "close"])];
        for (id, cap) in [("a", by_place), ("b", by_word)] {
            let d = json!({"id":id,"key":id,"name":id,"kind":"cover","adapter":"demo","capabilities":[cap.writable()]});
            hub.insert_for_test(serde_json::from_value(d).unwrap());
        }
        let blinds = |cap: &str, value: Value| {
            let all = engine.resolve(&Target::Home { kind: "cover".into() }, cap, &value).unwrap();
            all.iter().map(|(id, cap, value)| format!("{id}.{cap}={value}").replace('"', "")).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(blinds("position", json!(0)), "a.position=0 b.action=close");
        assert_eq!(blinds("position", json!(40)), "a.position=40");
        assert_eq!(blinds("action", json!("open")), "a.position=100.0 b.action=open");
        hub.edit("a", |d| d.capabilities.push(Capability::list("action", "action", &["stop"]).writable())).unwrap();
        assert_eq!(blinds("action", json!("open")), "a.position=100.0 b.action=open", "a button that only stops");
        // The second drive of a controller, which only takes words.
        hub.edit("a", |d| d.capabilities.push(Capability::list("action_2", "action", &["open", "stop", "close"]).writable())).unwrap();
        assert_eq!(blinds("action", json!("close")), "a.position=0.0 a.action_2=close b.action=close");
        assert_eq!(blinds("position", json!(40)), "a.position=40");
    }

    #[test]
    fn a_test_compares_only_what_can_be_compared() {
        let state = json!({ "t": 21.0, "mode": "heat", "gone": null }).as_object().unwrap().clone();
        let holds = |cap: &str, op: &str, value: Value| {
            let test: Test = serde_json::from_value(json!({ "deviceId": "d", "cap": cap, "op": op, "value": value })).unwrap();
            test.holds(&state, None)
        };
        assert!(holds("t", "==", json!(21)) && holds("t", "!=", json!(22)) && holds("t", ">", json!(20)) && holds("t", "<", json!(21.5)));
        assert!(!holds("t", ">", json!(21)) && !holds("t", "<", json!(21)) && !holds("mode", ">", json!(1)));
        // 73.4 °F, as a sensor in the USA says it.
        let warm: Test = serde_json::from_value(json!({ "deviceId": "d", "cap": "t", "op": ">", "value": 23 })).unwrap();
        let f = Map::from_iter([("t".to_string(), json!(73.4 * (5. / 9.) + (-32. * 5. / 9.)))]);
        assert!(!warm.holds(&f, None) && Test { op: Op::Eq, ..warm }.holds(&f, None));
        let measures = |unit: &str| -> crate::model::Device {
            let d = json!({"id":"d","key":"d","name":"D","kind":"meter","adapter":"demo","capabilities":[Capability::number("t", unit)]});
            serde_json::from_value(d).unwrap()
        };
        let (warmth, water) = (measures("°C"), measures("m³"));
        let is = |now: f64, value: f64| {
            Test { device_id: "d".into(), cap: "t".into(), op: Op::Eq, value: json!(value) }
                .holds(&Map::from_iter([("t".into(), json!(now))]), Some(&warmth))
        };
        assert_eq!([is(21.0 + 1. / 9., 21.11), is(21.0 + 1. / 9., 21.), is(0.003, 0.), is(0.003, 0.003)], [true, false, false, true]);
        assert!(is(5. / 9., 0.555556), "33 °F");
        let above = Test { device_id: "d".into(), cap: "t".into(), op: Op::Gt, value: json!(21.11) };
        assert!(!above.holds(&Map::from_iter([("t".into(), json!(21.0 + 1. / 9.))]), Some(&warmth)), "what is the same is not more");
        let more = Test { device_id: "d".into(), cap: "t".into(), op: Op::Gt, value: json!(123.45) };
        assert!(more.holds(&Map::from_iter([("t".into(), json!(123.451))]), Some(&water)), "a litre more is more");
        let gallons = Test { value: json!(1), ..more };
        assert!(gallons.holds(&Map::from_iter([("t".into(), json!(1.00313412276))]), Some(&water)), "so are three, from a meter in gallons");
        assert!(holds("mode", "!=", json!("cool")) && !holds("mode", "!=", json!("heat")));
        assert!(!holds("gone", "!=", json!(1)) && !holds("never", "!=", json!(1)), "nothing is known, so nothing is different");
    }

    #[test]
    fn a_rule_that_cannot_work_is_not_saved() {
        let notify = json!({ "type": "notify", "text": "x" });
        let refuses = |more: Value| {
            let mut a = json!({ "id": "a", "name": "a", "enabled": true, "actions": [notify] });
            a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            parse(a).validate().err().map(|e| e.to_string()).unwrap_or_default()
        };
        assert_eq!(refuses(json!({})), "");
        assert!(refuses(json!({ "name": " " })).contains("name"));
        assert!(refuses(json!({ "triggers": [{ "type": "time", "at": "25:00" }] })).contains("07:30"));
        assert!(refuses(json!({ "conditions": [{ "type": "time", "from": "22:00", "to": "late" }] })).contains("07:30"));
        assert!(refuses(json!({ "actions": [{ "type": "delay", "sec": 90_000 }] })).contains("a day at most"));
        assert!(refuses(json!({ "actions": vec![notify.clone(); 61] })).contains("too many steps"));
    }

    #[tokio::test]
    async fn people_who_come_and_go_set_things_off() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let engine = Engine::new(hub.clone());
        for id in ["anna", "ben"] {
            hub.db.put("people", id, &json!({ "id": id, "name": id })).unwrap();
            presence::signal(&hub, id, false, "manual").unwrap();
        }
        for (id, event, person) in [
            ("any", "arrives", None),
            ("ben", "arrives", Some("ben")),
            ("left", "leaves", None),
            ("first", "first_arrives", None),
            ("last", "last_leaves", None),
        ] {
            let trigger = json!({ "type": "presence", "event": event, "personId": person });
            let a = json!({ "id": id, "name": id, "enabled": true, "triggers": [trigger], "actions": [{ "type": "notify", "text": id }] });
            engine.save(&parse(a)).unwrap();
        }
        tokio::spawn(engine.clone().run());
        let ran = async |person: &str, home: bool| {
            hub.db.lock().execute("DELETE FROM automation_log", []).unwrap();
            presence::signal(&hub, person, home, "manual").unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            let mut ids: Vec<_> = engine.log(10).unwrap().iter().map(|l| l["automationId"].as_str().unwrap().to_string()).collect();
            ids.sort();
            ids.join(" ")
        };
        assert_eq!(ran("anna", true).await, "any first");
        assert_eq!(ran("ben", true).await, "any ben");
        assert_eq!(ran("anna", false).await, "left");
        assert_eq!(ran("ben", false).await, "last left");
    }

    #[tokio::test]
    async fn only_when_somebody_is_there_and_it_is_dark() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let engine = Engine::new(hub.clone());
        let holds = |all: bool, conditions: Value| {
            engine.conditions_hold(&parse(json!({ "name": "a", "enabled": true, "all": all, "conditions": conditions, "actions": [] })), Local::now())
        };
        let (anyone, dark) = (json!({ "type": "presence", "anyone": true }), |dark: bool| json!({ "type": "dark", "dark": dark }));
        assert!(!holds(true, json!([dark(true)])) && !holds(true, json!([dark(false)])), "nobody knows where the home is");
        // On the equator the sun stands high in one of four places, and is far below the horizon on the other side.
        let now = Local::now().timestamp();
        let day = [0., 90., 180., -90.].into_iter().max_by(|a, b| sun::altitude(now, 0., *a).total_cmp(&sun::altitude(now, 0., *b))).unwrap();
        for (lon, is_dark) in [(day, false), (if day > 0. { day - 180. } else { day + 180. }, true)] {
            let location = Some(crate::settings::Location { lat: 0., lon, name: String::new() });
            hub.save_settings(crate::settings::Settings { location, ..Default::default() }).unwrap();
            assert_eq!((holds(true, json!([dark(true)])), holds(true, json!([dark(false)]))), (is_dark, !is_dark), "{lon}");
        }
        assert!(!holds(true, json!([anyone, dark(true)])) && holds(false, json!([anyone, dark(true)])), "all of them, or any");
        hub.db.put("people", "a", &json!({ "id": "a", "name": "Anna" })).unwrap();
        presence::signal(&hub, "a", true, "manual").unwrap();
        assert!(holds(true, json!([anyone, dark(true)])));
        let today = Local::now().weekday().number_from_monday();
        let whole = |day: u32| json!([{ "type": "time", "from": "00:00", "to": "00:00", "days": [day] }]);
        assert!(holds(true, whole(today)) && !holds(true, whole(today % 7 + 1)) || Local::now().weekday().number_from_monday() != today);
    }

    #[tokio::test]
    async fn half_an_hour_before_the_sun_sets() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let berlin = Some(crate::settings::Location { lat: 52.52, lon: 13.405, name: String::new() });
        hub.save_settings(crate::settings::Settings { location: berlin, ..Default::default() }).unwrap();
        let engine = Engine::new(hub);
        // 2026-06-21, where the sun rises at 04:43 and sets at 21:33.
        let midnight = 1_781_992_800;
        let due = |rise: bool, offset_min: i32| {
            let all: Vec<i64> = (0..1440).filter(|m| engine.is_due(&Trigger::Sun { rise, offset_min }, midnight + m * 60)).collect();
            assert_eq!(all.len(), 1, "once a day");
            all[0]
        };
        assert!((due(true, 0) - 283).abs() <= 2 && (due(false, 0) - 1293).abs() <= 2);
        assert_eq!((due(false, -30), due(true, 15)), (due(false, 0) - 30, due(true, 0) + 15));
        assert!(!engine.is_due(&Trigger::Presence { event: "arrives".into(), person_id: None }, midnight));
    }

    #[tokio::test]
    async fn rules_that_set_each_other_off_are_stopped() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let engine = Engine::new(hub.clone());
        let a = parse(json!({ "id": "a", "name": "Circle", "enabled": true, "actions": [{ "type": "notify", "text": "again" }] }));
        engine.save(&a).unwrap();
        for runs in 1..=MAX_RUNS_PER_MINUTE {
            engine.trigger(a.clone(), None);
            while engine.log(50).unwrap().len() < runs {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
        assert!(engine.list().unwrap()[0].enabled);
        engine.trigger(a, None);
        // Much at once is one run and no circle.
        let many = parse(json!({ "id": "many", "name": "Many", "enabled": true, "actions": [{ "type": "delay", "sec": 60 }] }));
        engine.save(&many).unwrap();
        for _ in 0..=MAX_RUNS_PER_MINUTE {
            engine.trigger(many.clone(), None);
        }
        assert!(engine.list().unwrap().iter().any(|a| a.id == "many" && a.enabled) && engine.runs.lock().unwrap()["many"].len() == 1);
        assert_eq!((engine.log(50).unwrap().len(), engine.list().unwrap()[0].enabled), (MAX_RUNS_PER_MINUTE, false));
        let title: String = hub.db.lock().query_row("SELECT title FROM notifications ORDER BY id DESC", [], |r| r.get(0)).unwrap();
        assert_eq!(title, "Automation “Circle” was turned off");
        // Whoever changes or deletes it at the same moment has the last word.
        let old = parse(json!({ "id": "c", "name": "Before", "enabled": true, "actions": [{ "type": "notify", "text": "x" }] }));
        engine.runs.lock().unwrap().insert("c".into(), vec![steady_ms(); 99]);
        engine.trigger(old.clone(), None);
        assert!(engine.list().unwrap().iter().all(|a| a.id != "c"));
        engine.save(&Automation { name: "After".into(), ..old.clone() }).unwrap();
        engine.trigger(old, None);
        assert!(engine.list().unwrap().iter().any(|a| a.name == "After" && a.enabled));
    }

    /// The clock of this test runs as fast as it can.
    #[tokio::test(start_paused = true)]
    async fn a_pause_goes_on_after_a_restart() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let engine = Engine::new(hub.clone());
        let steps = json!([{ "type": "notify", "text": "on" }, { "type": "delay", "sec": 60 }, { "type": "notify", "text": "off" }]);
        for (id, saved) in [("lamp", true), ("deleted", false)] {
            let a = parse(json!({ "id": id, "name": id, "enabled": true, "actions": steps }));
            if saved {
                engine.save(&a).unwrap();
            }
            let row = params![id, serde_json::to_string(&a).unwrap(), 2, now_ms() + 30_000];
            hub.db.lock().execute("INSERT INTO paused VALUES(?1, ?2, ?3, ?4)", row).unwrap();
        }
        let began = tokio::time::Instant::now();
        tokio::spawn(engine.clone().run());
        while engine.log(10).unwrap().len() < 2 {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        let waited = began.elapsed().as_secs();
        assert!((20..=40).contains(&waited), "{waited} s: the rest of the pause, not all of it");
        let told: Vec<String> = {
            let c = hub.db.lock();
            let mut q = c.prepare("SELECT title || ' ' || body FROM notifications").unwrap();
            q.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
        };
        assert_eq!(told, ["lamp off"], "what was done before is not done again, and nothing for a rule that is gone");
        assert_eq!(hub.db.lock().query_row("SELECT count(*) FROM paused", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }

    /// The hub starts with a clock that is a day behind, and it is set right a little later.
    #[tokio::test(start_paused = true)]
    async fn a_pause_ends_when_the_clock_is_set_right() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let engine = Engine::new(hub.clone());
        let a = parse(json!({ "id": "tap", "name": "tap", "enabled": true, "actions": [{ "type": "delay", "sec": 1800 }] }));
        engine.save(&a).unwrap();
        let waits = async |due: i64| {
            let began = tokio::time::Instant::now();
            engine.steps(&a, 1, due, None).await;
            began.elapsed().as_secs()
        };
        assert_eq!(waits(now_ms() + 86_400_000).await, 1800, "never longer than all of it");
        // This clock really runs: due in half a second, looked at after the 20 seconds that devices get.
        assert_eq!(waits(now_ms() + 500).await, 20);
        let due = now_ms() + 1500;
        let clock = async {
            tokio::time::sleep(Duration::from_secs(25)).await;
            std::thread::sleep(Duration::from_millis(1600));
        };
        let most = 60_000;
        let (_, waited) = tokio::join!(clock, async {
            let began = tokio::time::Instant::now();
            engine.wait_until(&a, due, most).await;
            began.elapsed().as_secs()
        });
        assert_eq!(waited, 30, "at the next look at the clock");
    }

    #[tokio::test]
    async fn what_has_been_told_is_not_told_again_after_a_restart() {
        let (hub, engine, ids) = setup().await;
        let door = &ids["contact"];
        let open = |open: bool| hub.report(door, Map::from_iter([("contact".into(), json!(open))]));
        let a = parse(json!({ "id": "a", "name": "a", "enabled": true, "actions": [{ "type": "notify", "text": "open" }],
            "triggers": [{ "type": "state", "deviceId": door, "cap": "contact", "op": "==", "value": true, "forSec": 1 }] }));
        engine.save(&a).unwrap();
        let ran = || engine.log(10).unwrap().len();
        let runs = tokio::spawn(engine.clone().run());
        open(true);
        tokio::time::sleep(Duration::from_millis(3500)).await;
        assert_eq!(ran(), 1);
        runs.abort();
        let runs = tokio::spawn(engine.clone().run());
        tokio::time::sleep(Duration::from_millis(3500)).await;
        assert_eq!(ran(), 1, "it has been open all the time");
        open(false);
        tokio::time::sleep(Duration::from_millis(1500)).await;
        open(true);
        tokio::time::sleep(Duration::from_millis(3500)).await;
        assert_eq!(ran(), 2);
        // Shut, and at once the hub stops: open again is another time.
        let fired = || hub.db.get::<Vec<(String, usize)>>("fired").unwrap().unwrap_or_default().len();
        assert_eq!(fired(), 1);
        open(false);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(fired(), 0);
        runs.abort();
    }

    #[tokio::test]
    async fn one_report_is_one_reason_to_run() {
        let (hub, engine, ids) = setup().await;
        let light = &ids["light"];
        let says = |on: bool, brightness: i64| {
            hub.report(light, Map::from_iter([("on".into(), json!(on)), ("brightness".into(), json!(brightness))]));
        };
        says(false, 5);
        let a = parse(json!({ "id": "a", "name": "a", "enabled": true, "actions": [{ "type": "notify", "text": "bright" }],
            "triggers": [{ "type": "state", "deviceId": light, "cap": "on", "op": "==", "value": true },
                { "type": "state", "deviceId": light, "cap": "brightness", "op": ">", "value": 50 }] }));
        engine.save(&a).unwrap();
        tokio::spawn(engine.clone().run());
        tokio::time::sleep(Duration::from_millis(50)).await;
        says(true, 80);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(engine.log(10).unwrap().len(), 1, "both hold at once");
        says(false, 5);
        says(true, 5);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(engine.log(10).unwrap().len(), 2, "each of them is a reason of its own");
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
        let mut done = vec![];
        let mut minute = |t| engine.on_minute(std::slice::from_ref(&a), t, &mut done);
        minute(at(24, 7, 30)); // Thursday
        minute(at(25, 7, 31));
        assert!(!wait(&hub, plug, "on", json!(false)).await);
        minute(at(25, 7, 30));
        assert!(wait(&hub, plug, "on", json!(false)).await);
        // The clock is set back and comes by the same minute again.
        hub.command(plug, "on", json!(true)).await.unwrap();
        minute(at(25, 7, 30));
        assert!(!wait(&hub, plug, "on", json!(false)).await);
        // The hub was busy at that minute, which has gone by: its conditions are about then, and not about now.
        for (id, then, runs) in [("then", true, true), ("other", false, false)] {
            let t = Local::now().timestamp().div_euclid(60) * 60 - 7200;
            let about = |t: i64| Local.timestamp_opt(t, 0).unwrap().format("%H:%M").to_string();
            let [from, to] = if then { [t - 600, t + 600] } else { [t + 3600, t + 10_800] }.map(about);
            let late = parse(json!({ "id": id, "name": id, "enabled": true, "triggers": [{ "type": "time", "at": about(t) }],
                "conditions": [{ "type": "time", "from": from, "to": to }],
                "actions": [{ "type": "command", "target": { "scope": "home", "kind": "plug" }, "cap": "on", "value": false }] }));
            hub.command(plug, "on", json!(true)).await.unwrap();
            engine.on_minute(&[late], t, &mut vec![]);
            assert_eq!(wait(&hub, plug, "on", json!(false)).await, runs, "{id}");
        }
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
    async fn what_was_done_after_a_pause_is_not_done_again_by_a_restart() {
        let (hub, engine, ids) = setup().await;
        let steps = json!([{ "type": "delay", "sec": 1 }, { "type": "notify", "text": "fed" }, { "type": "delay", "sec": 0 },
            { "type": "command", "target": { "scope": "device", "id": ids["plug"] }, "cap": "on", "value": true }, { "type": "notify", "text": "stuck" }]);
        let a = parse(json!({ "id": "a", "name": "a", "enabled": true, "actions": steps }));
        hub.db.lock().execute("CREATE TRIGGER stop BEFORE DELETE ON paused BEGIN SELECT RAISE(ABORT, 'the power is gone'); END", []).unwrap();
        engine.save(&a).unwrap();
        engine.execute(&a).await;
        let step: i64 = hub.db.lock().query_row("SELECT step FROM paused", [], |r| r.get(0)).unwrap();
        assert_eq!(step, 5, "a restart has nothing left to do");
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
        // Changed while the step before the pause was still waiting for a device: nobody listened yet.
        let until = tokio::time::Instant::now() + Duration::from_millis(500);
        assert!(!tokio::time::timeout_at(until, engine.pause(&a("edited"), now_ms() + 60_000)).await.unwrap());
        assert_eq!((told("kept"), told("gone"), paused()), (true, false, 0));
        let ran = |id: &str| -> (bool, String) {
            hub.db.lock().query_row("SELECT ok, detail FROM automation_log WHERE automation_id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
        };
        assert_eq!((ran("kept"), ran("edited")), ((true, String::new()), (false, CHANGED.into())));
        // A second engine finds the step number that was stored.
        assert_eq!(Engine::new(hub.clone()).steps(&a("kept"), 1, 0, None).await, Vec::<String>::new());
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
        // Also when a camera that it watches too has just seen somebody.
        hub.db.lock().execute("INSERT INTO footage(device_id, t, label) VALUES(?1, ?2, 'person')", params![ids["light"], now_ms()]).unwrap();
        let mut either = rule("either", "Either");
        either.triggers.push(
            parse(json!({ "id": "x", "name": "x", "enabled": true, "actions": [{ "type": "notify", "text": "x" }],
            "triggers": [{ "type": "state", "deviceId": ids["light"], "cap": "on", "op": "==", "value": true }] }))
            .triggers[0]
                .clone(),
        );
        engine.steps(&either, 0, 0, Some(plug)).await;
        let about: String = hub.db.lock().query_row("SELECT device_id FROM notifications WHERE body='either'", [], |r| r.get(0)).unwrap();
        assert_eq!(&about, plug);

        // What has held long enough waits for its conditions and does not miss its turn.
        let mut later = rule("later", "Later");
        later.conditions = vec![Condition::Presence { anyone: true }];
        let (one, mut seen) = ([later], HashMap::from([(("later".to_string(), 0), Watch { since: Some(5), ..Default::default() })]));
        engine.check_states(&one, None, &mut seen, false);
        assert!(!seen[&("later".to_string(), 0)].fired, "nobody is at home");
        let one = one.map(|a| Automation { conditions: vec![Condition::Presence { anyone: false }], ..a });
        engine.check_states(&one, None, &mut seen, false);
        assert!(seen[&("later".to_string(), 0)].fired);

        // A reading that is gone for a moment and comes back as it was sets nothing off again.
        let mut once = rule("once", "Once");
        if let Trigger::State { for_sec, .. } = &mut once.triggers[0] {
            *for_sec = 0;
        }
        let (once, key_once, mut seen) = ([once], ("once".to_string(), 0), HashMap::new());
        let mut hear = |v: Value| {
            engine.check_states(&once, Some((plug, &Map::from_iter([("on".into(), v)]), true)), &mut seen, false);
            seen[&key_once].fired
        };
        assert_eq!([json!(true), Value::Null, json!(true), json!(false)].map(&mut hear), [true, true, true, false]);
        // Nor is what has been told forgotten when the hub starts while the reading is gone.
        let (long, mut seen) = ([rule("long", "Long")], HashMap::new());
        engine.check_states(&long, Some((plug, &Map::from_iter([("on".into(), Value::Null)]), true)), &mut seen, false);
        assert!(seen[&("long".to_string(), 0)].long);

        // After a restart there is what was remembered, until the device itself says something.
        let mut old = hub.device(plug).unwrap();
        (old.id, old.key, old.state) = ("old".into(), "old".into(), Map::from_iter([("on".into(), json!(true))]));
        hub.insert_for_test(old);
        let mut stale = rule("stale", "Stale");
        if let Trigger::State { test, .. } = &mut stale.triggers[0] {
            test.device_id = "old".into();
        }
        let (stale, mut since) = ([stale], HashMap::new());
        engine.check_states(&stale, None, &mut since, false);
        assert!(since[&("stale".to_string(), 0)].since.is_none());
        // What was remembered may be older than what has fired: a number is written down only now and then.
        let told = |fired: bool| HashMap::from([(("stale".to_string(), 0), Watch { fired, ..Default::default() })]);
        hub.edit("old", |d| drop(d.state.insert("on".into(), json!(false)))).unwrap();
        let mut seen = told(true);
        engine.check_states(&stale, None, &mut seen, true);
        assert!(seen[&("stale".to_string(), 0)].fired);
        engine.check_states(&stale, None, &mut seen, false);
        assert!(seen[&("stale".to_string(), 0)].fired, "nor does the clock know better");
        hub.report("old", Map::from_iter([("on".into(), json!(false))]));
        engine.check_states(&stale, None, &mut seen, false);
        assert!(!seen[&("stale".to_string(), 0)].fired);
        hub.report("old", Map::from_iter([("on".into(), json!(true))]));
        engine.check_states(&stale, None, &mut since, false);
        assert!(since[&("stale".to_string(), 0)].since.is_some());

        hub.set_online(plug, false);
        engine.check_states(&list, None, &mut watches, false);
        assert!(!watches[&key].fired && watches[&key].since.is_none());
        hub.set_online(plug, true);
        engine.check_states(&list, None, &mut watches, false);
        assert!(watches[&key].since.is_none(), "it is back, but has not said yet how things are");
        let state = hub.device(plug).unwrap().state;
        hub.report(plug, state);
        engine.check_states(&list, None, &mut watches, false);
        assert!(!watches[&key].fired && watches[&key].since.is_some_and(|t| t > 5), "the timer starts anew");
        engine.check_states(&list, Some((plug, &Map::new(), false)), &mut watches, false);
        assert!(watches[&key].since.is_none(), "gone and back between two ticks");
    }
}
