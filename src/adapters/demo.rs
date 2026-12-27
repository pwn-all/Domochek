//! Virtual devices: try the whole product, or develop it, without hardware.

use super::Adapter;
use crate::{
    hub::{Hub, now_ms},
    model::{Candidate, Capability, Device},
    recorder::{BUCKET, hour_start},
};
use async_trait::async_trait;
use chrono::{Datelike, Local, TimeZone, Timelike};
use rusqlite::params;
use serde_json::{Map, Value, json};
use std::{collections::HashMap, f64::consts::TAU, sync::Arc, time::Duration};
use tokio::{
    sync::{Mutex, mpsc::Sender},
    task::AbortHandle,
};

mod household;

#[derive(Default)]
pub struct Demo {
    tasks: Mutex<HashMap<String, AbortHandle>>,
}

const KINDS: &[(&str, &str)] = &[
    ("weather", "Weather station"),
    ("climate_sensor", "Climate sensor"),
    ("camera", "Camera"),
    ("plug", "Smart plug"),
    ("light", "Lamp"),
    ("switch", "Wall switch"),
    ("thermostat", "Thermostat"),
    ("motion", "Motion sensor"),
    ("contact", "Door sensor"),
    ("leak", "Leak sensor"),
    ("smoke", "Smoke detector"),
    ("gas_leak", "Gas leak sensor"),
    ("lock", "Smart lock"),
    ("cover", "Blinds"),
    ("gate", "Gate"),
    ("meter", "Electricity meter"),
    ("water_meter", "Water meter"),
    ("gas_meter", "Gas meter"),
    ("solar", "Solar inverter"),
    ("battery", "Home battery"),
    ("ev_charger", "EV charger"),
    ("appliance", "Fridge"),
];

/// The words web/src/lib/weather.ts knows.
const SKIES: [&str; 9] = ["auto", "sunny", "partly", "cloudy", "fog", "rain", "thunder", "hail", "snow"];

fn capabilities(kind: &str) -> Vec<Capability> {
    if let Some(caps) = household::capabilities(kind) {
        return caps;
    }
    let n = Capability::number;
    let on = || Capability::bool("on").writable();
    let brightness = || n("brightness", "%").writable().range(1.0, 100.0);
    match kind {
        "weather" => vec![
            n("temperature", "°C"),
            n("humidity", "%"),
            n("pressure", "hPa"),
            n("wind_speed", "m/s"),
            n("wind_direction", "°"),
            n("uv_index", ""),
            n("illuminance", "lx"),
            n("rain", "mm/h"),
            n("battery", "%"),
            // To see every kind of weather without waiting for it. "auto" leaves it to the readings and the forecast.
            Capability { kind: "enum".into(), options: SKIES.map(String::from).into(), ..n("condition", "").writable() },
        ],
        "climate_sensor" => {
            let co2 = Capability { step: Some(50.0), ..n("co2", "ppm").writable().range(400.0, 3000.0) };
            vec![n("temperature", "°C"), n("humidity", "%"), co2, n("battery", "%")]
        }
        // Writable, so that one can see what it does when it notices something.
        "camera" => vec![Capability { kind: "stream".into(), ..n("stream", "") }, Capability::bool("person").writable(), Capability::bool("motion")],
        "plug" => vec![on(), n("power", "W"), n("voltage", "V")],
        "light" => {
            let color = Capability { kind: "text".into(), ..n("color", "").writable() };
            vec![on(), brightness(), n("color_temp", "K").writable().range(2200.0, 6500.0), color, n("power", "W")]
        }
        "switch" => vec![on()],
        "thermostat" => vec![
            n("temperature", "°C"),
            Capability { step: Some(0.5), ..n("target_temperature", "°C").writable().range(5.0, 30.0) },
            Capability { kind: "enum".into(), options: vec!["off".into(), "heat".into()], ..n("mode", "").writable() },
        ],
        "motion" => vec![
            Capability::bool("motion"),
            n("illuminance", "lx"),
            n("battery", "%"),
            Capability {
                kind: "enum".into(),
                options: ["low", "medium", "high"].map(String::from).into(),
                setting: true,
                ..n("sensitivity", "").writable()
            },
        ],
        "contact" => vec![Capability::bool("contact"), n("battery", "%")],
        // Writable, so that one can see what an alarm looks like.
        "leak" | "smoke" | "gas_leak" => vec![Capability::bool(kind).writable(), n("battery", "%")],
        "lock" => vec![Capability::bool("lock").writable(), n("battery", "%")],
        "cover" => vec![n("position", "%").writable().range(0.0, 100.0)],
        "gate" => super::driven(true).into_iter().chain([n("position", "%").writable().range(0.0, 100.0)]).collect(),
        "meter" => vec![n("power", "W"), n("voltage", "V")],
        "water_meter" => vec![n("water", "m³"), n("battery", "%")],
        "gas_meter" => vec![n("gas", "m³"), n("battery", "%")],
        "solar" => vec![n("power", "W")],
        "battery" => vec![n("power", "W"), n("soc", "%")],
        "ev_charger" => vec![on(), n("power", "W")],
        "appliance" => vec![n("power", "W")],
        _ => vec![on()],
    }
}

