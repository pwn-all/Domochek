//! Turns the stream of readings into 30-minute history and hourly energy.

use crate::{
    db::Db,
    model::{Capability, Device},
    settings::Tariff,
};
use anyhow::Result;
use chrono::{Local, TimeZone};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    ops::RangeBounds,
    sync::Mutex,
};

pub const BUCKET: i64 = 1800;
/// Power readings further apart than this are a gap, not a plateau.
const MAX_GAP_MS: i64 = 10 * 60_000;

type Key = (String, String);

#[derive(Clone, Copy)]
struct Bucket {
    n: i64,
    sum: f64,
    min: f64,
    max: f64,
}

#[derive(Default)]
struct Pending {
    samples: HashMap<(Key, i64), Bucket>,
    energy: HashMap<(Key, i64), (f64, f64)>,
    /// Last value of every cumulative counter and when it was read (unix ms).
    counters: HashMap<Key, (f64, i64)>,
    unsaved_counters: HashSet<Key>,
    /// What those that say zero now have told before.
    zeroed: HashMap<Key, (f64, i64)>,
    /// Last power of every channel and when it was read.
    power: HashMap<Key, (i64, f64)>,
    /// What has told a number since the hub started. What is only remembered from before proves nothing.
    heard: HashMap<Key, i64>,
    /// Earlier prices, each with the moment it ended (unix ms): of electricity, or of the water or gas meter that is named.
    tariffs: Vec<Ended>,
}

/// 0.1.0 knew only those of electricity and wrote no meter down.
#[derive(Serialize, Deserialize)]
struct Ended(i64, Tariff, #[serde(default)] Option<String>);

/// Nothing is spread over more than this.
const YEAR_MS: i64 = 366 * 86_400_000;

/// "energy_export_2" → ("energy_export", "_2"): devices with several channels number them from 2.
pub fn channel(id: &str) -> (&str, &str) {
    let base = id.trim_end_matches(|c: char| c.is_ascii_digit());
    match base.strip_suffix('_') {
        Some(b) if base.len() < id.len() => (b, &id[b.len()..]),
        _ => (id, ""),
    }
}

/// Start of the local hour in unix seconds. Not every zone is a whole number of hours away from UTC.
pub fn hour_start(t: i64) -> i64 {
    let offset = Local.timestamp_opt(t, 0).unwrap().offset().local_minus_utc() as i64;
    t - (t + offset).rem_euclid(3600)
}
/// A bucket of samples belongs to one hour, or to two where the clocks are a quarter of an hour off.
pub fn hours_of(t: i64) -> [i64; 2] {
    [t, t + BUCKET - 1].map(hour_start)
}

#[derive(Default)]
pub struct Recorder(Mutex<Pending>);

/// Sums are in kWh. What a sensor tells in another unit is shown, but not added to them.
pub fn in_kwh(c: &Capability) -> bool {
    c.unit.as_deref().is_none_or(|u| u == "kWh")
}

/// Water and gas are in m³. Gas in kWh is shown, but nobody knows how many m³ it is.
pub fn in_cubic(c: &Capability) -> bool {
    !c.setting && !c.writable && c.unit.as_deref().is_none_or(|u| u == "m³")
}

/// Words for the direction, which the id tells already.
const WAYS: [&str; 18] = [
    "export",
    "exported",
    "returned",
    "отдача",
    "отдано",
    "экспорт",
    "import",
    "imported",
    "consumed",
    "consumption",
    "delivered",
    "used",
    "usage",
    "импорт",
    "потребление",
    "потреблено",
    "расход",
    "израсходовано",
];
fn undirected(c: &Capability) -> Capability {
    let way = |w: &&str| !WAYS.contains(&w.to_lowercase().as_str());
    Capability { name: c.name.as_deref().map(|n| n.split_whitespace().filter(way).collect::<Vec<_>>().join(" ")), ..c.clone() }
}

/// The words of a name without the quantity: an outlet that tells its power is in a total of energy as well.
fn thing(c: &Capability) -> Vec<String> {
    let name = c.name.as_deref().unwrap_or_default().to_lowercase();
    let quantity = |w: &str| ["", "energy", "power"].contains(&w) || w.starts_with("энерг") || w.starts_with("мощност");
    name.split(|c: char| !c.is_alphanumeric()).filter(|w| !quantity(w)).map(String::from).collect()
}

/// Whether the names say that one counts the other in, as “Total energy” does with “Outlet 1 energy”, “Energy today” and “Phase A
/// total energy”. “Total energy 2” is another one like it.
/// shortcut: a total under any other name is one more channel and counts twice, let the owner choose if that is ever missed
pub fn includes(total: &Capability, part: &Capability) -> bool {
    let sums = |w: &String| ["total", "всего", "общ", "суммар"].iter().any(|s| w.starts_with(s));
    let (all, one) = (thing(total), thing(part));
    let further = |w: &String| !all.contains(w) && w.parse::<u32>().is_err();
    all.iter().any(sums) && all.iter().all(|w| sums(w) || one.contains(w)) && (!one.iter().any(sums) || one.iter().any(further))
}

/// The channel of a reading of power and which way it flows: `power_export_2` leaves the house. The export that an inverter tells is no use of its own.
pub fn flow<'a>(kind: &str, cap: &'a str) -> Option<(&'a str, f64)> {
    match channel(cap).0 {
        "power" => Some((&cap[5..], 1.)),
        "power_export" if ["meter", "battery"].contains(&kind) => Some((&cap[5..], -1.)),
        _ => None,
    }
}

/// Whether a total of the same direction counts this reading of power in.
pub fn in_total(total: &Capability, part: &Capability) -> bool {
    channel(&total.id).0 == channel(&part.id).0 && includes(total, part)
}

