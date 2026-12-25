//! Understands short sentences about the home, typed or spoken: "turn off the light in the kitchen", "it is cold here",
//! "is the garage closed?". Rules and a list of words, no model: it answers at once and never invents an order. What it
//! wants goes the same way as a tap on a button, through `Hub::command_for`. If in doubt it asks.

mod words;

use crate::{
    automation::{Automation, Engine},
    hub::{Hub, needs_a_yes, now_ms},
    model::{Capability, Device},
    presence, stats, weather,
};
use anyhow::{Result, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::Duration,
};
use words::{Words, find, hits};

/// For how long "make it brighter" still knows what "it" is.
const MEMORY_MS: i64 = 3 * 60_000;
/// What "turn everything off" means. A fridge hangs on a plug too.
const EVERYTHING: [&str; 3] = ["light", "tv", "media"];
const DANGERS: [&str; 3] = ["leak", "smoke", "gas_leak"];
const CLIMATE: [&str; 4] = ["thermostat", "heater", "heat_pump", "ac"];
/// A lamp may well hang on one of these; its name says so.
const DISGUISE: [&str; 3] = ["switch", "plug", "other"];

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reply {
    pub text: String,
    pub lang: &'static str,
    /// What this was about.
    pub devices: Vec<String>,
    /// Ready answers to what was asked.
    pub choices: Vec<String>,
    /// Trouble, in the hub's own words.
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
struct Order {
    id: String,
    cap: String,
    value: Value,
}

/// What was said last in one conversation.
#[derive(Default)]
struct Talk {
    at: i64,
    about: Vec<String>,
    open: Option<Open>,
}
enum Open {
    /// Lets somebody in or lights a fire: waits for a yes.
    /// With the words it was asked for in.
    Sure(Vec<Order>, Option<String>, String, Vec<String>),
    /// Something was missing; the answer is added to it.
    More(Vec<String>),
}

enum Outcome {
    Say(String, Vec<String>),
    Do(Vec<Order>, String),
    Run(Automation),
    Ask(String, Vec<String>, Vec<String>),
    Weather,
    Lost,
}

/// Who is talking, and from where.
pub struct Speaker<'a> {
    /// Tells conversations apart.
    pub talk: &'a str,
    pub user: &'a crate::auth::User,
    pub ip: &'a str,
    /// The language of the page, for words that are written the same everywhere.
    pub lang: &'a str,
    /// The room that is open on the screen.
    pub here: Option<&'a str>,
}

#[derive(Default)]
pub struct Assistant(Mutex<HashMap<String, Talk>>);

impl Assistant {
    pub async fn hear(&self, hub: &Arc<Hub>, engine: &Arc<Engine>, by: Speaker<'_>, text: &str) -> Result<Reply> {
        ensure!(text.chars().count() <= 300, "this sentence is too long");
        let mut said = split(text);
        let w = language(&said, by.lang);
        // "The door open?" is no order, though "open" is in it. "Can you open the door?" begins with what is to be done, so it is one.
        let first = said.iter().find(|s| !hits(w.filler, s)).cloned();
        if text.trim_end().ends_with('?') && act(w, &said).is_some() && !first.is_some_and(|s| w.begins_an_order(&s)) {
            said.extend(w.ask.split(' ').next().map(String::from));
        }
        ensure!(!said.is_empty(), "say or type something");
        let home = World::read(hub, engine, by.here)?;
        let mut talk = {
            let mut all = self.0.lock().unwrap();
            all.retain(|_, t| now_ms() - t.at < MEMORY_MS);
            all.remove(by.talk).unwrap_or_default()
        };
        let mut reply = Reply { lang: w.code, ..Default::default() };
        let mut parts = vec![];
        match talk.open.take() {
            Some(Open::Sure(orders, run, text, asked)) if agrees(w, &said, &asked) => {
                self.carry_out(hub, engine, &by, w, orders, run, text, &mut reply, &mut talk).await?;
            }
            Some(Open::Sure(..)) if has(w.no, &said) || has(w.not, &said) => reply.text = w.say.left.into(),
            Some(Open::More(_)) if has(w.no, &said) => reply.text = w.say.left.into(),
            Some(Open::More(mut before)) if act(w, &said).is_none() && !is_question(w, &said) => {
                before.extend(said);
                parts.push(before);
            }
            _ => parts = clauses(w, &said),
        }
        let mut place = vec![];
        for part in parts {
            match home.decide(w, &part, &talk.about, &mut place) {
                Outcome::Say(text, devices) => {
                    reply.add(&text);
                    talk.about = devices.clone();
                    reply.devices.extend(devices);
                }
                Outcome::Weather => reply.add(&home.weather(w, hub).await),
                Outcome::Do(orders, text) if orders.iter().any(|o| home.is_grave(o)) => {
                    reply.add(&fill(w.say.sure, &[&text]));
                    reply.choices = vec![w.say.yes.into(), w.say.no.into()];
                    talk.open = Some(Open::Sure(orders, None, text, part));
                    break;
                }
                Outcome::Do(orders, text) => {
                    self.carry_out(hub, engine, &by, w, orders, None, text, &mut reply, &mut talk).await?;
                }
                Outcome::Run(a) => {
                    let text = fill(w.say.ran, &[&a.name]);
                    if engine.needs_a_yes(&a) {
                        reply.add(&fill(w.say.sure, &[&text]));
                        reply.choices = vec![w.say.yes.into(), w.say.no.into()];
                        talk.open = Some(Open::Sure(vec![], Some(a.id), text, part));
                        break;
                    }
                    self.carry_out(hub, engine, &by, w, vec![], Some(a.id), text, &mut reply, &mut talk).await?;
                }
                Outcome::Ask(text, choices, so_far) => {
                    reply.add(&text);
                    reply.choices = choices;
                    talk.open = Some(Open::More(so_far));
                    break;
                }
                Outcome::Lost => {
                    reply.add(w.say.lost);
                    reply.choices = w.say.examples.iter().map(|s| s.to_string()).collect();
                    break;
                }
            }
        }
        talk.at = now_ms();
        self.0.lock().unwrap().insert(by.talk.into(), talk);
        Ok(reply)
    }

    #[allow(clippy::too_many_arguments)]
    async fn carry_out(
        &self,
        hub: &Arc<Hub>,
        engine: &Arc<Engine>,
        by: &Speaker<'_>,
        w: &Words,
        orders: Vec<Order>,
        run: Option<String>,
        text: String,
        reply: &mut Reply,
        talk: &mut Talk,
    ) -> Result<()> {
        let jobs = orders.iter().map(|o| hub.command_for(&by.user.name, by.ip, "assistant", &o.id, &o.cap, o.value.clone()));
        let mut errors: Vec<String> =
            futures_util::future::join_all(jobs).await.into_iter().filter_map(|r| r.err()).map(|e| format!("{e:#}")).collect();
        // It may have been switched off since the question.
        let all = if run.is_some() { engine.list()? } else { vec![] };
        let one = run.map(|id| all.into_iter().find(|a| a.id == id && a.enabled));
        if let Some(None) = one {
            errors.push("no such automation".into());
        }
        if let Some(a) = one.flatten() {
            let (door, name) = (engine.opens(&a), a.name.clone());
            let failed = engine.run_for(a).await;
            // The lock's own line names the automation; this one says who has started it.
            if door {
                crate::journal::note(&hub.db, &by.user.name, by.ip, "assistant", &name, failed.is_empty());
            }
            errors.extend(failed);
        }
        // Several orders for one device fail for one reason.
        errors.dedup();
        reply.add(if errors.is_empty() { &text } else { w.say.failed });
        reply.errors.extend(errors);
        let mut seen = HashSet::new();
        talk.about = orders.into_iter().map(|o| o.id).filter(|id| seen.insert(id.clone())).collect();
        reply.devices.extend(talk.about.clone());
        Ok(())
    }
}

impl Reply {
    fn add(&mut self, text: &str) {
        if !self.text.is_empty() {
            self.text.push(' ');
        }
        self.text.push_str(text);
    }
}

// ── Words ─────────────────────────────────────────────────────────────────────

/// Every language there is a file for.
pub fn languages() -> Vec<&'static str> {
    words::ALL.iter().map(|w| w.code).collect()
}
/// The language that knows most of the words; the one of the page where several know as many.
fn language(said: &[String], page: &str) -> &'static Words {
    let means = |w: &Words, s: &String| w.knows(s) || hits(w.yes, s) || hits(w.no, s);
    let known = |w: &&Words| said.iter().filter(|s| *s != "," && number_of(s).is_none() && means(w, s)).count();
    words::ALL.iter().max_by_key(|w| (known(w), w.code == page)).unwrap()
}