/// Seconds between two readings.
const TICK: i64 = 5;

/// Repeatable noise in −1…1, so history and the live value agree.
fn noise(seed: u64, step: i64) -> f64 {
    let mut x = seed ^ (step as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((x ^ (x >> 31)) >> 11) as f64 / (1u64 << 52) as f64 - 1.0
}

/// Linear interpolation between noise points `period` seconds apart.
fn drift(seed: u64, t: i64, period: i64) -> f64 {
    let (i, f) = (t.div_euclid(period), t.rem_euclid(period) as f64 / period as f64);
    noise(seed, i) * (1.0 - f) + noise(seed, i + 1) * f
}

fn hour(t: i64) -> f64 {
    let l = Local.timestamp_opt(t, 0).unwrap();
    l.hour() as f64 + l.minute() as f64 / 60.0
}

/// 0 at night, 1 with the sun high; the same sun the house on the screen stands under.
fn daylight(t: i64) -> f64 {
    // shortcut: 48° north and the clock's own meridian, as the page assumes without a place; use the home's place if virtual panels must match it to the minute.
    let lon = Local.timestamp_opt(t, 0).unwrap().offset().local_minus_utc() as f64 / 240.0;
    (crate::sun::altitude(t, 48.0, lon) / 45.0).clamp(0.0, 1.0)
}

/// −1 in midwinter, 1 in midsummer.
fn summer(t: i64) -> f64 {
    -((t - 1_766_275_200) as f64 / 31_557_600.0 * TAU).cos()
}

fn solar_power(t: i64) -> f64 {
    (4600.0 * daylight(t) * (0.7 + 0.3 * drift(77, t, 5400))).round()
}

fn house_load(t: i64) -> f64 {
    let h = hour(t);
    let peak = |at: f64, width: f64, w: f64| w * (-((h - at) / width).powi(2)).exp();
    ((260.0 + peak(7.5, 1.2, 1100.0) + peak(13.0, 1.5, 500.0) + peak(19.5, 2.2, 1900.0) + 140.0 * drift(5, t, 2400))
        * (1.0 - 0.1 * summer(t) + 0.12 * drift(12, t, 40 * 86_400)))
    .max(120.0)
    .round()
}

/// The virtual car has charged for two hours every night.
fn car_history(t: i64) -> f64 {
    if (1.0..3.0).contains(&hour(t)) { 3700.0 } else { 0.0 }
}

/// What the main meter has counted before anybody switched anything: the parts must never add up to more than the whole.
fn past_load(t: i64) -> f64 {
    house_load(t) + car_history(t) + household::habit("heat_pump", hour(t), 0).unwrap_or_default()
}

/// Stores the day's surplus and gives it back in the evening; at night the house lives off the grid.
fn battery_power(t: i64, load: f64) -> f64 {
    let surplus = solar_power(t) - load;
    match hour(t) {
        9.0..17.0 => surplus.clamp(0.0, 1800.0),
        17.0..23.0 => surplus.clamp(-900.0 - 600.0 * summer(t), 0.0),
        _ => 0.0,
    }
}

/// A counter in m³ that has run for years: it turns when people are up, and `idle` of it round the clock.
fn counted(seed: u64, t: i64, daily: f64, idle: f64) -> f64 {
    const DAY: [f64; 13] = [0.0, 0.0, 0.0, 0.06, 0.26, 0.35, 0.42, 0.5, 0.56, 0.66, 0.84, 0.97, 1.0];
    let at = |d: i64| daily * (d as f64 + 0.35 * noise(seed, d));
    let (d, h) = (Local.timestamp_opt(t, 0).unwrap().num_days_from_ce() as i64 - 737_000, hour(t) / 2.0);
    let i = h as usize;
    let awake = DAY[i] + (DAY[i + 1] - DAY[i]) * h.fract();
    let part = idle * h / 12.0 + (1.0 - idle) * awake;
    ((at(d) + (at(d + 1) - at(d)) * part) * 1000.0).round() / 1000.0
}

/// The value a virtual sensor would show at unix second `t`; None for things only the user changes.
/// `load` is what the whole house draws then.
fn value(kind: &str, cap: &str, seed: u64, t: i64, load: f64) -> Option<f64> {
    let day = (hour(t) - 15.0) / 24.0 * TAU;
    let r1 = |v: f64| (v * 10.0).round() / 10.0;
    Some(match (kind, cap) {
        ("weather", "temperature") => r1(6.0 + 4.5 * day.cos() + 3.0 * drift(1, t, 86_400) + 0.4 * drift(2, t, 1800)),
        ("weather", "humidity") => (72.0 - 14.0 * day.cos() + 8.0 * drift(3, t, 21_600)).round(),
        ("weather", "pressure") => r1(1014.0 + 9.0 * drift(4, t, 172_800)),
        ("weather", "wind_speed") => r1((3.2 + 2.6 * drift(6, t, 10_800) + 0.9 * drift(7, t, 600)).max(0.0)),
        ("weather", "wind_direction") => (230.0 + 60.0 * drift(8, t, 14_400)).round(),
        ("weather", "uv_index") => r1(3.2 * daylight(t)),
        ("weather", "illuminance") => (42_000.0 * daylight(t) * (0.75 + 0.25 * drift(77, t, 5400))).round(),
        ("weather", "rain") => r1((drift(9, t, 14_400) - 0.55).max(0.0) * 3.0),
        ("heat_pump", "outdoor_temperature") => value("weather", "temperature", 1, t, load)?,
        ("valve", "water_temperature") => r1(9.0 + 4.0 * summer(t) + 0.3 * drift(seed, t, 7200)),
        (_, "temperature") => r1(21.3 + noise(seed, 0) * 1.3 + 0.9 * day.cos() + 0.3 * drift(seed, t, 3600)),
        (_, "humidity") => (46.0 + 7.0 * drift(seed ^ 1, t, 14_400)).round(),
        (_, "co2") => (620.0 + 240.0 * drift(seed ^ 2, t, 7200) + 90.0 * noise(seed, 3)).max(400.0).round(),
        // These run down and are charged in `household::step`.
        ("vacuum" | "mower", "battery") => return None,
        (_, "battery") => (82.0 + 15.0 * noise(seed, 9)).round(),
        (_, "voltage") => r1(231.0 + 2.0 * drift(11, t, 900)),
        ("motion", "illuminance") => (320.0 * daylight(t) + 5.0).round(),
        ("solar", "power") => solar_power(t),
        ("battery", "power") => battery_power(t, load).round(),
        ("battery", "soc") => match hour(t) {
            h @ 9.0..17.0 => (20.0 + 66.0 * (h - 9.0) / 8.0).round(),
            h @ 17.0..23.0 => (86.0 - 66.0 * (h - 17.0) / 6.0).round(),
            _ => 20.0,
        },
        ("meter", "power") => (load + battery_power(t, load) - solar_power(t)).round(),
        ("water_meter", "water") => counted(seed, t, 0.34, 0.0),
        ("gas_meter", "gas") => counted(seed, t, 5.2, 0.7),
        ("appliance", "power") => {
            if drift(seed, t, 1500) > -0.1 {
                (85.0 + 8.0 * noise(seed, t / 60)).round()
            } else {
                2.0
            }
        }
        _ => return None,
    })
}

fn seed(d: &Device) -> u64 {
    d.key.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// Watts drawn by something the user switches.
fn switched_power(kind: &str, seed: u64, state: &Map<String, Value>) -> Option<f64> {
    if let Some(w) = household::draw(kind, state) {
        return Some(w);
    }
    let on = state.get("on").and_then(Value::as_bool)?;
    let full = match kind {
        "plug" => 60.0 + 50.0 * (1.0 + noise(seed, 1)),
        "light" => 9.0 * state.get("brightness").and_then(Value::as_f64).unwrap_or(100.0) / 100.0,
        "ev_charger" => 3700.0,
        _ => return None,
    };
    Some(if on {
        (full * 10.0).round() / 10.0
    } else if kind == "plug" {
        0.8
    } else {
        0.0
    })
}

fn switched_load(d: &Device) -> Option<f64> {
    (d.adapter == "demo").then(|| switched_power(&d.kind, seed(d), &d.state)).flatten()
}

fn initial(kind: &str, seed: u64) -> Map<String, Value> {
    let v = match kind {
        "light" => json!({ "on": noise(seed, 4) > -0.2, "brightness": 80, "color_temp": 2700 }),
        "plug" | "switch" => json!({ "on": true }),
        "ev_charger" => json!({ "on": false }),
        "thermostat" => json!({ "target_temperature": 21.5, "mode": "heat" }),
        "motion" => json!({ "motion": false, "sensitivity": "medium" }),
        "camera" => json!({ "motion": false, "person": false }),
        "contact" => json!({ "contact": false }),
        "weather" => json!({ "condition": "auto" }),
        "leak" => json!({ "leak": false }),
        "smoke" => json!({ "smoke": false }),
        "gas_leak" => json!({ "gas_leak": false }),
        "lock" => json!({ "lock": true }),
        "cover" => json!({ "position": 100 }),
        "gate" => json!({ "position": 0, "status": "closed" }),
        _ => household::initial(kind),
    };
    v.as_object().cloned().unwrap_or_default()
}

/// Five years of hourly totals for whatever is counted, and the last two weeks in detail, so charts have something to show straight away.
fn backfill(hub: &Hub, d: &Device) -> anyhow::Result<()> {
    const YEAR: f64 = 31_557_600.0;
    let s = seed(d);
    let settings = hub.settings();
    let now = now_ms() / 1000;
    let end = now.div_euclid(BUCKET) * BUCKET;
    let reading = |cap: &str, mid: i64| {
        let evening = (17.5..23.0).contains(&hour(mid));
        let user = |full: f64| if evening { full } else { 0.8 };
        value(&d.kind, cap, s, mid, past_load(mid)).or_else(|| match (d.kind.as_str(), cap) {
            ("plug", "power") => Some(user(60.0 + 50.0 * (1.0 + noise(s, 1)))),
            ("light", "power") => Some(if evening { 7.2 } else { 0.0 }),
            ("ev_charger", "power") => Some(car_history(mid)),
            ("thermostat", "target_temperature") => Some(21.5),
            (kind, "power") => household::habit(kind, hour(mid), mid / 86_400),
            _ => None,
        })
    };
    // What one stretch adds to a counter: its name, the amount and the cost.
    let counted = |cap: &str, v: f64, t: i64, length: i64| {
        let (counter, used, price) = match cap {
            "power" if v < 0.0 => ("energy_export", -v * length as f64 / 3.6e6, settings.tariff.feed_in),
            "power" => ("energy", v * length as f64 / 3.6e6, settings.tariff.price_at(Local.timestamp_opt(t, 0).unwrap())),
            "water" | "gas" => {
                let at = |t| value(&d.kind, cap, s, t, 0.0).unwrap_or_default();
                (if cap == "gas" { "gas" } else { "water" }, at(t + length) - at(t), d.price.unwrap_or(0.0))
            }
            _ => return None,
        };
        (used > 0.0).then_some((counter, used, used * price))
    };
    let mut c = hub.db.lock();
    let tx = c.transaction()?;
    let first = |table: &str| tx.query_row(&format!("SELECT min(t) FROM {table} WHERE device_id=?1"), [&d.id], |r| r.get::<_, Option<i64>>(0));
    let mut since = first("energy")?;
    let seen = since.is_some() || first("samples")?.is_some();
    {
        let mut sample = tx.prepare("INSERT INTO samples VALUES(?1,?2,?3,30,?4,?5,?6)")?;
        let mut energy =
            tx.prepare("INSERT INTO energy VALUES(?1,?2,?3,?4,?5) ON CONFLICT DO UPDATE SET kwh=kwh+excluded.kwh, cost=cost+excluded.cost")?;
        let numbers = || d.capabilities.iter().filter(|c| c.kind == "number").map(|c| c.id.as_str());
        for t in (1..=(14 * 48)).map(|i| end - i * BUCKET).filter(|_| !seen) {
            for cap in numbers() {
                let Some(v) = reading(cap, t + BUCKET / 2) else { continue };
                let spread = v.abs() * 0.02;
                sample.execute(params![d.id, cap, t, v * 30.0, v - spread, v + spread])?;
                if let Some((counter, used, cost)) = counted(cap, v, t, BUCKET) {
                    let hour = hour_start(t);
                    energy.execute(params![d.id, counter, hour, used, cost])?;
                    since = Some(since.map_or(hour, |s| s.min(hour)));
                }
            }
        }
        // Devices made by an earlier version have only their two weeks.
        let from = hour_start(now - (5.0 * YEAR) as i64);
        for t in (from..since.filter(|s| s - from > 86_400).unwrap_or(from)).step_by(3600) {
            for cap in numbers().filter(|c| matches!(*c, "power" | "water" | "gas")) {
                let Some((counter, used, cost)) = reading(cap, t + 1800).and_then(|v| counted(cap, v, t, 3600)) else { continue };
                // Heating follows the winter, watering the summer, and everything was a little cheaper then.
                let used_then = match counter {
                    "gas" => (1.0 - 0.8 * summer(t)) / 1.8,
                    "water" => 1.0 + 0.15 * summer(t),
                    _ => 1.0,
                };
                let price_then = 0.95f64.powf((now - t) as f64 / YEAR);
                energy.execute(params![d.id, counter, t, used * used_then, cost * used_then * price_then])?;
            }
        }
    }
    Ok(tx.commit()?)
}

fn moving(id: &str) -> String {
    format!("{id}:moving")
}

/// Ten seconds from one end to the other.
async fn run_gate(hub: Arc<Hub>, id: String, mut at: f64, target: f64) {
    loop {
        let left = target - at;
        let status = match at {
            _ if left > 0.0 => "opening",
            _ if left < 0.0 => "closing",
            0.0 => "closed",
            100.0 => "open",
            _ => "stopped",
        };
        hub.report(&id, Map::from_iter([("position".into(), json!(at)), ("status".into(), json!(status))]));
        if left == 0.0 {
            return;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        at += left.clamp(-10.0, 10.0);
    }
}

#[async_trait]
impl Adapter for Demo {
    fn id(&self) -> &str {
        "demo"
    }

    fn transport(&self) -> &str {
        "demo"
    }

    async fn discover(&self, _hub: &Arc<Hub>, kind: Option<&str>, found: Sender<Candidate>) -> anyhow::Result<()> {
        for (k, name) in KINDS.iter().chain(household::KINDS).filter(|(k, ..)| kind.is_none_or(|want| want == *k)) {
            let c = Candidate {
                key: format!("{k}-{}", crate::hub::new_id()),
                adapter: "demo".into(),
                name: name.to_string(),
                model: Some("Virtual device".into()),
                kind: k.to_string(),
                detail: None,
                capabilities: capabilities(k),
                needs: vec![],
                device_id: None,
                config: Value::Null,
            };
            found.send(c).await?;
        }
        Ok(())
    }

    async fn snapshot(&self, _hub: &Arc<Hub>, d: &Device) -> anyhow::Result<Vec<u8>> {
        let visit = d.state.get("person") == Some(&json!(true));
        Ok(if visit { include_bytes!("demo-visit.jpg").to_vec() } else { include_bytes!("demo-camera.jpg").to_vec() })
    }

    async fn clip(&self, _hub: &Arc<Hub>, _d: &Device, _sec: u32) -> anyhow::Result<Vec<u8>> {
        Ok(include_bytes!("demo-camera.mp4").to_vec())
    }

    async fn attach(&self, hub: &Arc<Hub>, d: &Device) -> anyhow::Result<()> {
        backfill(hub, d)?;
        // A device made by an earlier version learns what its kind can do now.
        let caps = capabilities(d.key.split('-').next().unwrap_or_default());
        if d.capabilities != caps {
            hub.redefine(&d.id, Some(caps), None)?;
        }
        let (hub, id, kind, s) = (hub.clone(), d.id.clone(), d.kind.clone(), seed(d));
        let task = tokio::spawn(async move {
            // The status and the tick it was first seen on.
            let mut held = (Value::Null, 0);
            let mut seen = 0;
            for tick in 0i64.. {
                let Some(d) = hub.device(&id) else { return };
                if tick == 0 {
                    // It has kept its state itself, as a real one would have. A gate that was on its way has stopped there.
                    let mut kept = d.state.clone();
                    if kept.get("status").is_some_and(|s| s == "opening" || s == "closing") {
                        kept.insert("status".into(), json!("stopped"));
                    }
                    hub.report(&id, kept);
                }
                let mut next = if tick == 0 { initial(&kind, s) } else { Map::new() };
                next.retain(|k, _| !d.state.contains_key(k));
                let t = now_ms() / 1000;
                // Switching a virtual lamp or charger shows on the virtual meter too.
                let load = house_load(t)
                    + if matches!(kind.as_str(), "meter" | "battery") { hub.devices().iter().filter_map(switched_load).sum() } else { 0.0 };
                // Left to itself the air never gets this bad: somebody has set it, and it stays.
                let stuffy = d.state.get("co2").and_then(Value::as_f64).is_some_and(|v| v > 1000.0);
                for c in d.capabilities.iter().filter(|c| c.id != "co2" || !stuffy) {
                    if let Some(v) = value(&kind, &c.id, s, t, load) {
                        next.insert(c.id.clone(), json!(v));
                    }
                }
                let mut state = d.state.clone();
                state.extend(next.clone());
                let status = state.get("status").cloned().unwrap_or_default();
                if held.0 != status {
                    held = (status, tick);
                }
                if tick > 0 && household::capabilities(&kind).is_some() {
                    household::step(&kind, &mut state, s, t, (tick - held.1) * TICK, TICK as f64);
                    next.extend(state.iter().filter(|(k, v)| d.state.get(*k) != Some(v)).map(|(k, v)| (k.clone(), v.clone())));
                }
                if let Some(w) = switched_power(&kind, s, &state) {
                    next.insert("power".into(), json!(w));
                }
                if kind == "motion" {
                    next.insert("motion".into(), json!(noise(s, t / 20) > 0.75));
                }
                if kind == "camera" {
                    // Somebody comes to the door every hour or so. One who was called by hand leaves a little later too.
                    let person = noise(s, t / 20) > 0.99 || (d.state.get("person") == Some(&json!(true)) && tick - seen < 4);
                    if !person {
                        seen = tick;
                    }
                    next.extend([("person".into(), json!(person)), ("motion".into(), json!(person))]);
                }
                hub.report(&id, next);
                tokio::time::sleep(Duration::from_secs(TICK as u64)).await;
            }
        });
        if let Some(old) = self.tasks.lock().await.insert(d.id.clone(), task.abort_handle()) {
            old.abort();
        }
        Ok(())
    }

    async fn detach(&self, _hub: &Arc<Hub>, d: &Device) {
        let mut tasks = self.tasks.lock().await;
        for t in [d.id.clone(), moving(&d.id)].iter().filter_map(|key| tasks.remove(key)) {
            t.abort();
        }
    }

    async fn command(&self, hub: &Arc<Hub>, d: &Device, cap: &str, v: &Value) -> anyhow::Result<()> {
        if d.kind == "gate" {
            let at = d.state.get("position").and_then(Value::as_f64).unwrap_or(0.0);
            let target = match v.as_str() {
                Some("open") => 100.0,
                Some("close") => 0.0,
                _ => v.as_f64().unwrap_or(at),
            };
            let task = tokio::spawn(run_gate(hub.clone(), d.id.clone(), at, target)).abort_handle();
            if let Some(old) = self.tasks.lock().await.insert(moving(&d.id), task) {
                old.abort();
            }
            return Ok(());
        }
        let mut state = d.state.clone();
        if household::capabilities(&d.kind).is_some() {
            household::act(&d.kind, &mut state, cap, v);
            hub.report(&d.id, state);
            return Ok(());
        }
        state.insert(cap.into(), v.clone());
        let mut out = Map::from_iter([(cap.to_string(), v.clone())]);
        // Like the real ones, a lamp that is told how to shine shines.
        if d.kind == "light" && ["brightness", "color", "color_temp"].contains(&cap) {
            let on = json!(v.as_f64() != Some(0.0));
            state.insert("on".into(), on.clone());
            out.insert("on".into(), on);
        }
        if cap == "color_temp" {
            out.insert("color".into(), Value::Null);
        }
        if let Some(w) = switched_power(&d.kind, seed(d), &state) {
            out.insert("power".into(), json!(w));
        }
        hub.report(&d.id, out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_never_run_backwards() {
        let at = |i: i64| counted(7, 1_798_000_000 + i * 600, 0.34, 0.0);
        assert!((0..2000).all(|i| at(i + 1) >= at(i)) && (0.2..0.5).contains(&((at(1440) - at(0)) / 10.0)));
    }

    #[test]
    fn nobody_else_sets_what_an_appliance_uses_up() {
        for (kind, _) in household::KINDS {
            for k in initial(kind, 1).keys() {
                assert_eq!(value(kind, k, 1, 1_798_000_000, 0.0), None, "{kind} {k}");
            }
        }
    }

    #[tokio::test]
    async fn a_virtual_meter_has_five_years_behind_it() {
        let hub = Hub::new(crate::db::Db::memory(), std::env::temp_dir()).unwrap();
        let d: Device = serde_json::from_value(json!({
            "id": "gas", "name": "Gas", "kind": "gas_meter", "adapter": "demo", "model": null, "capabilities": capabilities("gas_meter"),
            "price": 1.0, "online": true, "lastSeen": null, "state": {}
        }))
        .unwrap();
        // It was made by an earlier version: nothing before the last hours.
        let recent = hour_start(now_ms() / 1000 - 7200);
        hub.db.lock().execute("INSERT INTO energy VALUES('gas','gas',?1,3.0,3.0)", [recent]).unwrap();
        let sums = || -> (i64, i64, f64, f64) {
            let sql = "SELECT count(*), min(t), total(kwh), total(cost) FROM energy";
            hub.db.lock().query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap()
        };
        backfill(&hub, &d).unwrap();
        let (rows, first, used, cost) = sums();
        assert!((now_ms() / 1000 - first) / 86_400 >= 1826 && rows > 35_000, "{rows} rows since {first}");
        assert!((3000.0..8000.0).contains(&used) && cost < used, "{used} m³ for {cost}");
        assert!(summer(1_782_000_000) > 0.95 && summer(1_797_800_000) < -0.95);
        backfill(&hub, &d).unwrap();
        assert_eq!(sums(), (rows, first, used, cost), "the past is made up once");
    }

    /// Everything there is to try out: a reading that is missing would leave a hole in its card.
    #[tokio::test(start_paused = true)]
    async fn every_virtual_device_shows_all_it_can_do() {
        let hub = Hub::new(crate::db::Db::memory(), std::env::temp_dir()).unwrap();
        let demo = Arc::new(Demo::default());
        let (tx, mut found) = tokio::sync::mpsc::channel(99);
        demo.discover(&hub, None, tx).await.unwrap();
        let mut kinds = vec![];
        while let Some(c) = found.recv().await {
            let d = json!({"id": c.kind, "name": c.name, "kind": c.kind, "adapter": "demo", "key": c.key, "capabilities": [], "state": {}});
            // Its past is there already.
            let old = hour_start(now_ms() / 1000 - 6 * 31_557_600);
            hub.db.lock().execute("INSERT INTO energy VALUES(?1,'energy',?2,0,0)", params![c.kind, old]).unwrap();
            let d = Device { config: Value::Null, ..serde_json::from_value(d).unwrap() };
            hub.insert_for_test(d.clone());
            demo.attach(&hub, &d).await.unwrap();
            kinds.push(c.kind);
        }
        assert_eq!(kinds.len(), KINDS.len() + household::KINDS.len());
        tokio::time::sleep(Duration::from_secs(12)).await;
        for kind in &kinds {
            let d = hub.device(kind).unwrap();
            assert!(d.online && !d.capabilities.is_empty(), "{kind}");
            for c in d.capabilities.iter().filter(|c| !matches!(c.kind.as_str(), "action" | "stream") && c.id != "color") {
                let v = d.state.get(&c.id).unwrap_or_else(|| panic!("{kind} says nothing about its {}", c.id));
                let fits = match c.kind.as_str() {
                    "number" => v.as_f64().is_some_and(|v| c.min.is_none_or(|min| v >= min) && c.max.is_none_or(|max| v <= max)),
                    "bool" => v.is_boolean(),
                    _ => c.options.iter().any(|o| *v == o.as_str()),
                };
                assert!(fits, "{kind}.{} = {v}", c.id);
            }
        }

        let tell = async |id: &str, cap: &str, v: Value| {
            demo.command(&hub, &hub.device(id).unwrap(), cap, &v).await.unwrap();
            hub.device(id).unwrap().state
        };
        tell("light", "on", json!(true)).await;
        assert_eq!(tell("light", "brightness", json!(50)).await["power"], 4.5);
        assert_eq!(tell("light", "color", json!("#ff0000")).await["color"], "#ff0000");
        assert_eq!(tell("light", "color_temp", json!(3000)).await.get("color"), None, "white light has no colour");
        assert_eq!(
            (tell("plug", "on", json!(false)).await["power"].clone(), tell("ev_charger", "on", json!(true)).await["power"].clone()),
            (json!(0.8), json!(3700.0))
        );
        assert_eq!(tell("washer", "action", json!("start")).await["status"], "running");
        // Bad air that somebody has set stays, and so does a visitor for a while.
        tell("climate_sensor", "co2", json!(1800)).await;
        tell("camera", "person", json!(true)).await;
        let camera = hub.device("camera").unwrap();
        let there = demo.snapshot(&hub, &camera).await.unwrap();
        tokio::time::sleep(Duration::from_secs(10)).await;
        assert!(hub.device("climate_sensor").unwrap().state["co2"] == 1800.0 && hub.device("camera").unwrap().state["motion"] == true);
        let empty = Device { state: Map::new(), ..camera.clone() };
        let away = demo.snapshot(&hub, &empty).await.unwrap();
        assert!(there != away && [there, away].iter().all(|jpeg| jpeg.starts_with(&[0xff, 0xd8])));
        assert_eq!(demo.clip(&hub, &camera, 5).await.unwrap()[4..8], *b"ftyp");
        demo.detach(&hub, &camera).await;
        assert_eq!(demo.tasks.lock().await.len(), kinds.len() - 1);
    }

    #[test]
    fn a_new_virtual_device_has_two_weeks_in_detail_and_five_years_by_the_hour() {
        let hub = Hub::new(crate::db::Db::memory(), std::env::temp_dir()).unwrap();
        for (kind, counts) in [("washer", "energy"), ("solar", "energy"), ("water_meter", "water"), ("thermostat", "")] {
            let d = json!({"id": kind, "name": "x", "kind": kind, "adapter": "demo", "key": kind, "capabilities": capabilities(kind), "state": {}});
            let d = Device { config: Value::Null, ..serde_json::from_value(d).unwrap() };
            backfill(&hub, &d).unwrap();
            let count = |table: &str, more: &str| -> i64 {
                hub.db.lock().query_row(&format!("SELECT count(*) FROM {table} WHERE device_id=?1 {more}"), [kind], |r| r.get(0)).unwrap()
            };
            assert!(count("samples", "") >= 14 * 48, "{kind}");
            assert_eq!(count("energy", &format!("AND cap='{counts}'")) > 15_000, !counts.is_empty(), "{kind}");
        }
    }

    #[tokio::test]
    async fn a_virtual_lamp_that_is_told_how_to_shine_shines() {
        let hub = Hub::new(crate::db::Db::memory(), std::env::temp_dir()).unwrap();
        let d = json!({"id":"l","name":"Lamp","key":"light-1","kind":"light","adapter":"demo","model":null,"online":true,"lastSeen":null,"state":{"on":false,"brightness":80},"capabilities":capabilities("light")});
        hub.insert_for_test(serde_json::from_value(d).unwrap());
        for (cap, v, on) in
            [("brightness", json!(50), true), ("on", json!(false), false), ("color", json!("#ff0000"), true), ("brightness", json!(0), false)]
        {
            Demo::default().command(&hub, &hub.device("l").unwrap(), cap, &v).await.unwrap();
            let s = hub.device("l").unwrap().state;
            assert_eq!((&s["on"], s["power"].as_f64() > Some(0.)), (&json!(on), on), "{cap}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_virtual_gate_takes_its_time_and_can_be_stopped() {
        let hub = Hub::new(crate::db::Db::memory(), std::env::temp_dir()).unwrap();
        let d = json!({"id":"g","name":"Gate","key":"gate-1","kind":"gate","adapter":"demo","model":null,"online":true,"lastSeen":null,"state":initial("gate", 1),"capabilities":capabilities("gate")});
        hub.insert_for_test(serde_json::from_value(d).unwrap());
        let demo = Demo::default();
        let told = async |action: &str, sec: u64| {
            demo.command(&hub, &hub.device("g").unwrap(), "action", &json!(action)).await.unwrap();
            tokio::time::sleep(Duration::from_millis(sec * 1000 + 500)).await;
            let s = hub.device("g").unwrap().state;
            (s["status"].as_str().unwrap().to_string(), s["position"].as_f64().unwrap())
        };
        assert_eq!(told("open", 3).await, ("opening".into(), 30.0));
        assert_eq!(told("stop", 2).await, ("stopped".into(), 30.0));
        assert_eq!(told("open", 9).await, ("open".into(), 100.0));
        assert_eq!(told("close", 12).await, ("closed".into(), 0.0));
        // The hub is switched off while it moves.
        told("open", 3).await;
        let d = hub.device("g").unwrap();
        demo.detach(&hub, &d).await;
        demo.attach(&hub, &d).await.unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        let s = hub.device("g").unwrap().state;
        assert_eq!((&s["status"], &s["position"]), (&json!("stopped"), &d.state["position"]));
    }

    #[test]
    fn grid_covers_exactly_what_sun_and_battery_do_not() {
        for i in 0..200 {
            let t = 1_798_000_000 + i * 700;
            let load = house_load(t) + 500.0;
            let v = |k, c| value(k, c, 1, t, load).unwrap();
            // import = load + charging − solar
            assert_eq!(v("meter", "power"), load + v("battery", "power") - v("solar", "power"));
        }
    }
}