/// Whether one of these readings, which count what is sold below zero, has this one in it already: the total has its outlets, and
/// whatever can go below zero has what is sold.
pub fn is_inside(cap: &Capability, all: &[(&Capability, f64)]) -> bool {
    let sold = |c: &Capability| channel(&c.id).0 == "power_export";
    all.iter().any(|(c, w)| in_total(c, cap) || sold(cap) && !sold(c) && *w < 0.0)
}

/// What a device draws now, over all its channels. What flows through an outlet is in the total already.
pub fn watts(d: &Device) -> Option<f64> {
    let watts = |c: &Capability| !c.setting && !c.writable && c.unit.as_deref().is_none_or(|u| u == "W");
    let all = d.capabilities.iter().filter(|c| watts(c)).filter_map(|c| Some((c, d.state.get(&c.id)?.as_f64()? * flow(&d.kind, &c.id)?.1)));
    let all: Vec<_> = all.collect();
    let own = all.iter().filter(|(c, _)| !is_inside(c, &all));
    let sum = own.map(|(_, w)| *w).reduce(|a, b| a + b);
    // That nothing is sold does not tell what is bought, if the reading for that is missing.
    let takes = |c: &Capability| channel(&c.id).0 == "power";
    let counts = |c: &Capability| channel(&c.id).0 == "energy" && !c.setting && !c.writable;
    let half = d.capabilities.iter().any(|c| watts(c) && takes(c) || counts(c)) && !all.iter().any(|(c, _)| takes(c));
    sum.filter(|w| !half || *w < 0.0)
}

/// Positive and negative power go to different counters where both directions make sense.
fn power_counter(kind: &str, watts: f64) -> Option<&'static str> {
    match kind {
        "meter" | "battery" if watts < 0.0 => Some("energy_export"),
        _ if watts > 0.0 => Some("energy"),
        _ => None,
    }
}

impl Recorder {
    /// Loads the last seen counter values, so energy used while the hub was off is not lost.
    pub fn load(&self, db: &Db) -> Result<()> {
        let mut p = self.0.lock().unwrap();
        p.tariffs = db.get("tariffs")?.unwrap_or_default();
        let c = db.lock();
        let mut q = c.prepare("SELECT device_id, cap, value, t FROM counters")?;
        let rows = q.query_map([], |r| Ok(((r.get(0)?, r.get(1)?), (r.get(2)?, r.get(3)?))))?;
        p.counters = rows.collect::<rusqlite::Result<_>>()?;
        Ok(())
    }

    /// The owner has changed the prices. What a meter says next was partly used while the old ones held.
    pub fn tariff_ended(&self, db: &Db, old: &Tariff, meter: Option<&str>, now_ms: i64) -> Result<()> {
        let mut p = self.0.lock().unwrap();
        p.tariffs.retain(|Ended(ended, ..)| (now_ms - YEAR_MS..=now_ms).contains(ended));
        p.tariffs.push(Ended(now_ms, old.clone(), meter.map(String::from)));
        db.set("tariffs", &p.tariffs)
    }

    /// `averaged` readings come from the once-a-minute sampler, which makes the mean time-weighted;
    /// the readings in between only widen min and max.
    pub fn number(&self, device: &str, cap: &str, v: f64, now_ms: i64, averaged: bool) {
        let t = (now_ms / 1000).div_euclid(BUCKET) * BUCKET;
        let mut p = self.0.lock().unwrap();
        if averaged && !p.heard.contains_key(&(device.into(), cap.into())) {
            return;
        }
        let b = p.samples.entry(((device.into(), cap.into()), t)).or_insert(Bucket { n: 0, sum: 0.0, min: v, max: v });
        (b.min, b.max) = (b.min.min(v), b.max.max(v));
        if averaged {
            b.n += 1;
            b.sum += v;
        }
    }

    /// A cumulative counter was read: kWh, or m³ of water and gas, which share the table. What it gained is spread over the time since the last reading.
    pub fn counter(&self, device: &str, cap: &str, kwh: f64, now_ms: i64, tariff: &Tariff) {
        // An error of the sensor. As a starting point it would add the whole life of the meter to the next hour.
        if kwh < 0.0 {
            return;
        }
        let key = (device.to_string(), cap.to_string());
        let mut p = self.0.lock().unwrap();
        // From a clock that was days ahead: nobody knows when that was.
        let last = p.counters.get(&key).copied().filter(|(_, t)| t - now_ms < 86_400_000);
        if last.is_none() {
            p.zeroed.remove(&key);
        }
        // Slightly less than before is rounding or a late message, not a reset: keep the higher value.
        if last.is_some_and(|(v, _)| kwh < v && kwh >= v * 0.99) {
            return;
        }
        // Read before the reading before it: the clock has started a little in the past. It counts once the time has come round.
        if last.is_some_and(|(_, t)| t > now_ms) {
            return;
        }
        p.counters.insert(key.clone(), (kwh, now_ms));
        p.unsaved_counters.insert(key.clone());
        let Some((v, since)) = last else { return };
        // It is remembered for as long as the zeros go on.
        let before = if kwh == 0.0 { None } else { p.zeroed.remove(&key).filter(|(b, _)| kwh >= b * 0.99) };
        if kwh == 0.0 && v >= 1.0 {
            p.zeroed.insert(key, (v, since));
        }
        let since = before.map_or(since, |(_, t)| t);
        let gained = if let Some((b, _)) = before {
            // Slightly less than before is no more a new starting point here than above.
            p.counters.insert((device.into(), cap.into()), (kwh.max(b), now_ms));
            kwh - b // Zeros in between, as many meters send while they start, are no new meter.
        } else if kwh >= v {
            kwh - v
        } else if kwh < v / 2.0 {
            kwh // It started again from zero.
        } else {
            0.0 // It jumped back for no known reason: only a new starting point.
        };
        add_energy(&mut p, (device.into(), channel(cap).0.into()), gained, since, now_ms, tariff);
    }