/// Lower case, no punctuation, and every number in digits: "двадцать три с половиной" is "23.5".
fn split(text: &str) -> Vec<String> {
    let text = text.to_lowercase().replace('ё', "е").replace('’', "'").replace('%', " % ").replace('°', " ° ");
    let chars: Vec<char> = text.chars().collect();
    let digit = |i: Option<usize>| i.and_then(|i| chars.get(i)).is_some_and(|c| c.is_ascii_digit());
    let mut clean = String::new();
    for (i, c) in chars.iter().enumerate() {
        clean.push(match c {
            '.' | ',' if digit(i.checked_sub(1)) && digit(Some(i + 1)) => '.',
            ',' | ';' => '\n',
            c if c.is_alphanumeric() || "'%°".contains(*c) => *c,
            _ => ' ',
        });
    }
    let mut out: Vec<String> = vec![];
    for (i, part) in clean.split('\n').enumerate() {
        if i > 0 {
            out.push(",".into());
        }
        out.extend(numbers(part.split_whitespace().map(|s| s.trim_matches('\'').to_string()).filter(|s| !s.is_empty()).collect()));
    }
    while out.last().is_some_and(|w| w == ",") {
        out.pop();
    }
    // "7 am" is a time, "I am cold" is not.
    for i in 1..out.len() {
        if out[i] == "am" && number_of(&out[i - 1]).is_some() {
            out[i] = "pm".into();
        }
    }
    out
}

fn numbers(words: Vec<String>) -> Vec<String> {
    let value = |s: &str| words::ALL.iter().flat_map(|w| &w.numbers).find(|(list, _)| hits(list, s)).map(|(_, n)| *n);
    let (mut out, mut i): (Vec<String>, usize) = (vec![], 0);
    while i < words.len() {
        let Some(mut n) = value(&words[i]) else {
            out.push(words[i].clone());
            i += 1;
            continue;
        };
        i += 1;
        // "one hundred", "twenty three", "сто двадцать три"
        while let Some(next) = words.get(i).and_then(|s| value(s)) {
            match (n, next) {
                (1..=9, 100) => n *= 100,
                (n0, 1..=99) if n0 >= 100 && n0 % 100 == 0 => n += next,
                (n0, 1..=9) if n0 % 100 >= 20 && n0 % 10 == 0 => n += next,
                _ => break,
            }
            i += 1;
        }
        let rest = &words[i..];
        let phrases = words::ALL.iter().flat_map(|w| &w.and_a_half).map(|p| p.split(' ').collect::<Vec<_>>());
        let half = phrases.filter(|p| rest.len() >= p.len() && p.iter().zip(rest).all(|(a, b)| a == b)).map(|p| p.len()).max();
        i += half.unwrap_or(0);
        out.push(if half.is_some() { format!("{n}.5") } else { n.to_string() });
    }
    out
}

/// "…and …": a new order begins where something new is to be done.
fn clauses(w: &Words, said: &[String]) -> Vec<Vec<String>> {
    if has(w.later, said) {
        return vec![said.iter().filter(|s| *s != ",").cloned().collect()];
    }
    let mut all: Vec<Vec<String>> = vec![vec![]];
    for word in said {
        if word == "," || hits(w.and, word) { all.push(vec![]) } else { all.last_mut().unwrap().push(word.clone()) }
    }
    let mut out: Vec<Vec<String>> = vec![];
    for part in all.into_iter().filter(|p| !p.is_empty()) {
        match out.last_mut() {
            // "the light in the kitchen and in the hall"; and please, polite words are no order either.
            Some(before) if act(w, &part).is_none() || act(w, before).is_none() && !is_question(w, before) => before.extend(part),
            _ => out.push(part),
        }
    }
    out
}

/// Without its ending: "кухня", "на кухне" and "кухню" are one word.
fn stem(word: &str) -> &str {
    if word.starts_with(|c: char| c.is_ascii_digit()) {
        return word;
    }
    words::ENDINGS.iter().find_map(|e| word.strip_suffix(e).filter(|s| s.chars().count() >= 3)).unwrap_or(word)
}
/// One wrong letter in a longer word is a slip of the tongue, the finger or the recogniser.
fn same(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (stem(a).chars().collect(), stem(b).chars().collect());
    if a == b {
        return true;
    }
    if a.len().min(b.len()) < 5 || a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let from_start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let from_end = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count();
    from_start + from_end + 1 >= a.len().max(b.len())
}

