//! Understands short sentences about the home, typed or spoken: "turn off the light in the kitchen", "it is cold here",
//! "is the garage closed?". Rules and a list of words, no model: it answers at once and never invents an order. What it
//! wants goes the same way as a tap on a button, through `Hub::command_for`. If in doubt it asks.

mod words;

use crate::{
    automation::{Automation, Engine},
    hub::{Hub, needs_a_yes, steady_ms},
    model::{Capability, Device},
    presence,
    recorder::{channel, watts},
    stats, weather,
};
use anyhow::{Result, ensure};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::{Arc, Mutex},
    time::Duration,
};
use words::{Words, find, hits, pair};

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
    /// Whose limit for cooling was set last.
    cooled: Vec<String>,
    /// Numbers that were set, and what the device said before: a cloud may go on telling that for a while.
    meant: Vec<(Order, Value, i64)>,
    open: Option<Open>,
}
enum Open {
    /// Lets somebody in or lights a fire: waits for a yes.
    /// With the words it was asked for in.
    Sure(Vec<Order>, Option<String>, String, Vec<String>, Rest),
    /// Something was missing; the answer, perhaps one of these, is added to it.
    /// The language of the question comes last: a room is called the same in any.
    More(Vec<String>, Vec<String>, Rest, &'static Words),
}
/// What the sentence went on with behind the question, and the rooms it was about so far.
type Rest = (Vec<Vec<String>>, Vec<String>);

enum Outcome {
    Say(String, Vec<String>),
    Do(Vec<Order>, String),
    Run(Automation),
    Ask(String, Vec<String>, Vec<String>),
    /// So many days ahead, if anybody can tell.
    /// And what else was asked in the same breath.
    Weather(Option<usize>, String),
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
        said = plainly(w, said);
        // "The door open?" is no order, though "open" is in it. "Can you open the door?" begins with what is to be done, so it is one.
        let first = said.iter().find(|s| !hits(w.filler, s)).cloned();
        let does = act(w, &said).is_some() || has(w.leaving, &said) || has(w.night, &said);
        if text.trim_end().ends_with('?') && does && !first.is_some_and(|s| w.begins_an_order(&s, &said)) {
            said.extend(w.asks());
        }
        ensure!(!said.is_empty(), "say or type something");
        let mut home = World::read(hub, engine, by.here)?;
        let mut talk = {
            let mut all = self.0.lock().unwrap();
            all.retain(|_, t| steady_ms() - t.at < MEMORY_MS);
            all.remove(by.talk).unwrap_or_default()
        };
        home.cooled = talk.cooled.clone();
        // What a device has taken in is no longer waited for.
        home.meant = std::mem::take(&mut talk.meant);
        // And a switch on the wall may have undone it since: only numbers seldom come back to what they were.
        home.meant.retain(|(o, _, at)| {
            let fresh = steady_ms() - at < if o.value.is_number() { MEMORY_MS } else { 30_000 };
            fresh && !home.devices.iter().any(|d| d.id == o.id && equal(d.state.get(&o.cap), &o.value))
        });
        let w = match &talk.open {
            Some(Open::More(_, choices, _, asked)) if choices.iter().any(|c| split(c) == said) => asked,
            _ => w,
        };
        let said = home.ones(w, said, &talk.about);
        let quoted = home.quoted(w, said.clone());
        let mut reply = Reply { lang: w.code, ..Default::default() };
        let (mut parts, mut place): Rest = Default::default();
        let mut ran = false;
        match talk.open.take() {
            Some(Open::Sure(orders, run, text, asked, rest)) if agrees(w, &said, &asked) => {
                ran = run.is_some();
                let refused = self.carry_out(hub, engine, &by, w, orders.clone(), run, text, &mut reply, &mut talk).await?;
                home.expect(hub, &orders, &refused);
                (parts, place) = rest;
            }
            Some(Open::Sure(..)) if has(w.no, &said) || has(w.not, &said) => reply.text = w.say.left.into(),
            Some(Open::More(..)) if has(w.no, &said) => reply.text = w.say.left.into(),
            Some(Open::More(mut before, choices, rest, _))
                if choices.iter().any(|c| split(c) == said) || act(w, &quoted).is_none() && !is_question(w, &said) =>
            {
                home.picked = choices.iter().any(|c| split(c) == said).then(|| home.called(&said)).flatten();
                // "All but the kitchen", "the bedroom": the answer is what is meant, and not another exception.
                let at = before_except(w, &before).len();
                before.splice(at..at, quoted);
                (parts, place) = rest;
                parts.insert(0, before);
            }
            _ => parts = clauses(w, &quoted, |before, part| home.anew(w, before, part)),
        }
        let mut parts = parts.into_iter();
        while let Some(part) = parts.next() {
            // An automation has changed what it wanted to, though not every device may have said so yet.
            if ran {
                home = World { sent: home.sent, meant: home.meant, cooled: home.cooled, ran: home.ran || ran, ..World::read(hub, engine, by.here)? };
                ran = false;
            }
            let outcome = home.decide(w, &part, &talk.about, &mut place);
            home.picked = None;
            match outcome {
                Outcome::Say(text, devices) => {
                    reply.add(&text);
                    talk.about = devices.clone();
                    reply.devices.extend(devices);
                }
                Outcome::Weather(day, more) => {
                    reply.add(&home.weather(w, hub, day).await);
                    if !more.is_empty() {
                        reply.add(&more);
                    }
                }
                Outcome::Do(orders, text) if orders.iter().any(|o| home.is_grave(o)) => {
                    reply.add(&fill(w.say.sure, &[&text]));
                    reply.choices = vec![w.say.yes.into(), w.say.no.into()];
                    talk.open = Some(Open::Sure(orders, None, text, part, (parts.collect(), place)));
                    break;
                }
                Outcome::Do(orders, text) => {
                    let refused = self.carry_out(hub, engine, &by, w, orders.clone(), None, text, &mut reply, &mut talk).await?;
                    home.expect(hub, &orders, &refused);
                }
                Outcome::Run(a) => {
                    let text = fill(w.say.ran, &[&a.name]);
                    if engine.needs_a_yes(&a) {
                        reply.add(&fill(w.say.sure, &[&text]));
                        reply.choices = vec![w.say.yes.into(), w.say.no.into()];
                        talk.open = Some(Open::Sure(vec![], Some(a.id), text, part, (parts.collect(), place)));
                        break;
                    }
                    self.carry_out(hub, engine, &by, w, vec![], Some(a.id), text, &mut reply, &mut talk).await?;
                    ran = true;
                }
                Outcome::Ask(text, choices, so_far) => {
                    reply.add(&text);
                    reply.choices = choices.clone();
                    talk.open = Some(Open::More(so_far, choices, (parts.collect(), place), w));
                    break;
                }
                Outcome::Lost => {
                    reply.add(w.say.lost);
                    reply.choices = w.say.examples.iter().map(|s| s.to_string()).collect();
                    break;
                }
            }
        }
        talk.meant = home.meant;
        (talk.at, talk.cooled) = (steady_ms(), home.cooled);
        self.0.lock().unwrap().insert(by.talk.into(), talk);
        Ok(reply)
    }

    /// The devices that have refused.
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
    ) -> Result<Vec<String>> {
        let mut each: Vec<Vec<&Order>> = vec![];
        for o in &orders {
            match each.iter_mut().find(|list| list[0].id == o.id) {
                Some(list) => list.push(o),
                None => each.push(vec![o]),
            }
        }
        // One device gets its orders in turn, the mode before the temperature, and none of them if one cannot be: 40 degrees must not
        // switch a heater on that goes up to 30.
        let jobs = each.iter().map(|list| async move {
            // An air conditioner has other limits when it heats than when it cools: which, it says once it is in the new mode.
            let before = hub.device(&list[0].id).filter(by_mode);
            let changes = before.filter(|d| list.iter().any(|o| o.cap == "mode" && d.state.get("mode") != Some(&o.value)));
            for o in list.iter().filter(|o| !(changes.is_some() && o.cap.starts_with("target"))) {
                hub.check(&o.id, &o.cap, &o.value)?;
            }
            let (id, who) = (&list[0].id, &by.user.name);
            for (i, o) in list.iter().enumerate() {
                let Err(e) = hub.command_for(who, by.ip, "assistant", id, &o.cap, o.value.clone()).await else { continue };
                // The new mode cannot be that warm: it goes back to what it did.
                for was in list[..i].iter().rev() {
                    if let Some(v) = changes.as_ref().and_then(|d| d.state.get(&was.cap)) {
                        let _ = hub.command_for(who, by.ip, "assistant", id, &was.cap, v.clone()).await;
                    }
                }
                return Err(e);
            }
            Ok(())
        });
        let ids: Vec<String> = each.iter().map(|list| list[0].id.clone()).collect();
        let failed = futures_util::future::join_all(jobs).await.into_iter().zip(ids).filter_map(|(r, id)| Some((id, format!("{:#}", r.err()?))));
        let (refused, mut errors): (Vec<_>, Vec<_>) = failed.unzip();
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
        Ok(refused)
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
    let polite = |w: &Words, s: &String| [w.leaving, w.night, w.greeting].iter().any(|l| parts_of(l).any(|p| hits(p, s)));
    let means = |w: &Words, s: &String| w.knows(s) || hits(w.yes, s) || hits(w.no, s) || polite(w, s);
    let known = |w: &&Words| said.iter().filter(|s| *s != "," && number_of(s).is_none() && means(w, s)).count();
    words::ALL.iter().max_by_key(|w| (known(w), w.code == page)).unwrap()
}

/// Lower case, no punctuation, and every number in digits: "двадцать три с половиной" is "23.5".
fn split(text: &str) -> Vec<String> {
    // "21С" in Russian letters. A small one is that of seconds.
    let warm = |(i, c): (usize, char)| if c == 'С' && text[..i].ends_with(|c: char| c.is_ascii_digit()) { 'c' } else { c };
    let text =
        text.char_indices().map(warm).collect::<String>().to_lowercase().replace('ё', "е").replace('’', "'").replace('%', " % ").replace('°', " ° ");
    let text = text.replace("a.m", "am").replace("p.m", "pm");
    let chars: Vec<char> = text.chars().collect();
    let digit = |i: Option<usize>| i.and_then(|i| chars.get(i)).is_some_and(|c| c.is_ascii_digit());
    let (mut clean, mut skip) = (String::new(), 0);
    for (i, c) in chars.iter().enumerate() {
        if i < skip {
            continue;
        }
        if digit(i.checked_sub(1)) {
            let dash = matches!(c, '-' | '‑');
            let end: String = chars[i + dash as usize..].iter().take_while(|c| c.is_alphanumeric()).collect();
            // "2nd", "2-й", and "2м" before a floor only: elsewhere it may be metres or minutes.
            let past = i + dash as usize + end.chars().count();
            let next: String = chars[past..].iter().skip_while(|c| c.is_whitespace()).take_while(|c| c.is_alphanumeric()).collect();
            if words::ALL.iter().any(|w| hits(w.ordinal, &end) || (dash || hits(w.floor, &next)) && hits(w.ordinal, &format!("-{end}"))) {
                skip = past;
                continue;
            }
            // "7pm"
            if ["am", "pm"].contains(&end.as_str()) {
                clean.push(' ');
            }
        }
        clean.push(match c {
            '.' | ',' if digit(i.checked_sub(1)) && digit(Some(i + 1)) => '.',
            ',' | ';' => '\n',
            // "at 07:30"
            ':' if digit(i.checked_sub(1)) && digit(Some(i + 1)) => ':',
            // "-18 degrees", but not "1-2"
            '-' | '−' if digit(Some(i + 1)) && !i.checked_sub(1).is_some_and(|i| chars[i].is_alphanumeric()) => '-',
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
    let minus = |out: &mut Vec<String>| out.pop_if(|s| words::ALL.iter().any(|w| hits(w.minus, s))).map(|_| "-");
    let (mut out, mut i): (Vec<String>, usize) = (vec![], 0);
    while i < words.len() {
        // "In a second" is a time and not the number of a floor.
        let time = i > 0 && (words[i - 1] == "a" || number_of(&words[i - 1]).or(value(&words[i - 1]).map(f64::from)).is_some());
        let time = time && words::ALL.iter().any(|w| hits(w.later, &words[i]));
        let digits = words[i].parse::<u32>().ok();
        // "The one in the hall" counts nothing, "the one hundred" does.
        let meant = words[i] == "one" && i > 0 && ["the", "this", "that", "other"].contains(&words[i - 1].as_str());
        if meant && words.get(i + 1).and_then(|s| value(s)).is_none() {
            // What it stands for, `ones` finds out. "This one" is just "this".
            if ["the", "other"].contains(&words[i - 1].as_str()) {
                out.push("one".into());
            }
            i += 1;
            continue;
        }
        let Some(mut n) = value(&words[i]).or(digits).filter(|_| !time) else {
            // "Minus 18.5"
            let below = number_of(&words[i]).and_then(|_| minus(&mut out)).unwrap_or_default();
            out.push(format!("{below}{}", words[i]));
            i += 1;
            continue;
        };
        i += 1;
        // "one hundred", "twenty three", "сто двадцать три"
        while let Some(next) = words.get(i).and_then(|s| value(s)).filter(|_| digits.is_none()) {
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
        // "Twenty one point five"
        let tenths = words::ALL.iter().flat_map(|w| &w.point).filter(|_| half.is_none()).find_map(|(phrase, then)| {
            let len = phrase.split(' ').count();
            let next = rest.get(len).and_then(|s| value(s).or(s.parse().ok())).filter(|n| *n < 10)?;
            let fits = then.is_empty() || rest.get(len + 1).is_some_and(|s| hits(then, s));
            (fits && phrase.split(' ').eq(rest[..len].iter().map(String::as_str))).then_some((len + 1, next))
        });
        i += tenths.map_or(0, |t| t.0);
        // "Minus eighteen"
        let below = minus(&mut out).unwrap_or_default();
        let part = tenths.map(|t| t.1).or(half.map(|_| 5));
        out.push(format!("{below}{n}{}", part.map(|p| format!(".{p}")).unwrap_or_default()));
    }
    out
}

/// Which of these midnights this day began with. The forecast may be from yesterday evening.
fn day_of(midnights: &Value, now: i64) -> Option<usize> {
    midnights.as_array()?.iter().rposition(|t| t.as_i64().is_some_and(|t| (0..90_000).contains(&(now - t))))
}

/// How many days ahead somebody asks for the weather. None: neither for today nor for tomorrow.
fn day_meant(w: &Words, said: &[String]) -> Option<usize> {
    (!has(w.other_days, said)).then(|| has(w.tomorrow, said) as usize)
}

/// A day in the month, the year or whatever it is, so many of them ago.
fn back(today: chrono::NaiveDate, range: &str, n: u32) -> chrono::NaiveDate {
    match range {
        "week" => today - chrono::Days::new(7 * u64::from(n)),
        "month" => today - chrono::Months::new(n),
        "year" => today - chrono::Months::new(12 * n),
        _ => today - chrono::Days::new(n.into()),
    }
}

fn before_except<'a>(w: &Words, said: &'a [String]) -> &'a [String] {
    said.iter().position(|s| hits(w.except, s)).map_or(said, |i| &said[..i])
}

/// "Good morning, turn it off right now": without what says neither what nor when. A greeting that is all may be the name of an automation.
fn plainly(w: &Words, said: Vec<String>) -> Vec<String> {
    let (mut rest, mut i): (Vec<String>, usize) = (vec![], 0);
    while i < said.len() {
        let two = |list: &str| said.get(i..i + 2).is_some_and(|p| find(list, p) == Some(vec![0, 1]));
        let skip = match () {
            _ if two(w.now) || two(w.greeting) && rest.iter().all(|s| hits(w.filler, s)) => 2,
            _ if hits(w.now, &said[i]) || two(w.again) => 1,
            _ => 0,
        };
        if skip == 0 {
            rest.push(said[i].clone());
        }
        i += skip.max(1);
    }
    // "Turn off the TV, thanks"
    while rest.last().is_some_and(|s| s == ",") {
        rest.pop();
    }
    if rest.iter().all(|s| s == "," || hits(w.filler, s)) { said } else { unqualified(w, rest) }
}
/// "Turn off all the lights that are on": the order says as much without it, and with it sounds like a question.
fn unqualified(w: &Words, mut said: Vec<String>) -> Vec<String> {
    let at = |i: usize| {
        let entries = w.that_is.split(' ').map(|e| e.split('+').collect::<Vec<_>>());
        let fits = |e: &Vec<&str>| said.get(i..i + e.len()).is_some_and(|s| e.iter().zip(s).all(|(p, s)| hits(p, s)));
        entries.filter(fits).map(|e| i + e.len()).next().map(|end| (i, end))
    };
    let Some((from, end)) = (1..said.len()).find_map(at) else { return said };
    let before = &said[..from];
    // "Dim the lights that are on" must not switch on the others.
    let plain = matches!(act(w, before), Some((Act::On | Act::Off | Act::Open | Act::Close | Act::Lock | Act::Unlock, None)));
    let first = before.iter().find(|s| !hits(w.filler, s)).is_some_and(|s| w.begins_an_order(s, before));
    let named = has(w.all, before) || w.kinds.iter().any(|k| has(k.1, before));
    let state = said.get(end).is_some_and(|s| [w.state_on, w.state, w.on, w.off, w.open, w.close].iter().any(|l| hits(l, s)));
    if plain && first && named && (state || end - from > 1) {
        let from = if said[from - 1] == "," { from - 1 } else { from };
        said.drain(from..end + state as usize);
    }
    said
}

/// "I'm leaving" or "good night", where it stands.
fn goodbye(w: &Words, said: &[String]) -> Option<Vec<usize>> {
    find(w.leaving, said).or_else(|| find(w.night, said))
}
/// "Turn off everything", "turn off the lights": what a goodbye does anyway.
fn is_goodbye(w: &Words, said: &[String]) -> bool {
    let said = before_except(w, said);
    let mut kinds = w.kinds.iter().filter(|k| has(k.1, said)).peekable();
    let plain = if kinds.peek().is_none() { has(w.all, said) } else { kinds.all(|k| k.0.iter().any(|k| EVERYTHING.contains(k))) };
    plain && matches!(act(w, said), Some((Act::Off, _)))
}

/// What stands behind "when", unless it is a question: "when it gets dark, close the blinds", but not "when does it close".
fn when<'a>(w: &Words, said: &'a [String]) -> Option<&'a [String]> {
    let i = said.iter().position(|s| !hits(w.filler, s))?;
    (conditions(w, &said[i]) > 0 && !said.get(i + 1).is_some_and(|s| hits(w.ask, s))).then(|| &said[i + 1..])
}
/// How many of the phrases for later begin with this word, if it is one that asks too.
fn conditions(w: &Words, word: &str) -> usize {
    let begins = |p: &&str| p.contains('+') && p.split('+').next().is_some_and(|p| hits(p, word));
    if hits(w.ask, word) { w.later.split(' ').filter(begins).count() } else { 0 }
}
/// "…the door opens, turn on the light": something is to be done behind the condition.
fn conditional(w: &Words, rest: &[String]) -> bool {
    let verbs = [w.on, w.off, w.open, w.close, w.lock, w.unlock, w.start, w.stop, w.pause];
    rest.windows(2).any(|p| p[0] == "," && w.begins_an_order(&p[1], rest)) || verbs.iter().filter(|l| has(l, rest)).count() > 1
}