    /// Whether a total has counted this meter in since its first number.
    pub fn counted_in(&self, device: &str, all: &[Capability], cap: &Capability) -> bool {
        let p = self.0.lock().unwrap();
        let counts = |t: &Capability| channel(&t.id).0 == channel(&cap.id).0 && p.counters.contains_key(&(device.into(), t.id.clone()));
        let same = |t: &Capability| t.unit == cap.unit || in_kwh(t) && in_kwh(cap);
        all.iter().any(|t| same(t) && includes(t, cap) && counts(t))
    }

    /// The device has told this itself since the hub was started; before that there is only what was remembered.
    pub fn hear(&self, device: &str, cap: &str, now_ms: i64) {
        self.0.lock().unwrap().heard.insert((device.into(), cap.into()), now_ms);
    }
    pub fn heard(&self, device: &str, cap: &str) -> bool {
        self.flows(device, cap, ..)
    }
    /// It has told this in that time. Its other readings may go on without it.
    pub fn flows(&self, device: &str, cap: &str, within: impl RangeBounds<i64>) -> bool {
        self.0.lock().unwrap().heard.get(&(device.into(), cap.into())).is_some_and(|t| within.contains(t))
    }

    /// Something else counts this channel in: what flows now is no part of its next reading.
    pub fn rest(&self, device: &str, suffix: &str) {
        self.0.lock().unwrap().power.remove(&(device.to_string(), suffix.to_string()));
    }

    /// It has gone silent. What it told before says nothing about what it will find when it is back.
    pub fn silence(&self, device: &str) {
        self.0.lock().unwrap().heard.retain(|(d, _), _| d != device);
    }

    /// Integrates watts between readings, for each direction that nothing counts for the channel. A counter that has never said anything
    /// counts nothing, and its first number is only one to begin with.
    pub fn power(&self, device: &Device, suffix: &str, watts: f64, now_ms: i64, tariff: &Tariff) {
        let mut p = self.0.lock().unwrap();
        let Some((t0, w0)) = p.power.insert((device.id.clone(), suffix.into()), (now_ms, watts)) else { return };
        if !(1..=MAX_GAP_MS).contains(&(now_ms - t0)) {
            return;
        }
        let told = || device.capabilities.iter().filter(|c| !c.setting && !c.writable);
        let own = told().find(|c| c.id.strip_prefix("power") == Some(suffix));
        let number = own.map_or(suffix, |c| channel(&c.id).1);
        // "Total power" may be the second power and "Total energy" the first energy: then the name counts, not the number.
        let same = |a: &Capability, b: &Capability| !thing(a).is_empty() && thing(a) == thing(b);
        let others = |c: &Capability| told().any(|o| channel(&o.id).0 == "power" && channel(&o.id).1 != number && same(o, c));
        let counts = |c: &Capability| {
            // Which way it flows is what is asked for here: “Total energy export” has “Power 1” in it.
            let c = &undirected(c);
            own.map(undirected).as_ref().is_some_and(|own| same(own, c) || includes(c, own) || includes(own, c))
                || channel(&c.id).1 == number && !others(c)
        };
        // A setting may have taken the first number, and there is only one of each: "Active power" and "Energy".
        let only = |c: &Capability| {
            let single = |c: &Capability| told().filter(|o| channel(&o.id).0 == channel(&c.id).0).count() == 1;
            // "Outlet 1 power" and "Outlet 2 energy" are not of one kind, "Active power" and "Imported energy" are.
            let numbers = |c: &Capability| thing(c).into_iter().filter(|w| w.parse::<u32>().is_ok()).collect::<Vec<_>>();
            single(c) && own.is_some_and(|own| single(own) && (numbers(own).is_empty() || numbers(c).is_empty() || numbers(own) == numbers(c)))
        };
        if let Some(cap) = power_counter(&device.kind, w0)
            && !told().any(|c| {
                // One that has been taken back counts nothing any more.
                let speaks = device.state.contains_key(&c.id) && p.counters.contains_key(&(device.id.clone(), c.id.clone()));
                channel(&c.id).0 == cap && in_kwh(c) && (counts(c) || only(c)) && speaks
            })
        {
            let kwh = w0.abs() * (now_ms - t0) as f64 / 3.6e9;
            // If its counter comes back, that begins anew: what it has gained meanwhile is counted here.
            let there = |id: &str| device.state.contains_key(id) && device.capabilities.iter().any(|c| c.id == id && in_kwh(c));
            let mut away: Vec<Key> = p.counters.keys().filter(|(d, id)| *d == device.id && channel(id).0 == cap && !there(id)).cloned().collect();
            // The only one of each belong together, whatever their numbers are.
            let several = away.len() > 1 || told().filter(|c| channel(&c.id).0 == "power").count() > 1;
            away.retain(|(_, id)| match told().find(|c| c.id == *id) {
                Some(c) => counts(c) || only(c),
                None => !several || channel(id).1 == number,
            });
            for key in away {
                p.counters.remove(&key);
                p.zeroed.remove(&key);
                p.unsaved_counters.insert(key);
            }
            add_energy(&mut p, (device.id.clone(), cap.into()), kwh, t0, now_ms, tariff);
        }
    }

    /// The next number of this meter is one to begin with: it counts in another measure now.
    pub fn begin(&self, device: &str, cap: &str) {
        let (key, mut p) = ((device.to_string(), cap.to_string()), self.0.lock().unwrap());
        p.zeroed.remove(&key);
        if p.counters.remove(&key).is_some() {
            p.unsaved_counters.insert(key);
        }
    }

    /// The last numbers of the meters of a device.
    pub fn counted(&self, device: &str) -> Vec<(Key, (f64, i64))> {
        self.0.lock().unwrap().counters.iter().filter(|((d, _), _)| d == device).map(|(k, v)| (k.clone(), *v)).collect()
    }