fn has(list: &str, words: &[String]) -> bool {
    find(list, words).is_some()
}
fn fill(template: &str, with: &[&str]) -> String {
    with.iter().fold(template.to_string(), |t, x| t.replacen("{}", x, 1))
}
fn number_of(word: &str) -> Option<f64> {
    word.parse().ok().filter(|n: &f64| n.is_finite())
}
/// 21.5 → "21,5"
fn plain(w: &Words, n: f64) -> String {
    let s = format!("{:.1}", n);
    let s = s.strip_suffix(".0").unwrap_or(&s);
    if w.comma { s.replace('.', ",") } else { s.into() }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Act {
    On,
    Off,
    Open,
    Close,
    Lock,
    Unlock,
    Start,
    Stop,
    Pause,
    Dock,
    Set,
    More,
    Less,
}
#[derive(Debug, Clone, Copy, PartialEq)]
enum Of {
    Brightness,
    Warmth,
    Volume,
    Humidity,
}

/// A yes and nothing else, or a yes to what was asked for: "I'm not sure" and "sure, but later" have one in them too.
fn agrees(w: &Words, said: &[String], asked: &[String]) -> bool {
    let fits = |s: &String| s == "," || [w.yes, w.filler, w.it].iter().any(|l| hits(l, s)) || asked.iter().any(|a| same(a, s));
    has(w.yes, said) && !has(w.no, said) && !has(w.not, said) && said.iter().all(fits)
}

fn is_question(w: &Words, said: &[String]) -> bool {
    [w.ask, w.who, w.r#where, w.time_left, w.state].iter().any(|l| has(l, said))
}

fn quantity(w: &Words, said: &[String]) -> Option<Of> {
    [(w.brightness, Of::Brightness), (w.volume, Of::Volume), (w.humidity, Of::Humidity), (w.warmth, Of::Warmth)]
        .into_iter()
        .find_map(|(list, of)| has(list, said).then_some(of))
}

/// What is to be done. The order matters: "turn off the light on the first floor" has an "on" in it.
fn act(w: &Words, said: &[String]) -> Option<(Act, Option<Of>)> {
    use Act::*;
    let of = quantity(w, said);
    let value = said.iter().any(|s| number_of(s).is_some()) || [w.half, w.full, w.least].iter().any(|l| has(l, said));
    let moods = [
        (w.brighter, More, Of::Brightness),
        (w.dimmer, Less, Of::Brightness),
        (w.warmer, More, Of::Warmth),
        (w.cooler, Less, Of::Warmth),
        (w.louder, More, Of::Volume),
        (w.quieter, Less, Of::Volume),
        (w.glaring, Less, Of::Brightness),
        (w.dark, More, Of::Brightness),
        (w.cold, More, Of::Warmth),
        (w.hot, Less, Of::Warmth),
    ];
    if let Some((_, a, of)) = moods.into_iter().find(|(list, ..)| has(list, said)) {
        return Some((a, Some(of)));
    }
    let colored = w.colors.iter().any(|(_, list)| has(list, said));
    let verbs = [
        (w.unlock, Unlock),
        // "raise the temperature" opens nothing.
        (w.open, if of.is_some() { More } else { Open }),
        (w.close, if of.is_some() { Less } else { Close }),
        (w.lock, Lock),
        (w.dock, Dock),
        (w.pause, Pause),
        (w.stop, Stop),
        (w.off, Off),
        (w.more, More),
        (w.less, Less),
        (w.start, Start),
    ];
    if let Some((_, a)) = verbs.into_iter().find(|(list, _)| has(list, said)) {
        return Some((a, of));
    }
    match (has(w.on, said), has(w.set, said)) {
        (_, true) if value => Some((Set, of)),
        (true, _) if value && (of.is_some() || has(w.degrees, said)) => Some((Set, of)),
        _ if colored => Some((Set, of)),
        (true, _) => Some((On, of)),
        // "поставь чайник", "make light"
        (_, true) => Some((On, of)),
        _ if value && (of.is_some() || has(w.percent, said)) => Some((Set, of)),
        _ => None,
    }
}

// ── The home ──────────────────────────────────────────────────────────────────

struct Place {
    id: String,
    name: String,
    /// The type of the room; empty for a floor.
    kind: String,
    basement: bool,
    words: Vec<String>,
}

struct World<'a> {
    hub: &'a Hub,
    devices: Vec<Device>,
    places: Vec<Place>,
    /// Room and floor of each device.
    at: HashMap<String, (Option<String>, Option<String>)>,
    automations: Vec<Automation>,
    here: Option<&'a str>,
}

fn name_words(name: &str) -> Vec<String> {
    let all: Vec<String> = split(name).into_iter().filter(|w| w != ",").collect();
    let own: Vec<String> = all.iter().filter(|s| !words::ALL.iter().any(|w| hits(w.filler, s))).cloned().collect();
    if own.is_empty() { all } else { own }
}

/// Where a sentence points.
#[derive(Default)]
struct Aim {
    ids: Vec<usize>,
    kinds: Vec<&'static str>,
    /// Kinds that are only meant where there is none of the others.
    spare: Vec<&'static str>,
    /// What the answer calls it if it is more than one thing.
    noun: Option<&'static str>,
    placed: bool,
    named: bool,
    /// Nothing was named: it is what the last sentence was about.
    recalled: bool,
    all: bool,
    /// The first word nobody here knows.
    odd: Option<String>,
    used: HashSet<usize>,
}

impl Aim {
    fn is_spare(&self, d: &Device) -> bool {
        !self.named && self.spare.contains(&d.kind.as_str())
    }
}

impl<'a> World<'a> {
    fn read(hub: &'a Hub, engine: &Engine, here: Option<&'a str>) -> Result<Self> {
        let mut devices = hub.devices();
        devices.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        let (mut places, mut at) = (vec![], HashMap::new());
        for l in hub.plan()?.levels {
            for r in l.rooms.iter().filter(|r| !r.name.is_empty()) {
                places.push(Place {
                    id: r.id.clone(),
                    name: r.name.clone(),
                    kind: if r.kind.is_empty() { "other".into() } else { r.kind.clone() },
                    basement: false,
                    words: name_words(&r.name),
                });
            }
            for p in l.placements {
                if let Some(d) = p.device_id {
                    at.insert(d, (p.room_id, Some(l.id.clone())));
                }
            }
            places.push(Place { words: name_words(&l.name), basement: l.kind == "basement", id: l.id, name: l.name, kind: String::new() });
        }
        for d in &devices {
            let place = at.entry(d.id.clone()).or_insert((None, None));
            if place.0.is_none() {
                // Not on the plan, or in a corner without a name; its own name may tell.
                let own = name_words(&d.name);
                let found = places.iter().filter(|p| !p.kind.is_empty() && p.words.iter().all(|x| own.iter().any(|y| same(x, y))));
                place.0 = found.max_by_key(|p| p.words.len()).map(|p| p.id.clone());
            }
        }
        Ok(Self { hub, devices, places, at, automations: engine.list()?, here })
    }

    fn room_of(&self, d: &Device) -> Option<&Place> {
        let id = self.at.get(&d.id)?.0.as_ref()?;
        self.places.iter().find(|p| p.id == *id)
    }

    /// By what it is, or by its name: a socket may be called "Lamp".
    fn is_a(&self, d: &Device, kinds: &[&str]) -> bool {
        let lists = || words::ALL.iter().flat_map(|w| &w.kinds).filter(|k| k.0.iter().any(|k| kinds.contains(k)));
        kinds.contains(&d.kind.as_str()) || DISGUISE.contains(&d.kind.as_str()) && name_words(&d.name).iter().any(|s| lists().any(|l| hits(l.1, s)))
    }

    /// Rooms and floors by their names, or rooms by what they are for. The longest name wins: "bathroom 2" is not "bathroom".
    fn places(&self, w: &Words, said: &[String]) -> (Vec<&Place>, HashSet<usize>) {
        let spot = |x: &String| said.iter().position(|y| same(x, y));
        let mut found: Vec<(&Place, Vec<usize>)> = self
            .places
            .iter()
            .filter_map(|p| Some((p, p.words.iter().map(spot).collect::<Option<Vec<_>>>()?)))
            .filter(|(_, at)| !at.is_empty())
            .collect();
        let all = found.clone();
        found.retain(|(_, at)| !all.iter().any(|(_, other)| other.len() > at.len() && at.iter().all(|i| other.contains(i))));
        let mut used: HashSet<usize> = found.iter().flat_map(|(_, at)| at.clone()).collect();
        // "The second floor", whatever it is called.
        let floor = said.iter().position(|s| hits(w.floor, s)).filter(|i| !used.contains(i));
        let number = |i: usize| said.get(i).and_then(|s| s.parse::<usize>().ok());
        if let Some((at, n)) = floor.and_then(|f| [f.checked_sub(1), Some(f + 1)].into_iter().flatten().find_map(|i| Some((i, number(i)?)))) {
            let named = self.places.iter().find(|p| p.kind.is_empty() && p.words.contains(&said[at]));
            if let Some(p) = named.or(self.places.iter().filter(|p| p.kind.is_empty() && !p.basement).nth(n.wrapping_sub(1))) {
                used.extend(floor.into_iter().chain([at]));
                found.push((p, vec![]));
            }
        }
        for (kind, list) in &w.rooms {
            let Some(at) = find(list, said).filter(|at| !at.iter().any(|i| used.contains(i))) else { continue };
            let rooms: Vec<_> = self.places.iter().filter(|p| p.kind == *kind).collect();
            if !rooms.is_empty() {
                used.extend(at);
                found.extend(rooms.into_iter().map(|p| (p, vec![])));
            }
        }
        (found.into_iter().map(|(p, _)| p).collect(), used)
    }

    /// What is meant. `before`: the rooms of the order just before in the same sentence.
    fn aim(&self, w: &Words, said: &[String], about: &[String], before: &mut Vec<String>) -> Aim {
        let (said, but) = match said.iter().position(|s| hits(w.except, s)) {
            Some(i) => (&said[..i], &said[i + 1..]),
            None => (said, &said[..0]),
        };
        let (mut places, mut used) = self.places(w, said);
        let (excluded, _) = self.places(w, but);
        let mut aim = Aim { all: has(w.all, said), ..Default::default() };
        let outside = has(w.outside, said);
        if has(w.here, said) && places.is_empty() {
            places = self.places.iter().filter(|p| Some(p.id.as_str()) == self.here).collect();
        }
        // The kind that is asked for, the more exact words first: "hot water" is not "water".
        let mut exact: Vec<&String> = vec![];
        for (kinds, list, noun) in &w.kinds {
            let Some(at) = find(list, said).filter(|at| at.iter().any(|i| !used.contains(i))) else { continue };
            exact.extend(at.iter().map(|i| &said[*i]).filter(|s| !name_words(noun).iter().any(|n| same(n, s))));
            used.extend(at);
            aim.kinds.extend(kinds.iter().map(|k| k.trim_start_matches('?')));
            aim.spare.extend(kinds.iter().filter_map(|k| k.strip_prefix('?')));
            aim.noun = aim.noun.or(Some(noun));
        }
        let lists =
            |d: &Device| w.kinds.iter().filter(|(k, ..)| k.iter().any(|k| k.trim_start_matches('?') == d.kind)).map(|k| k.1).collect::<Vec<_>>();
        let ids_of = |places: &[&Place]| places.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
        let inside = |d: &Device, places: &[String]| {
            let (room, level) = self.at.get(&d.id).cloned().unwrap_or_default();
            [room, level].into_iter().flatten().any(|x| places.contains(&x))
        };

        // By its own name: what is left of it without the room and without what it is anyway.
        let mut best: Vec<(usize, usize, usize)> = vec![];
        for (i, d) in self.devices.iter().enumerate() {
            let room = self.room_of(d).map(|p| p.words.clone()).unwrap_or_default();
            let own: Vec<String> = name_words(&d.name)
                .into_iter()
                .filter(|x| !room.iter().any(|y| same(x, y)) && !lists(d).iter().any(|l| parts_of(l).any(|p| hits(p, x))))
                .collect();
            let at = |x: &String| said.iter().enumerate().position(|(i, y)| !used.contains(&i) && !w.is_mood(y) && same(x, y));
            let digits = |x: &String| x.starts_with(|c: char| c.is_ascii_digit());
            let asked = aim.kinds.contains(&d.kind.as_str());
            let hit = own.iter().filter(|x| at(x).is_some() && (!digits(x) || asked)).count();
            if hit > 0 && (aim.kinds.is_empty() || asked || own.iter().any(|x| !digits(x) && at(x).is_some())) {
                best.push((i, hit, own.len() - hit));
            }
        }
        if let Some(top) = best.iter().map(|b| (b.1, usize::MAX - b.2)).max() {
            aim.named = true;
            aim.ids = best.iter().filter(|b| (b.1, usize::MAX - b.2) == top).map(|b| b.0).collect();
            for x in aim.ids.iter().flat_map(|i| name_words(&self.devices[*i].name)) {
                used.extend(said.iter().enumerate().filter(|(_, y)| same(&x, y)).map(|(i, _)| i));
            }
        } else if !aim.kinds.is_empty() {
            aim.ids = (0..self.devices.len()).filter(|i| self.is_a(&self.devices[*i], &aim.kinds)).collect();
            // "The chandelier" is a light, but not any light if one is called that; and a kettle is never the fridge.
            let called = |i: &usize| name_words(&self.devices[*i].name).iter().any(|n| exact.iter().any(|x| same(n, x)));
            if aim.ids.iter().any(called) {
                aim.ids.retain(called);
            } else if !exact.is_empty() {
                aim.ids.retain(|i| self.devices[*i].kind != "appliance" && aim.kinds.contains(&self.devices[*i].kind.as_str()));
            }
        }

        aim.odd = said
            .iter()
            .enumerate()
            .find(|(i, s)| !used.contains(i) && s.chars().count() > 2 && number_of(s).is_none() && !w.knows(s))
            .map(|x| x.1.clone());
        aim.placed = !places.is_empty() || outside;
        let mut rooms = ids_of(&places);
        if !aim.placed && !aim.all && aim.odd.is_none() && aim.ids.iter().any(|i| inside(&self.devices[*i], before)) {
            rooms = before.clone();
            aim.placed = true;
        } else if aim.placed {
            *before = rooms.clone();
        }
        if aim.placed {
            let out = |d: &Device| outside && self.at.get(&d.id).is_none_or(|(room, _)| room.is_none());
            // A floor and a room in one sentence narrow each other down.
            let (levels, only): (Vec<_>, Vec<_>) = rooms.iter().cloned().partition(|id| self.places.iter().any(|p| p.id == *id && p.kind.is_empty()));
            let fits = |d: &Device| match (levels.is_empty(), only.is_empty()) {
                (true, true) => false,
                (false, true) => inside(d, &levels),
                (true, false) => inside(d, &only),
                (false, false) => inside(d, &levels) && inside(d, &only),
            };
            aim.ids.retain(|i| out(&self.devices[*i]) || fits(&self.devices[*i]));
        }
        let excluded = ids_of(&excluded);
        aim.ids.retain(|i| !inside(&self.devices[*i], &excluded));
        // "Make it brighter": what was talked about just now.
        if aim.ids.is_empty() && aim.kinds.is_empty() && !aim.placed && !aim.all && aim.odd.is_none() {
            aim.ids = (0..self.devices.len()).filter(|i| about.contains(&self.devices[*i].id)).collect();
            aim.named = !aim.ids.is_empty();
            aim.recalled = aim.named;
        }
        aim.used = used;
        aim
    }

    fn is_grave(&self, o: &Order) -> bool {
        self.devices.iter().find(|d| d.id == o.id).is_some_and(|d| needs_a_yes(d, &o.cap, &o.value))
    }

    fn decide(&self, w: &Words, said: &[String], about: &[String], before: &mut Vec<String>) -> Outcome {
        let say = |t: &str| Outcome::Say(t.into(), vec![]);
        if has(w.help, said) {
            return Outcome::Ask(w.say.help.into(), w.say.examples.iter().map(|s| s.to_string()).collect(), vec![]);
        }
        if let Some(a) = self.automation(w, said) {
            return Outcome::Run(a.clone());
        }
        // Doing at once what was meant for later, or for another case, would be worse than doing nothing.
        if has(w.later, said) && !has(w.ask, said) {
            return say(w.say.later);
        }
        if is_question(w, said) {
            return self.answer(w, said, about, before);
        }
        if has(w.not, said) {
            return say(w.say.left);
        }
        let (leaving, night) = (has(w.leaving, said), has(w.night, said));
        if leaving || night {
            return self.good_bye(w);
        }
        let Some((act, of)) = act(w, said) else {
            let aim = self.aim(w, said, about, before);
            if aim.kinds == ["weather"] {
                return Outcome::Weather;
            }
            // "The heating in the bathroom, 24"
            if !aim.ids.is_empty() && said.iter().enumerate().any(|(i, s)| !aim.used.contains(&i) && number_of(s).is_some()) {
                return self.order(w, said, about, before, Act::Set, None);
            }
            // Just "the washing machine": how is it?
            return if aim.ids.is_empty() || aim.odd.is_some() { Outcome::Lost } else { self.answer(w, said, about, before) };
        };
        self.order(w, said, about, before, act, of)
    }

    /// Its name, and either nothing else or the word that it is one.
    fn automation(&self, w: &Words, said: &[String]) -> Option<&Automation> {
        let meant: Vec<&String> = said.iter().filter(|s| *s != "," && !hits(w.filler, s) && !hits(w.and, s)).collect();
        let told = has(w.scene, said) || has(w.start, said);
        let fits = |a: &&Automation| {
            let name = name_words(&a.name);
            let named = !name.is_empty() && name.iter().all(|x| meant.iter().any(|y| same(x, y)));
            // "Don't run Cinema", "Cinema in ten minutes", "did Cinema run": only its name may hold such words.
            let rest: Vec<String> = said.iter().filter(|s| !name.iter().any(|x| same(x, s))).cloned().collect();
            let now = !has(w.not, &rest) && !has(w.later, &rest) && !is_question(w, &rest);
            named && now && a.enabled && (told || meant.len() == name.len())
        };
        self.automations.iter().filter(fits).max_by_key(|a| name_words(&a.name).len())
    }

    fn good_bye(&self, w: &Words) -> Outcome {
        let on: Vec<&Device> = self.devices.iter().filter(|d| EVERYTHING.contains(&d.kind.as_str()) && is_on(d)).collect();
        let doors: Vec<&Device> =
            self.devices.iter().filter(|d| ["contact", "lock", "gate"].contains(&d.kind.as_str()) && (is_open(d).is_some() || !d.online)).collect();
        let (shut, open) =
            if doors.is_empty() { Default::default() } else { self.which(w, &doors, |d| is_open(d) == Some(true), [w.say.is_open, w.say.all_shut]) };
        let orders: Vec<Order> = on.iter().filter_map(|d| order(d, Act::Off)).collect();
        if orders.is_empty() {
            return Outcome::Say(format!("{} {shut}", w.say.all_off).trim_end().into(), open);
        }
        Outcome::Do(orders, format!("{} {shut}", fill(w.say.off, &[&self.names(w, &on)])).trim_end().into())
    }

    /// Which of them stand open, or are wet. One that no longer reports is named: nobody may leave because it was shut yesterday.
    fn which(&self, w: &Words, of: &[&Device], bad: impl Fn(&Device) -> bool, [some, none]: [&str; 2]) -> (String, Vec<String>) {
        let (heard, silent): (Vec<&Device>, Vec<&Device>) = of.iter().partition(|d| d.online);
        let open: Vec<&Device> = heard.iter().copied().filter(|d| bad(d)).collect();
        let mut text = vec![];
        if !open.is_empty() {
            text.push(fill(some, &[&self.names(w, &open)]));
        } else if silent.is_empty() {
            text.push(none.into());
        }
        if !silent.is_empty() {
            text.push(format!("{}: {}.", self.names(w, &silent), w.say.unreachable));
        }
        (text.join(" "), open.iter().chain(&silent).map(|d| d.id.clone()).collect())
    }

    fn order(&self, w: &Words, said: &[String], about: &[String], before: &mut Vec<String>, act: Act, of: Option<Of>) -> Outcome {
        // "I am cold" is about the heating, even if the last words were about a lamp.
        let felt: Option<&[&str]> = match () {
            _ if has(w.cold, said) || has(w.hot, said) => Some(&CLIMATE),
            _ if has(w.dark, said) || has(w.glaring, said) => Some(&["light"]),
            _ => None,
        };
        let fits = |id: &&String| felt.is_none_or(|kinds| self.devices.iter().any(|d| d.id == **id && kinds.contains(&d.kind.as_str())));
        let about: Vec<String> = about.iter().filter(fits).cloned().collect();
        let mut aim = self.aim(w, said, &about, before);
        let say = |t: String| Outcome::Say(t, vec![]);
        let free = |i: &usize| !aim.used.contains(i);
        let number = (0..said.len()).filter(free).find_map(|i| number_of(&said[i]));
        let share = if has(w.full, said) {
            Some(100.)
        } else if has(w.half, said) {
            Some(50.)
        } else if has(w.least, said) {
            Some(0.)
        } else {
            None
        };
        let percent = share.is_some() || has(w.percent, said);
        let number = number.or(share);
        let mode = w.modes.iter().find(|(_, list)| (0..said.len()).filter(free).any(|i| hits(list, &said[i]))).map(|m| m.0);
        let color = w.colors.iter().find(|(_, list)| (0..said.len()).filter(free).any(|i| hits(list, &said[i]))).map(|c| c.0);

        // Nothing was named: the quantity tells what it is about.
        if aim.kinds.is_empty() && !aim.named {
            let guess: &[&'static str] = match of {
                Some(Of::Brightness) => &["light"],
                Some(Of::Volume) => &["tv", "media"],
                Some(Of::Humidity) => &["dehumidifier", "freshener"],
                Some(Of::Warmth) => &CLIMATE,
                None if color.is_some() => &["light"],
                None if act == Act::Set && !percent && number.is_some_and(|n| (5. ..=35.).contains(&n)) => &CLIMATE,
                None if act == Act::Off && aim.all => &EVERYTHING,
                None if [Act::On, Act::Off].contains(&act) && aim.placed => {
                    if aim.all {
                        &EVERYTHING
                    } else {
                        &["light"]
                    }
                }
                None => &[],
            };
            if guess.is_empty() || aim.odd.is_some() {
                return Outcome::Lost;
            }
            aim.kinds = guess.to_vec();
            let (named_place, wanted) = (aim.placed, aim.all);
            // The same words again, now with the kind they stand for.
            let ids = (0..self.devices.len()).filter(|i| guess.contains(&self.devices[*i].kind.as_str()));
            let rooms: Vec<String> = before.clone();
            aim.ids = ids
                .filter(|i| {
                    let (room, level) = self.at.get(&self.devices[*i].id).cloned().unwrap_or_default();
                    !named_place || rooms.is_empty() && room.is_none() || [room, level].into_iter().flatten().any(|x| rooms.contains(&x))
                })
                .collect();
            // An air conditioner that is off is not what somebody means by "22 degrees" where the heating runs.
            if *guess == CLIMATE && aim.ids.iter().any(|i| !is_asleep(&self.devices[*i])) {
                aim.ids.retain(|i| !is_asleep(&self.devices[*i]));
            }
            aim.all = wanted;
            let (skip, _) = said.iter().position(|s| hits(w.except, s)).map(|i| self.places(w, &said[i + 1..])).unwrap_or_default();
            aim.ids.retain(|i| {
                !self.at.get(&self.devices[*i].id).is_some_and(|(r, l)| skip.iter().any(|p| Some(&p.id) == r.as_ref() || Some(&p.id) == l.as_ref()))
            });
        }
        let wish = Wish { act, of, number, percent, relative: !has(w.to, said), mode, color, dark: has(w.dark, said) };
        let mut able: Vec<(&Device, Vec<Order>)> = vec![];
        let mut known = vec![];
        for d in aim.ids.iter().map(|i| &self.devices[*i]) {
            known.push(d);
            let orders = wish.orders(d);
            if !orders.is_empty() {
                able.push((d, orders));
            }
        }
        if able.iter().any(|(d, _)| !aim.is_spare(d)) {
            able.retain(|(d, _)| !aim.is_spare(d));
        }
        if able.is_empty() {
            return match known.as_slice() {
                [] => say(w.say.nothing_there.into()),
                [d] => say(fill(w.say.cannot, &[&d.name])),
                _ => say(capital(&fill(w.say.cannot, &[aim.noun.unwrap_or(&known[0].name)]))),
            };
        }

        // More than one, and nobody said which.
        let vague = !aim.placed && !aim.all && able.len() > 1;
        if vague && !aim.named {
            let room = |d: &Device| self.at.get(&d.id).and_then(|a| a.0.clone());
            let here: Vec<_> = able.iter().filter(|(d, _)| self.here.is_some() && room(d).as_deref() == self.here).cloned().collect();
            let running: Vec<_> =
                able.iter().filter(|(d, _)| [Act::Off, Act::Less, Act::Pause, Act::Stop].contains(&act) && is_on(d)).cloned().collect();
            let lone = |of: &[(&Device, Vec<Order>)]| {
                of.len() == 1 || of.first().is_some_and(|f| room(f.0).is_some() && of.iter().all(|d| room(d.0) == room(f.0)))
            };
            if let Some(few) = [here, running, able.clone()].into_iter().find(|l| !l.is_empty() && lone(l)) {
                able = few;
            } else {
                return self.ask(w, said, &able.iter().map(|a| a.0).collect::<Vec<_>>());
            }
        }
        // A place nobody knows must not turn into every place. And a plug is not like the next one: a fridge may hang on it.
        let blunt = able.len() > 1
            && !aim.all
            && (aim.named || able.iter().any(|(d, _)| ["plug", "switch", "lock", "gate"].iter().any(|k| *k == d.kind && aim.kinds.contains(k))));
        if blunt || aim.odd.is_some() && !aim.placed && !aim.named {
            return self.ask(w, said, &able.iter().map(|a| a.0).collect::<Vec<_>>());
        }

        let devices: Vec<&Device> = able.iter().map(|a| a.0).collect();
        let whom = match aim.noun {
            Some(noun) if devices.len() > 1 => {
                format!("{noun}, {}", if aim.all && !aim.placed { w.say.everywhere.into() } else { self.rooms(w, &devices) })
            }
            _ => self.names(w, &devices),
        };
        let orders: Vec<Order> = able.into_iter().flat_map(|a| a.1).collect();
        let text = wish.told(w, &orders, &whom, &devices);
        if orders.iter().all(|o| self.devices.iter().any(|d| d.id == o.id && d.state.get(&o.cap) == Some(&o.value))) {
            return Outcome::Say(w.say.already.into(), devices.iter().map(|d| d.id.clone()).collect());
        }
        Outcome::Do(orders, text)
    }

    /// Rooms, if that tells them apart, otherwise names.
    fn ask(&self, w: &Words, said: &[String], of: &[&Device]) -> Outcome {
        let rooms: Vec<&str> =
            self.places.iter().filter(|p| of.iter().any(|d| self.room_of(d).is_some_and(|r| r.id == p.id))).map(|p| p.name.as_str()).collect();
        let outside = of.iter().any(|d| self.room_of(d).is_none());
        let by_room = !rooms.is_empty() && rooms.len() + outside as usize > 1;
        let mut choices: Vec<String> =
            if by_room { rooms.iter().take(7).map(|s| s.to_string()).collect() } else { of.iter().take(7).map(|d| d.name.clone()).collect() };
        if by_room {
            choices.extend(outside.then(|| w.say.outside.into()));
            choices.push(w.say.everywhere.into());
        }
        let known = |s: &&String| number_of(s).is_some() || w.knows(s) || self.places.iter().any(|p| p.words.iter().any(|x| same(x, s)));
        Outcome::Ask(if by_room { w.say.r#where } else { w.say.which }.into(), choices, said.iter().filter(known).cloned().collect())
    }

    // ── Answers ───────────────────────────────────────────────────────────────

    fn answer(&self, w: &Words, said: &[String], about: &[String], before: &mut Vec<String>) -> Outcome {
        let mut aim = self.aim(w, said, about, before);
        let ids = |l: &[&Device]| l.iter().map(|d| d.id.clone()).collect::<Vec<_>>();
        let say = |t: &str| Outcome::Say(t.into(), vec![]);
        if has(w.who, said) {
            let people = presence::people(self.hub, "").unwrap_or_default();
            let home: Vec<&str> = people.iter().filter(|p| p["home"] == true).filter_map(|p| p["name"].as_str()).collect();
            return if home.is_empty() { say(w.say.nobody) } else { say(&fill(w.say.home, &[&home.join(", ")])) };
        }
        let of = quantity(w, said);
        if aim.kinds.contains(&"weather")
            || of == Some(Of::Warmth) && has(w.outside, said)
            || has(w.cold, said) && (!aim.placed || has(w.outside, said))
            || has(w.hot, said) && has(w.outside, said)
        {
            return Outcome::Weather;
        }
        if has(w.time_left, said) && !aim.ids.is_empty() {
            let asked: Vec<&Device> = aim.ids.iter().map(|i| &self.devices[*i]).collect();
            let busy: Vec<&Device> = asked.iter().copied().filter(|d| is_busy(d)).collect();
            let told = if busy.is_empty() { asked } else { busy };
            return Outcome::Say(told.iter().map(|d| self.time_left(w, d)).collect::<Vec<_>>().join(" "), ids(&told));
        }
        if let Some(used) = self.used(w, said, &aim) {
            return used;
        }
        let sensors: Vec<&Device> = aim.ids.iter().map(|i| &self.devices[*i]).filter(|d| DANGERS.contains(&d.kind.as_str())).collect();
        if !sensors.is_empty() {
            let alarm = |d: &Device| DANGERS.iter().any(|cap| d.state.get(*cap) == Some(&Value::Bool(true)));
            let (text, found) = self.which(w, &sensors, alarm, [w.say.alarm, w.say.calm]);
            return Outcome::Say(text, found);
        }
        // How much is it?
        let caps: &[&str] = match of {
            _ if has(w.co2, said) => &["co2", "pm25"],
            _ if has(w.power, said) => &["power"],
            Some(Of::Humidity) => &["humidity"],
            Some(Of::Warmth) => &["temperature", "water_temperature", "oven_temperature"],
            Some(Of::Brightness) => &["brightness"],
            Some(Of::Volume) => &["volume"],
            None => &[],
        };
        if caps == ["power"] && aim.ids.is_empty() {
            aim.kinds = vec!["meter"];
        }
        if !caps.is_empty() {
            return self.readings(w, &aim, caps, before);
        }
        let mut known: Vec<&Device> = aim.ids.iter().map(|i| &self.devices[*i]).collect();
        if known.iter().any(|d| !aim.is_spare(d)) {
            known.retain(|d| !aim.is_spare(d));
        }
        let (doors, running) = (["lock", "contact", "gate", "cover"], has(w.state_on, said));
        let asks_open = has(w.open, said) || has(w.close, said) || has(w.lock, said) || has(w.unlock, said);
        if asks_open || !known.is_empty() && known.iter().all(|d| doors.contains(&d.kind.as_str())) {
            let asked: Vec<&Device> = if aim.kinds.is_empty() && !aim.named {
                self.within(&aim, before).filter(|d| ["contact", "lock", "gate"].contains(&d.kind.as_str())).collect()
            } else {
                known
            };
            let told: Vec<&Device> = asked.into_iter().filter(|d| is_open(d).is_some() || !d.online).collect();
            return match told.as_slice() {
                [] => say(w.say.nothing_there),
                [d] => Outcome::Say(format!("{}: {}.", self.names(w, &[d]), self.state(w, d)), ids(&[d])),
                many => {
                    let (text, open) = self.which(w, many, |d| is_open(d) == Some(true), [w.say.is_open, w.say.all_shut]);
                    Outcome::Say(text, open)
                }
            };
        }
        // "Where is the light on?" asks for rooms, not for lamps.
        if let (true, true, Some(noun)) = (has(w.r#where, said) && !known.is_empty(), running, aim.noun) {
            let off = has(w.off, said);
            known.retain(|d| is_on(d) != off);
            let text = if known.is_empty() { w.say.all_off.into() } else { format!("{}: {}.", capital(noun), self.rooms(w, &known)) };
            return Outcome::Say(text, ids(&known));
        }
        match known.as_slice() {
            [] if !aim.kinds.is_empty() => say(w.say.nothing_there),
            // "Is the iron off?" of an iron nobody knows: a list of other things would sound like a yes.
            [] if running && aim.odd.is_some() && !has(w.ask, said) => say(w.say.nothing_there),
            [] if running || aim.placed && aim.odd.is_none() => {
                let on: Vec<&Device> = self
                    .within(&aim, before)
                    .filter(|d| !["plug", "switch", "camera", "valve", "ev_charger"].contains(&d.kind.as_str()) && is_on(d))
                    .collect();
                let text = if on.is_empty() { w.say.all_off.into() } else { fill(w.say.is_on, &[&self.names(w, &on)]) };
                Outcome::Say(text, ids(&on))
            }
            [] => Outcome::Lost,
            // "Is the vacuum at work?"
            [d] if status(d).is_some() && is_open(d).is_none() && !d.capabilities.iter().any(|c| ["on", "mode"].contains(&c.id.as_str())) => {
                Outcome::Say(self.time_left(w, d), ids(&[d]))
            }
            [d] => Outcome::Say(format!("{}: {}.", self.names(w, &[d]), self.state(w, d)), ids(&[d])),
            many => {
                let on: Vec<&Device> = many.iter().copied().filter(|d| is_on(d)).collect();
                let text = if on.is_empty() { w.say.all_off.into() } else { fill(w.say.is_on, &[&self.names(w, &on)]) };
                Outcome::Say(text, ids(&on))
            }
        }
    }

    fn within<'b>(&'b self, aim: &'b Aim, places: &'b [String]) -> impl Iterator<Item = &'b Device> {
        self.devices.iter().filter(move |d| {
            let (room, level) = self.at.get(&d.id).cloned().unwrap_or_default();
            !aim.placed || places.is_empty() && room.is_none() || [room, level].into_iter().flatten().any(|x| places.contains(&x))
        })
    }

    fn readings(&self, w: &Words, aim: &Aim, caps: &[&str], places: &[String]) -> Outcome {
        let value = |d: &Device| caps.iter().find_map(|c| Some((c.to_string(), d.state.get(*c)?.as_f64()?)));
        let chosen = aim.named || !aim.kinds.is_empty();
        let mut found: Vec<(&Device, String, f64)> = vec![];
        for d in self.within(aim, places) {
            let wanted = if aim.named || !aim.ids.is_empty() {
                aim.ids.iter().any(|i| self.devices[*i].id == d.id)
            } else {
                !chosen || aim.kinds.contains(&d.kind.as_str())
            };
            if let Some((cap, n)) = value(d).filter(|_| wanted) {
                // The air of a room, not of the fridge that stands in it.
                if chosen || cap != "temperature" || ["climate_sensor", "thermostat", "ac", "heater", "heat_pump"].contains(&d.kind.as_str()) {
                    found.push((d, cap, n));
                }
            }
        }
        if !chosen {
            // One value for a room, and a sensor knows better than a radiator.
            found.sort_by_key(|(d, ..)| d.kind != "climate_sensor");
            let mut seen = HashSet::new();
            found.retain(|(d, ..)| self.at.get(&d.id).and_then(|a| a.0.clone()).is_none_or(|room| seen.insert(room)));
        }
        if found.is_empty() {
            return Outcome::Say(w.say.no_reading.into(), vec![]);
        }
        if let [(d, cap, n)] = found.as_slice()
            && cap == "power"
            && d.kind == "meter"
        {
            return Outcome::Say(fill(w.say.now, &[&plain(w, n.round())]), vec![d.id.clone()]);
        }
        let place = |d: &Device| if chosen { d.name.clone() } else { self.room_of(d).map_or(d.name.clone(), |p| p.name.clone()) };
        let list: Vec<String> = found.iter().take(8).map(|(d, cap, n)| format!("{} {}{}", place(d), plain(w, *n), unit_of(w, d, cap))).collect();
        Outcome::Say(format!("{}.", list.join(", ")), found.iter().take(8).map(|(d, ..)| d.id.clone()).collect())
    }

    /// "How much water this month?", "What did the kettle use yesterday?"
    fn used(&self, w: &Words, said: &[String], aim: &Aim) -> Option<Outcome> {
        let period = w.periods.iter().find(|p| has(p.0, said));
        let cap = match () {
            _ if period.is_none() && !has(w.spent, said) || quantity(w, said).is_some() => return None,
            _ if has(w.water, said) => "water",
            _ if has(w.gas, said) => "gas",
            _ if has(w.power, said) || has(w.spent, said) => "energy",
            _ => return None,
        };
        let (_, range, ago, name) = period.or(w.periods.last())?;
        let now = chrono::Local::now().naive_local();
        let _ = self.hub.save_history();
        let r = stats::report(self.hub, range, (*ago > 0).then(|| now.date() - chrono::Days::new(*ago)), now).ok()?;
        let price = |cost: f64| if cost < 0.05 { String::new() } else { format!(", {} {}", plain(w, cost), self.hub.settings().currency) };
        let kwh = |n: f64| format!("{} {}", plain(w, n), w.unit("kWh"));
        let say = |text: String, ids| Some(Outcome::Say(format!("{name}: {text}."), ids));
        if cap != "energy" {
            let of: Vec<_> = r.volumes.iter().filter(|v| v.cap == cap).collect();
            let (n, cost) = of.iter().fold((0., 0.), |a, v| (a.0 + v.total, a.1 + v.cost));
            // Water by the glass is said in litres.
            let amount = if cap == "water" && n < 1. {
                format!("{} {}", plain(w, (n * 1000.).round()), w.unit("L"))
            } else {
                format!("{} {}", plain(w, n), w.unit("m³"))
            };
            return if of.is_empty() { Some(Outcome::Say(w.say.no_reading.into(), vec![])) } else { say(amount + &price(cost), vec![]) };
        }
        let chosen: Vec<&Device> = aim.ids.iter().map(|i| &self.devices[*i]).filter(|d| !aim.recalled && d.kind != "meter").collect();
        if chosen.is_empty() && (r.has_meter || r.total.consumption > 0.) {
            return say(kwh(r.total.consumption) + &price(r.total.cost), vec![]);
        }
        let list: Vec<_> = r.devices.iter().filter_map(|e| Some((*chosen.iter().find(|d| d.id == e.device_id)?, e))).collect();
        if list.is_empty() {
            return Some(Outcome::Say(w.say.no_reading.into(), vec![]));
        }
        let text = some_of(w, list.iter().map(|(d, e)| format!("{} {}{}", d.name, kwh(e.kwh), price(e.cost))).collect());
        say(text, list.iter().map(|(d, _)| d.id.clone()).collect())
    }

    async fn weather(&self, w: &Words, hub: &Hub) -> String {
        let degrees = |n: f64| format!("{}°", plain(w, n));
        let station = self.devices.iter().filter(|d| d.kind == "weather" && d.online).find_map(|d| d.state.get("temperature")?.as_f64());
        // Yesterday and before come first: the forecast begins two weeks ago.
        let sky = tokio::time::timeout(Duration::from_secs(8), weather::forecast(hub)).await.ok().and_then(Result::ok).unwrap_or_default();
        let today = |k: &str| sky["daily"][k].as_array().and_then(|a| a.get(14)).and_then(Value::as_f64);
        let now = station.or(sky["current"]["temperature_2m"].as_f64());
        match (now, today("temperature_2m_min"), today("temperature_2m_max"), today("precipitation_sum")) {
            (Some(now), Some(min), Some(max), Some(rain)) => {
                fill(w.say.forecast, &[&degrees(now), &degrees(min.round()), &degrees(max.round()), &plain(w, rain)])
            }
            (Some(now), ..) => format!("{}.", degrees(now)),
            _ => w.say.no_reading.into(),
        }
    }

    /// "Входная дверь, Кухонное окно и ещё 3"
    fn names(&self, w: &Words, of: &[&Device]) -> String {
        let one = |d: &&Device| {
            let own = name_words(&d.name);
            let room = self.room_of(d).filter(|p| !p.words.iter().all(|x| own.iter().any(|y| same(x, y))));
            room.map_or(d.name.clone(), |p| format!("{} ({})", d.name, p.name))
        };
        some_of(w, of.iter().map(one).collect())
    }
    fn rooms(&self, w: &Words, of: &[&Device]) -> String {
        let mut list: Vec<String> = vec![];
        for name in of.iter().map(|d| self.room_of(d).map_or(w.say.outside.into(), |p| p.name.clone())) {
            if !list.contains(&name) {
                list.push(name);
            }
        }
        some_of(w, list)
    }

    /// "The washing machine: 1 h 20 min left, until 15:20."
    fn time_left(&self, w: &Words, d: &Device) -> String {
        let name = self.names(w, &[d]);
        let minutes = d.state.get("remaining").and_then(Value::as_f64).map(|n| n.round() as i64).filter(|n| *n > 0);
        match (is_busy(d), minutes) {
            (true, Some(m)) => {
                let parts = [(w.say.hours, m / 60), (w.say.minutes, m % 60)];
                let long: Vec<_> = parts.iter().filter(|(_, n)| *n > 0).map(|(say, n)| fill(say, &[&n.to_string()])).collect();
                let until = chrono::Local::now() + chrono::Duration::minutes(m);
                fill(w.say.left_for, &[&name, &long.join(" "), &until.format("%H:%M").to_string()])
            }
            (true, None) => fill(w.say.busy, &[&name]),
            _ if status(d).is_some_and(|s| ["finish", "done", "end", "complete"].iter().any(|w| s.contains(w))) => fill(w.say.finished, &[&name]),
            _ => fill(w.say.idle, &[&name]),
        }
    }

    /// How one device is doing.
    fn state(&self, w: &Words, d: &Device) -> String {
        let [on, off, open, shut, locked, unlocked] = w.say.state;
        if !d.online {
            return w.say.unreachable.into();
        }
        let mut out: Vec<String> = vec![];
        if let Some(l) = d.state.get("lock").and_then(Value::as_bool) {
            out.push(if l { locked } else { unlocked }.into());
        } else if let Some(o) = is_open(d) {
            out.push(if o { open } else { shut }.into());
        } else if d.capabilities.iter().any(|c| ["on", "mode"].contains(&c.id.as_str())) {
            out.push(if is_on(d) { on } else { off }.into());
        }
        for cap in ["temperature", "water_temperature", "humidity", "soc", "power", "brightness"] {
            if let Some(n) = d.state.get(cap).and_then(Value::as_f64).filter(|_| cap != "brightness" || is_on(d)) {
                out.push(format!("{}{}", plain(w, n), unit_of(w, d, cap)));
            }
        }
        if out.is_empty() { w.say.no_reading.trim_end_matches('.').into() } else { out.join(", ") }
    }
}

fn capital(text: &str) -> String {
    let mut rest = text.chars();
    rest.next().into_iter().flat_map(char::to_uppercase).chain(rest).collect()
}
fn some_of(w: &Words, list: Vec<String>) -> String {
    let more = list.len().saturating_sub(5);
    // "Light, Hall" is one thing.
    let and = if list.iter().any(|x| x.contains(',')) { "; " } else { ", " };
    let text = list.iter().take(5).cloned().collect::<Vec<_>>().join(and);
    if more > 0 { format!("{text} {}", fill(w.say.more, &[&more.to_string()])) } else { text }
}
fn unit_of(w: &Words, d: &Device, cap: &str) -> String {
    match d.capabilities.iter().find(|c| c.id == cap).and_then(|c| c.unit.as_deref()) {
        Some("°C") => "°".into(),
        Some(u) => format!(" {}", w.unit(u)),
        None => String::new(),
    }
}

fn status(d: &Device) -> Option<String> {
    d.state.get("status").and_then(Value::as_str).map(str::to_lowercase)
}
fn is_on(d: &Device) -> bool {
    match (d.state.get("on"), d.state.get("mode").and_then(Value::as_str)) {
        (Some(on), _) => on == true,
        (_, Some(mode)) => mode != "off",
        _ => status(d).is_some() && is_busy(d),
    }
}
/// A washing machine that is switched on need not be washing.
fn is_busy(d: &Device) -> bool {
    const BUSY: [&str; 13] = ["run", "work", "clean", "play", "heat", "brew", "wash", "dry", "mow", "rins", "spin", "return", "in_use"];
    match status(d) {
        Some(s) => BUSY.iter().any(|w| s.starts_with(w)),
        None => d.state.get("power").and_then(Value::as_f64).is_some_and(|w| w > 10.),
    }
}
/// It can be switched, and is off.
fn is_asleep(d: &Device) -> bool {
    !is_on(d) && (d.state.contains_key("on") || d.state.contains_key("mode"))
}
fn is_open(d: &Device) -> Option<bool> {
    let s = &d.state;
    if d.kind == "valve" {
        return s.get("on")?.as_bool();
    }
    s.get("contact").and_then(Value::as_bool).or(s.get("lock").and_then(Value::as_bool).map(|l| !l)).or_else(|| match d.kind.as_str() {
        "cover" | "gate" => {
            s.get("position").and_then(Value::as_f64).map(|p| p > 0.).or(s.get("status").and_then(Value::as_str).map(|s| s != "closed"))
        }
        _ => None,
    })
}

// ── From the wish to the order ────────────────────────────────────────────────

/// Whole numbers without a point, as the devices report them.
fn number(n: f64) -> Value {
    let n = (n * 10.).round() / 10.;
    if n.fract() == 0. { json!(n as i64) } else { json!(n) }
}

struct Wish {
    act: Act,
    of: Option<Of>,
    number: Option<f64>,
    percent: bool,
    /// "by two degrees" rather than "to 22 degrees".
    relative: bool,
    mode: Option<&'static str>,
    color: Option<&'static str>,
    dark: bool,
}

fn writable<'d>(d: &'d Device, id: &str) -> Option<&'d Capability> {
    d.capabilities.iter().find(|c| c.id == id && c.writable)
}