/// Not now: "in ten minutes", "at 07:30", "at 7", but not "at 50 percent" and not "cooling at 21".
fn is_later(w: &Words, said: &[String]) -> bool {
    // "Good night" is no time, nor is "good morning".
    let polite = find(w.night, said).or_else(|| find(w.greeting, said)).unwrap_or_default();
    let said: Vec<String> = said.iter().enumerate().filter(|(i, _)| !polite.contains(i)).map(|(_, s)| s.clone()).collect();
    let said = said.as_slice();
    // Nobody is told to switch the heating off at 18 degrees.
    let cools = w.modes.iter().any(|(_, list)| has(list, said)) && !matches!(act(w, said), Some((Act::Off | Act::Stop, _)));
    // "Cooling at 21" is a value where the same word stands before both, as in English.
    // But not where the degrees are told already: "to 21 degrees at 18". Those behind an "and" are of another room.
    let one = |i: usize, j: usize| !said[i.min(j)..i.max(j)].iter().any(|s| s == "," || hits(w.and, s));
    let degrees = |i: usize| {
        (0..said.len()).filter(|j| *j != i && number_of(&said[*j]).is_some() && one(i, *j)).any(|j| {
            let to = j > 0 && hits(w.to, &said[j - 1]) && !hits(w.till, &said[i - 1]);
            to || said.get(j + 1).is_some_and(|s| hits(w.degrees, s))
        })
    };
    let most = |i: usize| if cools && hits(w.to, &said[i - 1]) && !degrees(i) { 15. } else { 24. };
    let hour = |i: usize| number_of(&said[i]).is_some_and(|n| n.fract() == 0. && (0. ..=most(i)).contains(&n));
    // "Turn on at 7", "at 7 turn on" and "at 7 in the kitchen" mean the time, "in 2 rooms" does not.
    let ends = |next: Option<&String>| {
        next.is_none_or(|s| {
            // "At seven today"
            let today = w.periods.last().is_some_and(|p| hits(p.0, s));
            s == ","
                || today
                || [w.and, w.at, w.till, w.filler].iter().any(|l| hits(l, s) && !hits(w.room, s))
                || act(w, std::slice::from_ref(s)).is_some()
        })
    };
    let till = |i: &usize| hits(w.till, &said[i - 1]);
    let hours: Vec<usize> = (1..said.len()).filter(|i| (hits(w.at, &said[i - 1]) || till(i)) && hour(*i) && ends(said.get(i + 1))).collect();
    // "Set it at 20" is a value, "set it to 40 percent at 7" has one already.
    let measured = |i: usize| said.get(i + 1).is_some_and(|s| hits(w.percent, s) || hits(w.degrees, s));
    let unit = |i: usize| measured(i) || i > 0 && hits(w.to, &said[i - 1]);
    let share = [w.full, w.half, w.least].iter().any(|l| has(l, said));
    let colored = w.colors.iter().any(|(_, list)| has(list, said));
    // "Поставь на 21 в 8"
    let bare = |i: usize| i > 0 && hits(w.filler, &said[i - 1]) && ends(said.get(i + 1));
    let valued = share || colored || (0..said.len()).any(|i| number_of(&said[i]).is_some() && !hours.contains(&i) && (unit(i) || bare(i)));
    let timed = match act(w, said) {
        None | Some((Act::Set, _)) => valued,
        // "Dim it at 7", but not "убавь до 7".
        Some((Act::More | Act::Less, _)) => valued || !hours.iter().all(till),
        // "Опусти шторы до 20"
        Some((Act::Close, _)) if has(w.less, said) => valued || !hours.iter().all(till),
        _ => true,
    };
    // "At ten thirty", "at ten to seven" and "at half seven", as it is spoken.
    let below = |i: usize, most: f64| said.get(i).and_then(|s| number_of(s)).is_some_and(|n| n.fract() == 0. && (0. ..most).contains(&n));
    let minutes = |i: usize| below(i, 60.) && !unit(i);
    let before = |i: usize| below(i, 60.) && said.get(i + 1).is_some_and(|s| hits(w.to, s)) && below(i + 2, 25.) && !measured(i + 2);
    let half = |i: usize| hits(w.half, &said[i]) && i + 1 < said.len() && hour(i + 1);
    // Two numbers in a row are no temperature.
    let full = |i: usize| below(i, 25.) && minutes(i + 1);
    let spoken = (1..said.len()).any(|i| hits(w.at, &said[i - 1]) && (full(i) || before(i) || half(i)));
    // "At 22.30", as many write it. No temperature has two digits behind the dot.
    let two = |s: &str, most: u32| s.len() == 2 && s.parse::<u32>().is_ok_and(|n| n < most);
    let dotted = |i: usize| said[i].split_once('.').is_some_and(|(h, m)| (two(h, 25) || h.len() == 1 && two(&format!("0{h}"), 25)) && two(m, 60));
    let spoken = spoken || (1..said.len()).any(|i| (hits(w.at, &said[i - 1]) || till(&i)) && dotted(i) && !measured(i));
    let clock = said.iter().any(|s| s.contains(':')) || spoken || !hours.is_empty() && timed;
    // "Turn on the light when the door opens"
    let first = said.iter().position(|s| !hits(w.filler, s)).filter(|i| w.begins_an_order(&said[*i], said));
    let waits = first.is_some_and(|i| said[i..].iter().any(|s| conditions(w, s) > 1));
    // "In 10 min", where "min" alone is the least there is.
    let short = |s: &String| {
        let unit = s.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
        // "5m" and "1.5h", but a lone "m" is no time.
        unit.len() < s.len() && [w.short_times, w.shortest_times, w.later].iter().any(|l| hits(l, unit))
    };
    let brief = said.windows(2).any(|p| number_of(&p[0]).is_some() && hits(w.short_times, &p[1])) || said.iter().any(short);
    // "Every night", but neither "turn off every night light" nor "the night light at 40 percent".
    let thing = |s: &String| w.kinds.iter().any(|k| hits(k.1, s));
    let named = |i: usize| said.get(i + 2).is_some_and(thing) && act(w, &said[..i]).is_some();
    let nightly = said.windows(2).enumerate().any(|(i, p)| find(w.nightly, p) == Some(vec![0, 1]) && !named(i));
    clock || waits || brief || nightly || has(w.later, said) || when(w, said).is_some_and(|rest| conditional(w, rest))
}

/// "…and …": a new order begins where something new is to be done. `anew` gives the whole of both if the second leaves out the verb.
fn clauses(w: &Words, said: &[String], anew: impl Fn(&[String], &[String]) -> Option<Vec<Vec<String>>>) -> Vec<Vec<String>> {
    if is_later(w, said) {
        // Behind "when…" it tells where the condition ends.
        let keep = when(w, said).is_some();
        return vec![said.iter().filter(|s| keep || *s != ",").cloned().collect()];
    }
    // "I'm leaving start the vacuum", as it is spoken. "Turn on the night mode" is one order.
    let apart = goodbye(w, said).filter(|at| !at.iter().any(|i| hits(w.scene, &said[*i])));
    let apart = apart.and_then(|at| Some((*at.iter().min()?, *at.iter().max()?)));
    // Nor are "run Good Night", "don't run Good Night" and "the Good Night scene" two.
    let called = |at: &(usize, usize)| {
        let front = said[..at.0].iter().rev().take_while(|s| *s != "," && !hits(w.and, s)).filter(|s| !hits(w.filler, s));
        // "Water the plants" and "make coffee" say for themselves what they are about.
        let calls = |s: &&String| [w.on, w.start, w.not, w.scene].iter().any(|l| l.split(' ').any(|p| !p.contains('+') && hits(p, s)));
        let front: Vec<&String> = front.collect();
        // "Turn on", "switch on"
        front.iter().any(calls) && front.iter().all(|s| calls(s) || parts_of(w.set).any(|p| hits(p, s)))
            || said.get(at.1 + 1).is_some_and(|s| hits(w.scene, s))
    };
    let apart = apart.filter(|at| !called(at));
    let comma = |fits: bool| fits.then(|| ",".to_string());
    let spoken = said
        .iter()
        .enumerate()
        .flat_map(|(i, s)| [comma(apart.is_some_and(|a| a.0 == i)), Some(s.clone()), comma(apart.is_some_and(|a| a.1 == i))].into_iter().flatten());
    let said: Vec<String> = spoken.collect();
    let mut all: Vec<Vec<String>> = vec![vec![]];
    for word in &said {
        if word == "," || hits(w.and, word) { all.push(vec![]) } else { all.last_mut().unwrap().push(word.clone()) }
    }
    // `chain`: where the orders begin that share a verb.
    let (mut out, mut chain): (Vec<Vec<String>>, usize) = (vec![], 0);
    for mut part in all.into_iter().filter(|p| !p.is_empty()) {
        // "Are the kitchen lights on and the bedroom lights off": how things are, and not what to do.
        let told = |before: &Vec<String>| {
            let first = part.iter().find(|s| !hits(w.filler, s));
            let bare: Vec<String> = part.iter().filter(|s| ![w.state, w.state_on, w.state_too].iter().any(|l| hits(l, s))).cloned().collect();
            // "…and off in the bedroom" goes on asking.
            let goes_on = |s: &String| [w.state, w.state_on].iter().any(|l| hits(l, s)) || !w.begins_an_order(s, &part);
            is_question(w, before) && !has(w.ask, &part) && act(w, &bare).is_none() && first.is_none_or(goes_on)
        };
        if act(w, &part).is_some() && out.last().is_some_and(told) {
            part.extend(w.asks());
        }
        // "I'm leaving, start the vacuum": a goodbye and a wish of its own.
        let leaves = |p: &[String]| goodbye(w, p).is_some();
        if let Some(before) = out.last_mut().filter(|b| leaves(b) != leaves(&part)) {
            let wish = if leaves(before) { &part } else { &*before };
            if act(w, wish).is_some() && !is_goodbye(w, wish) {
                chain = out.len();
                out.push(part);
                continue;
            }
            // "Turn off everything except the TV, I'm leaving": the goodbye is no exception.
            if has(w.except, before) {
                before.splice(0..0, part);
                continue;
            }
        }
        let verb = act(w, &part).is_some();
        let before = out.last().filter(|_| !verb);
        // "Turn on the light and tell me the temperature"
        let asks = part.iter().find(|s| !hits(w.filler, s)).is_some_and(|s| hits(w.ask, s));
        // "Who is home and what is the temperature?", but not "what is the temperature in the kitchen and what in the hall".
        let about = |p: &[String]| (quantity(w, p).is_some(), has(w.who, p));
        let own = |p: &[String]| about(p) != (false, false) || w.kinds.iter().any(|k| has(k.1, p));
        let another = |b: &[String]| is_question(w, b) && about(b) != about(&part) && own(&part);
        let asks = asks || !verb && part.iter().find(|s| !hits(w.filler, s)).is_some_and(|s| hits(w.who, s));
        if asks && before.is_some_and(|b| act(w, b).is_some() && !is_question(w, b) || another(b)) {
            chain = out.len();
            out.push(part);
            continue;
        }
        // "All lights except the desk lamp and the bedside lamp": the list goes on until something else is to be done. A "white lamp" is
        // no order either.
        let plain: Vec<String> = part.iter().filter(|s| !w.colors.iter().any(|c| hits(c.1, s))).cloned().collect();
        if out.last().is_some_and(|b| has(w.except, b)) && act(w, &plain).is_none() {
            let before = out.last_mut().unwrap();
            before.push(",".into());
            before.extend(part);
            continue;
        }
        // "…to 50 % and in the bedroom to 20 %" has a value and no verb.
        let bare = !verb || act(w, &part.iter().filter(|s| !w.is_value(s)).cloned().collect::<Vec<_>>()).is_none();
        let whole = out.last().filter(|before| bare && act(w, before).is_some()).and_then(|before| anew(before, &part));
        match out.last_mut() {
            _ if whole.is_some() => {
                let before = out.pop().unwrap_or_default();
                let whole = whole.unwrap_or_default();
                // "The desk lamp, the floor lamp and the bedroom light to 40 %"
                let value = whole[0].get(before.len()..).filter(|_| whole.len() > 1).unwrap_or_default();
                out[chain..].iter_mut().filter(|o| !o.iter().any(|s| w.is_value(s))).for_each(|o| o.extend_from_slice(value));
                out.extend(whole)
            }
            // "the light in the kitchen and in the hall"; and please, polite words are no order either.
            Some(before) if !verb || act(w, before).is_none() && !is_question(w, before) => {
                // "Turn the lights and the towel warmer off": the verb comes last and is for both.
                if let Some(two) = anew(&part, before).filter(|two| verb && two.len() == 2) {
                    out.pop();
                    chain = out.len();
                    out.extend(two.into_iter().rev());
                } else {
                    before.extend(part)
                }
            }
            _ => {
                chain = out.len();
                out.push(part)
            }
        }
    }
    out
}

/// Without its ending: "кухня", "на кухне" and "кухню" are one word.
fn stem(word: &str) -> &str {
    let word = unquoted(word);
    if word.starts_with(|c: char| c.is_ascii_digit()) {
        return word;
    }
    words::ENDINGS.iter().find_map(|e| word.strip_suffix(e).filter(|s| s.chars().count() >= 3)).unwrap_or(word)
}
/// See `World::quoted`.
fn unquoted(word: &str) -> &str {
    word.strip_prefix('_').unwrap_or(word)
}
/// One wrong letter in a longer word is a slip of the tongue, the finger or the recogniser.
fn same(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (stem(a).chars().collect(), stem(b).chars().collect());
    if a == b {
        return true;
    }
    // “Bedroom1” is not “Bedroom2”.
    let digits = |s: &[char]| s.iter().copied().filter(char::is_ascii_digit).collect::<String>();
    if a.len().min(b.len()) < 5 || a.len().abs_diff(b.len()) > 1 || digits(&a) != digits(&b) {
        return false;
    }
    let from_start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let from_end = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count();
    from_start + from_end + 1 >= a.len().max(b.len())
}

/// By its name: "Outdoor thermometer".
pub fn sounds_outside(name: &str) -> bool {
    words::ALL.iter().any(|w| has(w.outside, &split(name)))
}

fn has(list: &str, words: &[String]) -> bool {
    find(list, words).is_some()
}
fn fill(template: &str, with: &[&str]) -> String {
    with.iter().fold(template.to_string(), |t, x| t.replacen("{}", x, 1))
}
/// "20 percent", "to 20"
fn is_amount(w: &Words, said: &[String], i: usize) -> bool {
    said.get(i + 1).is_some_and(|s| hits(w.percent, s) || hits(w.degrees, s)) || i > 0 && hits(w.to, &said[i - 1])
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
    // "Да, открывай", for what was "открой".
    let verbs = [w.open, w.close, w.unlock, w.lock, w.on, w.off, w.start, w.stop];
    let again = |s: &String| asked.iter().any(|a| same(a, s) || verbs.iter().any(|l| hits(l, a) && hits(l, s)));
    let fits = |s: &String| s == "," || [w.yes, w.filler, w.it].iter().any(|l| parts_of(l).any(|p| hits(p, s))) || again(s);
    has(w.yes, said) && !has(w.no, said) && !has(w.not, said) && said.iter().all(fits)
}