    /// Counting goes on from there.
    pub fn go_on(&self, counted: Vec<(Key, (f64, i64))>) {
        let mut p = self.0.lock().unwrap();
        p.unsaved_counters.extend(counted.iter().map(|(k, _)| k.clone()));
        p.counters.extend(counted);
    }

    pub fn flush(&self, db: &Db) -> Result<()> {
        let mut p = self.0.lock().unwrap();
        if p.samples.is_empty() && p.energy.is_empty() && p.unsaved_counters.is_empty() {
            return Ok(());
        }
        let mut c = db.lock();
        let tx = c.transaction()?;
        {
            let mut q = tx.prepare_cached(
                "INSERT INTO samples VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT DO UPDATE SET
                 n=n+excluded.n, sum=sum+excluded.sum, min=min(min,excluded.min), max=max(max,excluded.max)",
            )?;
            for (((d, cap), t), b) in &p.samples {
                q.execute(params![d, cap, t, b.n, b.sum, b.min, b.max])?;
            }
            let mut q = tx.prepare_cached(
                "INSERT INTO energy VALUES(?1,?2,?3,?4,?5) ON CONFLICT DO UPDATE SET kwh=kwh+excluded.kwh, cost=cost+excluded.cost",
            )?;
            for (((d, cap), t), (kwh, cost)) in &p.energy {
                q.execute(params![d, cap, t, kwh, cost])?;
            }
            let mut q = tx.prepare_cached("INSERT INTO counters VALUES(?1,?2,?3,?4) ON CONFLICT DO UPDATE SET value=excluded.value, t=excluded.t")?;
            for key in &p.unsaved_counters {
                match p.counters.get(key) {
                    // A zero may last for a moment only, and a restart just then must not forget what was before.
                    Some(last) => {
                        let (v, t) = p.zeroed.get(key).unwrap_or(last);
                        q.execute(params![key.0, key.1, v, t])?
                    }
                    None => tx.execute("DELETE FROM counters WHERE device_id=?1 AND cap=?2", params![key.0, key.1])?,
                };
            }
        }
        tx.commit()?;
        // Only now: a failed write keeps everything for the next attempt.
        p.samples.clear();
        p.energy.clear();
        p.unsaved_counters.clear();
        Ok(())
    }

    /// `erase` takes it off the disk. Nothing is written meanwhile, and nothing is forgotten unless the disk agreed to forget it too.
    pub fn forget(&self, device: &str, erase: impl FnOnce() -> Result<()>) -> Result<()> {
        let mut p = self.0.lock().unwrap();
        erase()?;
        p.samples.retain(|((d, _), _), _| d != device);
        p.energy.retain(|((d, _), _), _| d != device);
        p.counters.retain(|(d, _), _| d != device);
        p.unsaved_counters.retain(|(d, _)| d != device);
        p.zeroed.retain(|(d, _), _| d != device);
        p.power.retain(|(d, _), _| d != device);
        p.heard.retain(|(d, _), _| d != device);
        Ok(())
    }
}

/// Spreads the energy evenly over the time it was used in, so every hour gets its share at its own price.
fn add_energy(p: &mut Pending, key: Key, kwh: f64, from_ms: i64, to_ms: i64, tariff: &Tariff) {
    if kwh <= 0.0 {
        return;
    }
    // The price of water and gas belongs to its meter.
    let meter = (!key.1.starts_with("energy")).then_some(&key.0);
    let earlier: Vec<_> = p.tariffs.iter().filter(|e| e.2.as_ref() == meter).collect();
    let zones = earlier.iter().map(|e| &e.1).chain([tariff]).flat_map(|t| &t.zones);
    // Zones change on a quarter of an hour, but nobody has to keep to that.
    let quarters = zones.flat_map(|z| [&z.from, &z.to]).all(|t| [":00", ":15", ":30", ":45"].iter().any(|q| t.ends_with(q)));
    let step = if quarters { 15 } else { 1 } * 60_000;
    // Longer than a year only when the clock was wrong before.
    let from = from_ms.clamp(to_ms - YEAR_MS, to_ms - 1);
    let mut t = from;
    while t < to_ms {
        // One that ends after this reading was written down by a clock that has been set back since.
        let old = earlier.iter().find(|Ended(ended, ..)| (t + 1..=to_ms).contains(ended));
        let (ended, tariff) = old.map_or((to_ms, tariff), |Ended(ended, old, _)| (*ended, old));
        let next = ((t.div_euclid(step) + 1) * step).min(to_ms).min(ended);
        let part = kwh * (next - t) as f64 / (to_ms - from) as f64;
        let price = if key.1 == "energy_export" { tariff.feed_in } else { tariff.price_at(Local.timestamp_millis_opt(t).unwrap()) };
        let e = p.energy.entry((key.clone(), hour_start(t / 1000))).or_default();
        e.0 += part;
        e.1 += part * price;
        t = next;
    }
}

/// Non-numeric values are stored on every change, so a door that opened for a minute is never missed.
pub fn change(db: &Db, device: &str, cap: &str, value: &Value, now_ms: i64) -> Result<()> {
    // Two changes within one millisecond are two events: the second one moves on by a millisecond.
    db.lock().execute(
        "INSERT OR REPLACE INTO changes VALUES(?1, ?2,
         max(?3, (SELECT ifnull(max(t) + 1, 0) FROM changes WHERE device_id=?1 AND cap=?2 AND t BETWEEN ?3 AND ?3 + 1000)), ?4)",
        params![device, cap, now_ms, value.to_string()],
    )?;
    Ok(())
}