fn order(d: &Device, act: Act) -> Option<Order> {
    use Act::*;
    let to = |cap: &str, value: Value| writable(d, cap).map(|_| Order { id: d.id.clone(), cap: cap.into(), value });
    let press = |names: &[&str]| {
        let c = writable(d, "action")?;
        names.iter().find(|n| c.options.iter().any(|o| o == *n)).and_then(|n| to("action", json!(n)))
    };
    let mode = |on: bool| {
        let c = writable(d, "mode").filter(|c| c.options.iter().any(|o| o == "off"))?;
        let first = ["auto", "heat"].into_iter().find(|m| c.options.iter().any(|o| o == m));
        let wanted = if on { first.or(c.options.iter().map(String::as_str).find(|o| *o != "off"))? } else { "off" };
        to("mode", json!(wanted))
    };
    // Up and down belong to what moves; "open" for the tap means that water runs.
    let end =
        |open: bool| writable(d, "position").and_then(|c| to("position", number(if open { c.max.unwrap_or(100.) } else { c.min.unwrap_or(0.) })));
    let tap = |open: bool| (d.kind == "valve").then(|| to("on", json!(open))).flatten();
    match act {
        On => to("on", json!(true)).or_else(|| mode(true)).or_else(|| press(&["start", "play"])),
        Off => to("on", json!(false)).or_else(|| mode(false)).or_else(|| press(&["stop", "dock", "pause"])),
        Open => tap(true).or_else(|| to("lock", json!(false))).or_else(|| press(&["open"])).or_else(|| end(true)),
        Close => tap(false).or_else(|| to("lock", json!(true))).or_else(|| press(&["close"])).or_else(|| end(false)),
        Lock => to("lock", json!(true)),
        Unlock => to("lock", json!(false)),
        Start => press(&["start", "play", "feed", "water", "clean"]).or_else(|| order(d, On)),
        Stop => press(&["stop", "pause"]).or_else(|| order(d, Off)),
        Pause => press(&["pause"]),
        Dock => press(&["dock"]),
        Set | More | Less => None,
    }
}

