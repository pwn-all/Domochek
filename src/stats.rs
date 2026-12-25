//! Questions about the past: history of one value, energy balance and cost, and things worth telling the owner.

use crate::{
    hub::{Hub, now_ms},
    model::Device,
    recorder::{channel, hour_start},
};
use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, Datelike, Days, Local, Months, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike};
use rusqlite::params;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// 30-minute points for numbers, every change for the rest. Times are unix ms.
pub fn history(hub: &Hub, device: &str, cap: &str, from: i64, to: i64) -> Result<Value> {
    hub.save_history()?;
    let c = hub.db.lock();
    let mut q = c.prepare("SELECT t, CASE n WHEN 0 THEN (min+max)/2 ELSE sum/n END, min, max FROM samples WHERE device_id=?1 AND cap=?2 AND t BETWEEN ?3 AND ?4 ORDER BY t")?;
    let points = q
        .query_map(params![device, cap, from / 1000, to / 1000], |r| {
            Ok(json!({ "t": r.get::<_, i64>(0)? * 1000, "avg": r.get::<_, f64>(1)?, "min": r.get::<_, f64>(2)?, "max": r.get::<_, f64>(3)? }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut q = c.prepare("SELECT t, value FROM changes WHERE device_id=?1 AND cap=?2 AND t BETWEEN ?3 AND ?4 ORDER BY t DESC LIMIT 5000")?;
    let mut changes = q
        .query_map(params![device, cap, from, to], |r| {
            Ok(json!({ "t": r.get::<_, i64>(0)?, "value": serde_json::from_str::<Value>(&r.get::<_, String>(1)?).unwrap_or_default() }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    changes.reverse();
    Ok(json!({ "points": points, "changes": changes }))
}

#[derive(Debug, Default, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Balance {
    pub t: i64,
    pub import: f64,
    pub export: f64,
    pub solar: f64,
    /// The part of `solar` that stayed at home, and what it would have cost from the grid.
    pub own: f64,
    pub saved: f64,
    pub charge: f64,
    pub discharge: f64,
    pub consumption: f64,
    pub cost: f64,
    pub income: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Energy {
    /// Without a main meter, consumption is only the sum of the devices that measure themselves.
    pub has_meter: bool,
    pub buckets: Vec<Balance>,
    pub total: Balance,
    pub devices: Vec<DeviceEnergy>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceEnergy {
    pub device_id: String,
    pub kwh: f64,
    pub cost: f64,
}

fn bucket_start(t: DateTime<Local>, group: &str) -> Result<i64> {
    let date = match group {
        "hour" => return Ok(hour_start(t.timestamp())),
        "day" => t.date_naive(),
        "month" => t.date_naive().with_day(1).unwrap(),
        _ => bail!("group must be hour, day or month"),
    };
    Ok(moment(date.and_time(NaiveTime::MIN)))
}

/// Seconds of a local wall-clock time. An hour skipped when clocks change stands for the one after it.
fn moment(t: NaiveDateTime) -> i64 {
    let at = |t| Local.from_local_datetime(&t).earliest();
    at(t).or_else(|| at(t + chrono::Duration::hours(1))).map_or_else(|| t.and_utc().timestamp(), |d| d.timestamp())
}

/// The same for the present. Of an hour that comes twice this is the second one, so that nothing counted yet is left out.
fn present(now: NaiveDateTime) -> i64 {
    Local.from_local_datetime(&now).latest().map_or_else(|| moment(now), |d| d.timestamp())
}

#[derive(Serialize)]
pub struct Slot {
    /// Wall-clock time at the hub: a phone in another time zone must not shift the days.
    local: String,
    #[serde(flatten)]
    balance: Balance,
}

/// Energy for a period as people mean it, with every slot filled and the use in the same stretch before.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub has_meter: bool,
    pub buckets: Vec<Slot>,
    pub total: Balance,
    pub devices: Vec<DeviceEnergy>,
    pub before: Balance,
    /// The same days of a month one year earlier; zero for other periods.
    pub year_ago: Balance,
    pub volumes: Vec<Volume>,
    /// The date at the hub, and the first one on which it counted electricity, solar, water and gas.
    pub today: String,
    pub since: BTreeMap<&'static str, String>,
}

/// What one water or gas meter counted in the same slots, in cubic metres.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Volume {
    pub device_id: String,
    pub cap: &'static str,
    pub total: f64,
    pub cost: f64,
    pub before: f64,
    pub year_ago: f64,
    pub buckets: Vec<f64>,
    pub costs: Vec<f64>,
}

/// One entry for every meter there is, always in the same order.
fn volumes(hub: &Hub, slots: &[i64], to: i64) -> Result<Vec<Volume>> {
    let mut out = vec![];
    // The meter has already counted what runs through the valve behind it.
    let metered = hub.devices().iter().any(|d| d.kind == "water_meter");
    for d in hub.devices().into_iter().filter(|d| d.kind != "valve" || !metered) {
        for cap in ["water", "gas"].into_iter().filter(|cap| d.capabilities.iter().any(|c| channel(&c.id).0 == *cap)) {
            let (mut buckets, mut costs) = (vec![0.0; slots.len()], vec![0.0; slots.len()]);
            let c = hub.db.lock();
            let mut q = c.prepare_cached("SELECT t, kwh, cost FROM energy WHERE device_id=?1 AND cap=?2 AND t >= ?3 AND t < ?4")?;
            let mut rows = q.query(params![d.id, cap, slots.first().unwrap_or(&to), to])?;
            while let Some(r) = rows.next()? {
                let i = slots.partition_point(|s| *s <= r.get(0).unwrap_or(0)).max(1) - 1;
                buckets[i] += r.get::<_, f64>(1)?;
                costs[i] += r.get::<_, f64>(2)?;
            }
            let (total, cost) = (buckets.iter().sum(), costs.iter().sum());
            out.push(Volume { device_id: d.id.clone(), cap, total, cost, before: 0.0, year_ago: 0.0, buckets, costs });
        }
    }
    Ok(out)
}

#[derive(Clone, Copy)]
enum Step {
    Days(u64),
    Months(u32),
}

struct Period {
    start: NaiveDateTime,
    end: NaiveDateTime,
    /// How far back the period before it begins.
    step: Step,
    group: &'static str,
}

fn back(t: NaiveDateTime, step: Step) -> NaiveDateTime {
    match step {
        Step::Days(n) => t - Days::new(n),
        Step::Months(n) => t - Months::new(n),
    }
}

impl Period {
    /// The stretch up to now ("the last 30 days") or, with a date, the calendar period this date is in.
    fn new(range: &str, at: Option<NaiveDate>, now: NaiveDateTime) -> Result<Self> {
        ensure!(at.is_none_or(|d| (2000..2100).contains(&d.year())), "the date is out of range");
        let month = |d: NaiveDate| d.with_day(1).unwrap();
        let january = |d: NaiveDate| month(d).with_month(1).unwrap();
        let today = now.date();
        let (first, step, group) = match (range, at) {
            ("day", _) => (at.unwrap_or(today), Step::Days(1), "hour"),
            ("week", None) => (today - Days::new(6), Step::Days(7), "day"),
            ("month", None) => (today - Days::new(29), Step::Days(30), "day"),
            ("year", None) => (month(today) - Months::new(11), Step::Months(12), "month"),
            ("month", Some(d)) => (month(d), Step::Months(1), "day"),
            ("year", Some(d)) => (january(d), Step::Months(12), "month"),
            ("years", Some(d)) => (january(d) - Months::new(48), Step::Months(60), "month"),
            _ => bail!("range must be day, week, month or year; with a date day, month, year or years"),
        };
        let start = first.and_time(NaiveTime::MIN);
        let end = match (at, step) {
            (None, _) => now + chrono::Duration::seconds(1),
            (_, Step::Days(n)) => start + Days::new(n),
            (_, Step::Months(n)) => start + Months::new(n),
        };
        Ok(Self { start, end, step, group })
    }

    fn slots(&self) -> Vec<i64> {
        let from = |f: &dyn Fn(u32) -> NaiveDateTime| (0..).map(f).take_while(|t| *t < self.end).map(moment).collect();
        match self.group {
            "hour" => (moment(self.start)..moment(self.end)).step_by(3600).collect(),
            "day" => from(&|i| self.start + Days::new(i.into())),
            _ => from(&|i| self.start + Months::new(i)),
        }
    }

    /// Everything counted in it so far, slot by slot.
    fn read(&self, hub: &Hub, now: NaiveDateTime) -> Result<(Energy, Vec<Slot>, Vec<Volume>)> {
        let (slots, to) = (self.slots(), moment(self.end).min(present(now) + 1));
        let mut e = energy(hub, moment(self.start) * 1000, to * 1000, self.group)?;
        let mut found: BTreeMap<i64, Balance> = std::mem::take(&mut e.buckets).into_iter().map(|b| (b.t, b)).collect();
        let buckets = slots.iter().map(|t| Slot {
            local: Local.timestamp_opt(*t, 0).unwrap().format("%Y-%m-%dT%H:%M").to_string(),
            balance: found.remove(&(t * 1000)).unwrap_or(Balance { t: t * 1000, ..Default::default() }),
        });
        Ok((e, buckets.collect(), volumes(hub, &slots, to)?))
    }
}

pub fn report(hub: &Hub, range: &str, at: Option<NaiveDate>, now: NaiveDateTime) -> Result<Report> {
    let p = Period::new(range, at, now)?;
    let (e, buckets, mut volumes_now) = p.read(hub, now)?;
    let since = first_hours(hub)?;
    // A period that is not over yet is compared with as much of the other one, and never with one that was counted only in part.
    let earlier = |step: Step| -> Result<(Balance, Vec<Volume>)> {
        let (from, to) = (moment(back(p.start, step)), moment(back(p.end.min(now), step)));
        let whole = |name: &str| since.get(name).is_some_and(|t| *t <= from);
        let mut balance = energy(hub, from * 1000, to * 1000, "month")?.total;
        if !whole("electricity") {
            balance = Balance::default();
        } else if !whole("solar") {
            (balance.solar, balance.own, balance.saved) = (0.0, 0.0, 0.0);
        }
        let mut volumes = volumes(hub, &[from], to)?;
        volumes.iter_mut().filter(|v| !whole(v.cap)).for_each(|v| v.total = 0.0);
        Ok((balance, volumes))
    };
    let (before, volumes_before) = earlier(p.step)?;
    let mut year_ago = Balance::default();
    for (v, b) in volumes_now.iter_mut().zip(volumes_before) {
        v.before = b.total;
    }
    if at.is_some() && range == "month" {
        let (balance, volumes) = earlier(Step::Months(12))?;
        year_ago = balance;
        for (v, b) in volumes_now.iter_mut().zip(volumes) {
            v.year_ago = b.total;
        }
    }
    Ok(Report {
        has_meter: e.has_meter,
        buckets,
        total: e.total,
        devices: e.devices,
        before,
        year_ago,
        volumes: volumes_now,
        today: now.date().to_string(),
        since: since.iter().map(|(name, t)| (*name, Local.timestamp_opt(*t, 0).unwrap().date_naive().to_string())).collect(),
    })
}

/// Since when the hub has counted each thing.
fn first_hours(hub: &Hub) -> Result<BTreeMap<&'static str, i64>> {
    // Before the database, as everywhere: the other way round two threads could wait for each other for ever.
    let devices = hub.devices();
    let c = hub.db.lock();
    // One step along the primary key for each counter, instead of reading the whole table.
    let mut q = c.prepare_cached("SELECT min(t) FROM energy WHERE device_id=?1 AND cap=?2")?;
    let mut first = BTreeMap::new();
    for d in devices {
        for cap in ["energy", "energy_export", "water", "gas"] {
            let Some(t) = q.query_row(params![d.id, cap], |r| r.get::<_, Option<i64>>(0))? else { continue };
            let names: &[_] = match cap {
                "water" => &["water"],
                "gas" => &["gas"],
                _ if d.kind == "solar" => &["solar", "electricity"],
                _ => &["electricity"],
            };
            for name in names {
                first.entry(*name).and_modify(|x: &mut i64| *x = t.min(*x)).or_insert(t);
            }
        }
    }
    Ok(first)
}

/// The same period as a table: one row per slot of `group`, from the first one that has anything in it.
/// Russian spreadsheets read a decimal comma, and a semicolon between the columns.
pub fn csv(hub: &Hub, of: &str, range: &str, at: Option<NaiveDate>, group: &str, ru: bool, now: NaiveDateTime) -> Result<String> {
    let mut p = Period::new(range, at, now)?;
    p.group = ["hour", "day", "month"].into_iter().find(|g| *g == group).context("step must be hour, day or month")?;
    let (_, rows, volumes) = p.read(hub, now)?;
    let currency = hub.settings().currency.clone();
    let money = |en: &str, name: &str| format!("{}, {currency}", if ru { name } else { en });
    let kwh = |en: &str, name: &str| if ru { format!("{name}, кВт·ч") } else { format!("{en}, kWh") };
    let each = |f: fn(&Balance) -> f64| rows.iter().map(|r| f(&r.balance)).collect::<Vec<_>>();
    let mut columns: Vec<(String, Vec<f64>)> = match of {
        "electricity" => vec![
            (kwh("Used", "Израсходовано"), each(|b| b.consumption)),
            (kwh("From the grid", "Из сети"), each(|b| b.import)),
            (kwh("From the sun", "От солнца"), each(|b| b.solar)),
            (kwh("From the battery", "Из аккумулятора"), each(|b| b.discharge)),
            (kwh("Into the battery", "В аккумулятор"), each(|b| b.charge)),
            (kwh("To the grid", "В сеть"), each(|b| b.export)),
            (money("Cost", "Стоимость"), each(|b| b.cost)),
            (money("Earned by export", "Заработано на отдаче"), each(|b| b.income)),
        ],
        "solar" => vec![
            (kwh("Produced", "Выработано"), each(|b| b.solar)),
            (kwh("Used at home", "Потрачено дома"), each(|b| b.own)),
            (kwh("To the grid", "В сеть"), each(|b| b.solar - b.own)),
            (money("Saved", "Сэкономлено"), each(|b| b.saved)),
            (money("Earned by export", "Заработано на отдаче"), each(|b| b.income)),
        ],
        "water" | "gas" => {
            let mine: Vec<_> = volumes.into_iter().filter(|v| v.cap == of).collect();
            let costs = (0..rows.len()).map(|i| mine.iter().map(|v| v.costs[i]).sum()).collect();
            let name = |v: &Volume| hub.device(&v.device_id).map_or(String::new(), |d| d.name);
            let unit = if ru { "м³" } else { "m³" };
            mine.iter().map(|v| (format!("{}, {unit}", name(v)), v.buckets.clone())).chain([(money("Cost", "Стоимость"), costs)]).collect()
        }
        _ => bail!("no such statistics"),
    };
    // What this home does not have at all, such as a battery, gets no column.
    let mut first = true;
    columns.retain(|(_, v)| std::mem::take(&mut first) || v.iter().any(|x| *x > 0.0));

    let line = |cells: Vec<String>| cells.join(if ru { ";" } else { "," }) + "\r\n";
    // The mark at the start tells Excel that this is UTF-8.
    let mut out = String::from("\u{feff}");
    out += &line([if ru { "Время" } else { "Time" }].into_iter().chain(columns.iter().map(|(name, _)| name.as_str())).map(cell).collect());
    let empty = |i: &usize| columns.iter().all(|(_, v)| v[*i] == 0.0);
    for i in (0..rows.len()).skip_while(empty).take_while(|i| rows[*i].balance.t / 1000 <= present(now)) {
        let length = match p.group {
            "hour" => 16,
            "day" => 10,
            _ => 7,
        };
        let number = |(_, v): &(String, Vec<f64>)| if ru { format!("{:.3}", v[i]).replace('.', ",") } else { format!("{:.3}", v[i]) };
        out += &line([rows[i].local[..length].replace('T', " ")].into_iter().chain(columns.iter().map(number)).collect());
    }
    Ok(out)
}

/// A name as one cell. Devices bring their own names: one that starts like a formula must stay text.
fn cell(text: &str) -> String {
    let guard = if text.starts_with(['=', '+', '-', '@', '\t', '\r']) { "'" } else { "" };
    format!("\"{guard}{}\"", text.replace('"', "\"\""))
}

pub fn energy(hub: &Hub, from: i64, to: i64, group: &str) -> Result<Energy> {
    hub.save_history()?;
    let all = hub.devices();
    // One query per device along the primary key: a long report never holds the database for long.
    let read = |id: &str, each: &mut dyn FnMut(bool, i64, f64, f64)| -> Result<()> {
        let c = hub.db.lock();
        let mut q = c.prepare_cached(
            "SELECT cap='energy_export', t, kwh, cost FROM energy WHERE device_id=?1 AND cap IN ('energy', 'energy_export') AND t >= ?2 AND t < ?3",
        )?;
        let mut rows = q.query(params![id, from / 1000, to / 1000])?;
        while let Some(r) = rows.next()? {
            each(r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
        }
        Ok(())
    };
    // The past before the main meter came stays what it was: the sum of what measured itself.
    let mut metered_from: Option<i64> = None;
    for d in all.iter().filter(|d| d.kind == "meter") {
        let first: Option<i64> =
            hub.db.lock().query_row("SELECT min(t) FROM energy WHERE device_id=?1 AND cap IN ('energy', 'energy_export')", [&d.id], |r| r.get(0))?;
        metered_from = metered_from.into_iter().chain(first).min();
    }
    let metered = |t: i64| metered_from.is_some_and(|m| t >= m);

    let mut hours: BTreeMap<i64, Balance> = BTreeMap::new();
    let mut devices = vec![];
    for d in &all {
        let (mut used, mut paid) = (0.0, 0.0);
        read(&d.id, &mut |export, t, kwh, cost| match (d.kind.as_str(), export) {
            ("meter", false) => {
                let h = hours.entry(t).or_default();
                (h.import, h.cost) = (h.import + kwh, h.cost + cost);
            }
            ("meter", true) => {
                let h = hours.entry(t).or_default();
                (h.export, h.income) = (h.export + kwh, h.income + cost);
            }
            ("solar", false) => {
                let h = hours.entry(t).or_default();
                (h.solar, h.saved) = (h.solar + kwh, h.saved + cost);
            }
            ("battery", false) => hours.entry(t).or_default().charge += kwh,
            ("battery", true) => hours.entry(t).or_default().discharge += kwh,
            (_, false) => {
                (used, paid) = (used + kwh, paid + cost);
                if !metered(t) {
                    let h = hours.entry(t).or_default();
                    (h.consumption, h.cost) = (h.consumption + kwh, h.cost + cost);
                }
            }
            _ => {}
        })?;
        if used > 0.0 {
            devices.push(DeviceEnergy { device_id: d.id.clone(), kwh: used, cost: paid });
        }
    }
    devices.sort_by(|a, b| b.kwh.total_cmp(&a.kwh));

    // Balanced hour by hour and only then added up, so days and months agree with their hours.
    let mut buckets: BTreeMap<i64, Balance> = BTreeMap::new();
    let mut total = Balance { t: from, ..Default::default() };
    for (t, mut h) in hours {
        if metered(t) {
            h.consumption = (h.import + h.solar + h.discharge - h.charge - h.export).max(0.0);
        }
        if h.solar > 0.0 {
            h.own = (h.solar - h.export).max(0.0);
            h.saved *= h.own / h.solar;
        }
        let start = bucket_start(Local.timestamp_opt(t, 0).unwrap(), group)?;
        let b = buckets.entry(start).or_insert_with(|| Balance { t: start * 1000, ..Default::default() });
        for b in [b, &mut total] {
            b.import += h.import;
            b.export += h.export;
            b.solar += h.solar;
            b.own += h.own;
            b.saved += h.saved;
            b.charge += h.charge;
            b.discharge += h.discharge;
            b.consumption += h.consumption;
            b.cost += h.cost;
            b.income += h.income;
        }
    }
    Ok(Energy { has_meter: metered(to / 1000), buckets: buckets.into_values().collect(), total, devices })
}

/// One finding; the browser turns `code` and `values` into a sentence in the owner's language.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Insight {
    pub code: &'static str,
    /// info | warning | alarm
    pub level: &'static str,
    pub device_id: Option<String>,
    pub values: Value,
}

/// Percent at which something wants to be refilled or emptied.
const LEVELS: &[(&str, f64, &str)] = &[
    ("soil_moisture", 15.0, "soil_dry"),
    ("food", 10.0, "food_low"),
    ("litter", 10.0, "litter_low"),
    ("water_level", 10.0, "water_low"),
    ("liquid", 10.0, "liquid_low"),
    ("beans", 10.0, "beans_low"),
    ("waste", 95.0, "empty_it"),
    ("tank", 95.0, "empty_it"),
];

pub fn insights(hub: &Hub) -> Result<Vec<Insight>> {
    hub.save_history()?;
    let now = now_ms();
    let devices = hub.devices();
    let rooms = hub.rooms()?;
    let mut out = vec![];
    let mut add = |code, level, d: Option<&Device>, values| out.push(Insight { code, level, device_id: d.map(|d| d.id.clone()), values });
    let num = |d: &Device, k: &str| d.state.get(k).and_then(Value::as_f64);
    let is = |d: &Device, k: &str| d.state.get(k).and_then(Value::as_bool) == Some(true);

    for d in &devices {
        for danger in ["leak", "smoke", "gas_leak"].into_iter().filter(|k| is(d, k)) {
            add(danger, "alarm", Some(d), json!({}));
        }
        if !d.online && d.last_seen.is_some_and(|t| now - t > 3_600_000) {
            add("offline", "warning", Some(d), json!({ "since": d.last_seen }));
        }
        if d.kind != "battery" && num(d, "battery").is_some_and(|b| b <= 15.0) {
            add("battery_low", "warning", Some(d), json!({ "percent": num(d, "battery") }));
        }
        for (cap, limit, code) in LEVELS {
            if num(d, cap).is_some_and(|v| if *code == "empty_it" { v >= *limit } else { v <= *limit }) {
                add(
                    code,
                    if *code == "empty_it" || *cap == "soil_moisture" { "warning" } else { "info" },
                    Some(d),
                    json!({ "percent": num(d, cap) }),
                );
            }
        }
        if d.state.get("status").and_then(Value::as_str) == Some("error") {
            add("fault", "warning", Some(d), json!({}));
        }
        if d.online && d.kind != "weather" {
            if num(d, "co2").is_some_and(|v| v >= 1200.0) {
                add("co2_high", "warning", Some(d), json!({ "ppm": num(d, "co2") }));
            }
            let humid = day_mean(hub, &d.id, "humidity", now)?;
            if humid.is_some_and(|h| h >= 65.0) {
                add("humidity_high", "warning", Some(d), json!({ "percent": humid.map(f64::round) }));
            }
        }
        // An open window in a room that is being heated.
        if d.kind == "contact" && is(d, "contact") {
            let same_room = |o: &&Device| rooms.get(&o.id).is_some_and(|r| r.is_some() && Some(r) == rooms.get(&d.id));
            let heater = devices.iter().filter(same_room).find(|o| {
                matches!(o.kind.as_str(), "thermostat" | "heater")
                    && o.state.get("on") != Some(&Value::Bool(false))
                    && o.state.get("mode").and_then(Value::as_str) != Some("off")
                    && num(o, "target_temperature") > num(o, "temperature")
            });
            if heater.is_some() {
                add("open_while_heating", "warning", Some(d), json!({}));
            }
        }
    }

    // What the house draws while everyone sleeps, from the quietest hour of each of the last 7 nights.
    let past = energy(hub, now - 14 * 86_400_000, now, "hour")?.buckets;
    let mut nights: BTreeMap<i64, f64> = BTreeMap::new();
    for b in past.iter().filter(|b| now - b.t < 7 * 86_400_000) {
        let t = Local.timestamp_millis_opt(b.t).unwrap();
        if (1..5).contains(&t.hour()) && b.consumption > 0.0 {
            let n = nights.entry(t.num_days_from_ce() as i64).or_insert(f64::MAX);
            *n = n.min(b.consumption);
        }
    }
    if nights.len() >= 3 {
        let watts = median(nights.into_values().collect()) * 1000.0;
        let yearly = watts / 1000.0 * 8766.0 * hub.settings().tariff.price;
        if watts >= 50.0 {
            add("base_load", "info", None, json!({ "watts": watts.round(), "yearlyCost": yearly.round() }));
        }
    }

    // Today against the same hours of the previous days.
    let hour_now = Local::now().hour();
    let mut days: BTreeMap<i32, f64> = BTreeMap::new();
    for b in &past {
        let t = Local.timestamp_millis_opt(b.t).unwrap();
        if t.hour() < hour_now {
            *days.entry(t.num_days_from_ce()).or_default() += b.consumption;
        }
    }
    let today = days.remove(&Local::now().num_days_from_ce()).unwrap_or(0.0);
    if days.len() >= 5 && hour_now >= 6 {
        let usual = median(days.into_values().collect());
        if usual > 0.5 && today > usual * 1.4 {
            add("usage_high", "warning", None, json!({ "percent": ((today / usual - 1.0) * 100.0).round(), "kwh": today, "usual": usual }));
        } else if usual > 0.5 && today < usual * 0.7 {
            add("usage_low", "info", None, json!({ "percent": ((1.0 - today / usual) * 100.0).round(), "kwh": today, "usual": usual }));
        }
    }
    let rank = |l: &str| ["alarm", "warning", "info"].iter().position(|x| *x == l);
    out.sort_by_key(|i| rank(i.level));
    Ok(out)
}

fn day_mean(hub: &Hub, device: &str, cap: &str, now: i64) -> Result<Option<f64>> {
    let sql = "SELECT sum(sum)/sum(n) FROM samples WHERE device_id=?1 AND cap=?2 AND t >= ?3 HAVING count(*) >= 24 AND sum(n) > 0";
    let c = hub.db.lock();
    let mut q = c.prepare_cached(sql)?;
    let mut rows = q.query(params![device, cap, now / 1000 - 86_400])?;
    Ok(match rows.next()? {
        Some(r) => r.get(0)?,
        None => None,
    })
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use serde_json::Map;

    fn device(hub: &Hub, id: &str, kind: &str, state: Value) {
        if hub.device(id).is_some() {
            return;
        }
        let d = Device {
            id: id.into(),
            name: id.into(),
            kind: kind.into(),
            adapter: "test".into(),
            model: None,
            key: id.into(),
            config: Value::Null,
            capabilities: vec![],
            price: None,
            online: true,
            last_seen: Some(now_ms()),
            state: state.as_object().cloned().unwrap_or(Map::new()),
        };
        hub.insert_for_test(d);
    }
    fn used(hub: &Hub, id: &str, cap: &str, t: i64, kwh: f64, cost: f64) {
        hub.db.lock().execute("INSERT INTO energy VALUES(?1,?2,?3,?4,?5)", params![id, cap, t, kwh, cost]).unwrap();
    }

    #[tokio::test]
    async fn a_main_meter_replaces_the_sum_of_plugs() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        device(&hub, "plug", "plug", json!({}));
        used(&hub, "plug", "energy", 3600, 2.0, 0.6);
        let e = energy(&hub, 0, 100_000_000, "hour").unwrap();
        assert_eq!((e.has_meter, e.total.consumption, e.total.cost), (false, 2.0, 0.6));

        for (id, kind, cap, kwh, cost) in [
            ("grid", "meter", "energy", 5.0, 1.5),
            ("grid", "meter", "energy_export", 1.0, 0.1),
            ("pv", "solar", "energy", 4.0, 1.2),
            ("bat", "battery", "energy", 2.0, 0.6),
            ("bat", "battery", "energy_export", 1.5, 0.1),
        ] {
            device(&hub, id, kind, json!({}));
            used(&hub, id, cap, 3600, kwh, cost);
        }
        let e = energy(&hub, 0, 100_000_000, "hour").unwrap();
        // 5 in + 4 sun + 1.5 discharged − 2 charged − 1 out
        assert_eq!((e.has_meter, e.total.consumption, e.total.cost, e.total.income), (true, 7.5, 1.5, 0.1));
        assert_eq!(e.devices.len(), 1, "only real consumers are listed");
        assert!(energy(&hub, 0, 100_000_000, "week").is_err());
    }

    #[tokio::test]
    async fn the_past_does_not_change_when_a_meter_arrives() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let hour = |h: i64| hour_start(1_800_000_000) + h * 3600;
        let total = || energy(&hub, hour(0) * 1000, hour(48) * 1000, "day").unwrap().total;
        device(&hub, "plug", "plug", json!({}));
        used(&hub, "plug", "energy", hour(1), 2.0, 0.6);
        device(&hub, "grid", "meter", json!({}));
        assert_eq!(total().consumption, 2.0, "a meter without readings changes nothing");
        used(&hub, "grid", "energy", hour(5), 3.0, 0.9);
        used(&hub, "plug", "energy", hour(5), 1.0, 0.3);
        assert_eq!((total().consumption, total().cost), (5.0, 1.5));
        // Export in one hour must not eat the consumption of another.
        device(&hub, "pv", "solar", json!({}));
        used(&hub, "grid", "energy_export", hour(6), 1.0, 0.1);
        used(&hub, "pv", "energy", hour(7), 1.0, 0.0);
        assert_eq!(total().consumption, 6.0);
    }

    #[tokio::test]
    async fn finds_an_open_window_only_in_the_heated_room() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        device(&hub, "window", "contact", json!({ "contact": true }));
        device(&hub, "heat", "thermostat", json!({ "mode": "heat", "temperature": 19.0, "target_temperature": 21.0 }));
        let home = |room: &str| crate::plan::sample(&[("window", "contact", "bed"), ("heat", "thermostat", room)]);
        hub.save_home(0, home("bed")).unwrap();
        assert!(insights(&hub).unwrap().iter().any(|i| i.code == "open_while_heating"));
        hub.save_home(1, home("kitchen")).unwrap();
        assert!(!insights(&hub).unwrap().iter().any(|i| i.code == "open_while_heating"));
    }

    #[tokio::test]
    async fn says_what_to_refill_and_what_to_empty() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        device(&hub, "pot", "planter", json!({ "soil_moisture": 9.0, "water_level": 60.0 }));
        device(&hub, "robot", "vacuum", json!({ "waste": 97.0, "status": "error" }));
        device(&hub, "feeder", "feeder", json!({ "food": 40.0 }));
        let codes: Vec<_> = insights(&hub).unwrap().into_iter().map(|i| (i.code, i.device_id.unwrap())).collect();
        for want in [("soil_dry", "pot"), ("empty_it", "robot"), ("fault", "robot")] {
            assert!(codes.contains(&(want.0, want.1.into())), "{codes:?}");
        }
        assert_eq!(codes.len(), 3, "{codes:?}");
    }

    #[tokio::test]
    async fn a_report_fills_every_slot_and_compares_with_the_period_before() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let at = |s: &str| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap();
        device(&hub, "plug", "plug", json!({}));
        for (t, kwh) in
            [("2026-10-25 12:00", 2.0), ("2026-10-20 00:00", 1.0), ("2026-10-18 23:00", 4.0), ("2025-10-01 00:00", 8.0), ("2024-10-31 12:00", 32.0)]
        {
            used(&hub, "plug", "energy", moment(at(t)), kwh, 0.0);
        }
        // The night when Europe turns the clocks back lies inside this week.
        let now = at("2026-10-26 09:30");
        let week = report(&hub, "week", None, now).unwrap();
        assert_eq!((week.buckets.len(), week.total.consumption, week.before.consumption), (7, 3.0, 4.0));
        assert_eq!(week.buckets.iter().map(|b| b.balance.consumption).sum::<f64>(), 3.0, "nothing falls between the slots");
        assert_eq!(week.buckets[5].local, "2026-10-25T00:00");
        let year = report(&hub, "year", None, now).unwrap();
        assert_eq!((year.buckets.len(), year.total.consumption, year.before.consumption), (12, 7.0, 8.0));
        assert_eq!(report(&hub, "day", None, now).unwrap().buckets.len(), 10);
        assert!(report(&hub, "decade", None, now).is_err());
        assert!(report(&hub, "day", "9999-12-31".parse().ok(), now).is_err());
    }

    #[tokio::test]
    async fn any_month_or_year_can_be_opened_and_compared() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let at = |s: &str| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap();
        device(&hub, "plug", "plug", json!({}));
        for (t, kwh) in [
            ("2022-01-01 00:00", 1.0),
            ("2025-10-20 23:00", 2.0),
            ("2025-10-26 23:00", 64.0),
            ("2026-09-30 23:00", 4.0),
            ("2026-10-01 00:00", 8.0),
            ("2026-10-26 09:00", 16.0),
        ] {
            used(&hub, "plug", "energy", moment(at(t)), kwh, kwh / 2.0);
        }
        let now = at("2026-10-26 09:30");
        let open = |range: &str, date: &str| report(&hub, range, Some(date.parse().unwrap()), now).unwrap();
        let october = open("month", "2026-10-17");
        assert_eq!((october.buckets.len(), october.total.consumption, october.total.cost), (31, 24.0, 12.0));
        assert_eq!(october.before.consumption, 0.0, "23:00 on the 30th is later in the month than now");
        assert_eq!(october.year_ago.consumption, 2.0, "and so is the evening of the 26th a year ago");
        assert_eq!((october.today.as_str(), october.since["electricity"].as_str()), ("2026-10-26", "2022-01-01"));
        let september = open("month", "2026-09-01");
        assert_eq!((september.buckets.len(), september.total.consumption, september.before.consumption), (30, 4.0, 0.0));
        assert_eq!((open("year", "2025-05-05").buckets.len(), open("year", "2025-05-05").total.consumption), (12, 66.0));
        let all = open("years", "2026-10-26");
        assert_eq!(open("year", "2022-10-26").before.consumption, 0.0, "nothing was counted before 2022, which is not the same as nothing used");
        assert_eq!((all.buckets.len(), all.buckets[0].local.as_str(), all.total.consumption), (60, "2022-01-01T00:00", 95.0));
        assert_eq!(all.buckets.iter().map(|b| b.balance.consumption).sum::<f64>(), 95.0, "nothing falls between the slots");
        assert_eq!(open("day", "2026-10-26").buckets.len(), 24, "a day is drawn whole");
    }

    #[tokio::test]
    async fn solar_saves_what_the_house_used_itself() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        for (id, kind) in [("grid", "meter"), ("pv", "solar")] {
            device(&hub, id, kind, json!({}));
        }
        // Noon: 4 kWh worth 1.20, a quarter of it sold. Night: a battery sells what is not from this hour's sun.
        for (id, cap, t, kwh, cost) in
            [("pv", "energy", 3600, 4.0, 1.2), ("grid", "energy_export", 3600, 1.0, 0.1), ("grid", "energy_export", 90_000, 2.0, 0.2)]
        {
            used(&hub, id, cap, t, kwh, cost);
        }
        let e = energy(&hub, 0, 100_000_000, "month").unwrap().total;
        assert_eq!((e.solar, e.own, (e.saved * 100.0).round()), (4.0, 3.0, 90.0));
    }

    #[tokio::test]
    async fn a_table_opens_in_both_kinds_of_spreadsheet() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let at = |s: &str| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap();
        device(&hub, "plug", "plug", json!({}));
        used(&hub, "plug", "energy", moment(at("2026-10-25 12:00")), 1234.5, 0.25);
        let table = |of, group, ru| csv(&hub, of, "month", "2026-10-01".parse().ok(), group, ru, at("2026-10-26 09:30")).unwrap();
        assert_eq!(
            table("electricity", "day", false),
            "\u{feff}\"Time\",\"Used, kWh\",\"Cost, EUR\"\r\n2026-10-25,1234.500,0.250\r\n2026-10-26,0.000,0.000\r\n"
        );
        assert_eq!(
            table("electricity", "month", true),
            "\u{feff}\"Время\";\"Израсходовано, кВт·ч\";\"Стоимость, EUR\"\r\n2026-10;1234,500;0,250\r\n"
        );
        assert!(table("electricity", "hour", false).contains("\r\n2026-10-25 12:00,1234.500"));
        assert_eq!(table("water", "day", false).lines().count(), 1, "nothing counted, nothing invented");
        assert!(csv(&hub, "people", "month", None, "day", false, at("2026-10-26 09:30")).is_err());
        assert_eq!(cell("=HYPERLINK(\"x\")"), "\"'=HYPERLINK(\"\"x\"\")\"");
    }
}