pub fn prune(db: &Db, now_ms: i64, history_days: u32, presence_days: u32) -> Result<()> {
    let day = 86_400_000;
    let (cut, people) = (now_ms - history_days as i64 * day, now_ms - presence_days as i64 * day);
    let c = db.lock();
    c.execute("DELETE FROM samples WHERE t < ?1", [cut / 1000])?;
    c.execute("DELETE FROM changes WHERE t < ?1", [cut])?;
    c.execute("DELETE FROM automation_log WHERE t < ?1", [cut])?;
    c.execute("DELETE FROM notifications WHERE t < ?1", [now_ms - 90 * day])?;
    // The latest entry is the person's current state: keep it however old it is.
    c.execute("DELETE FROM presence WHERE t < ?1 AND t < (SELECT max(t) FROM presence p WHERE p.person_id = presence.person_id)", [people])?;
    c.execute("DELETE FROM journal WHERE t < ?1", [now_ms - 365 * day])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Map, json};

    fn total(db: &Db, cap: &str) -> (f64, f64) {
        db.lock().query_row("SELECT total(kwh), total(cost) FROM energy WHERE cap=?1", [cap], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
    }
    fn tariff() -> Tariff {
        Tariff { price: 0.5, feed_in: 0.1, zones: vec![] }
    }

    #[test]
    fn buckets_merge_across_flushes_and_keep_extremes() {
        let (db, r) = (Db::memory(), Recorder::default());
        let t = 1_800_000_000_000;
        r.number("d", "temperature", 5.0, t, true);
        r.hear("d", "temperature", 0);
        r.number("d", "temperature", 20.0, t, false);
        r.number("d", "temperature", 20.0, t, true);
        r.flush(&db).unwrap();
        r.number("d", "temperature", 30.0, t + 60_000, true);
        r.number("d", "temperature", 90.0, t + 61_000, false);
        r.flush(&db).unwrap();
        let row: (i64, f64, f64, f64) =
            db.lock().query_row("SELECT n, sum/n, min, max FROM samples", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap();
        assert_eq!(row, (2, 25.0, 20.0, 90.0), "and nothing of what was only remembered from before the start");
    }

    #[test]
    fn counter_survives_restart_and_reset() {
        let (db, r) = (Db::memory(), Recorder::default());
        r.counter("d", "energy", 100.0, 0, &tariff()); // the first reading is only a reference
        r.counter("d", "energy", 101.0, 1000, &tariff());
        r.flush(&db).unwrap();
        let r = Recorder::default();
        r.load(&db).unwrap();
        r.counter("d", "energy", 103.0, 2000, &tariff());
        r.counter("d", "energy", 0.5, 3000, &tariff());
        r.flush(&db).unwrap();
        assert_eq!(total(&db, "energy"), (3.5, 1.75));
        // A zero while the meter starts is no new meter, one from which it goes on is.
        for (i, v) in [100.0, 0.0, 0.0, 101.0, 0.0, 1.0, 102.0].into_iter().enumerate() {
            r.counter("other", "water", v, 4000 + i as i64, &tariff());
        }
        r.counter("other", "water", 0.0, 4010, &tariff());
        r.flush(&db).unwrap();
        // The hub is started anew in the middle of it.
        let r = Recorder::default();
        r.load(&db).unwrap();
        r.counter("other", "water", 103.0, 4011, &tariff());
        r.flush(&db).unwrap();
        assert_eq!(total(&db, "water").0, 1.0 + 1.0 + 101.0 + 1.0);
    }

    #[test]
    fn a_tariff_may_change_at_any_minute() {
        let (db, r) = (Db::memory(), Recorder::default());
        let zone = crate::settings::Zone { name: "cheap".into(), from: "07:05".into(), to: "22:00".into(), days: vec![], price: 0.2 };
        let t = Tariff { zones: vec![zone], ..tariff() };
        let seven = Local.with_ymd_and_hms(2026, 12, 25, 7, 0, 0).unwrap().timestamp_millis();
        r.counter("d", "energy", 0.0, seven, &t);
        r.counter("d", "energy", 3.0, seven + 15 * 60_000, &t);
        r.flush(&db).unwrap();
        let (kwh, cost) = total(&db, "energy");
        assert!((kwh - 3.0).abs() < 1e-9 && (cost - (1.0 * 0.5 + 2.0 * 0.2)).abs() < 1e-9, "{kwh} {cost}");
    }

    #[test]
    fn prices_that_0_1_0_has_written_down_are_read() {
        let (db, r) = (Db::memory(), Recorder::default());
        db.set("tariffs", &serde_json::json!([[5, { "price": 0.5, "feedIn": 0.1, "zones": [] }]])).unwrap();
        r.load(&db).unwrap();
        r.tariff_ended(&db, &tariff(), Some("tap"), 6).unwrap();
        r.load(&db).unwrap();
        assert_eq!(r.0.lock().unwrap().tariffs.iter().map(|e| (e.0, e.2.as_deref())).collect::<Vec<_>>(), [(5, None), (6, Some("tap"))]);
    }

    #[test]
    fn a_new_price_does_not_reach_back() {
        let (db, r) = (Db::memory(), Recorder::default());
        let hour = 3_600_000;
        let ten = hour_start(1_800_000_000) * 1000;
        for cap in ["energy", "water"] {
            r.counter("d", cap, 100.0, ten, &tariff());
        }
        r.tariff_ended(&db, &tariff(), None, ten + hour).unwrap();
        r.tariff_ended(&db, &tariff(), Some("other"), ten + hour).unwrap();
        r.flush(&db).unwrap();
        // The hub starts anew in between: it still knows what held before.
        let r = Recorder::default();
        r.load(&db).unwrap();
        for cap in ["energy", "water"] {
            r.counter("d", cap, 102.0, ten + 2 * hour, &Tariff { price: -0.1, ..tariff() });
        }
        r.tariff_ended(&db, &tariff(), None, ten + 99 * hour).unwrap();
        r.counter("d", "energy", 103.0, ten + 3 * hour, &Tariff { price: 2.0, ..tariff() });
        r.flush(&db).unwrap();
        let (kwh, cost) = total(&db, "energy");
        assert!((kwh - 3.0).abs() < 1e-9 && (cost - (0.5 - 0.1 + 2.0)).abs() < 1e-9, "an hour at each price: {cost}");
        assert!((total(&db, "water").1 + 0.2).abs() < 1e-9, "water has a price of its own");
        // Which changes too: 2 for the first hour, 4 for the second.
        let price = |price| Tariff { price, ..Default::default() };
        r.counter("m", "gas", 100.0, ten, &price(2.0));
        r.tariff_ended(&db, &price(2.0), Some("m"), ten + hour).unwrap();
        r.counter("m", "gas", 102.0, ten + 2 * hour, &price(4.0));
        r.flush(&db).unwrap();
        assert!((total(&db, "gas").1 - 6.0).abs() < 1e-9);
    }

    #[test]
    fn a_counter_that_was_gone_for_a_while_does_not_count_that_time_again() {
        let (db, r) = (Db::memory(), Recorder::default());
        r.counter("m", "energy", 100.0, 0, &tariff());
        r.flush(&db).unwrap();
        // One hour with 1000 W and nothing else.
        (0..=60).for_each(|minute| r.power(&device("plug"), "", 1000.0, minute * 60_000, &tariff()));
        r.flush(&db).unwrap();
        let after = Recorder::default();
        after.load(&db).unwrap();
        for r in [&r, &after] {
            r.counter("m", "energy", 101.0, 3_600_000, &tariff());
            r.flush(&db).unwrap();
            assert!((total(&db, "energy").0 - 1.0).abs() < 1e-9);
        }
    }

    #[test]
    fn a_total_is_known_by_its_name() {
        let named = |name: &str| Capability { name: Some(name.into()), ..Capability::number("energy", "kWh") };
        for (total, part, is) in [
            ("Total energy", "Outlet 1 energy", true),
            ("Total energy", "Energy today", true),
            ("Total", "Socket 2", true),
            ("Strip total energy", "Strip L1 energy", true),
            ("Total active energy", "Phase A total active energy", true),
            ("Phase A total active energy", "Total active energy", false),
            ("Total energy", "Outlet 1 power", true),
            ("Общая энергия", "Энергия розетки 1", true),
            ("Энергия всего", "Энергия розетка 1", true),
            ("Общая энергия", "Мощность розетки 1", true),
            ("Общая энергия", "Расход энергии 1", true),
            ("Total energy", "Total energy", false),
            ("Total energy", "Total energy 2", false),
            ("House total energy", "Garage energy", false),
            ("Energy", "Outlet 1 energy", false),
            ("Outlet 1 energy", "Total energy", false),
        ] {
            assert_eq!(includes(&named(total), &named(part)), is, "{total} and {part}");
        }
        assert!(!includes(&Capability::number("energy", "kWh"), &Capability::number("energy_2", "kWh")), "without names each one counts");
    }

    #[test]
    fn a_counter_belongs_to_the_power_of_the_same_name() {
        let cap =
            |id: &str, name: &str| Capability { name: Some(name.into()), ..Capability::number(id, if id.starts_with('e') { "kWh" } else { "W" }) };
        for (energy, power, counted) in [
            // One of them has a total of its own, whatever its number.
            ("Total energy", [("power", "Outlet 1 power", 100.0), ("power_2", "Total power", 1000.0)], 0.0),
            // The counter of the second outlet says nothing about the first.
            ("Outlet 2 energy", [("power", "Outlet 1 power", 100.0), ("power_2", "Outlet 2 power", 900.0)], 0.1),
            ("Energy import", [("power", "Active power", 100.0), ("power_2", "Heater", 900.0)], 0.9),
        ] {
            let (db, r) = (Db::memory(), Recorder::default());
            let strip = Device { capabilities: power.iter().map(|p| cap(p.0, p.1)).chain([cap("energy", energy)]).collect(), ..device("plug") };
            r.counter("m", "energy", 1.0, 0, &tariff());
            for minute in 0..=60 {
                power.iter().for_each(|p| r.power(&strip, channel(p.0).1, p.2, minute * 60_000, &tariff()));
            }
            r.counter("m", "energy", 1.5, 3_600_000, &tariff());
            r.flush(&db).unwrap();
            assert!((total(&db, "energy").0 - counted - 0.5).abs() < 1e-9, "{energy}: {}", total(&db, "energy").0);
        }
        // What two channels sell is in the total of what is sold.
        for (id, name, watts) in [
            ("energy_export", "Total energy export", -500.0),
            ("energy", "Total imported energy", 500.0),
            ("energy", "Всего потребление энергии", 500.0),
        ] {
            let (db, r) = (Db::memory(), Recorder::default());
            let mut roof = Device { capabilities: vec![cap("power", "Power 1"), cap("power_2", "Power 2"), cap(id, name)], ..device("meter") };
            roof.state.insert(id.into(), serde_json::json!(100));
            r.counter("m", id, 100.0, 0, &tariff());
            for minute in 0..=60 {
                ["", "_2"].iter().for_each(|n| r.power(&roof, n, watts, minute * 60_000, &tariff()));
            }
            r.counter("m", id, 101.0, 3_600_000, &tariff());
            r.flush(&db).unwrap();
            assert!((total(&db, id).0 - 1.0).abs() < 1e-9, "{name}: {}", total(&db, id).0);
        }
    }

    #[test]
    fn a_counter_that_is_back_begins_anew_under_whatever_number() {
        let cap =
            |id: &str, name: &str| Capability { name: Some(name.into()), ..Capability::number(id, if id.starts_with('e') { "kWh" } else { "W" }) };
        let caps = [("power", "Outlet 1 power"), ("power_2", "Outlet 2 power"), ("energy", "Outlet 2 energy"), ("energy_2", "Outlet 1 energy")];
        let mut strip = Device { capabilities: caps.map(|c| cap(c.0, c.1)).to_vec(), ..device("plug") };
        let (db, r) = (Db::memory(), Recorder::default());
        r.counter("m", "energy_2", 10.0, 0, &tariff());
        strip.state.remove("energy_2");
        (0..=60).for_each(|minute| r.power(&strip, "", 1000.0, minute * 60_000, &tariff()));
        r.counter("m", "energy_2", 11.0, 3_600_000, &tariff());
        r.flush(&db).unwrap();
        assert!((total(&db, "energy").0 - 1.0).abs() < 1e-9, "{}", total(&db, "energy").0);
        // Nor does it go on from where it was before the zeros of a start.
        let mut plug = Device { capabilities: vec![cap("power", ""), cap("energy", "")], ..device("plug") };
        plug.state.remove("energy");
        let (db, r) = (Db::memory(), Recorder::default());
        r.counter("m", "energy", 100.0, 0, &tariff());
        r.counter("m", "energy", 0.0, 10_000, &tariff());
        for t in [10_000, 30_000] {
            r.power(&plug, "", 3600.0, t, &tariff());
        }
        r.counter("m", "energy", 100.03, 30_000, &tariff());
        r.counter("m", "energy", 100.04, 40_000, &tariff());
        r.flush(&db).unwrap();
        assert!((total(&db, "energy").0 - 0.03).abs() < 1e-9, "{}", total(&db, "energy").0);
    }

    #[test]
    fn a_setting_neither_counts_nor_stands_in_the_way() {
        let cap = |id: &str| Capability::number(id, if id.starts_with('e') { "kWh" } else { "W" });
        let set = |id: &str| Capability { setting: true, ..cap(id).writable() };
        // The limit of the power has taken the first number, or the target of the energy has.
        for (caps, power, counted) in
            [([set("power"), cap("power_2"), cap("energy")], "_2", 0.0), ([cap("power"), set("energy"), cap("soc")], "", 1.0)]
        {
            let (db, r) = (Db::memory(), Recorder::default());
            let d = Device { capabilities: caps.to_vec(), ..device("plug") };
            r.counter("m", "energy", 10.0, 0, &tariff());
            (0..=60).for_each(|minute| r.power(&d, power, 1000.0, minute * 60_000, &tariff()));
            r.flush(&db).unwrap();
            assert!((total(&db, "energy").0 - counted).abs() < 1e-9, "{}", total(&db, "energy").0);
        }
        // There is no other power that such a counter could belong to.
        let named = |id: &str, name: &str| Capability { name: Some(name.into()), ..cap(id) };
        for (power, energy, counted) in [
            ("Active power", "Energy", 0.0),
            ("Active power", "Imported energy", 0.0),
            ("Outlet 1 power", "Outlet 2 energy", 1.0),
            ("Outlet 1 active power", "Outlet 1 energy import", 0.0),
        ] {
            let (db, r) = (Db::memory(), Recorder::default());
            let caps = vec![named("power", "Power limit").writable(), named("power_2", power), named("energy", energy)];
            let d = Device { capabilities: caps, ..device("plug") };
            r.counter("m", "energy", 10.0, 0, &tariff());
            (0..=60).for_each(|minute| r.power(&d, "_2", 1000.0, minute * 60_000, &tariff()));
            r.flush(&db).unwrap();
            assert!((total(&db, "energy").0 - counted).abs() < 1e-9, "{power} and {energy}");
        }
    }

    #[test]
    fn a_counter_that_wobbles_is_not_a_reset() {
        let (db, r) = (Db::memory(), Recorder::default());
        for (t, v) in [100.0, 99.9, 100.1, 100.0, 100.1, 80.0, 81.0].into_iter().enumerate() {
            r.counter("d", "energy", v, t as i64 * 1000, &tariff());
        }
        r.flush(&db).unwrap();
        assert!((total(&db, "energy").0 - 1.1).abs() < 1e-9); // 0.1, then a new start at 80 and 1 more
        for (t, v) in [100.0, 0.0, 99.9, 100.0].into_iter().enumerate() {
            r.counter("d", "water", v, t as i64 * 1000, &tariff());
        }
        r.flush(&db).unwrap();
        assert_eq!(total(&db, "water").0, 0.0, "nor behind a zero");
    }

    #[test]
    fn energy_goes_to_the_hours_and_prices_it_was_used_at() {
        let (db, r) = (Db::memory(), Recorder::default());
        let t = |h: i64, m: i64| (hour_start(1_800_000_000) - hour_of(1_800_000_000) * 3600 + h * 3600 + m * 60) * 1000;
        let night = Tariff {
            price: 0.6,
            feed_in: 0.1,
            zones: vec![crate::settings::Zone { name: "night".into(), price: 0.1, from: "00:00".into(), to: "02:00".into(), days: vec![] }],
        };
        r.counter("d", "energy_2", 10.0, t(0, 0), &night);
        r.counter("d", "energy_2", 14.0, t(4, 0), &night); // the hub was off for four hours
        r.flush(&db).unwrap();
        let rows: i64 = db.lock().query_row("SELECT count(*) FROM energy WHERE cap='energy'", [], |r| r.get(0)).unwrap();
        let (kwh, cost) = total(&db, "energy");
        assert!(rows == 4 && (kwh - 4.0).abs() < 1e-9 && (cost - 1.4).abs() < 1e-9, "{rows} {kwh} {cost}");
    }
    fn hour_of(t: i64) -> i64 {
        use chrono::Timelike;
        Local.timestamp_opt(t, 0).unwrap().hour() as i64
    }

    #[test]
    fn channels() {
        assert_eq!(
            [channel("energy"), channel("energy_export_2"), channel("pm25"), channel("power_12")],
            [("energy", ""), ("energy_export", "_2"), ("pm25", ""), ("power", "_12")]
        );
    }

    #[test]
    fn neither_a_wrong_clock_nor_a_wrong_reading_makes_up_a_past() {
        let (db, r) = (Db::memory(), Recorder::default());
        let now = 1_766_000_000_000;
        r.counter("d", "energy", 1000.0, 0, &tariff()); // 1970: no clock yet
        r.counter("d", "energy", 1001.0, now, &tariff());
        r.counter("d", "energy", -1.0, now + 1000, &tariff());
        r.counter("d", "energy", 1002.0, now + 2000, &tariff());
        r.flush(&db).unwrap();
        let (kwh, rows): (f64, i64) = db.lock().query_row("SELECT sum(kwh), count(*) FROM energy", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert!((kwh - 2.0).abs() < 1e-6 && rows < 9000, "{kwh} {rows}");
    }

    #[test]
    fn a_clock_that_starts_in_the_past_books_nothing_there() {
        let (db, r) = (Db::memory(), Recorder::default());
        let (hour, now) = (3_600_000, hour_start(1_800_000_000) * 1000);
        for (at, kwh) in [(now, 100.0), (now - 3 * hour, 101.0), (now + hour, 102.0)] {
            r.counter("d", "energy", kwh, at, &tariff());
        }
        r.flush(&db).unwrap();
        let (kwh, first): (f64, i64) = db.lock().query_row("SELECT sum(kwh), min(t) FROM energy", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(((kwh * 1e6).round(), first), (2e6, now / 1000));
    }

    #[test]
    fn a_clock_that_was_days_ahead_leaves_only_a_new_starting_point() {
        let (db, r) = (Db::memory(), Recorder::default());
        let (hour, now) = (3_600_000, hour_start(1_800_000_000) * 1000);
        for (at, kwh) in [(now, 100.0), (now - 48 * hour, 101.0), (now - 47 * hour, 103.0)] {
            r.counter("d", "energy", kwh, at, &tariff());
        }
        r.flush(&db).unwrap();
        let kwh: f64 = db.lock().query_row("SELECT sum(kwh) FROM energy", [], |r| r.get(0)).unwrap();
        assert!((kwh - 2.0).abs() < 1e-6, "{kwh}");
    }

    #[test]
    fn changes_in_one_millisecond_are_all_kept() {
        let db = Db::memory();
        for v in [true, false, true] {
            change(&db, "d", "contact", &Value::Bool(v), 5000).unwrap();
        }
        let n: i64 = db.lock().query_row("SELECT count(*) FROM changes", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 3);
    }

    /// What was used while the counter said nothing but zeros was used since it was read last, at the prices of that time.
    #[test]
    fn zeros_in_between_do_not_move_what_was_used() {
        let (db, r) = (Db::memory(), Recorder::default());
        let ten = hour_start(1_800_000_000) * 1000;
        for (minute, kwh) in [(50, 10.0), (60, 0.0), (70, 12.0)] {
            r.counter("m", "energy", kwh, ten + minute * 60_000, &tariff());
        }
        r.flush(&db).unwrap();
        let first: f64 = db.lock().query_row("SELECT kwh FROM energy ORDER BY t LIMIT 1", [], |r| r.get(0)).unwrap();
        assert!((first - 1.0).abs() < 1e-9, "{first}");
    }

    fn device(kind: &str) -> Device {
        Device {
            id: "m".into(),
            name: String::new(),
            kind: kind.into(),
            adapter: String::new(),
            model: None,
            key: String::new(),
            config: Value::Null,
            capabilities: vec![],
            price: None,
            online: true,
            last_seen: None,
            state: Map::from_iter([("energy".into(), json!(1))]),
        }
    }

    #[test]
    fn power_is_integrated_by_direction_and_not_across_gaps() {
        let (db, r, meter) = (Db::memory(), Recorder::default(), device("meter"));
        let min = 60_000;
        r.power(&meter, "", 1200.0, 0, &tariff());
        r.power(&meter, "", -600.0, 5 * min, &tariff()); // 1200 W for 5 min = 0.1 kWh in
        r.power(&meter, "", 0.0, 10 * min, &tariff()); // 600 W for 5 min = 0.05 kWh out
        r.power(&meter, "", 5000.0, 11 * min, &tariff());
        r.power(&meter, "", 5000.0, 60 * min, &tariff()); // gap: unknown, not counted
        r.flush(&db).unwrap();
        let ((i, _), (e, gain)) = (total(&db, "energy"), total(&db, "energy_export"));
        assert!((i - 0.1).abs() < 1e-9 && (e - 0.05).abs() < 1e-9 && (gain - 0.005).abs() < 1e-9, "{i} {e} {gain}");
        // An outlet that a total has counted in already.
        let named = |id: &str, unit: &str, name: &str| Capability { name: Some(name.into()), ..Capability::number(id, unit) };
        let caps = vec![named("energy", "kWh", "Total energy"), named("power_2", "W", "Outlet 2 power")];
        let strip = Device { capabilities: caps, ..device("plug") };
        for (counts, used) in [(true, 0.0), (false, 0.1)] {
            let (db, r) = (Db::memory(), Recorder::default());
            if counts {
                r.counter("m", "energy", 7.0, 0, &tariff());
            }
            (0..=6).for_each(|i| r.power(&strip, "_2", 1000.0, i * min, &tariff()));
            // Its first number does not bring what was counted without it.
            r.counter("m", "energy", 7.0, 6 * min, &tariff());
            r.flush(&db).unwrap();
            assert!((total(&db, "energy").0 - used).abs() < 1e-9, "{counts}");
        }
        // An inverter whose counter turned out to count the battery in has none any more, and one that is back begins anew.
        let (db, r) = (Db::memory(), Recorder::default());
        r.counter("m", "energy", 7.0, 0, &tariff());
        let without = Device { state: Map::new(), ..strip };
        (0..=6).for_each(|i| r.power(&without, "_2", 1000.0, i * min, &tariff()));
        r.counter("m", "energy", 9.0, 6 * min, &tariff());
        r.flush(&db).unwrap();
        assert!((total(&db, "energy").0 - 0.1).abs() < 1e-9, "{}", total(&db, "energy").0);
    }
}