/// "We are leaving" asks nothing, "has Anna left?" and "who is leaving" do.
fn is_question(w: &Words, said: &[String]) -> bool {
    let first = said.iter().find(|s| !hits(w.filler, s));
    let asks = first.is_some_and(|s| hits(w.ask, s) || hits(w.who, s)) || w.asks().is_some_and(|ask| said.last() == Some(&ask));
    // Nor does "the kitchen is too dark".
    let complains = || [w.cold, w.hot, w.dark, w.glaring].iter().any(|l| has(l, &apart(w, said)));
    (asks || !has(w.leaving, said) && !complains()) && [w.ask, w.who, w.r#where, w.time_left, w.state].iter().any(|l| has(l, said))
}

fn quantity(w: &Words, said: &[String]) -> Option<Of> {
    [(w.brightness, Of::Brightness), (w.volume, Of::Volume), (w.humidity, Of::Humidity), (w.warmth, Of::Warmth)]
        .into_iter()
        .find_map(|(list, of)| has(list, said).then_some(of))
}

/// Without the things that are called by two words: "hot water" is no complaint, and an "air conditioner" is not about the air.
fn apart(w: &Words, said: &[String]) -> Vec<String> {
    let things = w.kinds.iter().filter_map(|k| find(k.1, said)).filter(|at| at.len() > 1 && at.windows(2).all(|p| p[1] == p[0] + 1));
    let things: HashSet<usize> = things.flatten().collect();
    said.iter().enumerate().filter(|(i, _)| !things.contains(i)).map(|(_, s)| s.clone()).collect()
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
    if let Some((_, a, of)) = moods.into_iter().find(|(list, ..)| has(list, &apart(w, said))) {
        return Some((a, Some(of)));
    }
    let colored = w.colors.iter().any(|(_, list)| has(list, said));
    let verbs = [
        (w.unlock, Unlock),
        // "raise the temperature" opens nothing.
        (w.open, if of.is_some() { More } else { Open }),
        // "Shut off the lights"
        (
            w.close,
            if has(w.off, said) {
                Off
            } else if of.is_some() {
                Less
            } else {
                Close
            },
        ),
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
        (true, _) if value && (of.is_some() || [w.degrees, w.percent, w.half, w.full, w.least].iter().any(|l| has(l, said))) => Some((Set, of)),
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
    /// What hangs in the open.
    open: HashSet<String>,
    here: Option<&'a str>,
    /// What got an order just now, in the same sentence.
    sent: Vec<String>,
    /// Whose limit for cooling was set last.
    cooled: Vec<String>,
    meant: Vec<(Order, Value, i64)>,
    /// An automation has run in this sentence.
    ran: bool,
    /// The device that was chosen by its name when it was asked which one is meant.
    picked: Option<String>,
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
    /// In the garden, alone or next to rooms.
    outside: bool,
    /// Anywhere but there.
    inside: bool,
    named: bool,
    /// Nothing was named: it is what the last sentence was about.
    recalled: bool,
    all: bool,
    /// The first word nobody here knows.
    odd: Option<String>,
    /// Something is to be left out, and nobody knows what.
    unsure: bool,
    /// "This room" was said, and none is open.
    astray: bool,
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
        let plan = hub.plan()?;
        let mut open = plan.outside();
        for l in plan.levels {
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
                let found =
                    places.iter().filter(|p| !p.kind.is_empty() && !p.words.is_empty() && p.words.iter().all(|x| own.iter().any(|y| same(x, y))));
                place.0 = found.max_by_key(|p| p.words.len()).map(|p| p.id.clone());
                if place.1.is_none() && sounds_outside(&d.name) {
                    open.insert(d.id.clone());
                }
            }
        }
        Ok(Self {
            hub,
            devices,
            places,
            at,
            open,
            automations: engine.list()?,
            here,
            sent: vec![],
            cooled: vec![],
            meant: vec![],
            ran: false,
            picked: None,
        })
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

    /// Is it in these places? A floor and a room in one sentence narrow each other down.
    fn is_in(&self, d: &Device, places: &[String]) -> bool {
        let (levels, rooms): (Vec<_>, Vec<_>) = places.iter().partition(|id| self.places.iter().any(|p| p.id == **id && p.kind.is_empty()));
        let (room, level) = self.at.get(&d.id).cloned().unwrap_or_default();
        let among = |all: &[&String], own: &Option<String>| all.is_empty() || own.as_ref().is_some_and(|own| all.contains(&own));
        !places.is_empty() && among(&levels, &level) && among(&rooms, &room)
    }

    /// Rooms and floors by their names, or rooms by what they are for. The longest name wins: "bathroom 2" is not "bathroom".
    /// The words for them, and whether "this room" was said while none is open: all the lights in it are not those of the whole home. But
    /// "here" is the home where no room is open.
    fn places(&self, w: &Words, said: &[String]) -> (Vec<&Place>, HashSet<usize>, bool) {
        // The number of a room stands beside its name: "warm the bedroom by 2" is not about "Bedroom 2", but "bedroom 1 and 2" is.
        let beside = |i: usize, j: usize| i.abs_diff(j) == 1 || j < i && said[j + 1..i].iter().all(|s| number_of(s).is_some() || hits(w.and, s));
        let spots = |p: &Place| -> Option<Vec<usize>> {
            let (number, name): (Vec<&String>, Vec<&String>) = p.words.iter().partition(|x| number_of(x).is_some());
            // "Bedroom 1 and bedroom 2": of each word the one next to the number.
            let around = |i: usize| {
                let spot = |x: &&String| (0..said.len()).filter(|j| same(x, &said[*j])).min_by_key(|j| j.abs_diff(i));
                name.iter().map(spot).collect::<Option<Vec<_>>>()
            };
            let Some(first) = number.first() else { return around(0) };
            let mut at = (0..said.len()).filter(|i| said[*i] == **first && !is_amount(w, said, *i)).find_map(|i| {
                let at = around(i)?;
                (at.is_empty() || at.iter().any(|j| beside(i, *j))).then(|| [at, vec![i]].concat())
            })?;
            for x in &number[1..] {
                at.push((0..said.len()).find(|i| said[*i] == **x && at.iter().any(|j| beside(*i, *j)) && !is_amount(w, said, *i))?);
            }
            Some(at)
        };
        let mut found: Vec<(&Place, Vec<usize>)> = self.places.iter().filter_map(|p| Some((p, spots(p)?))).filter(|(_, at)| !at.is_empty()).collect();
        let all = found.clone();
        found.retain(|(_, at)| !all.iter().any(|(_, other)| other.len() > at.len() && at.iter().all(|i| other.contains(i))));
        let open = || self.places.iter().skip_while(|p| Some(p.id.as_str()) != self.here);
        // A room that is just called "Room" is meant neither by "living room" nor by "this room".
        let of_another = |i: usize| {
            said.get(i).is_some_and(|s| w.rooms.iter().any(|(_, l)| parts_of(l).any(|p| hits(p, s)))) || all.iter().any(|(_, at)| at.contains(&i))
        };
        let the = pair(w.the_room, said).filter(|_| open().next().is_some_and(|p| !p.kind.is_empty()));
        let this: Vec<usize> = [pair(w.this_room, said), the].into_iter().flatten().flatten().collect();
        found.retain(|(_, at)| {
            !at.iter().all(|i| hits(w.room, &said[*i]))
                || !at.iter().any(|i| this.contains(i) || i.checked_sub(1).is_some_and(of_another) || of_another(i + 1))
        });
        found.retain(|(p, at)| p.kind.is_empty() || !self.is_thing(w, said, at));
        let mut used: HashSet<usize> = found.iter().flat_map(|(_, at)| at.clone()).collect();
        // "The second floor", whatever it is called.
        let floors: Vec<usize> = (0..said.len()).filter(|i| hits(w.floor, &said[*i]) && !used.contains(i)).collect();
        for floor in floors {
            let number = |i: usize| said.get(i).filter(|_| !used.contains(&i)).and_then(|s| s.parse::<usize>().ok());
            let Some((at, n)) = [floor.checked_sub(1), Some(floor + 1)].into_iter().flatten().find_map(|i| Some((i, number(i)?))) else { continue };
            let named = self.places.iter().find(|p| p.kind.is_empty() && p.words.contains(&said[at]));
            if let Some(p) = named.or(self.places.iter().filter(|p| p.kind.is_empty() && !p.basement).nth(n.wrapping_sub(1))) {
                used.extend([floor, at]);
                found.push((p, vec![]));
            }
        }
        for (kind, list) in &w.rooms {
            let side_by_side = |at: &Vec<usize>| at.windows(2).all(|p| p[1] == p[0] + 1);
            let Some(at) = find(list, said).filter(|at| side_by_side(at) && !at.iter().any(|i| used.contains(i))) else { continue };
            let rooms: Vec<_> = self.places.iter().filter(|p| p.kind == *kind).collect();
            if !rooms.is_empty() {
                used.extend(at);
                found.extend(rooms.into_iter().map(|p| (p, vec![])));
            }
        }
        let mut places: Vec<&Place> = found.into_iter().map(|(p, _)| p).collect();
        let (this, floor) = (pair(w.this_room, said), pair(w.this_floor, said));
        let room = this.or(pair(w.the_room, said));
        let mut astray = false;
        let level = places.iter().any(|p| p.kind.is_empty());
        if !level && (this.is_some() || places.is_empty() && (room.is_some() || has(w.here, said))) {
            let here = open().next();
            astray = here.is_none() && (room.is_some() || self.here.is_some());
            places.extend(here.filter(|p| !places.iter().any(|x| x.id == p.id)));
        } else if !level && floor.is_some() {
            // A floor stands behind its rooms.
            let here = open().find(|p| p.kind.is_empty());
            astray = here.is_none();
            places.extend(here);
        }
        used.extend([room, floor].into_iter().flatten().flatten());
        (places, used, astray)
    }

    /// "Turn off the boiler" and "start the laundry" are about the thing and not about the room that is called so, unless something else is
    /// named or it is "in" there. `at`: the words that name the room.
    fn is_thing(&self, w: &Words, said: &[String], at: &[usize]) -> bool {
        let (Some(first), Some(last)) = (at.iter().min(), at.iter().max()) else { return false };
        let before = (0..*first).rev().take_while(|i| hits(w.filler, &said[*i])).any(|i| hits(w.within, &said[i]));
        if before || said.get(last + 1).is_some_and(|s| hits(w.room, s)) {
            return false;
        }
        let named: Vec<_> = w.kinds.iter().filter_map(|k| Some((&k.0, find(k.1, said)?))).collect();
        if named.is_empty() || !named.iter().all(|(_, words)| words.iter().all(|i| at.contains(i))) {
            return false;
        }
        let warmth = quantity(w, said) == Some(Of::Warmth) || [w.hot, w.cold, w.warmer, w.cooler].iter().any(|l| has(l, said));
        let can = |d: &Device, id: &str| d.capabilities.iter().any(|c| channel(&c.id).0 == id);
        let does = |d: &Device| match act(w, said) {
            _ if has(w.time_left, said) => can(d, "remaining") || can(d, "status"),
            // A laundry has a temperature of its own, whatever the machine washes at.
            _ if warmth => d.kind == "boiler" || can(d, "water_temperature"),
            Some((Act::Set, _)) => writable(d, "target_temperature").is_some(),
            Some((act @ (Act::On | Act::Off | Act::Start | Act::Stop | Act::Pause), _)) => order(d, act).is_some(),
            _ => false,
        };
        self.devices.iter().any(|d| named.iter().any(|(kinds, _)| kinds.contains(&d.kind.as_str())) && does(d))
    }

    /// The devices behind "except": by name, by kind or by place. None if that says nothing here: then all of them could be wrong.
    fn spared(&self, w: &Words, said: &[String]) -> Option<HashSet<usize>> {
        let Some(at) = said.iter().position(|s| hits(w.except, s)) else { return Some(HashSet::new()) };
        let each = said[at + 1..].split(|s| s == ",").filter(|but| but.iter().any(|s| !hits(w.filler, s))).map(|but| self.spare(w, but));
        each.collect::<Option<Vec<_>>>().filter(|all| !all.is_empty()).map(|all| all.into_iter().flatten().collect())
    }
    /// One of them.
    fn spare(&self, w: &Words, but: &[String]) -> Option<HashSet<usize>> {
        let (places, aim) = (self.places(w, but).0, self.aim(w, but, &[], &mut vec![]));
        if aim.named || !aim.kinds.is_empty() {
            return (!aim.unsure && aim.odd.is_none()).then(|| aim.ids.into_iter().collect());
        }
        let within = |i: &usize| {
            let (room, level) = self.at.get(&self.devices[*i].id).cloned().unwrap_or_default();
            aim.outside && self.is_out(&self.devices[*i]) || places.iter().any(|p| Some(&p.id) == room.as_ref() || Some(&p.id) == level.as_ref())
        };
        aim.placed.then(|| (0..self.devices.len()).filter(within).collect())
    }

    /// The words that a name which is said in full has borrowed from other things: a "TV light" is no television, and the "Gas valve", which
    /// is a switch for the hub, is neither any gas sensor nor any valve.
    fn borrowed(&self, w: &Words, said: &[String]) -> HashSet<usize> {
        let mut out = HashSet::new();
        for d in &self.devices {
            let full: Vec<String> = split(&d.name).into_iter().filter(|x| x != ",").collect();
            // "Living room TV light": of the whole name of the room, also what says nothing by itself.
            let room = self.room_of(d).map(|p| split(&p.name)).unwrap_or_default();
            let core: Vec<String> = full.iter().filter(|x| !room.iter().any(|y| same(x, y))).cloned().collect();
            for name in [full, core].iter().filter(|n| n.len() > 1) {
                let Some(from) = said.windows(name.len()).position(|s| s.iter().zip(name).all(|(a, b)| same(a, b))) else { continue };
                let part = &said[from..from + name.len()];
                let (own, others): (Vec<_>, Vec<_>) = w.kinds.iter().partition(|k| k.0.iter().any(|k| k.trim_start_matches('?') == d.kind));
                let is_own = |i: &usize| own.iter().any(|k| parts_of(k.1).any(|p| hits(p, &part[*i])));
                let others: Vec<Vec<usize>> = others.iter().filter_map(|k| find(k.1, part)).filter(|at| !at.iter().any(is_own)).collect();
                // A socket called "Lamp" or "Water heater" is one.
                let words: HashSet<usize> = others.iter().flatten().copied().collect();
                let poses = DISGUISE.contains(&d.kind.as_str()) && !others.iter().any(|at| words.iter().all(|i| at.contains(i)));
                if (0..part.len()).any(|i| is_own(&i)) || poses {
                    out.extend(words.iter().map(|i| from + i));
                }
            }
        }
        out
    }

    /// What is meant. `before`: the rooms of the order just before in the same sentence.
    fn aim(&self, w: &Words, said: &[String], about: &[String], before: &mut Vec<String>) -> Aim {
        let spared = self.spared(w, said);
        let said = before_except(w, said);
        let (places, mut used, astray) = self.places(w, said);
        let outside = has(w.outside, said);
        let astray = astray && !outside;
        // "The outdoor lights" are all of them, even if one is called "Outdoor light".
        let word_for_word = |d: &Device| {
            let name = split(&d.name);
            name.len() > 1 && said.windows(name.len()).any(|s| s.iter().map(|x| unquoted(x)).eq(&name))
        };
        if outside && self.devices.iter().any(|d| self.is_out(d)) && !self.devices.iter().any(word_for_word) {
            used.extend((0..said.len()).filter(|i| hits(w.outside, &said[*i])));
        }
        // "Dim all lights by 2 percent" is not about "Lamp 2".
        let all = has(w.all, said) && !astray;
        let amount = |i: usize| number_of(&said[i]).is_some() && (all || is_amount(w, said, i));
        let mut aim = Aim { all, astray, outside, unsure: spared.is_none(), ..Default::default() };
        // In "water the plants" the first word is what to do, not a tap.
        used.extend(find(w.start, said).filter(|at| at.len() > 1).map(|at| at[0]));
        let borrowed = self.borrowed(w, said);
        let kinds_in: Vec<String> = said.iter().enumerate().map(|(i, s)| if borrowed.contains(&i) { String::new() } else { s.clone() }).collect();
        // The kind that is asked for, the more exact words first: "hot water" is not "water".
        let mut exact: Vec<&String> = vec![];
        let of_places = used.clone();
        // "Close the garage" is about its gate, but "close the window in the garage" is not, nor is "heating on the second floor" a warm floor.
        let whole = |at: &Vec<usize>| at.iter().all(|i| !of_places.contains(i));
        let mut asked: Vec<&str> = vec![];
        // "Close the garage door", if there is one with a drive in it, is not about any door of the garage.
        let one = |at: &Vec<usize>| at.len() > 1 && at.windows(2).all(|p| p[1] == p[0] + 1) && !whole(at);
        let spots: Vec<String> = places.iter().map(|p| p.id.clone()).collect();
        let named = w.kinds.iter().filter(|k| self.devices.iter().any(|d| k.0.contains(&d.kind.as_str()) && self.is_in(d, &spots)));
        let named: HashSet<usize> = named.filter_map(|(_, list, _)| find(list, &kinds_in).filter(one)).flatten().collect();
        let clear = w.kinds.iter().any(|(_, list, _)| find(list, &kinds_in).is_some_and(|at| whole(&at) && !at.iter().all(|i| named.contains(i))));
        for (kinds, list, noun) in &w.kinds {
            let Some(at) = find(list, &kinds_in).filter(|at| at.iter().any(|i| !used.contains(i)) && (whole(at) || !clear)) else { continue };
            exact.extend(at.iter().map(|i| &said[*i]).filter(|s| !name_words(noun).iter().any(|n| same(n, s))));
            used.extend(at);
            aim.kinds.extend(kinds.iter().map(|k| k.trim_start_matches('?')));
            aim.spare.extend(kinds.iter().filter_map(|k| k.strip_prefix('?')));
            asked.extend(kinds.iter().filter(|k| !k.starts_with('?')));
            aim.noun = aim.noun.or(Some(noun));
        }
        // "How hot is the water?" is about where it is heated, not about the tap.
        let heat = ![w.open, w.close].iter().any(|l| has(l, said)) && w.modes.iter().any(|(mode, list)| *mode == "heat" && has(list, said));
        if (heat || quantity(w, said) == Some(Of::Warmth) || [w.hot, w.cold, w.warmer, w.cooler].iter().any(|l| has(l, &apart(w, said))))
            && has(w.water, said)
            && (aim.kinds == ["valve"] || aim.kinds == ["boiler"])
        {
            let warms = |k: &&str| {
                self.devices.iter().any(|d| d.kind == **k && (*k == "boiler" || d.capabilities.iter().any(|c| c.id == "water_temperature")))
            };
            let kinds: Vec<_> = ["boiler", "heat_pump"].into_iter().filter(warms).take(1).collect();
            if !kinds.is_empty() {
                aim.noun = w.kinds.iter().find(|k| k.0.contains(&kinds[0])).map(|k| k.2);
                aim.kinds = kinds;
            }
        }
        // "Close the gas valve", "is the gas shut?": the tap in the gas pipe, and "the water" is not that one.
        let (gas, water) = (has(w.piped, said), has(w.water, said));
        let burns = |d: &Device| is_tap(d) && name_words(&d.name).iter().any(|n| words::ALL.iter().any(|w| hits(w.piped, n)));
        let valve = aim.kinds.contains(&"valve");
        let stands = |s: &String| w.say.state[2..4].iter().any(|x| same(x, s)) || [w.open, w.close, w.on, w.off].iter().any(|l| hits(l, s));
        let shuts = said.iter().any(stands) && self.devices.iter().any(burns);
        let gas_tap = gas && !water && (valve || shuts) && !aim.kinds.is_empty() && aim.kinds.iter().all(|k| ["valve", "gas_leak"].contains(k));
        if gas_tap {
            (aim.kinds, aim.noun) = (vec!["valve"], None);
        }
        // "The doors and windows": the sensor of a window is meant, although it only stands in for the lock of a door.
        aim.spare.retain(|k| !asked.contains(k));
        let lists =
            |d: &Device| w.kinds.iter().filter(|(k, ..)| k.iter().any(|k| k.trim_start_matches('?') == d.kind)).map(|k| k.1).collect::<Vec<_>>();
        let ids_of = |places: &[&Place]| places.iter().map(|p| p.id.clone()).collect::<Vec<_>>();

        // By its own name: what is left of it without the room and without what it is anyway.
        let mut best: Vec<(usize, (usize, bool, bool, usize))> = vec![];
        for (i, d) in self.devices.iter().enumerate() {
            let room = self.room_of(d).map(|p| p.words.clone()).unwrap_or_default();
            // "The front light": words that mostly say nothing count where the whole name is said.
            let full: Vec<String> = split(&d.name).into_iter().filter(|x| x != ",").collect();
            let entire = full.len() > 1 && said.windows(full.len()).any(|s| s.iter().zip(&full).all(|(a, b)| same(a, b)));
            let own: Vec<String> = if entire { full } else { name_words(&d.name) }
                .into_iter()
                .filter(|x| !room.iter().any(|y| same(x, y)) && !lists(d).iter().any(|l| parts_of(l).any(|p| hits(p, x))))
                .collect();
            // "At home" is no "Home meter".
            // And "the water valve" is no "Water pump".
            let says = |y: &String| !w.is_mood(y) && (entire || !hits(w.home, y) && !(valve && hits(w.water, y)));
            let at = |x: &String| said.iter().enumerate().position(|(i, y)| !used.contains(&i) && says(y) && same(x, y) && !amount(i));
            let digits = |x: &String| x.starts_with(|c: char| c.is_ascii_digit());
            let asked = aim.kinds.contains(&d.kind.as_str());
            let hit = own.iter().filter(|x| at(x).is_some() && (!digits(x) || asked)).count();
            if hit > 0 && (aim.kinds.is_empty() || asked || own.iter().any(|x| !digits(x) && at(x).is_some())) {
                // "The desk lamp" is rather the reading lamp on the desk than the socket called "Desk".
                // And whatever is called exactly so comes before what is called nearly so.
                best.push((i, (hit, entire, self.is_a(d, &aim.kinds), usize::MAX - (own.len() - hit))));
            }
        }
        // "The desk lamp in the bedroom" is not the one in the office, however well that one is called so.
        if best.iter().any(|b| self.is_in(&self.devices[b.0], &spots)) {
            best.retain(|b| self.is_in(&self.devices[b.0], &spots));
        }
        if let Some(top) = best.iter().map(|b| b.1).max() {
            aim.named = true;
            aim.ids = best.iter().filter(|b| b.1 == top).map(|b| b.0).collect();
            for x in aim.ids.iter().flat_map(|i| name_words(&self.devices[*i].name)) {
                // "Set lamp 10 to 10 %": only one of them is its name.
                let most = if number_of(&x).is_some() { 1 } else { said.len() };
                used.extend(said.iter().enumerate().filter(|(i, y)| same(&x, y) && !amount(*i)).map(|(i, _)| i).take(most));
            }
        } else if !aim.kinds.is_empty() {
            aim.ids = (0..self.devices.len()).filter(|i| self.is_a(&self.devices[*i], &aim.kinds)).collect();
            // "The chandelier" is a light, but not any light if one is called that; and a kettle is never the fridge.
            let called = |i: &usize| name_words(&self.devices[*i].name).iter().any(|n| exact.iter().any(|x| same(n, x)));
            // Of those in the room that is named, or the lamp of another one would hide the light of this one.
            let here = |i: &usize| spots.is_empty() && !outside || self.is_there(&self.devices[*i], &spots, outside);
            // "The lamps and the TV": a lamp that is called one says nothing about the television.
            let by = |x: &String| exact.contains(&x) && aim.ids.iter().any(|i| name_words(&self.devices[*i].name).iter().any(|n| same(n, x)));
            let others = w.kinds.iter().filter(|(_, list, _)| find(list, said).is_some_and(|at| !at.iter().any(|i| by(&said[*i]))));
            let others: HashSet<&str> = others.flat_map(|k| k.0.iter().map(|k| k.trim_start_matches('?'))).collect();
            if aim.ids.iter().any(|i| here(i) && called(i)) {
                aim.ids.retain(|i| called(i) || others.contains(self.devices[*i].kind.as_str()));
            } else if !exact.is_empty() {
                aim.ids.retain(|i| self.devices[*i].kind != "appliance" && aim.kinds.contains(&self.devices[*i].kind.as_str()));
            }
            if gas_tap {
                aim.ids = (0..self.devices.len()).filter(|i| burns(&self.devices[*i])).collect();
            } else if water && !gas && valve {
                aim.ids.retain(|i| !burns(&self.devices[*i]));
            }
        }

        aim.odd = said
            .iter()
            .enumerate()
            .find(|(i, s)| !used.contains(i) && s.chars().count() > 2 && number_of(s).is_none() && !w.knows(s))
            .map(|x| x.1.clone());
        aim.placed = !places.is_empty() || outside;
        let mut rooms = ids_of(&places);
        if !aim.placed && !aim.all && aim.odd.is_none() && aim.ids.iter().any(|i| self.is_in(&self.devices[*i], before)) {
            rooms = before.clone();
            aim.placed = true;
        } else if aim.placed {
            *before = rooms.clone();
        }
        if aim.placed {
            // The garden door is in a wall of the house, and the relay of the garden lights may hang in the hall.
            let called = |d: &Device| {
                let name = split(&d.name);
                let entire = name.len() > 1 && said.windows(name.len()).any(|s| s.iter().zip(&name).all(|(a, b)| same(a, b)));
                entire && has(w.outside, &name)
            };
            aim.ids.retain(|i| self.is_there(&self.devices[*i], &rooms, outside) || outside && places.is_empty() && called(&self.devices[*i]));
        }
        aim.ids.retain(|i| spared.as_ref().is_some_and(|s| !s.contains(i)));
        // "Make it brighter": what was talked about just now. But "what is on?" is about the whole house.
        let any = has(w.what, said) && !points(w, said) && [w.state_on, w.open, w.close].iter().any(|l| has(l, said));
        let any = any || has(w.home, said) && !points(w, said);
        let any = any || astray && has(w.all, said);
        if aim.ids.is_empty() && aim.kinds.is_empty() && !aim.placed && !aim.all && !any && aim.odd.is_none() {
            let spared = |i: &usize| spared.as_ref().is_some_and(|s| s.contains(i));
            aim.ids = (0..self.devices.len()).filter(|i| about.contains(&self.devices[*i].id) && !spared(i)).collect();
            aim.named = !aim.ids.is_empty();
            aim.recalled = aim.named;
        }
        aim.used = used;
        aim
    }

    /// "Turn off the kitchen light and the bedroom TV", "22 in the bedroom and 20 in the kitchen": another thing or another value at
    /// another place. What belongs to both is taken over. The orders that these are together, or `None` if they do not belong together.
    fn anew(&self, w: &Words, before: &[String], part: &[String]) -> Option<Vec<Vec<String>>> {
        let (one, two) = (self.aim(w, before, &[], &mut vec![]), self.aim(w, part, &[], &mut vec![]));
        let value = |s: &[String], aim: &Aim| s.iter().enumerate().any(|(i, s)| !aim.used.contains(&i) && w.is_value(s));
        // "All the lights and the bedroom TV" are not only those of the bedroom, nor are they the other way round.
        // And if there is only one TV, it is meant wherever it stands. "The desk lamp and the TV", "the desk lamp and the kitchen lights":
        // the name belongs to one of them, and "the aquarium" says enough if only one thing is called so.
        let whole = |a: &Aim| a.placed || a.all || a.named || a.ids.len() == 1;
        let told = |a: &Aim| !a.kinds.is_empty() || a.named && a.ids.len() == 1;
        let (named, alike, both) = (one.named || two.named, one.kinds == two.kinds, whole(&one) && whole(&two));
        let single = one.ids.len() == 1 && two.ids.len() == 1;
        let things = told(&one) && told(&two) && if alike { named && both } else { named || (one.placed || two.placed || single) && both };
        let one_value = value(part, &two) && !value(before, &one);
        // "The kitchen and bedroom lights to 40 %", "the heating in the kitchen and the bedroom to 22 degrees"; but a lamp has no degrees.
        let says = |a: &Aim| a.odd.is_none() && (a.placed || a.named || !a.kinds.is_empty());
        let fits = alike || one.kinds.is_empty() || two.kinds.is_empty() && !(one.kinds == ["light"] && part.iter().any(|s| hits(w.degrees, s)));
        let sets = matches!(act(w, before), Some((Act::On | Act::Set | Act::More | Act::Less, _)));
        if !things && one_value && fits && sets && says(&one) && says(&two) {
            return Some(vec![[before, part].concat()]);
        }
        if !things && !(value(before, &one) && value(part, &two) && (two.placed || !two.ids.is_empty())) {
            return None;
        }
        // "The desk lamp and the bedroom light to 40 %"
        let shared = things && alike && one_value;
        let more = part.iter().enumerate().filter(|(i, _)| shared && !two.used.contains(i)).map(|(_, s)| s);
        let first = before.iter().chain(more).cloned().collect();
        let gone = if two.kinds.is_empty() && !two.named { self.places(w, before).1 } else { one.used };
        let unit = |s: &String| hits(w.percent, s) || hits(w.degrees, s);
        let measured = part.iter().any(unit);
        let rest = before
            .iter()
            .enumerate()
            .filter(|(i, s)| !gone.contains(i) && !hits(w.room, s) && !w.is_value(s) && !(measured && unit(s)))
            .map(|(_, s)| s);
        Some(vec![first, rest.chain(part).cloned().collect()])
    }

    /// "Turn it on, then turn it off": the devices answer later than the next order comes. What they would refuse they never do.
    fn expect(&mut self, hub: &Hub, orders: &[Order], refused: &[String]) {
        // What was refused is not so, and what it was told before still is.
        for o in orders.iter().filter(|o| !refused.contains(&o.id)) {
            let Some(now) = self.devices.iter().find(|d| d.id == o.id).and_then(|d| d.state.get(&o.cap)) else { continue };
            let last = self.meant.iter().position(|(m, ..)| m.id == o.id && m.cap == o.cap).map(|i| self.meant.remove(i));
            let was = last.filter(|(m, ..)| equal(Some(now), &m.value)).map_or_else(|| now.clone(), |(_, was, _)| was);
            self.meant.push((o.clone(), was, steady_ms()));
        }
        self.sent = orders.iter().map(|o| o.id.clone()).collect();
        self.sent.dedup();
        self.cooled = orders.iter().filter(|o| o.cap == "target_cool").map(|o| o.id.clone()).collect();
        // Some have answered already, as a washing machine that says how long it will take.
        for d in self.devices.iter_mut().filter(|d| orders.iter().any(|o| o.id == d.id)) {
            *d = hub.device(&d.id).unwrap_or_else(|| d.clone());
        }
        let sent =
            |o: &&Order| !refused.contains(&o.id) && orders.iter().filter(|x| x.id == o.id).all(|x| hub.check(&x.id, &x.cap, &x.value).is_ok());
        for o in orders.iter().filter(sent) {
            self.devices.iter_mut().filter(|d| d.id == o.id).for_each(|d| drop(d.state.insert(o.cap.clone(), o.value.clone())));
        }
    }

    /// "To 24", and at once "one degree lower": that is 23, though the device has not taken the 24 in yet.
    fn told(&self, d: &Device) -> Device {
        let mut d = d.clone();
        for (o, was, _) in self.meant.iter().filter(|(o, ..)| o.id == d.id) {
            if equal(d.state.get(&o.cap), was) {
                d.state.insert(o.cap.clone(), o.value.clone());
            }
        }
        d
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
        // "Turn on the light when I am home" is one, "when does the washing machine stop" is a question.
        let first = said.iter().position(|s| !hits(w.filler, s));
        let order = first.map(|i| &said[i]).is_some_and(|s| w.begins_an_order(s, said) || act(w, std::slice::from_ref(s)).is_some());
        let order = order || when(w, said).is_some_and(|rest| conditional(w, rest) || act(w, said).is_some() && !has(w.time_left, said));
        // "The weather tomorrow"
        let sky = act(w, said).is_none() && w.kinds.iter().any(|k| k.0 == ["weather"] && has(k.1, said));
        if is_later(w, said) && (order || !has(w.ask, said) && !sky) {
            return say(w.say.later);
        }
        if is_question(w, said) {
            return self.answers(w, said, about, before);
        }
        if has(w.not, said) {
            return say(w.say.left);
        }
        // "Turn the night mode off" is no good night.
        let ends = matches!(self.act(w, said), Some((Act::Off | Act::Stop, _)));
        let night = find(w.night, said).is_some_and(|at| !ends || !at.iter().any(|i| hits(w.scene, &said[*i])));
        if has(w.leaving, said) || night {
            return self.good_bye(w, said);
        }
        let Some((act, of)) = self.act(w, said) else {
            let aim = self.aim(w, said, about, before);
            if aim.kinds == ["weather"] {
                return Outcome::Weather(day_meant(w, said), String::new());
            }
            // "The heating in the bathroom, 24"
            if !aim.ids.is_empty() && said.iter().enumerate().any(|(i, s)| !aim.used.contains(&i) && number_of(s).is_some()) {
                return self.order(w, said, about, before, Act::Set, None);
            }
            // Just "the washing machine": how is it? Or "the temperature in the bedroom".
            let known = !aim.ids.is_empty() || quantity(w, said).is_some() || [w.co2, w.power].iter().any(|l| has(l, said));
            return if known && aim.odd.is_none() { self.answers(w, said, about, before) } else { Outcome::Lost };
        };
        // "На улице холодно": nobody heats the street, so it asks for the weather.
        if [w.cold, w.hot].iter().any(|l| has(l, said)) && has(w.outside, said) && self.aim(w, said, &[], &mut vec![]).kinds.is_empty() {
            return self.answers(w, said, about, before);
        }
        self.order(w, said, about, before, act, of)
    }

    /// What is to be done, apart from what belongs to a name: a "Lower hall" closes nothing, and a "White lamp" is not made white.
    fn act(&self, w: &Words, said: &[String]) -> Option<(Act, Option<Of>)> {
        // "All lights except the red lamp" asks for no red.
        let said = before_except(w, said);
        let (mut names, aim) = (self.places(w, said).1, self.aim(w, said, &[], &mut vec![]));
        let called: Vec<String> = aim.ids.iter().filter(|_| aim.named).flat_map(|i| name_words(&self.devices[*i].name)).collect();
        let color = |x: &&String| w.colors.iter().any(|(_, list)| hits(list, x));
        names.extend(called.iter().filter(color).filter_map(|x| said.iter().position(|y| same(x, y))));
        let rest: Vec<String> = said.iter().enumerate().filter(|(i, _)| !names.contains(i)).map(|(_, s)| s.clone()).collect();
        act(w, &rest).or_else(|| act(w, said))
    }

    /// Is it about on and off? "Warmer on the second floor" switches nothing, "put on the hall light" does.
    fn switches(&self, w: &Words, part: &[String]) -> bool {
        let places = self.places(w, part).1;
        let how = |i: usize| {
            let before = (0..i).rev().find(|k| !hits(w.filler, &part[*k]));
            before.is_some_and(|k| w.is_mood(&part[k]) || places.contains(&k) || hits(w.set, &part[k]) && k + 1 < i)
                && [i + 1, i + 2].iter().any(|k| places.contains(k))
        };
        has(w.off, part) || part.iter().enumerate().any(|(i, s)| hits(w.on, s) && !how(i))
    }

    /// "Turn off the lights and the towel warmer" wants nothing to be warmer: from here on a word that only belongs to a name begins with
    /// `_` and is no more than that. And "the heat" in it is the heating, and not what to do.
    fn quoted(&self, w: &Words, mut said: Vec<String>) -> Vec<String> {
        let ends = |s: &String| s == "," || hits(w.and, s);
        let parts: Vec<Vec<String>> = said.split(ends).map(<[String]>::to_vec).collect();
        let asked = is_question(w, &said);
        // `idle`: the part before says nothing about what to do.
        let (mut from, mut switching, mut idle) = (0, false, false);
        for (n, part) in parts.iter().enumerate() {
            let switches = !asked && self.switches(w, part);
            let another = act(w, &part.iter().filter(|s| !w.is_mood(s)).cloned().collect::<Vec<_>>()).is_some();
            // "Turn the dimmer and the TV off": it may also come later.
            let later = || !asked && parts.get(n + 1).is_some_and(|p| self.switches(w, p));
            switching = switches || !another && (switching || later());
            let kind = w.kinds.iter().any(|k| has(k.1, part));
            for (i, s) in part.iter().enumerate() {
                if w.is_mood(s) && self.is_part_of_a_name(w, part, i, switching, switches && !kind) {
                    said[from + i] = format!("_{s}");
                }
                let noun = || w.modes.iter().find(|m| hits(m.1, s))?.1.split(' ').find(|p| !hits(w.set, p) && w.kinds.iter().any(|k| hits(k.1, p)));
                let next = part
                    .get(i + 1)
                    .is_some_and(|x| hits(w.scene, x) || w.kinds.iter().any(|k| find(k.1, &part[i..i + 2]).is_some_and(|at| at.len() > 1)));
                if i > 0 && hits(w.article, &part[i - 1]) && hits(w.set, s) && !next {
                    let does = |p: &[String]| act(w, p).is_some();
                    let alone = !does(&[&part[..i], &part[i + 1..]].concat());
                    let shares = if alone { parts.iter().enumerate().any(|(k, p)| k != n && does(p)) } else { idle };
                    if let Some(noun) = noun().filter(|_| shares) {
                        said[from + i] = noun.into();
                    }
                }
            }
            idle = act(w, &said[from..from + part.len()]).is_none();
            from += part.len() + 1;
        }
        said
    }
    /// `switched`: something is turned on or off here, and what it is may be called "Dimmer". `loose`: nothing else says what.
    fn is_part_of_a_name(&self, w: &Words, part: &[String], i: usize, switched: bool, loose: bool) -> bool {
        // "Make the bedroom cooler" and "the light dimmer" want just that, whatever is called so.
        let own = |x: &String| !w.is_mood(x) && !hits(w.filler, x) && !self.is_common(w, x);
        let whole = |name: &[String]| {
            let fits = |s: &[String]| s.iter().zip(name).all(|(a, b)| same(a, b));
            !name.is_empty() && part.windows(name.len()).enumerate().any(|(at, s)| (at..at + name.len()).contains(&i) && fits(s))
        };
        self.devices.iter().any(|d| {
            let full: Vec<String> = split(&d.name).into_iter().filter(|x| x != ",").collect();
            let room = self.room_of(d).map(|p| split(&p.name)).unwrap_or_default();
            let lists = || w.kinds.iter().filter(|k| k.0.iter().any(|k| k.trim_start_matches('?') == d.kind)).map(|k| k.1);
            let plain = |x: &&String| !room.iter().any(|y| same(x, y)) && !lists().any(|l| parts_of(l).any(|p| hits(p, x)));
            let core: Vec<String> = full.iter().filter(plain).cloned().collect();
            whole(&full) && (switched || full.iter().any(own))
                || whole(&core) && core.iter().any(own)
                || loose && full.iter().any(|x| same(x, &part[i]))
        })
    }

    /// "Turn off the TV in the hall and turn on the one in the bedroom": a TV again. If the sentence has named nothing yet, it is one
    /// like that of a moment ago. And "21C" is a temperature, unless something is called "Lamp 2C".
    fn ones(&self, w: &Words, said: Vec<String>, about: &[String]) -> Vec<String> {
        let last = self.devices.iter().find(|d| about.first() == Some(&d.id));
        let noun = last.and_then(|d| w.kinds.iter().find(|k| k.0 == [d.kind.as_str()])).map(|k| split(k.2)).unwrap_or_default();
        let names =
            || self.devices.iter().map(|d| &d.name).chain(self.places.iter().map(|p| &p.name)).chain(self.automations.iter().map(|a| &a.name));
        let mut out: Vec<String> = vec![];
        for s in said {
            if let Some(n) = s.strip_suffix(['c', 'f']).filter(|n| number_of(n).is_some() && !names().any(|name| split(name).contains(&s))) {
                out.extend([n.into(), s[n.len()..].into()]);
                continue;
            }
            if s != "one" {
                out.push(s);
                continue;
            }
            let thing = w.kinds.iter().filter_map(|k| find(k.1, &out)).max_by_key(|at| at.iter().max().copied());
            out.extend(thing.map_or_else(|| noun.clone(), |at| at.iter().map(|i| out[*i].clone()).collect()));
        }
        out
    }

    /// The only device of this name, unless a place is called so.
    fn called(&self, said: &[String]) -> Option<String> {
        let mut all = self.devices.iter().filter(|d| split(&d.name) == said);
        let one = all.next().filter(|_| all.next().is_none() && !self.places.iter().any(|p| split(&p.name) == said))?;
        Some(one.id.clone())
    }

    /// Does this word name a thing, a place or a way to run?
    fn is_name(&self, w: &Words, word: &str) -> bool {
        self.is_common(w, word) || self.devices.iter().any(|d| name_words(&d.name).iter().any(|x| same(x, word)))
    }
    /// It is a kind of thing, a room or a mode.
    fn is_common(&self, w: &Words, word: &str) -> bool {
        let lists = w.kinds.iter().map(|k| k.1).chain(w.rooms.iter().map(|r| r.1)).chain(w.modes.iter().map(|m| m.1));
        lists.into_iter().any(|l| parts_of(l).any(|p| hits(p, word))) || self.places.iter().any(|p| p.words.iter().any(|x| same(x, word)))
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
            let now = !has(w.not, &rest) && !is_later(w, &rest) && !is_question(w, &rest);
            // "Stop the Cinema scene" does not start it, nor does "delete".
            let now = now && matches!(act(w, &rest), None | Some((Act::On | Act::Start, _)));
            // "Turn on Cinema", but not "turn on the kitchen". "Movie Night" is no "Night light".
            // And "Cinema" is said word for word, a "Cinema lamp" is not.
            let names = self.devices.iter().map(|d| name_words(&d.name)).filter(|of| of.iter().all(|x| name.iter().any(|y| same(x, y))));
            let said_of: Vec<String> = names.flatten().collect();
            let thing = name.iter().all(|x| self.is_common(w, x) || said_of.iter().any(|y| same(x, y)));
            let on = matches!(act(w, &rest), Some((Act::On, _))) && !thing;
            let turns = |s: &str| on && (hits(w.on, s) || parts_of(w.set).any(|p| hits(p, s)));
            // "Make coffee in the kitchen" does not mean an automation that is called "Kitchen", but "Turn on the Kitchen scene" does.
            let other = |s: &&&String| !name.iter().any(|x| same(x, s)) && !hits(w.scene, s) && !hits(w.start, s) && !turns(s);
            let more = meant.iter().filter(other).any(|s| !has(w.scene, said) || self.is_name(w, s) || !w.knows(s));
            // "Turn on the lights in the evening" is not "Turn on Evening lights".
            let full: Vec<String> = split(&a.name).into_iter().filter(|x| x != ",").collect();
            let in_order = || said.windows(full.len()).any(|s| s.iter().zip(&full).all(|(a, b)| same(a, b)));
            named
                && now
                && a.enabled
                && (told || on || meant.len() == name.len())
                && !more
                && (has(w.scene, said) || !is_later(w, said) || in_order())
        };
        self.automations.iter().filter(fits).max_by_key(|a| name_words(&a.name).len())
    }

    fn good_bye(&self, w: &Words, said: &[String]) -> Outcome {
        // "I'm leaving, turn off everything except the TV"
        let Some(spared) = self.spared(w, said) else { return Outcome::Lost };
        let asked = self.devices.iter().enumerate().filter(|(i, _)| !spared.contains(i)).map(|(_, d)| d);
        let on = asked.filter(|d| EVERYTHING.contains(&d.kind.as_str()) && (is_on(d) || is_dim(d)));
        let (there, lost): (Vec<&Device>, Vec<&Device>) = on.partition(|d| d.online && is_on(d));
        // Some players only tell what they do.
        let (off, stays): (Vec<&Device>, Vec<&Device>) = there.into_iter().partition(|d| !whole(d, Act::Off).is_empty());
        let doors: Vec<&Device> = self
            .devices
            .iter()
            .filter(|d| ["contact", "lock", "gate"].contains(&d.kind.as_str()) && (is_open(d).is_some() || is_silent(d)))
            .collect();
        let (shut, open) = if doors.is_empty() { Default::default() } else { self.doors(w, &doors, false) };
        let mut text = vec![];
        if !off.is_empty() {
            text.push(fill(w.say.off, &[&self.names(w, &off)]));
        } else if stays.is_empty() && lost.is_empty() {
            text.push(w.say.all_off.into());
        }
        if !stays.is_empty() {
            text.push(fill(w.say.is_on, &[&self.names(w, &stays)]));
        }
        if !lost.is_empty() {
            text.push(format!("{}: {}.", self.names(w, &lost), w.say.unreachable));
        }
        let text = format!("{} {shut}", text.join(" ")).trim_end().to_string();
        let orders: Vec<Order> = off.iter().flat_map(|d| whole(d, Act::Off)).collect();
        if orders.is_empty() {
            return Outcome::Say(text, open.into_iter().chain([stays, lost].concat().iter().map(|d| d.id.clone())).collect());
        }
        Outcome::Do(orders, text)
    }

    /// Which doors are open. One that is shut and only not locked is no open one, but it is told. `locked`: that was the question.
    fn doors(&self, w: &Words, of: &[&Device], locked: bool) -> (String, Vec<String>) {
        let shut = |d: &Device| d.has("lock", false) && (locked || d.each("contact").any(Value::is_boolean)) && !d.has("contact", true);
        let (text, mut ids) = self.which(w, of, |d| is_open(d) == Some(true) && !shut(d), [w.say.is_open, w.say.all_shut]);
        let unlocked: Vec<&Device> = of.iter().copied().filter(|d| !is_silent(d) && shut(d)).collect();
        let mut text = vec![text];
        text.retain(|t| !locked || unlocked.is_empty() || t != w.say.all_shut);
        text.extend(unlocked.iter().map(|d| format!("{}: {}.", self.names(w, &[d]), self.state(w, d))));
        ids.extend(unlocked.iter().map(|d| d.id.clone()));
        (text.join(" "), ids)
    }

    /// Which of them stand open, or are wet. One that no longer reports is named: nobody may leave because it was shut yesterday.
    fn which(&self, w: &Words, of: &[&Device], bad: impl Fn(&Device) -> bool, [some, none]: [&str; 2]) -> (String, Vec<String>) {
        let (heard, silent): (Vec<&Device>, Vec<&Device>) = of.iter().partition(|d| !is_silent(d));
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
        if let Some(i) = self.devices.iter().position(|d| self.picked.as_ref() == Some(&d.id)) {
            aim = Aim { ids: vec![i], named: true, odd: None, recalled: false, ..aim };
        }
        // "Turn on all the lights and set them to 40 %"
        aim.all |= aim.recalled && (has(w.them, said) || about.len() > 1 && about == self.sent);
        if aim.unsure {
            return Outcome::Lost;
        }
        let say = |t: String| Outcome::Say(t, vec![]);
        // How far and in which colour is said before the exception: "all blinds except blind 2".
        let whole = said;
        let said = before_except(w, said);
        let free = |i: &usize| !aim.used.contains(i);
        let at = (0..said.len()).filter(free).find(|i| number_of(&said[*i]).is_some());
        let number = at.and_then(|i| number_of(&said[i]));
        // "I want to dim it by 20 percent" names no target: "to" stands before the number, at most with an "about" between them.
        let to = at.map_or(has(w.to, said), |i| i > 0 && hits(w.to, &said[i - 1]) || i > 1 && free(&(i - 1)) && hits(w.to, &said[i - 2]));
        // "72F", "by 2 degrees Fahrenheit": half a degree is finer than one of those.
        let unit = |i: usize| said[i + 1..].iter().take_while(|s| hits(w.degrees, s) || hits(w.filler, s)).any(|s| hits(w.fahrenheit, s));
        // "Lower it by 2°F" is still to shut something here.
        let zero = if to || [Act::Set, Act::On].contains(&act) { 32. } else { 0. };
        let number = number.map(|n| if at.is_some_and(unit) { ((n - zero) / 0.9).round() / 2. } else { n });
        // "Half a degree more" is no half of anything.
        let half_a_degree = number.is_none() && has(w.half, said) && has(w.degrees, said);
        let number = number.or(half_a_degree.then_some(0.5));
        let share = if has(w.full, said) {
            Some(100.)
        } else if half_a_degree {
            None
        } else if has(w.half, said) {
            Some(50.)
        } else if has(w.least, said) {
            Some(0.)
        } else {
            None
        };
        let little = number.or(share).is_none() && has(w.little, said);
        let (half, least) = (share == Some(50.) && number.is_none(), share == Some(0.) && number.is_none());
        // Nothing is nothing in any unit and switches a lamp off, while the least a lamp can do is still light.
        let percent = share.is_some() || has(w.percent, said) && number != Some(0.);
        let number = number.or(share);
        let mode = w.modes.iter().find(|(_, list)| (0..said.len()).filter(free).any(|i| hits(list, &said[i]))).map(|m| m.0);
        // "One degree lower", behind "set the cooling to 24"
        let goes_on = |i: &usize| self.cooled.contains(&self.devices[*i].id) && self.devices[*i].state.get("mode").is_some_and(|m| m == "heat_cool");
        let again = aim.recalled && [Act::Set, Act::More, Act::Less].contains(&act) && !aim.ids.is_empty() && aim.ids.iter().all(goes_on);
        let mode = mode.or(again.then_some("cool"));
        let color = w.colors.iter().find(|(_, list)| (0..said.len()).filter(free).any(|i| hits(list, &said[i]))).map(|c| c.0);
        // A heat pump is called so also while it cools.
        let pump = w.kinds.iter().filter(|k| k.0 == ["heat_pump"]).find_map(|k| find(k.1, said)).unwrap_or_default();
        let heating = |i: usize| !pump.contains(&i) && w.modes.iter().any(|(mode, list)| *mode == "heat" && hits(list, &said[i]));
        let heating = (0..said.len()).any(heating);
        let mut wish = Wish {
            act,
            of,
            number,
            percent,
            relative: !to && !least,
            mode,
            color,
            dark: has(w.dark, said),
            water: has(w.water, said),
            heating,
            little,
            half,
            least,
        };

        // "Turn the cooling off" is about what cools, not about the lamp of a moment ago nor a heater.
        let ends = mode.filter(|_| act == Act::Off);
        let runs = |i: &usize| {
            let d = &self.devices[*i];
            ends.is_none()
                || d.state.get("mode").and_then(Value::as_str) == ends
                || ends == Some("cool") && d.state.get("status").is_some_and(|s| s == "cooling")
                || ends == Some("heat") && d.kind != "ac" && CLIMATE.contains(&d.kind.as_str())
        };
        if aim.recalled && !aim.ids.iter().any(runs) {
            return self.order(w, whole, &[], before, act, of);
        }
        // Nothing was named: the quantity tells what it is about.
        if aim.kinds.is_empty() && !aim.named {
            let guess: &[&'static str] = match of {
                Some(Of::Brightness) => &["light"],
                Some(Of::Volume) => &["tv", "media"],
                Some(Of::Humidity) => &["dehumidifier", "freshener"],
                Some(Of::Warmth) => &CLIMATE,
                None if color.is_some() => &["light"],
                None if mode.is_some() => &CLIMATE,
                None if act == Act::Set && !percent && number.is_some_and(|n| (5. ..=35.).contains(&n)) => &CLIMATE,
                None if act == Act::Off && (aim.all || aim.astray && has(w.all, said)) => &EVERYTHING,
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
            aim.ids = ids.filter(|i| !named_place || self.is_there(&self.devices[*i], &rooms, aim.outside)).collect();
            // An air conditioner that is off is not what somebody means by "22 degrees" where the heating runs.
            // But it is the one that cools.
            if *guess == CLIMATE && aim.ids.iter().map(|i| &self.devices[*i]).any(|d| !is_asleep(d) && !wish.orders(d).is_empty()) {
                aim.ids.retain(|i| !is_asleep(&self.devices[*i]));
            }
            aim.all = wanted;
            let spared = self.spared(w, whole).unwrap_or_default();
            aim.ids.retain(|i| !spared.contains(i) && runs(i));
        }
        // "Put the blinds down" is all the way, "a little lower" is not.
        let hangs = |i: &usize| ["cover", "gate"].contains(&self.devices[*i].kind.as_str());
        if number.is_none() && !little && of.is_none() && !aim.ids.is_empty() && aim.ids.iter().all(hangs) {
            wish.act = match act {
                Act::More if has(w.up, said) => Act::Open,
                Act::Less if has(w.down, said) => Act::Close,
                _ => act,
            };
        }
        // "Lower the heating to 19" shuts nothing, and "включи кондиционер на 22" also says how far.
        let far = at.is_some_and(|i| {
            let next = said.get(i + 1);
            i > 0 && hits(w.filler, &said[i - 1]) && next.is_none_or(|s| s == "," || hits(w.filler, s) && !hits(w.room, s))
        });
        // "Lower the blinds to 30 percent" says where they stop, "close them to 70" how far they are closed.
        let stops = to && at.is_some() && number.is_some_and(|n| n < 100.);
        let instead: &[Act] = match act {
            Act::Open if has(w.more, said) => &[Act::More],
            Act::Close if has(w.less, said) => &[Act::Set, Act::Less][usize::from(!stops)..],
            Act::On if far => &[Act::Set],
            // "Shut off the water" and "shut the blinds off"
            Act::Off if has(w.close, said) => &[Act::Close],
            _ => &[],
        };
        for act in instead.iter().copied() {
            let other = Wish { act, ..wish };
            // "On 5" is the channel of a television.
            let level = if wish.act == Act::Close { "position" } else { "target_temperature" };
            let takes = |d: &Device| act != Act::Set || d.kind == "light" && wish.act == Act::On || writable(d, level).is_some();
            let can = |wish: &Wish| aim.ids.iter().map(|i| &self.devices[*i]).any(|d| takes(d) && !wish.orders(d).is_empty());
            if can(&other) && (act == Act::Set || !can(&wish)) {
                wish = other;
                break;
            }
        }
        let mut able: Vec<(&Device, Vec<Order>)> = vec![];
        let mut known = vec![];
        for d in aim.ids.iter().map(|i| &self.devices[*i]) {
            known.push(d);
            let orders = wish.orders(&self.told(d));
            if !orders.is_empty() {
                able.push((d, orders));
            }
        }
        if able.iter().any(|(d, _)| !aim.is_spare(d)) {
            able.retain(|(d, _)| !aim.is_spare(d));
        }
        // The water and the gas: nobody opens the one because the other does not answer.
        let taps = aim.kinds == ["valve"] && !aim.named && !aim.all && able.iter().any(|(d, _)| d.kind != "valve") && able.len() > 1;
        if taps {
            return self.ask(w, whole, &able.iter().map(|a| a.0).collect::<Vec<_>>());
        }
        // A lamp that is switched off at the wall must not spoil the order for all the others.
        let away: Vec<&Device> = able.iter().map(|(d, _)| *d).filter(|d| !d.online && able.iter().any(|(d, _)| d.online)).collect();
        able.retain(|(d, _)| d.online || away.is_empty());
        if able.is_empty() {
            // "Set 22 degrees" is not about the lamp of a moment ago.
            if aim.recalled {
                match self.order(w, whole, &[], before, act, of) {
                    Outcome::Lost => {}
                    found => return found,
                }
            }
            return match known.as_slice() {
                [] => say(w.say.nothing_there.into()),
                [d] => say(fill(w.say.cannot, &[&d.name])),
                _ => say(capital(&fill(w.say.cannot, &[aim.noun.unwrap_or(&known[0].name)]))),
            };
        }

        // More than one, and nobody said which.
        let vague = (!aim.placed || aim.astray) && !aim.all && able.len() > 1;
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
                return self.ask(w, whole, &able.iter().map(|a| a.0).collect::<Vec<_>>());
            }
        }
        // A place nobody knows must not turn into every place. And a plug is not like the next one: a fridge may hang on it.
        let blunt = able.len() > 1
            && !aim.all
            && (aim.named || able.iter().any(|(d, _)| ["plug", "switch", "lock", "gate"].iter().any(|k| *k == d.kind && aim.kinds.contains(k))));
        if blunt || aim.odd.is_some() && !aim.placed && !aim.named {
            return self.ask(w, whole, &able.iter().map(|a| a.0).collect::<Vec<_>>());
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
        let missing = if away.is_empty() { String::new() } else { format!(" {}: {}.", self.names(w, &away), w.say.unreachable) };
        // What was remembered from before a restart or a silence may have changed since.
        if !self.ran
            && orders.iter().all(|o| {
                self.devices.iter().any(|d| {
                    d.id == o.id
                        && equal(self.told(d).state.get(&o.cap), &o.value)
                        && equal(d.state.get(&o.cap), &o.value)
                        && self.hub.is_current(d, &o.cap)
                })
            })
        {
            return Outcome::Say(w.say.already.to_string() + &missing, devices.iter().map(|d| d.id.clone()).collect());
        }
        Outcome::Do(orders, text + &missing)
    }

    /// Rooms, if that tells them apart, otherwise names.
    fn ask(&self, w: &Words, said: &[String], of: &[&Device]) -> Outcome {
        // The bathroom upstairs is not the one downstairs.
        let called = |p: &Place| {
            let (twin, of) = (self.places.iter().any(|x| x.id != p.id && x.words == p.words), |(room, _): &&(_, _)| *room == Some(p.id.clone()));
            let level = self
                .at
                .values()
                .filter(|(_, level)| level.is_some())
                .find(of)
                .and_then(|(_, level)| self.places.iter().find(|l| Some(&l.id) == level.as_ref()));
            match level.filter(|l| twin && !l.name.is_empty()) {
                // Next to “2 этаж” it would be “Ванная 2”.
                Some(l) if l.words.first().is_some_and(|x| number_of(x).is_some()) => format!("{}: {}", l.name, p.name),
                Some(l) => format!("{} ({})", p.name, l.name),
                None => p.name.clone(),
            }
        };
        let rooms: Vec<String> =
            self.places.iter().filter(|p| of.iter().any(|d| self.room_of(d).is_some_and(|r| r.id == p.id))).map(called).collect();
        let outside = of.iter().any(|d| self.room_of(d).is_none() && self.is_out(d));
        // What nobody has put anywhere yet, or only into a room without a name, goes by its own.
        let loose: Vec<&str> = of.iter().filter(|d| self.room_of(d).is_none() && !self.is_out(d)).map(|d| d.name.as_str()).collect();
        let by_room = !rooms.is_empty() && rooms.len() + loose.len() + outside as usize > 1;
        let mut choices: Vec<String> =
            if by_room { rooms.iter().take(7).map(|s| s.to_string()).collect() } else { of.iter().take(7).map(|d| d.name.clone()).collect() };
        if by_room {
            choices.extend(outside.then(|| w.say.outside.into()));
            choices.extend(loose.iter().take(3).map(|s| s.to_string()));
            choices.push(w.say.everywhere.into());
        }
        let mut names = self.places.iter().map(|p| p.words.clone()).chain(of.iter().map(|d| name_words(&d.name))).flatten().collect::<Vec<_>>();
        names.dedup();
        // What is left out of it was understood already, in whichever way.
        let whole = before_except(w, said).len();
        // "In the pantry room, everywhere" is not the room that is open.
        let open: Vec<usize> = [w.this_room, w.the_room, w.this_floor].iter().filter_map(|l| pair(l, said)).flatten().collect();
        let astray = self.places(w, said).2;
        let kept = |i: usize, s: &String| if open.contains(&i) || hits(w.here, s) { !astray } else { !hits(w.room, s) };
        let known = |(i, s): &(usize, &String)| *i >= whole || *s == "," || number_of(s).is_some() || w.knows(s) || names.iter().any(|x| same(x, s));
        let kept = said.iter().enumerate().filter(known).filter(|(i, s)| kept(*i, s)).map(|(_, s)| s.clone()).collect();
        Outcome::Ask(if by_room { w.say.r#where } else { w.say.which }.into(), choices, kept)
    }

    // ── Answers ───────────────────────────────────────────────────────────────

    /// "What is the temperature and humidity in the bedroom?": one after the other.
    fn answers(&self, w: &Words, said: &[String], about: &[String], before: &mut Vec<String>) -> Outcome {
        let mut asked: Vec<(usize, &str)> = [w.warmth, w.humidity, w.co2].iter().filter_map(|l| Some((find(l, said)?[0], *l))).collect();
        asked.sort_unstable();
        if asked.len() < 2 {
            return self.answer(w, said, about, before);
        }
        // "The temperature in the kitchen and the humidity in the bedroom" asks for each in its own room.
        // And so does "the kitchen temperature and the bedroom humidity", only the other way round.
        // Outside is one more place.
        let places = |s: &[String]| self.places(w, s).1.into_iter().chain((0..s.len()).filter(|i| hits(w.outside, &s[*i]))).collect::<HashSet<_>>();
        let mine = places(&said[..asked[0].0]);
        let begin = |n: usize| match n {
            0 => 0,
            _ if mine.is_empty() => asked[n].0,
            _ => asked[n - 1].0 + 1,
        };
        let part = |n: usize| &said[begin(n)..if n + 1 < asked.len() { begin(n + 1) } else { said.len() }];
        let first: Vec<String> = said[..asked[0].0].iter().enumerate().filter(|(i, _)| !mine.contains(i)).map(|(_, s)| s.clone()).collect();
        let own = (0..asked.len()).all(|n| !places(part(n)).is_empty());
        let (mut texts, mut ids, mut sky) = (Vec::<String>::new(), Vec::<String>::new(), None);
        for (n, (_, one)) in asked.iter().enumerate() {
            let other = |s: &String| asked.iter().any(|(_, l)| l != one && hits(l, s));
            let said =
                if own { [if n == 0 { &[] } else { &first[..] }, part(n)].concat() } else { said.iter().filter(|s| !other(s)).cloned().collect() };
            match self.answer(w, &said, about, before) {
                Outcome::Say(text, devices) => {
                    texts.extend(Some(text).filter(|t| !texts.contains(t)));
                    ids.extend(devices);
                }
                Outcome::Weather(day, more) => {
                    texts.extend(Some(more).filter(|t| !t.is_empty()));
                    sky = Some(day)
                }
                other => return other,
            }
        }
        match sky {
            Some(day) => {
                texts.retain(|t| t != w.say.only_now);
                Outcome::Weather(day, texts.join(" "))
            }
            None => Outcome::Say(texts.join(" "), ids),
        }
    }
    fn answer(&self, w: &Words, said: &[String], about: &[String], before: &mut Vec<String>) -> Outcome {
        let mut aim = self.aim(w, said, about, before);
        let ids = |l: &[&Device]| l.iter().map(|d| d.id.clone()).collect::<Vec<_>>();
        let say = |t: &str| Outcome::Say(t.into(), vec![]);
        // How it was last night or will be tomorrow nobody knows here, whatever the "Weekend lamp" is called.
        let called = |s: &String| aim.named && aim.ids.iter().any(|i| name_words(&self.devices[*i].name).iter().any(|n| same(n, s)));
        let when: Vec<String> = said.iter().filter(|s| !called(s)).cloned().collect();
        let then = day_meant(w, &when) != Some(0) || w.periods.iter().any(|p| p.1 != "day" && has(p.0, &when));
        // "Did anyone leave the lights on?" asks for the lights.
        if has(w.who, said) && aim.kinds.is_empty() && (!aim.named || aim.recalled) && (!aim.placed || has(w.here, said)) {
            if then {
                return say(w.say.only_now);
            }
            let people = presence::people(self.hub, "").unwrap_or_default();
            let home: Vec<&str> = people.iter().filter(|p| p["home"] == true).filter_map(|p| p["name"].as_str()).collect();
            return if home.is_empty() { say(w.say.nobody) } else { say(&fill(w.say.home, &[&home.join(", ")])) };
        }
        let of = quantity(w, said);
        let ahead = has(w.outside, said) || day_meant(w, said) != Some(0) && !aim.placed && !aim.named;
        // "Is it cold inside?", "at home"
        let indoors = has(w.inside, said) || has(w.home, said);
        if aim.kinds.contains(&"weather")
            || of == Some(Of::Warmth) && ahead
            || has(w.cold, said)
                && !(has(w.water, said) && (has(w.spent, said) || w.periods.iter().any(|p| has(p.0, said))))
                && (!aim.placed && !indoors && (aim.ids.is_empty() || aim.recalled) || has(w.outside, said))
            || has(w.hot, &apart(w, said)) && ahead
        {
            // "In the bedroom and outside", "at home and outside", but not "outside the house".
            let out = said.iter().position(|s| hits(w.outside, s)).unwrap_or_default();
            let within =
                |i: usize| i < out || said[..i].iter().rev().take_while(|s| hits(w.filler, s) || hits(w.within, s)).any(|s| hits(w.within, s));
            let home = (0..said.len()).any(|i| hits(w.inside, &said[i]) || hits(w.home, &said[i]) && within(i));
            let rest: Vec<String> = said.iter().filter(|s| !hits(w.outside, s)).cloned().collect();
            let both =
                of == Some(Of::Warmth) && aim.outside && !then && !aim.kinds.contains(&"weather") && (aim.placed && !before.is_empty() || home);
            let more = match both.then(|| self.answer(w, &rest, about, before)) {
                Some(Outcome::Say(text, _)) => text,
                _ => String::new(),
            };
            return Outcome::Weather(day_meant(w, said), more);
        }
        if has(w.time_left, said) && !aim.ids.is_empty() && !then {
            let asked: Vec<&Device> = aim.ids.iter().map(|i| &self.devices[*i]).collect();
            let busy: Vec<&Device> = asked.iter().copied().filter(|d| is_busy(d)).collect();
            let told = if busy.is_empty() { asked } else { busy };
            return Outcome::Say(told.iter().map(|d| self.time_left(w, d)).collect::<Vec<_>>().join(" "), ids(&told));
        }
        if let Some(used) = self.used(w, said, &aim, before, then) {
            return used;
        }
        if then {
            return say(w.say.only_now);
        }
        // "A gas leak" is one thing, and water is another.
        let at = |kind: &str| w.kinds.iter().find(|k| k.0 == [kind]).and_then(|k| find(k.1, said)).map(|at| at[0]);
        if at("gas_leak").zip(at("leak")).is_some_and(|(a, b)| a.abs_diff(b) == 1) {
            aim.kinds.retain(|k| *k != "leak");
            aim.ids.retain(|i| self.devices[*i].kind != "leak");
        }
        // "A water leak" does not ask whether the tap is open.
        if aim.kinds.contains(&"leak") && !aim.named {
            aim.kinds.retain(|k| *k != "valve");
            aim.ids.retain(|i| self.devices[*i].kind != "valve" || self.devices[*i].each("leak").next().is_some());
        }
        // Some taps feel a leak themselves, also when nobody speaks of water.
        let asked = |cap: &str| aim.kinds.contains(&cap) || !aim.kinds.iter().any(|k| DANGERS.contains(k));
        let feels = |d: &Device| DANGERS.iter().any(|cap| asked(cap) && *cap == d.kind || aim.kinds.contains(cap) && d.each(cap).next().is_some());
        let meant = |i: usize, d: &Device| {
            let any = !aim.named && !has(w.except, said) && aim.kinds.iter().any(|k| DANGERS.contains(k));
            aim.ids.contains(&i) || any && (!aim.placed || self.is_there(d, before, aim.outside))
        };
        let sensors: Vec<&Device> = self.devices.iter().enumerate().filter(|(i, d)| feels(d) && meant(*i, d)).map(|(_, d)| d).collect();
        if !sensors.is_empty() {
            let alarm = |d: &Device| DANGERS.iter().any(|cap| asked(cap) && d.has(cap, true));
            let (text, found) = self.which(w, &sensors, alarm, [w.say.alarm, w.say.calm]);
            return Outcome::Say(text, found);
        }
        if of.is_none() && aim.kinds.contains(&"motion") {
            let any = !aim.named && !has(w.except, said);
            let one = |(i, d): &(usize, &Device)| {
                aim.ids.contains(i) || any && d.each("motion").next().is_some() && (!aim.placed || self.is_there(d, before, aim.outside))
            };
            let sensors: Vec<&Device> = self.devices.iter().enumerate().filter(one).map(|(_, d)| d).collect();
            if !sensors.is_empty() {
                let moves = |d: &Device| d.has("motion", true) || d.has("occupancy", true);
                let (text, found) = self.which(w, &sensors, moves, [w.say.moves, w.say.calm]);
                return Outcome::Say(text, found);
            }
        }
        // How much is it?
        let hot = [w.cold, w.hot].iter().any(|l| has(l, &apart(w, said)));
        let caps: &[&str] = match of {
            Some(Of::Humidity) => &["humidity"],
            Some(Of::Warmth) if has(w.water, said) => &["water_temperature", "temperature"],
            Some(Of::Warmth) => &["temperature", "water_temperature", "oven_temperature"],
            Some(Of::Brightness) => &["brightness"],
            Some(Of::Volume) => &["volume"],
            // "The temperature of the air" is above.
            None if has(w.co2, said) => &["co2"],
            None if has(w.air, &apart(w, said)) => &["co2", "pm25"],
            None if has(w.power, said) => &["power"],
            None if hot && has(w.water, said) => &["water_temperature", "temperature"],
            None if hot => &["temperature", "water_temperature", "oven_temperature"],
            None => &[],
        };
        // "What is the temperature at home?" is not about the lamp of a moment ago.
        // "How much power is it using?" is, and nobody else's watts answer it.
        let its = caps == ["power"] && points(w, said);
        // "How much are we using?" is not, whatever the lamp may measure.
        let ours = caps == ["power"] && !its && has(w.us, said);
        let tells = |i: &usize| caps.iter().any(|c| self.devices[*i].state.contains_key(*c));
        if aim.recalled && !its && !caps.is_empty() && (ours || !aim.ids.iter().any(tells)) {
            aim = self.aim(w, said, &[], before);
        }
        // What a dishwasher draws that is not here is not what the whole house draws.
        if caps == ["power"] && aim.ids.is_empty() && !aim.kinds.is_empty() {
            return say(w.say.nothing_there);
        }
        if caps == ["power"] && aim.ids.is_empty() && !aim.placed {
            match self.house() {
                Ok(watts) => {
                    let all = fill(w.say.now, &[&plain(w, watts.round())]);
                    // Something was named that is not known here: nobody may take this for what it draws.
                    let whose = aim.odd.is_some() && !has(w.home, said);
                    return say(&if whose { format!("{}: {all}", capital(w.say.whole_home)) } else { all });
                }
                Err(silent) if !silent.is_empty() => return say(&format!("{}: {}.", self.names(w, &silent), w.say.unreachable)),
                Err(_) => aim.kinds = vec!["meter"],
            }
        }
        if !caps.is_empty() {
            // "What is the temperature inside?" is not about the thermometer on the fence.
            aim.inside = indoors && !aim.outside && !aim.placed && caps != ["power"];
            return self.readings(w, &aim, caps, before);
        }
        let mut known: Vec<&Device> = aim.ids.iter().map(|i| &self.devices[*i]).collect();
        // A door that has only a sensor is a door as well, and a window is none.
        let called = |d: &Device, kind: &str| {
            let lists = || words::ALL.iter().flat_map(|w| &w.kinds).filter(|k| k.0.first() == Some(&kind));
            name_words(&d.name).iter().any(|n| lists().any(|k| hits(k.1, n)))
        };
        let window = |d: &Device| called(d, "contact");
        known.retain(|d| !aim.is_spare(d) || d.kind != "contact" || !window(d));
        // And the other way round.
        if !aim.named && aim.kinds.contains(&"contact") && !aim.kinds.contains(&"lock") {
            known.retain(|d| d.kind != "contact" || window(d) || !["lock", "gate"].iter().any(|k| called(d, k)));
        }
        if known.iter().any(|d| !aim.is_spare(d)) {
            known.retain(|d| !aim.is_spare(d) || d.kind == "contact" && (is_open(d) != Some(false) || is_silent(d)));
        }
        let (doors, running) = (["lock", "contact", "gate", "cover"], has(w.state_on, said));
        let state = has(w.state, said) && !running && aim.ids.is_empty();
        let asks_open = state || has(w.open, said) || has(w.close, said) || has(w.lock, said) || has(w.unlock, said);
        if asks_open || !known.is_empty() && known.iter().all(|d| doors.contains(&d.kind.as_str())) {
            let asked: Vec<&Device> = if aim.kinds.is_empty() && !aim.named {
                self.within(&aim, before).filter(|d| ["contact", "lock", "gate"].contains(&d.kind.as_str())).collect()
            } else {
                known
            };
            let told: Vec<&Device> = asked.into_iter().filter(|d| is_open(d).is_some() || is_silent(d)).collect();
            return match told.as_slice() {
                [] => say(w.say.nothing_there),
                [d] => Outcome::Say(format!("{}: {}.", self.names(w, &[d]), self.state(w, d)), ids(&[d])),
                many => {
                    let locked =
                        said.iter().any(|s| [w.lock, w.unlock].iter().flat_map(|l| parts_of(l)).any(|p| s.starts_with(p.trim_end_matches('*'))));
                    let (text, open) = self.doors(w, many, locked);
                    Outcome::Say(text, open)
                }
            };
        }
        // "Where is the light on?" asks for rooms, not for lamps.
        if let (true, true, Some(noun)) = (has(w.r#where, said) && !known.is_empty(), running, aim.noun) {
            let off = has(w.off, said);
            let (heard, silent): (Vec<&Device>, Vec<&Device>) = known.iter().partition(|d| d.online && !is_silent(d));
            known = heard.into_iter().filter(|d| is_on(d) != off).collect();
            let mut text = vec![];
            if !known.is_empty() {
                text.push(format!("{}: {}.", capital(noun), self.rooms(w, &known)));
            } else if silent.is_empty() {
                text.push(if off { w.say.all_on } else { w.say.all_off }.into());
            }
            if !silent.is_empty() {
                text.push(format!("{}: {}.", self.names(w, &silent), w.say.unreachable));
            }
            return Outcome::Say(text.join(" "), ids(&[known, silent].concat()));
        }
        // "Which lights are off?", but "are all lights off?" is about those that are on. The last word may only stand for the question mark.
        let off = has(w.off, said) && said.iter().rev().skip(1).any(|s| hits(w.what, s));
        // It is no news that a socket is on, or that nobody charges the car.
        let tells = |d: &&Device| !["plug", "switch", "camera", "valve", "ev_charger"].contains(&d.kind.as_str());
        match known.as_slice() {
            [] if !aim.kinds.is_empty() => say(w.say.nothing_there),
            // "Is the iron off?" of an iron nobody knows: a list of other things would sound like a yes.
            [] if running && aim.odd.is_some() && !has(w.what, said) => say(w.say.nothing_there),
            [] if off => {
                let some: Vec<&Device> = self.within(&aim, before).filter(|d| tells(d) && (d.online && is_asleep(d) || is_dim(d))).collect();
                let (text, found) = self.which(w, &some, is_asleep, [&format!("{}: {{}}.", capital(w.say.state[1])), w.say.all_on]);
                Outcome::Say(text, found)
            }
            [] if running || aim.placed && aim.odd.is_none() => {
                // What was on when it was heard last may still be.
                let (on, lost): (Vec<&Device>, Vec<&Device>) =
                    self.within(&aim, before).filter(|d| tells(d) && (is_on(d) || is_dim(d))).partition(|d| d.online && is_on(d));
                let mut text = vec![];
                if !on.is_empty() {
                    text.push(fill(w.say.is_on, &[&self.names(w, &on)]));
                } else if lost.is_empty() {
                    text.push(w.say.all_off.into());
                }
                if !lost.is_empty() {
                    text.push(format!("{}: {}.", self.names(w, &lost), w.say.unreachable));
                }
                Outcome::Say(text.join(" "), ids(&[on, lost].concat()))
            }
            [] => Outcome::Lost,
            // "Is the vacuum at work?"
            // One with a door of its own is not asked about that here.
            [d] if status(d).is_some() && d.kind != "valve" && !doors.contains(&d.kind.as_str()) && (is_open(d).is_some() || !can_switch(d)) => {
                Outcome::Say(self.time_left(w, d), ids(&[d]))
            }
            [d] => Outcome::Say(format!("{}: {}.", self.names(w, &[d]), self.state(w, d)), ids(&[d])),
            many if many.iter().all(|d| d.kind == "battery") => {
                Outcome::Say(many.iter().map(|d| self.time_left(w, d)).collect::<Vec<_>>().join(" "), ids(many))
            }
            many if off => {
                let some = format!("{}: {{}}.", capital(w.say.state[1]));
                let (text, found) = self.which(w, many, |d| !is_on(d), [&some, w.say.all_on]);
                Outcome::Say(text, found)
            }
            many => {
                let (text, found) = self.which(w, many, is_on, [w.say.is_on, w.say.all_off]);
                Outcome::Say(text, found)
            }
        }
    }

    /// What the whole house takes now, counted as on the page for energy (web/src/lib/power.ts), or who would have to say it and does not.
    fn house(&self) -> Result<f64, Vec<&Device>> {
        let now = |d: &Device| if d.online { watts(d) } else { None };
        let sum = |kinds: &[&str]| self.devices.iter().filter(|d| kinds.contains(&d.kind.as_str())).filter_map(now).reduce(|a, b| a + b);
        let measures = |d: &Device, what: &str, unit: &str| {
            let own = d.capabilities.iter().filter(|c| !c.setting && !c.writable && channel(&c.id).0 == what);
            own.into_iter().any(|c| c.unit.as_deref().is_none_or(|u| u == unit))
        };
        let silent =
            |kinds: &[&str]| -> Vec<&Device> { self.devices.iter().filter(|d| kinds.contains(&d.kind.as_str()) && now(d).is_none()).collect() };
        let grid = sum(&["meter"]);
        // A main meter that says nothing right now is not a home without one.
        let mut mute = silent(&["meter"]);
        mute.retain(|d| measures(d, "power", "W") || measures(d, "energy", "kWh"));
        // One that is there and only counts has never told any power.
        let away = |mut l: Vec<_>| {
            l.retain(|d: &&Device| !d.online || measures(d, "power", "W"));
            Err(l)
        };
        if !mute.is_empty() {
            return away(mute);
        }
        let Some(grid) = grid else {
            let loads = self.devices.iter().filter(|d| !["solar", "battery"].contains(&d.kind.as_str())).filter_map(now);
            return loads.reduce(|a, b| a + b).ok_or(vec![]);
        };
        let rest = grid + sum(&["solar"]).unwrap_or(0.) - sum(&["battery"]).unwrap_or(0.);
        // More is sold than comes from anywhere: what makes it does not answer.
        let lost = if rest < 0. { silent(&["solar", "battery"]) } else { vec![] };
        if lost.is_empty() { Ok(rest.max(0.)) } else { away(lost) }
    }
    fn within<'b>(&'b self, aim: &'b Aim, places: &'b [String]) -> impl Iterator<Item = &'b Device> {
        let meant = |d: &Device| aim.ids.iter().any(|i| self.devices[*i].id == d.id);
        self.devices.iter().filter(move |d| !(aim.placed || aim.inside && self.is_out(d)) || self.is_there(d, places, aim.outside) || meant(d))
    }
    fn is_there(&self, d: &Device, places: &[String], outside: bool) -> bool {
        self.is_in(d, places) || outside && self.is_out(d)
    }
    fn is_out(&self, d: &Device) -> bool {
        self.open.contains(&d.id)
    }

    fn readings(&self, w: &Words, aim: &Aim, caps: &[&str], places: &[String]) -> Outcome {
        // What somebody wants is not what is; only light and sound are what they are set to.
        let set = |d: &Device, c: &Capability| c.setting || c.writable && d.adapter != "demo" && !["brightness", "volume"].contains(&c.id.as_str());
        let value = |d: &Device| {
            caps.iter().find_map(|cap| {
                if *cap == "power" {
                    return Some((cap.to_string(), vec![(cap.to_string(), watts(d)?)]));
                }
                let own = d.capabilities.iter().filter(|c| channel(&c.id).0 == *cap && !set(d, c));
                let own: Vec<_> = own.filter_map(|c| Some((c.id.clone(), d.state.get(&c.id)?.as_f64()?))).collect();
                Some((own.first()?.0.clone(), own))
            })
        };
        // Of what each device draws the sum would not be the room.
        let chosen = aim.named || !aim.kinds.is_empty() || caps == ["power"];
        let (mut found, mut away) = (Vec::<(&Device, String, Vec<(String, f64)>)>::new(), Vec::<&Device>::new());
        for d in self.within(aim, places) {
            let wanted = if aim.named || !aim.ids.is_empty() {
                aim.ids.iter().any(|i| self.devices[*i].id == d.id)
            } else {
                aim.kinds.is_empty() || aim.kinds.contains(&d.kind.as_str())
            };
            if let Some((cap, n)) = value(d).filter(|_| wanted) {
                // The air of a room, not of the fridge that stands in it, nor the water of its boiler.
                let of = channel(&cap).0;
                let air = |cap: &str| {
                    let kinds =
                        ["climate_sensor", "thermostat", "ac", "heater", "heat_pump", "motion", "contact", "smoke", "dehumidifier", "freshener"];
                    cap == "temperature" && kinds.contains(&d.kind.as_str())
                };
                if chosen || !of.ends_with("temperature") || air(of) {
                    if d.online { found.push((d, cap, n)) } else { away.push(d) }
                }
            }
        }
        if !chosen {
            // One value for a room, and a sensor knows better than a radiator.
            found.sort_by_key(|(d, ..)| d.kind != "climate_sensor");
            let mut seen = HashSet::new();
            found.retain(|(d, ..)| self.at.get(&d.id).and_then(|a| a.0.clone()).is_none_or(|room| seen.insert(room)));
        }
        if found.is_empty() && !away.is_empty() {
            return Outcome::Say(format!("{}: {}.", self.names(w, &away), w.say.unreachable), away.iter().map(|d| d.id.clone()).collect());
        }
        if found.is_empty() {
            return Outcome::Say(w.say.no_reading.into(), vec![]);
        }
        if let [(d, cap, n)] = found.as_slice()
            && cap == "power"
            && d.kind == "meter"
        {
            return Outcome::Say(fill(w.say.now, &[&plain(w, n[0].1.round())]), vec![d.id.clone()]);
        }
        let place = |d: &Device| if chosen { d.name.clone() } else { self.room_of(d).map_or(d.name.clone(), |p| p.name.clone()) };
        // The fridge and the freezer of one appliance: which is which nobody can tell from its numbers better than who asks.
        let all = |d: &Device, n: &[(String, f64)]| {
            let n = &n[..if chosen { n.len() } else { 1 }];
            let units: Vec<String> = n.iter().map(|(cap, _)| unit_of(w, d, cap)).collect();
            // One unit for all of them, if it is one.
            let same = units.iter().all(|u| *u == units[0]);
            let each = n.iter().zip(&units).map(|((_, n), u)| format!("{}{}", plain(w, *n), if same { "" } else { u }));
            format!("{}{}", each.collect::<Vec<_>>().join(" / "), if same { &units[0] } else { "" })
        };
        let list: Vec<String> = found.iter().take(8).map(|(d, _, n)| format!("{} {}", place(d), all(d, n))).collect();
        Outcome::Say(format!("{}.", list.join(", ")), found.iter().take(8).map(|(d, ..)| d.id.clone()).collect())
    }

    /// "How much water this month?", "What did the kettle use yesterday?"
    /// `then`: about another time than today.
    fn used(&self, w: &Words, said: &[String], aim: &Aim, rooms: &[String], then: bool) -> Option<Outcome> {
        let period = w.periods.iter().find(|p| has(p.0, said));
        // "How much water are we using?" has no watts, "our water heater" and the plug "Water pump" have.
        // "How much hot water did we use?" asks for the water, "how much did the hot water use" for the heater.
        let tank = |w: &Words| w.kinds.iter().find(|k| k.0 == ["boiler"]).map_or("", |k| k.1);
        let around = |s: &String| {
            [w.filler, w.spent, w.us, w.litres, w.cubic].iter().any(|l| hits(l, s))
                || w.periods.iter().any(|p| p.0.split([' ', '+']).any(|x| hits(x, s)))
        };
        let hot = find(tank(w), said)
            .filter(|at| at.len() > 1)
            .zip(said.iter().position(|s| hits(w.ask, s)))
            .is_some_and(|(at, ask)| said.get(ask + 1..at[0]).is_some_and(|between| between.iter().all(around)));
        let itself = !has(w.watts, said)
            && (hot || !aim.named)
            && aim.kinds.iter().all(|k| ["valve", "leak", "gas_leak"].contains(k) || hot && *k == "boiler");
        let ours = itself && has(w.us, said) && has(w.power, said) && !has(w.electricity, said) && (has(w.water, said) || has(w.gas, said));
        let cap = match () {
            // "How many litres" counts what has flowed, and "is the water on" does not.
            _ if period.is_none() && !ours && !(itself && has(w.litres, said)) && (!has(w.spent, said) || has(w.watts, said))
                || quantity(w, said).is_some() =>
            {
                return None;
            }
            // "How much electricity did the gas boiler use?"
            _ if has(w.electricity, said) => "energy",
            _ if has(w.water, said) || has(w.litres, said) && !has(w.gas, said) => "water",
            _ if has(w.gas, said) => "gas",
            _ if has(w.power, said) || has(w.spent, said) => "energy",
            _ => return None,
        };
        // "Last night" and "on Monday" are none of the periods, and today is no answer to them.
        // Nor are the last 24 hours; but kilowatt hours are no time.
        let unit = |s: &String| [w.power, w.electricity, w.watts].iter().any(|l| hits(l, s));
        let hours = (0..said.len()).any(|i| hits(w.hours, &said[i]) && !i.checked_sub(1).is_some_and(|k| unit(&said[k])));
        if period.is_none() && (then || hours) {
            return Some(Outcome::Say(w.say.only_periods.into(), vec![]));
        }
        // "How much did it use?" is about the last thing, "how much was used" is not, nor is "this month".
        let when = |s: &String| period.is_some_and(|p| p.0.split([' ', '+']).any(|x| hits(x, s)));
        let bare: Vec<String> = said.iter().filter(|s| !when(s)).cloned().collect();
        let recalled = aim.recalled && !points(w, &bare);
        let (_, range, ago, name) = period.or(w.periods.last())?;
        let now = chrono::Local::now().naive_local();
        let _ = self.hub.save_history();
        let day = ago.map(|n| back(now.date(), range, n));
        let r = stats::report(self.hub, range, day, now).ok()?;
        let price = |cost: f64| if cost.abs() < 0.05 { String::new() } else { format!(", {} {}", plain(w, cost), self.hub.settings().currency) };
        // A water heater has water in its name only, unless it counts that.
        let mine = |id: &String| aim.ids.iter().any(|i| self.devices[*i].id == *id);
        let hot = hot && cap == "water";
        let taps = ["valve", "leak", "gas_leak"];
        let heater = |s: &String| w.kinds.iter().any(|k| !taps.contains(&k.0[0]) && hits(k.1, s));
        let rest: Vec<String> = apart(w, said).into_iter().filter(|s| !heater(s)).collect();
        let named = cap != "energy" && !hot && ![w.water, w.gas].iter().any(|l| has(l, &rest));
        let kwh = |n: f64| format!("{} {}", plain(w, n), w.unit("kWh"));
        // Of yesterday only yesterday can tell, and of today not what has been away all day.
        let current = ago.is_none_or(|n| n == 0);
        let told = |d: &Device, caps: &[&str]| {
            d.capabilities.iter().any(|c| stats::measures(c, caps) && d.state.contains_key(&c.id) && self.hub.is_current(d, &c.id))
        };
        let then =
            |d: &Device, caps: &[&str]| current && d.online && told(d, caps) || stats::was_heard(self.hub, d, caps, range, day, now).unwrap_or(false);
        // It may have drawn nothing, too.
        let dry = |d: &Device| mine(&d.id) && !d.capabilities.iter().any(|c| stats::measures(c, &[cap])) && then(d, &["energy", "power"]);
        let draws = named
            && !has(w.litres, said)
            && !r.volumes.iter().any(|v| v.cap == cap && mine(&v.device_id))
            && (r.devices.iter().any(|e| mine(&e.device_id)) || self.devices.iter().any(dry));
        let cap = if draws { "energy" } else { cap };
        let lost = |of: Vec<&Device>| {
            let away: Vec<&Device> = of.into_iter().filter(|d| current && !d.online).collect();
            let ids = away.iter().map(|d| d.id.clone()).collect();
            Some(Outcome::Say(
                if away.is_empty() { w.say.no_reading.into() } else { format!("{}: {}.", self.names(w, &away), w.say.unreachable) },
                ids,
            ))
        };
        let say = |text: String, ids| Some(Outcome::Say(format!("{name}: {text}."), ids));
        if cap != "energy" {
            let mut of: Vec<_> = r.volumes.iter().filter(|v| v.cap == cap).collect();
            // "How much water did the washing machine use?" is not about the main tap, whatever it has counted.
            let another = !aim.named && aim.kinds.iter().any(|k| !["valve", "gas_leak"].contains(k));
            let its = |d: &Device| !another || !["valve", "gas_leak"].contains(&d.kind.as_str());
            let meant = |v: &&stats::Volume| aim.ids.iter().map(|i| &self.devices[*i]).any(|d| d.id == v.device_id && its(d));
            // "Water" itself is a tap here, and "gas" a sensor: anything else has to have a meter of its own.
            let own = |x: &String| {
                !hits(w.water, x) && !hits(w.gas, x) && !self.places.iter().any(|p| p.words.contains(x)) && said.iter().any(|y| same(x, y))
            };
            let called = || aim.ids.iter().flat_map(|i| name_words(&self.devices[*i].name)).any(|x| own(&x));
            if hot {
                let there = |d: &Device| !aim.placed || self.is_there(d, rooms, aim.outside);
                of.retain(|v| {
                    self.devices
                        .iter()
                        .any(|d| d.id == v.device_id && there(d) && (d.kind == "boiler" || words::ALL.iter().any(|w| has(tank(w), &split(&d.name)))))
                });
            } else if aim.kinds.iter().any(|k| !["valve", "gas_leak"].contains(k)) || aim.named && !recalled && (of.iter().any(meant) || called()) {
                of.retain(meant);
            } else if aim.placed {
                of.retain(|v| self.devices.iter().any(|d| d.id == v.device_id && self.is_there(d, rooms, aim.outside)));
            }
            // "Cold water": of several meters the one that is called so.
            let cold = |v: &&stats::Volume| {
                self.devices.iter().any(|d| d.id == v.device_id && name_words(&d.name).iter().any(|x| hits(w.cold, x) && own(x)))
            };
            if cap == "water" && of.iter().any(cold) {
                of.retain(cold);
            }
            let (n, cost) = of.iter().fold((0., 0.), |a, v| (a.0 + v.total, a.1 + v.cost));
            // What some of it has cost is not what all of it has.
            let free = |v: &&stats::Volume| v.total > 0. && self.devices.iter().any(|d| d.id == v.device_id && d.price.is_none());
            let cost = if of.iter().any(free) { 0. } else { cost };
            let meters = self.devices.iter().filter(|d| of.iter().any(|v| v.device_id == d.id)).collect();
            // Nothing has flown where somebody looked, and not where nobody did.
            of.retain(|v| n > 0. || self.devices.iter().any(|d| d.id == v.device_id && then(d, &[cap])));
            // Water by the glass is said in litres.
            let amount = if cap == "water" && n < 1. {
                format!("{} {}", plain(w, (n * 1000.).round()), w.unit("L"))
            } else {
                format!("{} {}", plain(w, n), w.unit("m³"))
            };
            return if of.is_empty() { lost(meters) } else { say(amount + &price(cost), vec![]) };
        }
        let mut chosen: Vec<&Device> = aim.ids.iter().map(|i| &self.devices[*i]).filter(|d| !recalled && d.kind != "meter").collect();
        if aim.placed && aim.kinds.is_empty() && !aim.named {
            chosen = self.devices.iter().filter(|d| self.is_there(d, rooms, aim.outside)).collect();
        }
        if !chosen.is_empty() && chosen.iter().all(|d| d.kind == "solar") {
            let made: f64 = r.panels.iter().filter(|e| chosen.iter().any(|d| d.id == e.device_id)).map(|e| e.kwh).sum();
            // Nothing was made, or nobody has heard of it.
            if made == 0. && (current && chosen.iter().all(|d| !d.online) || !chosen.iter().any(|d| then(d, &["energy", "power"]))) {
                return lost(chosen);
            }
            return say(kwh(made), chosen.iter().map(|d| d.id.clone()).collect());
        }
        // What a dishwasher that is not here has used is not what the whole house has.
        if chosen.is_empty() && (aim.placed || !aim.kinds.is_empty() && aim.ids.is_empty()) {
            return Some(Outcome::Say(w.say.nothing_there.into(), vec![]));
        }
        // What measures and has counted nothing has used nothing.
        let counts = |d: &Device| {
            let told = |c: &Capability| {
                !c.setting && !c.writable && ["energy", "power"].contains(&channel(&c.id).0) && (!current || d.state.contains_key(&c.id))
            };
            // What a battery takes and gives is not what it uses, nor what a meter counts.
            let uses = !current || d.online;
            uses && !["battery", "meter", "solar"].contains(&d.kind.as_str()) && d.capabilities.iter().any(told) && then(d, &["energy", "power"])
        };
        // Without a main meter the home is the sum of what measures itself.
        let metered = || {
            let main = |d: &Device| d.kind == "meter" && then(d, &["energy", "power"]);
            self.devices.iter().any(|d| if r.has_meter { main(d) } else { counts(d) })
        };
        if chosen.is_empty() && (r.total.consumption > 0. || metered()) {
            let all = kwh(r.total.consumption) + &price(r.total.cost);
            // Something was named that is not known here: nobody may take this for what it has used.
            let mode = || w.modes.iter().any(|(_, list)| has(list, said));
            let whose = (aim.odd.is_some() || mode()) && !has(w.home, said);
            return say(if whose { format!("{} {all}", w.say.whole_home) } else { all }, vec![]);
        }
        if chosen.is_empty() && r.has_meter {
            return lost(self.devices.iter().filter(|d| d.kind == "meter").collect());
        }
        let list: Vec<_> = r.devices.iter().filter_map(|e| Some((*chosen.iter().find(|d| d.id == e.device_id)?, e))).collect();
        let idle: Vec<&Device> = chosen.iter().copied().filter(|d| counts(d)).collect();
        if list.is_empty() && !idle.is_empty() {
            return say(format!("{} {}", self.names(w, &idle), kwh(0.)), idle.iter().map(|d| d.id.clone()).collect());
        }
        if list.is_empty() {
            return Some(Outcome::Say(w.say.no_reading.into(), vec![]));
        }
        let text = some_of(w, list.iter().map(|(d, e)| format!("{} {}{}", d.name, kwh(e.kwh), price(e.cost))).collect());
        say(text, list.iter().map(|(d, _)| d.id.clone()).collect())
    }

    async fn weather(&self, w: &Words, hub: &Hub, ahead: Option<usize>) -> String {
        let Some(ahead) = ahead else { return w.say.only_tomorrow.into() };
        let degrees = |n: f64| format!("{}°", plain(w, n));
        let told =
            |of: &dyn Fn(&Device) -> bool| self.devices.iter().filter(|d| d.online && of(d)).find_map(|d| d.state.get("temperature")?.as_f64());
        // Or a thermometer that hangs outside. A virtual one makes its numbers up: the forecast knows better, unless somebody plays with it.
        let plays = |d: &Device| d.state.get("condition").and_then(Value::as_str).is_some_and(|c| c != "auto");
        let of = |demo: bool| {
            let mine = move |d: &Device| (d.adapter == "demo") == demo;
            told(&|d| mine(d) && d.kind == "weather").or_else(|| told(&|d| mine(d) && d.kind == "climate_sensor" && self.is_out(d)))
        };
        let station = told(&|d| d.adapter == "demo" && d.kind == "weather" && plays(d)).or_else(|| of(false));
        // Yesterday and before come first: the forecast begins two weeks ago.
        let sky = tokio::time::timeout(Duration::from_secs(8), weather::forecast(hub)).await.ok().and_then(Result::ok).unwrap_or_default();
        let day = day_of(&sky["daily"]["time"], crate::hub::now_ms() / 1000);
        let today = |k: &str| sky["daily"][k].get(day? + ahead).and_then(Value::as_f64);
        let now = station.or(sky["current"]["temperature_2m"].as_f64()).or_else(|| of(true));
        match (now, today("temperature_2m_min"), today("temperature_2m_max"), today("precipitation_sum")) {
            (_, Some(min), Some(max), Some(rain)) if ahead > 0 => {
                fill(w.say.forecast_tomorrow, &[&degrees(min.round()), &degrees(max.round()), &plain(w, rain)])
            }
            _ if ahead > 0 => w.say.no_reading.into(),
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
        for name in of.iter().map(|d| self.room_of(d).map_or(if self.is_out(d) { w.say.outside.into() } else { d.name.clone() }, |p| p.name.clone()))
        {
            if !list.contains(&name) {
                list.push(name);
            }
        }
        some_of(w, list)
    }

    /// "The washing machine: 1 h 20 min left, until 15:20."
    fn time_left(&self, w: &Words, d: &Device) -> String {
        let name = self.names(w, &[d]);
        if !d.online {
            return format!("{name}: {}.", w.say.unreachable);
        }
        if d.kind == "battery" {
            return format!("{name}: {}.", self.state(w, d));
        }
        let minutes = d.state.get("remaining").and_then(Value::as_f64).map(|n| n.round() as i64).filter(|n| (1..525_600).contains(n));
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
        if is_silent(d) {
            return w.say.unreachable.into();
        }
        let mut out: Vec<String> = vec![];
        let way = status(d).filter(|_| d.kind == "battery").and_then(|s| ["charg", "discharg"].iter().position(|way| s.starts_with(way)));
        out.extend(way.map(|i| w.say.charges[i].into()));
        if d.each("lock").any(Value::is_boolean) {
            out.push(if d.has("lock", false) { unlocked } else { locked }.into());
            // Unlocked is not open yet.
            if d.each("contact").any(Value::is_boolean) {
                out.push(if d.has("contact", true) { open } else { shut }.into());
            }
        } else if let Some(o) = is_open(d) {
            out.push(if o { open } else { shut }.into());
        } else if can_switch(d) {
            out.push(if is_on(d) { on } else { off }.into());
        }
        for cap in ["temperature", "water_temperature", "humidity", "soc", "power", "brightness"] {
            let n = if cap == "power" { watts(d) } else { d.state.get(cap).and_then(Value::as_f64) };
            if let Some(n) = n.filter(|_| cap != "brightness" || is_on(d)) {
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
    match (d.each("on").next(), d.each("mode").next().and_then(Value::as_str)) {
        (Some(_), _) => d.has("on", true),
        (_, Some(mode)) => mode != "off",
        // A dimmer that only tells how bright it is.
        _ if d.kind == "light" => d.each("brightness").any(|n| n.as_f64() > Some(0.)),
        // A song that was paused is not switched off.
        _ => status(d).is_some_and(|s| is_busy(d) || s == "paused" && ["media", "tv"].contains(&d.kind.as_str())),
    }
}
/// A washing machine that is switched on need not be washing.
fn is_busy(d: &Device) -> bool {
    const BUSY: [&str; 13] = ["run", "work", "clean", "play", "heat", "brew", "wash", "dry", "mow", "rins", "spin", "return", "in_use"];
    match status(d) {
        // A robot that charges has a rest.
        Some(s) => BUSY.iter().any(|w| s.starts_with(w)) || d.kind == "ev_charger" && s.starts_with("charg"),
        None => {
            let more = |cap: &str, than: f64| d.state.get(cap).and_then(Value::as_f64).is_some_and(|n| n > than);
            more("power", 10.) || d.has("on", true) && more("remaining", 0.)
        }
    }
}
fn can_switch(d: &Device) -> bool {
    d.capabilities.iter().any(|c| !c.setting && (c.id == "mode" || channel(&c.id).0 == "on"))
}
/// It can be switched, and is off.
fn is_asleep(d: &Device) -> bool {
    !is_on(d) && (d.each("on").next().is_some() || d.each("mode").next().is_some())
}
fn is_open(d: &Device) -> Option<bool> {
    let s = &d.state;
    if is_tap(d) {
        return d.each("on").any(Value::is_boolean).then(|| d.has("on", true));
    }
    // Two doors of one device are open while one of them is, and one that is shut but not locked is not shut for the night.
    let told = |cap: &str, open: bool| d.each(cap).any(Value::is_boolean).then(|| d.has(cap, open));
    let door = [told("contact", true), told("lock", false)].into_iter().flatten().reduce(|a, b| a || b);
    if door == Some(true) || !["cover", "gate"].contains(&d.kind.as_str()) {
        return door;
    }
    // “Node status: alive” is none of a gate.
    fn place(v: Option<&Value>) -> Option<&str> {
        v.and_then(Value::as_str).filter(|s| ["open", "closed", "opening", "closing", "stopped"].contains(s))
    }
    let its = |c: &&Capability| channel(&c.id).0 != "status" || c.options.iter().any(|o| o == "closed") || place(s.get(&c.id)).is_some();
    let all = || d.capabilities.iter().filter(|c| !c.setting).filter(its);
    let of = |cap: &str| all().filter(|c| channel(&c.id).0 == cap).map(|c| channel(&c.id).1).collect::<HashSet<_>>();
    let (ats, statuses) = (of("position"), of("status"));
    let drives: HashSet<&str> = ats.union(&statuses).copied().collect();
    // What only one of two drives tells does not say by its number which of them it is.
    let read = |cap: &str, by: &HashSet<&str>, n: &str| s.get(&format!("{cap}{n}")).filter(|_| by.len() == drives.len());
    let open = |n: &&str| {
        let (at, status) = (read("position", &ats, n).and_then(Value::as_f64), place(read("status", &statuses, n)));
        at.map(|p| p > 0. || matches!(status, Some("opening" | "closing"))).or(status.map(|s| s != "closed"))
    };
    let told: Vec<_> = drives.iter().map(open).collect();
    if told.contains(&Some(true)) { Some(true) } else { door.or((!told.is_empty() && !told.contains(&None)).then_some(false)) }
}

/// A lamp nobody knows about: it may be on.
fn is_dim(d: &Device) -> bool {
    d.kind == "light" && is_silent(d)
}

/// It is not there, or does not say what it is there for: a detector that has not said anything yet is not a quiet one, and a
/// jammed lock not a locked one.
fn is_silent(d: &Device) -> bool {
    let has = |cap: &str| d.capabilities.iter().any(|c| c.id == cap && !c.setting);
    let missing = |cap: &str| d.capabilities.iter().any(|c| !c.setting && channel(&c.id).0 == cap && !d.state.contains_key(&c.id));
    let mute = match d.kind.as_str() {
        // One of two probes that is wet is enough.
        k if DANGERS.contains(&k) => {
            !DANGERS.iter().any(|cap| d.each(cap).any(Value::is_boolean)) || missing(k) && !DANGERS.iter().any(|cap| d.has(cap, true))
        }
        k @ ("contact" | "lock") => (has("contact") || has("lock")) && is_open(d).is_none() || missing(k) && is_open(d) != Some(true),
        "light" | "plug" | "switch" => missing("on") && !is_on(d),
        "motion" => {
            let (moves, stays) = (d.has("motion", true) || d.has("occupancy", true), |cap: &str| d.each(cap).any(Value::is_boolean));
            !moves && (missing("motion") && !stays("occupancy") || missing("occupancy") && !stays("motion"))
        }
        "gate" | "cover" => (has("position") || has("status") || has("contact")) && is_open(d).is_none(),
        _ => false,
    };
    !d.online || mute
}

// ── From the wish to the order ────────────────────────────────────────────────

/// 21 and 21.0 are the same.
fn equal(a: Option<&Value>, b: &Value) -> bool {
    a == Some(b) || a.and_then(Value::as_f64).is_some_and(|n| b.as_f64() == Some(n))
}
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
    /// It is about the water, and not about the air.
    water: bool,
    /// The word for it is the one for heating.
    heating: bool,
    /// "A little"
    little: bool,
    /// "Half" and "the minimum", not a number.
    half: bool,
    least: bool,
}

/// Their limits depend on the mode they are in.
fn by_mode(d: &Device) -> bool {
    ["ac", "heat_pump", "thermostat"].contains(&d.kind.as_str())
}

/// The target of the hot water: it is called so, or no room could be that warm.
fn heats_water(c: &Capability) -> bool {
    let called = c.name.as_deref().is_some_and(|n| split(n).iter().any(|s| words::ALL.iter().any(|w| hits(w.water, s))));
    called || c.max.is_some_and(|max| max > 40.)
}

/// A tap in the pipe of the gas or of a radiator is a switch for the hub, so that nobody takes it for the water.
fn is_tap(d: &Device) -> bool {
    let valve = |s: &String| words::ALL.iter().any(|w| !hits(w.water, s) && w.kinds.iter().any(|k| k.0 == ["valve"] && hits(k.1, s)));
    d.kind == "valve" || DISGUISE.contains(&d.kind.as_str()) && name_words(&d.name).iter().any(valve)
}

fn writable<'d>(d: &'d Device, id: &str) -> Option<&'d Capability> {
    d.capabilities.iter().find(|c| c.id == id && c.writable && !c.setting)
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
        // What runs already goes on as it does.
        let now = d.state.get("mode").and_then(Value::as_str).filter(|m| *m != "off" && c.options.iter().any(|o| o == m));
        let wanted = if on { now.or(first).or(c.options.iter().map(String::as_str).find(|o| *o != "off"))? } else { "off" };
        to("mode", json!(wanted))
    };
    // Up and down belong to what moves; "open" for the tap means that water runs.
    let end =
        |open: bool| writable(d, "position").and_then(|c| to("position", number(if open { c.max.unwrap_or(100.) } else { c.min.unwrap_or(0.) })));
    // The first of several switches may be gone.
    let switch = |on: bool| d.switches().next().map(|c| Order { id: d.id.clone(), cap: c.id.clone(), value: json!(on) });
    let tap = |open: bool| switch(open).filter(|_| is_tap(d));
    match act {
        On => switch(true).or_else(|| mode(true)).or_else(|| press(&["start", "play"])),
        Off => switch(false).or_else(|| mode(false)).or_else(|| press(&["stop", "dock", "pause"])),
        // Some locks can pull the latch too; without that an unlocked door stays shut.
        Open => tap(true).or_else(|| press(&["open"])).or_else(|| to("lock", json!(false))).or_else(|| end(true)),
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

/// With all the channels of what is switched on or off.
fn whole(d: &Device, act: Act) -> Vec<Order> {
    match order(d, act) {
        Some(o) if channel(&o.cap).0 == "on" => d.switches().map(|c| Order { cap: c.id.clone(), ..o.clone() }).collect(),
        o => o.into_iter().collect(),
    }
}

impl Wish {
    /// What sets the temperature that is meant: of the water, or of the rooms.
    fn degrees<'d>(&self, d: &'d Device) -> Option<&'d Capability> {
        if let Some(upper) = self.upper(d) {
            return Some(upper);
        }
        let mut all = d.capabilities.iter().filter(|c| c.writable && !c.setting && channel(&c.id).0 == "target_temperature");
        if self.water && d.kind != "boiler" {
            return all.find(|c| heats_water(c));
        }
        // "All heating to 22 degrees" is about the rooms, and the tank of a heat pump would only get cold.
        let room = |c: &&Capability| !heats_water(c) || self.number.is_some_and(|n| n > 35.);
        all.find(|c| if d.kind == "heat_pump" { room(c) } else { c.id == "target_temperature" })
    }

    /// Between two limits the upper one is that of the cooling.
    fn upper<'d>(&self, d: &'d Device) -> Option<&'d Capability> {
        let both = self.mode == Some("cool") && d.state.get("mode").is_some_and(|m| m == "heat_cool");
        writable(d, "target_cool").filter(|_| both)
    }

    fn orders(&self, d: &Device) -> Vec<Order> {
        let drives = |c: &&Capability| matches!(channel(&c.id).0, "action" | "position") && c.writable && !c.setting;
        let numbers: BTreeSet<&str> = d.capabilities.iter().filter(drives).map(|c| channel(&c.id).1).collect();
        if !["cover", "gate"].contains(&d.kind.as_str()) || numbers.len() < 2 {
            return self.orders_of_one(d);
        }
        // Each of two drives as if it were alone.
        let alone = |n: &str| {
            let mut one = Device { state: Map::new(), ..d.clone() };
            one.capabilities.retain(|c| channel(&c.id).1 == n);
            one.capabilities.iter_mut().for_each(|c| c.id = channel(&c.id).0.to_string());
            one.state.extend(d.state.iter().filter(|(k, _)| channel(k).1 == n).map(|(k, v)| (channel(k).0.to_string(), v.clone())));
            one
        };
        numbers.into_iter().flat_map(|n| self.orders_of_one(&alone(n)).into_iter().map(move |o| Order { cap: o.cap + n, ..o })).collect()
    }
    fn orders_of_one(&self, d: &Device) -> Vec<Order> {
        let to = |cap: &str, value: Value| Order { id: d.id.clone(), cap: cap.into(), value };
        // "Turn the sound off" leaves the television on.
        if let (Some(Of::Volume), Act::On | Act::Off) = (self.of, self.act) {
            let off = self.act == Act::Off;
            let least = writable(d, "volume").filter(|_| off).map(|c| to("volume", number(c.min.unwrap_or(0.))));
            return writable(d, "mute").map(|_| to("mute", json!(off))).or(least).into_iter().collect();
        }
        // Whatever only heats has no mode for it, and the water of a heat pump has a target of its own.
        let has_mode = || writable(d, "mode").is_some_and(|c| c.options.iter().any(|o| o == "heat"));
        // "Heat the bedroom" without saying how warm switches it on.
        let plainly = || matches!(self.act, Act::On | Act::Start) && !has_mode() && (d.kind == "boiler" || CLIMATE.contains(&d.kind.as_str()));
        let heats = self.mode == Some("heat")
            && d.kind != "ac"
            && if self.number.is_some() { self.water && d.kind != "boiler" || !has_mode() } else { plainly() };
        let limit = self.act == Act::Set && self.number.is_some() && self.upper(d).is_some();
        if let Some(mode) = self.mode.filter(|_| !heats && !limit && [Act::On, Act::Set, Act::Start].contains(&self.act)) {
            let Some(_) = writable(d, "mode").filter(|c| c.options.iter().any(|o| o == mode)) else { return vec![] };
            // "Heat to 23 degrees"
            let some = d.capabilities.iter().any(|c| c.writable && !c.setting && channel(&c.id).0 == "target_temperature");
            let degrees = match self.number.filter(|_| some || by_mode(d) && !self.percent) {
                // Not the water instead of the rooms.
                Some(n) if some => match self.degrees(d) {
                    Some(c) => Some(to(&c.id, number(n))),
                    None => return vec![],
                },
                n => n.map(|n| to("target_temperature", number(n))),
            };
            // Some have a switch beside the mode, and keep the mode while they are off.
            let on = d.switches().next().filter(|_| !is_on(d)).map(|c| to(&c.id, json!(true)));
            return on.into_iter().chain([to("mode", json!(mode))]).chain(degrees).collect();
        }
        // "Blue at 0 %" is dark.
        if let (Some(color), Act::On | Act::Set | Act::Start) = (self.color.filter(|_| self.number != Some(0.)), self.act) {
            let on = order(d, Act::On).filter(|_| !is_on(d));
            // "Blue at 40 percent"
            let bright = Wish { act: Act::Set, of: Some(Of::Brightness), color: None, ..*self };
            let bright = if self.percent { bright.orders(d) } else { vec![] }.into_iter().filter(|o| o.cap == "brightness");
            return writable(d, "color").map(|_| on.into_iter().chain([to("color", json!(color))]).chain(bright).collect()).unwrap_or_default();
        }
        // "Open the blinds halfway", or "a little" more than they are.
        let c = writable(d, "position");
        let (min, max) = c.map_or((0., 100.), |c| (c.min.unwrap_or(0.), c.max.unwrap_or(100.)));
        let now = d.state.get("position").and_then(Value::as_f64).map(|p| (p - min) / (max - min) * 100.);
        let closing = self.act == Act::Close;
        let little = || now.filter(|_| self.little).map(|p| (if closing { 100. - p } else { p }) + 20.);
        if let (Act::Open | Act::Close, Some(n), Some(_)) = (self.act, self.number.or_else(little), c) {
            let open = if closing { 100. - n } else { n };
            return vec![to("position", number((min + (max - min) * open / 100.).clamp(min, max)))];
        }
        // What can only be opened and closed is not opened all the way instead.
        if matches!(self.act, Act::Open | Act::Close) && (self.little || self.number.is_some_and(|n| n == 0. || self.percent && n < 100.)) {
            return vec![];
        }
        // "Turn on the heating" does not mean that it goes on cooling.
        let chills = |v: Option<&Value>| v.and_then(Value::as_str).is_some_and(|m| ["cool", "dry", "fan", "fan_only"].contains(&m));
        // One that chooses by itself has chosen to cool.
        let chose = d.state.get("status").is_some_and(|s| s == "cooling");
        // Now, or as soon as it is switched on.
        let cools = chose || chills(d.state.get("mode")) || order(d, Act::On).is_some_and(|o| o.cap == "mode" && chills(Some(&o.value)));
        let warmer = matches!(self.act, Act::On | Act::Start) || self.act == Act::Set && self.number.is_some() && !self.water;
        // And one that may do either on its own would only perhaps heat.
        let offers = |mode: &str| writable(d, "mode").is_some_and(|c| c.options.iter().any(|o| o == mode));
        let either = |v: Option<&Value>| v.and_then(Value::as_str).is_some_and(|m| ["auto", "heat_cool"].contains(&m));
        let begins = matches!(self.act, Act::On | Act::Start) || self.act == Act::Set && !is_on(d);
        let perhaps = begins
            && offers("heat")
            && offers("cool")
            && d.state.get("status").is_none_or(|s| s != "heating")
            && (either(d.state.get("mode")) || order(d, Act::On).is_some_and(|o| o.cap == "mode" && either(Some(&o.value))));
        if self.heating && (cools || perhaps) && warmer {
            let on = d.switches().next().filter(|_| !is_on(d)).map(|c| to(&c.id, json!(true)));
            let warm = writable(d, "mode").and_then(|c| ["heat", "auto"].into_iter().find(|m| c.options.iter().any(|o| o == m)));
            let degrees = self.number.filter(|_| !self.percent).and_then(|n| Some(to(&self.degrees(d)?.id, number(n))));
            return warm.map(|m| on.into_iter().chain([to("mode", json!(m))]).chain(degrees).collect()).unwrap_or_default();
        }
        if !matches!(self.act, Act::Set | Act::More | Act::Less) {
            return whole(d, self.act);
        }
        // Warm light is a colour, not a temperature.
        if d.kind == "light" && self.of == Some(Of::Warmth) {
            let Some(c) = writable(d, "color_temp").filter(|_| self.act != Act::Set) else { return vec![] };
            let (min, max) = (c.min.unwrap_or(2200.), c.max.unwrap_or(6500.));
            let now = d.state.get("color_temp").and_then(Value::as_f64).unwrap_or((min + max) / 2.);
            let step = (max - min) / 5. * if self.act == Act::More { -1. } else { 1. };
            return vec![to("color_temp", number((now + step).clamp(min, max).round()))];
        }
        let of = self.of.or(heats.then_some(Of::Warmth));
        let wanted: &[&str] = match of {
            Some(Of::Brightness) => &["brightness"],
            Some(Of::Volume) => &["volume"],
            Some(Of::Humidity) => &["target_humidity"],
            Some(Of::Warmth) => &["target_temperature"],
            None => &["brightness", "position", "volume", "target_temperature", "target_humidity"],
        };
        let found = match of {
            Some(Of::Warmth) => self.degrees(d),
            _ => wanted.iter().find_map(|id| if *id == "target_temperature" { self.degrees(d) } else { writable(d, id) }),
        };
        let Some(c) = found else {
            // "На кухне темно", and the lamp there can only be on or off.
            let still = |o: &Order| d.state.get(&o.cap) != Some(&o.value);
            return if self.dark { whole(d, Act::On).into_iter().filter(still).collect() } else { vec![] };
        };
        let (min, max) = (c.min.unwrap_or(0.), c.max.unwrap_or(100.));
        let now = d.state.get(&c.id).and_then(Value::as_f64);
        let warmth = ["target_temperature", "target_cool"].contains(&channel(&c.id).0);
        let step = match c.id.as_str() {
            _ if warmth => 1.,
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
            (Act::More, _) if asleep && (d.kind == "ac" || cools) => return vec![],
            // One degree less than nobody knows what is no temperature.
            _ if now.is_none() && warmth => return vec![],
            (act, by) => {
                let now = now.unwrap_or((min + max) / 2.);
                // "By half" is half of what it is now.
                let by = if self.half { now / 2. } else { by.unwrap_or(step) };
                now + if act == Act::More { by } else { -by }
            }
        };
        let explicit = self.act == Act::Set || !self.relative;
        // 50 % of something that is not counted in percent.
        let n = if self.percent && explicit && c.unit.as_deref() != Some("%") { min + (max - min) * n / 100. } else { n };
        // What was asked for exactly is not bent: the hub says what the limits are.
        let n = if explicit && !(self.percent && n <= 0.) { n } else { n.clamp(min, max) };
        // The least a lamp can do is still light, though some count from nothing.
        let n = if c.id == "brightness" && self.least && n <= 0. { c.step.unwrap_or(1.) } else { n };
        if c.id == "brightness" && n <= 0. {
            return whole(d, Act::Off);
        }
        let mut out = vec![];
        if asleep && c.id != "position" && (explicit || self.act == Act::More) {
            out.extend(switched);
        }
        let round = number(n);
        // 80 °F are no round number of degrees, and more than that is refused.
        let beyond = !explicit && round.as_f64().is_some_and(|n| n < min || n > max);
        out.push(to(&c.id, if beyond { json!(n) } else { round }));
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
            Act::On | Act::Off if self.of == Some(Of::Volume) => s.change,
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
                [one] if self.color.is_none() => return fill(s.set, &[one, whom]),
                [] if orders.iter().all(|o| o.value == false || o.value == "off") => s.off,
                [] if self.color.is_some() => s.change,
                [] => s.on,
                _ => s.change,
            },
        };
        fill(template, &[whom])
    }
}

