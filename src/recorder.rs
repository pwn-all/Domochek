//! Turns the stream of readings into 30-minute history and hourly energy.

use crate::{db::Db, model::Device, settings::Tariff};
use anyhow::Result;
use chrono::{Local, TimeZone};
use rusqlite::params;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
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
    /// Last power of every channel and when it was read.
    power: HashMap<Key, (i64, f64)>,
}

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

#[derive(Default)]
pub struct Recorder(Mutex<Pending>);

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
        let c = db.lock();
        let mut q = c.prepare("SELECT device_id, cap, value, t FROM counters")?;
        let rows = q.query_map([], |r| Ok(((r.get(0)?, r.get(1)?), (r.get(2)?, r.get(3)?))))?;
        self.0.lock().unwrap().counters = rows.collect::<rusqlite::Result<_>>()?;
        Ok(())
    }

    /// `averaged` readings come from the once-a-minute sampler, which makes the mean time-weighted;
    /// the readings in between only widen min and max.
    pub fn number(&self, device: &str, cap: &str, v: f64, now_ms: i64, averaged: bool) {
        let t = (now_ms / 1000).div_euclid(BUCKET) * BUCKET;
        let mut p = self.0.lock().unwrap();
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
        let last = p.counters.get(&key).copied();
        // Slightly less than before is rounding or a late message, not a reset: keep the higher value.
        if last.is_some_and(|(v, _)| kwh < v && kwh >= v * 0.99) {
            return;
        }
        p.counters.insert(key.clone(), (kwh, now_ms));
        p.unsaved_counters.insert(key);
        let Some((v, since)) = last else { return };
        let gained = if kwh >= v {
            kwh - v
        } else if kwh < v / 2.0 {
            kwh // It started again from zero.
        } else {
            0.0 // It jumped back for no known reason: only a new starting point.
        };
        add_energy(&mut p, (device.into(), channel(cap).0.into()), gained, since, now_ms, tariff);
    }

    /// Integrates watts between readings, for each direction that the channel has no counter for.
    pub fn power(&self, device: &Device, suffix: &str, watts: f64, now_ms: i64, tariff: &Tariff) {
        let mut p = self.0.lock().unwrap();
        let Some((t0, w0)) = p.power.insert((device.id.clone(), suffix.into()), (now_ms, watts)) else { return };
        if !(1..=MAX_GAP_MS).contains(&(now_ms - t0)) {
            return;
        }
        if let Some(cap) = power_counter(&device.kind, w0)
            && !device.capabilities.iter().any(|c| channel(&c.id) == (cap, suffix))
        {
            let kwh = w0.abs() * (now_ms - t0) as f64 / 3.6e9;
            add_energy(&mut p, (device.id.clone(), cap.into()), kwh, t0, now_ms, tariff);
        }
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
                if let Some((v, t)) = p.counters.get(key) {
                    q.execute(params![key.0, key.1, v, t])?;
                }
            }
        }
        tx.commit()?;
        // Only now: a failed write keeps everything for the next attempt.
        p.samples.clear();
        p.energy.clear();
        p.unsaved_counters.clear();
        Ok(())
    }

    pub fn forget(&self, device: &str) {
        let mut p = self.0.lock().unwrap();
        p.samples.retain(|((d, _), _), _| d != device);
        p.energy.retain(|((d, _), _), _| d != device);
        p.counters.retain(|(d, _), _| d != device);
        p.unsaved_counters.retain(|(d, _)| d != device);
        p.power.retain(|(d, _), _| d != device);
    }
}

/// Spreads the energy evenly over the time it was used in, so every hour gets its share at its own price.
fn add_energy(p: &mut Pending, key: Key, kwh: f64, from_ms: i64, to_ms: i64, tariff: &Tariff) {
    if kwh <= 0.0 {
        return;
    }
    const STEP: i64 = 15 * 60_000; // shortcut: tariffs change on a quarter of an hour, split finer if one ever does not
    // Longer than a year only when the clock was wrong before.
    let from = from_ms.clamp(to_ms - 366 * 86_400_000, to_ms - 1);
    let mut t = from;
    while t < to_ms {
        let next = ((t.div_euclid(STEP) + 1) * STEP).min(to_ms);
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
        r.number("d", "temperature", 20.0, t, true);
        r.flush(&db).unwrap();
        r.number("d", "temperature", 30.0, t + 60_000, true);
        r.number("d", "temperature", 90.0, t + 61_000, false);
        r.flush(&db).unwrap();
        let row: (i64, f64, f64, f64) =
            db.lock().query_row("SELECT n, sum/n, min, max FROM samples", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap();
        assert_eq!(row, (2, 25.0, 20.0, 90.0));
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
    }

    #[test]
    fn a_counter_that_wobbles_is_not_a_reset() {
        let (db, r) = (Db::memory(), Recorder::default());
        for (t, v) in [100.0, 99.9, 100.1, 100.0, 100.1, 80.0, 81.0].into_iter().enumerate() {
            r.counter("d", "energy", v, t as i64 * 1000, &tariff());
        }
        r.flush(&db).unwrap();
        assert!((total(&db, "energy").0 - 1.1).abs() < 1e-9); // 0.1, then a new start at 80 and 1 more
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
    fn changes_in_one_millisecond_are_all_kept() {
        let db = Db::memory();
        for v in [true, false, true] {
            change(&db, "d", "contact", &Value::Bool(v), 5000).unwrap();
        }
        let n: i64 = db.lock().query_row("SELECT count(*) FROM changes", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 3);
    }

    #[test]
    fn power_is_integrated_by_direction_and_not_across_gaps() {
        let (db, r) = (Db::memory(), Recorder::default());
        let meter = Device {
            id: "m".into(),
            name: String::new(),
            kind: "meter".into(),
            adapter: String::new(),
            model: None,
            key: String::new(),
            config: Value::Null,
            capabilities: vec![],
            price: None,
            online: true,
            last_seen: None,
            state: Default::default(),
        };
        let min = 60_000;
        r.power(&meter, "", 1200.0, 0, &tariff());
        r.power(&meter, "", -600.0, 5 * min, &tariff()); // 1200 W for 5 min = 0.1 kWh in
        r.power(&meter, "", 0.0, 10 * min, &tariff()); // 600 W for 5 min = 0.05 kWh out
        r.power(&meter, "", 5000.0, 11 * min, &tariff());
        r.power(&meter, "", 5000.0, 60 * min, &tariff()); // gap: unknown, not counted
        r.flush(&db).unwrap();
        let ((i, _), (e, gain)) = (total(&db, "energy"), total(&db, "energy_export"));
        assert!((i - 0.1).abs() < 1e-9 && (e - 0.05).abs() < 1e-9 && (gain - 0.005).abs() < 1e-9, "{i} {e} {gain}");
    }
}