impl Wish {
    fn orders(&self, d: &Device) -> Vec<Order> {
        let to = |cap: &str, value: Value| Order { id: d.id.clone(), cap: cap.into(), value };
        if let Some(mode) = self.mode.filter(|_| [Act::On, Act::Set, Act::Start].contains(&self.act)) {
            let Some(_) = writable(d, "mode").filter(|c| c.options.iter().any(|o| o == mode)) else { return vec![] };
            // "Heat to 23 degrees"
            let degrees = self.number.filter(|_| writable(d, "target_temperature").is_some()).map(|n| to("target_temperature", number(n)));
            return [to("mode", json!(mode))].into_iter().chain(degrees).collect();
        }
        if let (Some(color), Act::On | Act::Set | Act::Start) = (self.color, self.act) {
            let on = order(d, Act::On).filter(|_| !is_on(d));
            return writable(d, "color").map(|_| on.into_iter().chain([to("color", json!(color))]).collect()).unwrap_or_default();
        }
        // "Open the blinds halfway"
        if let (Act::Open | Act::Close, Some(n), Some(c)) = (self.act, self.number, writable(d, "position")) {
            let (min, max) = (c.min.unwrap_or(0.), c.max.unwrap_or(100.));
            let open = if self.act == Act::Open { n } else { 100. - n };
            return vec![to("position", number((min + (max - min) * open / 100.).clamp(min, max)))];
        }
        if !matches!(self.act, Act::Set | Act::More | Act::Less) {
            return order(d, self.act).into_iter().collect();
        }
        // Warm light is a colour, not a temperature.
        if d.kind == "light" && self.of == Some(Of::Warmth) {
            let Some(c) = writable(d, "color_temp").filter(|_| self.act != Act::Set) else { return vec![] };
            let (min, max) = (c.min.unwrap_or(2200.), c.max.unwrap_or(6500.));
            let now = d.state.get("color_temp").and_then(Value::as_f64).unwrap_or((min + max) / 2.);
            let step = (max - min) / 5. * if self.act == Act::More { -1. } else { 1. };
            return vec![to("color_temp", number((now + step).clamp(min, max).round()))];
        }
        let wanted: &[&str] = match self.of {
            Some(Of::Brightness) => &["brightness"],
            Some(Of::Volume) => &["volume"],
            Some(Of::Humidity) => &["target_humidity"],
            Some(Of::Warmth) => &["target_temperature"],
            None => &["brightness", "position", "volume", "target_temperature", "target_humidity"],
        };
        let Some(c) = wanted.iter().find_map(|id| writable(d, id)) else {
            // "На кухне темно", and the lamp there can only be on or off.
            return if self.dark && !is_on(d) { order(d, Act::On).into_iter().collect() } else { vec![] };
        };
        let (min, max) = (c.min.unwrap_or(0.), c.max.unwrap_or(100.));
        let now = d.state.get(&c.id).and_then(Value::as_f64);
        let step = match c.id.as_str() {
            "target_temperature" => 1.,
            "volume" => 10.,
            "target_humidity" => 5.,
            _ => 20.,
        };
        let (switched, asleep) = (order(d, Act::On), is_asleep(d));
        let n = match (self.act, self.number) {
            (Act::Set, Some(n)) => n,
            (Act::More | Act::Less, Some(n)) if !self.relative => n,
            (Act::Set, None) => return vec![],
            // A lamp that is off is not made brighter but switched on, and one that is off is dark enough.
            (Act::More, None) if asleep && c.id == "brightness" => return switched.into_iter().collect(),
            (Act::Less, _) if asleep => return vec![],
            // Cooling is not meant by "it is cold".
            (Act::More, _) if asleep && d.kind == "ac" => return vec![],
            (act, by) => {
                let by = by.unwrap_or(step);
                now.unwrap_or((min + max) / 2.) + if act == Act::More { by } else { -by }
            }
        };
        let explicit = self.act == Act::Set || !self.relative;
        // 50 % of something that is not counted in percent.
        let n = if self.percent && explicit && c.unit.as_deref() != Some("%") { min + (max - min) * n / 100. } else { n };
        // What was asked for exactly is not bent: the hub says what the limits are.
        let n = if explicit && !(self.percent && n <= 0.) { n } else { n.clamp(min, max) };
        if c.id == "brightness" && n <= 0. {
            return order(d, Act::Off).into_iter().collect();
        }
        let mut out = vec![];
        if asleep && c.id != "position" && (explicit || self.act == Act::More) {
            out.extend(switched);
        }
        out.push(to(&c.id, number(n)));
        out
    }