/// "How much is it using?" is about the thing of a moment ago, "this house" is not.
fn points(w: &Words, said: &[String]) -> bool {
    said.iter().enumerate().any(|(i, s)| hits(w.it, s) && !(hits(w.this, s) && said.get(i + 1).is_some_and(|s| hits(w.home, s))))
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
    /// How much, or which colour.
    fn is_value(&self, word: &str) -> bool {
        number_of(word).is_some() || [self.half, self.full, self.least].into_iter().chain(self.colors.iter().map(|c| c.1)).any(|l| hits(l, word))
    }
    fn unit<'a>(&self, unit: &'a str) -> &'a str {
        self.units.iter().find(|u| u.0 == unit).map_or(unit, |u| u.1)
    }
    /// Is it a word that an order begins with, as in "open the door"?
    fn begins_an_order(&self, word: &str, said: &[String]) -> bool {
        let verbs = [self.on, self.off, self.open, self.close, self.lock, self.unlock, self.start, self.stop, self.pause, self.dock, self.set];
        let ways = [self.more, self.less, self.brighter, self.dimmer, self.warmer, self.cooler, self.louder, self.quieter];
        // "Water the plants?" and "Lock the door?" are orders, "Water off?" and "Lock open?" are not.
        let thing = self.kinds.iter().any(|k| parts_of(k.1).any(|p| hits(p, word)));
        let rest: Vec<String> = said.iter().filter(|s| *s != word).cloned().collect();
        let fits = |entry: &str| if entry.contains('+') { has(entry, said) } else { act(self, &rest).is_none() };
        let begins = |entry: &str| entry.split('+').next().is_some_and(|p| hits(p, word)) && (!thing || fits(entry));
        verbs.iter().chain(&ways).any(|list| list.split(' ').any(begins))
    }
    /// Makes a question of what is only one by its mark, and no "what", which would ask about the whole house.
    fn asks(&self) -> Option<String> {
        self.ask.split(' ').find(|s| !hits(self.what, s)).map(String::from)
    }
    /// Does this word mean anything here?
    fn knows(&self, word: &str) -> bool {
        let w = self;
        if word.starts_with('_') {
            return true;
        }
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
            w.up,
            w.down,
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
            w.air,
            w.power,
            w.water,
            w.gas,
            w.piped,
            w.electricity,
            w.spent,
            w.hours,
            w.percent,
            w.degrees,
            w.to,
            w.half,
            w.full,
            w.least,
            w.all,
            w.here,
            w.home,
            w.outside,
            w.inside,
            w.it,
            w.them,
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