    fn told(&self, w: &Words, orders: &[Order], whom: &str, devices: &[&Device]) -> String {
        let values: HashSet<String> = orders
            .iter()
            .filter(|o| !["on", "action", "lock"].contains(&o.cap.as_str()) && !(o.cap == "mode" && self.mode.is_none()))
            .filter_map(|o| Some(format!("{}{}", plain(w, o.value.as_f64()?), devices.iter().find(|d| d.id == o.id).map(|d| unit_of(w, d, &o.cap))?)))
            .collect();
        let s = &w.say;
        let template = match self.act {
            Act::Off => s.off,
            Act::Open => s.open,
            Act::Close => s.close,
            Act::Lock => s.lock,
            Act::Unlock => s.unlock,
            Act::Start => s.start,
            Act::Stop => s.stop,
            Act::Pause => s.pause,
            Act::Dock => s.dock,
            Act::On | Act::Set | Act::More | Act::Less => match values.into_iter().collect::<Vec<_>>().as_slice() {
                [one] => return fill(s.set, &[one, whom]),
                [] if orders.iter().all(|o| o.value == false || o.value == "off") => s.off,
                [] if self.color.is_some() => s.change,
                [] => s.on,
                _ => s.change,
            },
        };
        fill(template, &[whom])
    }
}

fn parts_of(list: &'static str) -> impl Iterator<Item = &'static str> {
    list.split([' ', '+'])
}

impl Words {
    /// "Warmer", "dark": says what is wanted and names nothing.
    fn is_mood(&self, word: &str) -> bool {
        [self.brighter, self.dimmer, self.warmer, self.cooler, self.louder, self.quieter, self.glaring, self.dark, self.cold, self.hot]
            .into_iter()
            .any(|l| parts_of(l).any(|p| hits(p, word)))
    }
    fn unit<'a>(&self, unit: &'a str) -> &'a str {
        self.units.iter().find(|u| u.0 == unit).map_or(unit, |u| u.1)
    }
    /// Is it a word that an order begins with, as in "open the door"?
    fn begins_an_order(&self, word: &str) -> bool {
        let verbs = [self.on, self.off, self.open, self.close, self.lock, self.unlock, self.start, self.stop, self.pause, self.dock, self.set];
        verbs.iter().any(|list| parts_of(list).any(|p| hits(p, word)))
    }
    /// Does this word mean anything here?
    fn knows(&self, word: &str) -> bool {
        let w = self;
        let lists = [
            w.on,
            w.off,
            w.open,
            w.close,
            w.lock,
            w.unlock,
            w.start,
            w.stop,
            w.pause,
            w.dock,
            w.set,
            w.more,
            w.less,
            w.brighter,
            w.dimmer,
            w.warmer,
            w.cooler,
            w.louder,
            w.quieter,
            w.dark,
            w.glaring,
            w.cold,
            w.hot,
            w.brightness,
            w.volume,
            w.warmth,
            w.humidity,
            w.co2,
            w.power,
            w.water,
            w.gas,
            w.spent,
            w.percent,
            w.degrees,
            w.to,
            w.half,
            w.full,
            w.least,
            w.all,
            w.here,
            w.outside,
            w.it,
            w.except,
            w.and,
            w.ask,
            w.who,
            w.r#where,
            w.time_left,
            w.state,
            w.state_on,
            w.scene,
            w.floor,
            w.filler,
        ];
        let any = |list: &'static str| parts_of(list).any(|p| hits(p, word));
        lists.into_iter().any(any)
            || w.modes.iter().chain(&w.colors).any(|m| any(m.1))
            || w.kinds.iter().any(|k| any(k.1))
            || w.periods.iter().any(|p| any(p.0))
    }
}

#[cfg(test)]
mod tests;
