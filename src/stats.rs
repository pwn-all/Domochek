//! Questions about the past: history of one value, energy balance and cost, and things worth telling the owner.

use crate::{
    hub::Hub,
    model::Device,
    recorder::{channel, hour_start, hours_of, in_cubic},
};
use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, Datelike, Days, Local, Months, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, TimeZone, Timelike};
use rusqlite::params;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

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
    /// The part of `solar` that was sold. What neither this nor `own` tells went where nobody measured.
    pub sent: f64,
    /// The part of `solar` that stayed at home, and what it would have cost from the grid.
    pub own: f64,
    pub saved: f64,
    pub charge: f64,
    pub discharge: f64,
    pub consumption: f64,
    /// Where `consumption` came from: straight from the sun, out of the battery, or from where no main meter has told. The rest is the grid's.
    pub from_sun: f64,
    pub from_battery: f64,
    pub unmetered: f64,
    /// What `cost` was paid for: `import`, and before there was a main meter `consumption`.
    pub paid: f64,
    pub cost: f64,
    pub income: f64,
    /// The part of `income` that the sun has earned: a battery may sell too.
    pub sold: f64,
}

impl Balance {
    /// Without this share of another one.
    fn less(&mut self, o: &Balance, share: f64) {
        for (mine, its) in [
            (&mut self.import, o.import),
            (&mut self.export, o.export),
            (&mut self.solar, o.solar),
            (&mut self.sent, o.sent),
            (&mut self.own, o.own),
            (&mut self.saved, o.saved),
            (&mut self.charge, o.charge),
            (&mut self.discharge, o.discharge),
            (&mut self.consumption, o.consumption),
            (&mut self.from_sun, o.from_sun),
            (&mut self.from_battery, o.from_battery),
            (&mut self.unmetered, o.unmetered),
            (&mut self.paid, o.paid),
            (&mut self.cost, o.cost),
            (&mut self.income, o.income),
            (&mut self.sold, o.sold),
        ] {
            *mine -= its * share;
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Energy {
    /// Without a main meter, consumption is only the sum of the devices that measure themselves.
    pub has_meter: bool,
    pub buckets: Vec<Balance>,
    pub total: Balance,
    pub devices: Vec<DeviceEnergy>,
    /// What each solar device has produced; for the assistant.
    #[serde(skip)]
    pub panels: Vec<DeviceEnergy>,
    /// For how many full hours the main meter was silent.
    #[serde(skip)]
    missed: i64,
    /// Since when it counts.
    #[serde(skip)]
    metered: Option<i64>,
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
    #[serde(skip)]
    pub panels: Vec<DeviceEnergy>,
    pub before: Balance,
    /// The same days of a month one year earlier; zero for other periods.
    pub year_ago: Balance,
    pub volumes: Vec<Volume>,
    /// When it is no longer today at the hub, in milliseconds: a page may be in another time zone.
    pub until: i64,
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
fn volumes(hub: &Hub, slots: &[i64], from: i64, to: i64) -> Result<Vec<Volume>> {
    let mut out = vec![];
    let first = |d: &Device| -> Result<Option<i64>> {
        Ok(hub.db.lock().query_row("SELECT min(t) FROM energy WHERE device_id=?1 AND cap='water'", [&d.id], |r| r.get(0))?)
    };
    let mut devices = hub.devices();
    devices.sort_by(|a, b| a.id.cmp(&b.id));
    // The meter has already counted what runs through the valve behind it, but only since there is one.
    let metered = devices.iter().filter(|d| d.kind == "water_meter").map(first).collect::<Result<Vec<_>>>()?.into_iter().flatten().min();
    // What a meter has counted stays, also when a device without one has taken its place.
    let counted = |d: &Device, cap: &str| -> Result<bool> {
        Ok(hub.db.lock().query_row("SELECT EXISTS(SELECT 1 FROM energy WHERE device_id=?1 AND cap=?2)", [&d.id, cap], |r| r.get(0))?)
    };
    for d in devices {
        for cap in ["water", "gas"] {
            let to = match metered.filter(|_| d.kind == "valve" && cap == "water") {
                Some(m) if first(&d)?.is_none_or(|t| t >= m) => continue,
                Some(m) => m.min(to),
                None => to,
            };
            if !d.capabilities.iter().any(|c| channel(&c.id).0 == cap && in_cubic(c)) && !counted(&d, cap)? {
                continue;
            }
            let (mut buckets, mut costs) = (vec![0.0; slots.len()], vec![0.0; slots.len()]);
            let c = hub.db.lock();
            let mut q = c.prepare_cached("SELECT t, kwh, cost FROM energy WHERE device_id=?1 AND cap=?2 AND t >= ?3 AND t < ?4")?;
            let mut rows = q.query(params![d.id, cap, from, to])?;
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
    /// `end` in seconds.
    until: i64,
    /// How far back the period before it begins.
    step: Step,
    group: &'static str,
}

fn back(t: NaiveDateTime, step: Step) -> NaiveDateTime {
    match step {
        Step::Days(n) => t - Days::new(n),
        Step::Months(n) => {
            let then = t - Months::new(n);
            // The 31st of a shorter month is the end of it.
            if then.day() < t.day() { (then.date() + Days::new(1)).and_time(NaiveTime::MIN) } else { then }
        }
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
            ("week", Some(d)) => (d - Days::new(d.weekday().num_days_from_monday().into()), Step::Days(7), "day"),
            ("month", Some(d)) => (month(d), Step::Months(1), "day"),
            ("year", Some(d)) => (january(d), Step::Months(12), "month"),
            ("years", Some(d)) => (january(d) - Months::new(48), Step::Months(60), "month"),
            _ => bail!("range must be day, week, month or year; with a date also years"),
        };
        let start = first.and_time(NaiveTime::MIN);
        let end = match (at, step) {
            (None, _) => now + chrono::Duration::seconds(1),
            (_, Step::Days(n)) => start + Days::new(n),
            (_, Step::Months(n)) => start + Months::new(n),
        };
        Ok(Self { start, end, until: if at.is_none() { present(end) } else { moment(end) }, step, group })
    }

    fn slots(&self) -> Vec<i64> {
        let from = |f: &dyn Fn(u32) -> NaiveDateTime| (0..).map(f).take_while(|t| *t < self.end).map(moment).collect();
        match self.group {
            "hour" => (moment(self.start)..self.until).step_by(3600).collect(),
            "day" => from(&|i| self.start + Days::new(i.into())),
            // A month is counted from its first day, also where only the end of it is asked for.
            _ => from(&|i| self.start.with_day(1).unwrap() + Months::new(i)),
        }
    }

    /// Everything counted in it so far, slot by slot.
    fn read(&self, hub: &Hub, now: NaiveDateTime) -> Result<(Energy, Vec<Slot>, Vec<Volume>)> {
        let (slots, to) = (self.slots(), self.until.min(present(now) + 1));
        let mut e = energy(hub, moment(self.start) * 1000, to * 1000, self.group)?;
        let mut found: BTreeMap<i64, Balance> = std::mem::take(&mut e.buckets).into_iter().map(|b| (b.t, b)).collect();
        let buckets = slots.iter().map(|t| Slot {
            local: Local.timestamp_opt(*t, 0).unwrap().format("%Y-%m-%dT%H:%M").to_string(),
            balance: found.remove(&(t * 1000)).unwrap_or(Balance { t: t * 1000, ..Default::default() }),
        });
        Ok((e, buckets.collect(), volumes(hub, &slots, moment(self.start), to)?))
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
        let then = energy(hub, from * 1000, to * 1000, "month")?;
        let mut balance = then.total;
        // Kept by the hour: of the last one only as much counts as has passed of this one.
        let hour = hour_start(to).max(from);
        let rest = 1.0 - (to - hour) as f64 / 3600.0;
        balance.less(&energy(hub, hour * 1000, to * 1000, "month")?.total, rest);
        // An outage of the main meter must not look like a saving. An hour may be lacking, or the fiftieth part.
        // And the plugs before it came were never the whole house.
        let came = e.metered.is_some_and(|t| t > from && t < moment(p.end.min(now)));
        if came || (e.missed - then.missed).abs() * 50 > ((to - from) / 3600).max(50) {
            balance.consumption = 0.0;
        }
        if !whole("electricity") {
            balance = Balance::default();
        } else if !whole("solar") {
            (balance.solar, balance.sent, balance.own, balance.saved, balance.sold) = Default::default();
        }
        let (mut volumes, last) = (volumes(hub, &[from], from, to)?, volumes(hub, &[hour], hour, to)?);
        for v in &mut volumes {
            v.total -= last.iter().filter(|l| l.device_id == v.device_id && l.cap == v.cap).map(|l| l.total * rest).sum::<f64>();
        }
        volumes.iter_mut().filter(|v| !whole(v.cap)).for_each(|v| v.total = 0.0);
        Ok((balance, volumes))
    };
    let (before, volumes_before) = earlier(p.step)?;
    let mut year_ago = Balance::default();
    // A meter may have been added in between.
    let of = |list: &[Volume], v: &Volume| list.iter().find(|b| b.device_id == v.device_id && b.cap == v.cap).map_or(0.0, |b| b.total);
    for v in &mut volumes_now {
        v.before = of(&volumes_before, v);
    }
    if at.is_some() && range == "month" {
        let (balance, volumes) = earlier(Step::Months(12))?;
        year_ago = balance;
        for v in &mut volumes_now {
            v.year_ago = of(&volumes, v);
        }
    }
    volumes_now.retain(|v| v.total + v.before + v.year_ago > 0.0 || !is_metered(hub, v));
    Ok(Report {
        has_meter: e.has_meter,
        buckets,
        total: e.total,
        devices: e.devices,
        panels: e.panels,
        before,
        year_ago,
        volumes: volumes_now,
        until: moment((now.date() + chrono::Days::new(1)).and_time(NaiveTime::MIN)) * 1000,
        today: now.date().to_string(),
        since: since.iter().map(|(name, t)| (*name, Local.timestamp_opt(*t, 0).unwrap().date_naive().to_string())).collect(),
    })
}

/// A valve that has a meter before it now is listed only where it counted for itself.
fn is_metered(hub: &Hub, v: &Volume) -> bool {
    let all = hub.devices();
    v.cap == "water" && all.iter().any(|d| d.kind == "water_meter") && all.iter().all(|d| d.id != v.device_id || d.kind == "valve")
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
            (kwh("To the grid", "В сеть"), each(|b| b.sent)),
            (money("Saved", "Сэкономлено"), each(|b| b.saved)),
            (money("Earned by export", "Заработано на отдаче"), each(|b| b.sold)),
        ],
        "water" | "gas" => {
            let mine: Vec<_> = volumes.into_iter().filter(|v| v.cap == of && (v.total > 0.0 || !is_metered(hub, v))).collect();
            // What a part without a price has cost nobody knows, and so not what all of it has.
            let free = |v: &Volume| hub.device(&v.device_id).is_some_and(|d| d.price.is_none());
            let cost = |v: &Volume, i: usize| if v.buckets[i] > 0. && free(v) { f64::NAN } else { v.costs[i] };
            let costs = (0..rows.len()).map(|i| mine.iter().map(|v| cost(v, i)).sum()).collect();
            let name = |v: &Volume| hub.device(&v.device_id).map_or(String::new(), |d| d.name);
            let unit = if ru { "м³" } else { "m³" };
            mine.iter().map(|v| (format!("{}, {unit}", name(v)), v.buckets.clone())).chain([(money("Cost", "Стоимость"), costs)]).collect()
        }
        _ => bail!("no such statistics"),
    };
    // What this home does not have at all, such as a battery, gets no column. A price may be below zero.
    let mut first = true;
    columns.retain(|(_, v)| std::mem::take(&mut first) || v.iter().any(|x| *x != 0.0 && !x.is_nan()));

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
        let number = |(_, v): &(String, Vec<f64>)| match format!("{:.3}", v[i]) {
            _ if v[i].is_nan() => String::new(),
            n if ru => n.replace('.', ","),
            n => n,
        };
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
    // While the main meter was silent nobody knows what was used here. That is known for as long as readings are kept.
    let (mut heard, mut kept): (HashSet<i64>, Option<i64>) = Default::default();
    // The same for each of several: what one of them misses is missing in the sum.
    let mut each: Vec<(HashSet<i64>, Option<i64>)> = vec![];
    for d in all.iter().filter(|d| d.kind == "meter") {
        let (mut hours, mut from_first) = (HashSet::new(), None::<i64>);
        let c = hub.db.lock();
        // That nothing was sold does not tell what was bought.
        let buys = d.capabilities.iter().any(|c| measures(c, &["energy", "power"]));
        for cap in d.capabilities.iter().filter(|c| measures(c, &["energy", "energy_export", "power", "power_export"])) {
            let sells = buys && measures(cap, &["energy_export", "power_export"]);
            let first = c.query_row("SELECT min(t) FROM samples WHERE device_id=?1 AND cap=?2", params![d.id, cap.id], |r| r.get(0))?;
            from_first = from_first.into_iter().chain::<Option<i64>>(first).min();
            // What a counter has sold is among the hours below.
            if sells && measures(cap, &["energy_export"]) {
                continue;
            }
            let mut q = c.prepare_cached("SELECT t FROM samples WHERE device_id=?1 AND cap=?2 AND t >= ?3 AND t < ?4 AND (max > 0 OR NOT ?5)")?;
            // The first of them may have begun before midnight.
            let first = (from / 1000).div_euclid(crate::recorder::BUCKET) * crate::recorder::BUCKET;
            for t in q.query_map(params![d.id, cap.id, first, to / 1000, sells], |r| r.get(0))? {
                hours.extend(hours_of(t?));
            }
        }
        let mut q = c.prepare_cached("SELECT t FROM energy WHERE device_id=?1 AND cap IN ('energy', 'energy_export') AND t >= ?2 AND t < ?3")?;
        for t in q.query_map(params![d.id, from / 1000, to / 1000], |r| r.get(0))? {
            hours.insert(t?);
        }
        heard.extend(&hours);
        kept = kept.into_iter().chain(from_first).min();
        each.push((hours, from_first));
    }
    // It is there from its first word on, though it may have nothing to count for hours.
    let began = metered_from.into_iter().chain(kept.map(|first| hour_start(first) + 3600)).min();
    let since = |t: i64| metered_from.is_some_and(|m| t >= m) || kept.is_some_and(|first| t > first);
    let silent = |t: i64| kept.is_some_and(|first| t > first) && !heard.contains(&t);
    let metered = |t: i64| since(t) && !silent(t);

    let lacks = |t: i64| each.iter().any(|(hours, first)| first.is_some_and(|first| t > first) && !hours.contains(&t));
    let missed = (hour_start(from / 1000)..to / 1000 - 3599).step_by(3600).filter(|t| since(*t) && lacks(*t)).count() as i64;

    let mut hours: BTreeMap<i64, Balance> = BTreeMap::new();
    let (mut devices, mut panels) = (vec![], vec![]);
    for d in &all {
        let (mut used, mut paid, mut made) = (0.0, 0.0, 0.0);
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
                made += kwh;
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
        if d.kind == "solar" {
            panels.push(DeviceEnergy { device_id: d.id.clone(), kwh: made, cost: 0.0 });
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
        h.paid = if metered(t) { h.import } else { h.consumption };
        if h.solar > 0.0 {
            h.own = (h.solar - h.export).max(0.0).min(if since(t) && silent(t) { h.consumption } else { f64::MAX });
            // shortcut: an hour with two prices saves at their mean, keep half-hours once that matters to somebody
            h.saved *= h.own / h.solar;
            if h.export > 0.0 {
                h.sent = h.export.min(h.solar);
                h.sold = h.income * h.sent / h.export;
            }
        }
        // What the sun has put into the battery is used when it comes out of it again.
        h.unmetered = if metered(t) { 0.0 } else { h.consumption };
        h.from_sun = (h.own - h.charge).clamp(0.0, h.consumption - h.unmetered);
        h.from_battery = h.discharge.min(h.consumption - h.unmetered - h.from_sun);
        let start = bucket_start(Local.timestamp_opt(t, 0).unwrap(), group)?;
        let b = buckets.entry(start).or_insert_with(|| Balance { t: start * 1000, ..Default::default() });
        for b in [b, &mut total] {
            b.import += h.import;
            b.export += h.export;
            b.solar += h.solar;
            b.sent += h.sent;
            b.own += h.own;
            b.saved += h.saved;
            b.charge += h.charge;
            b.discharge += h.discharge;
            b.consumption += h.consumption;
            b.from_sun += h.from_sun;
            b.from_battery += h.from_battery;
            b.unmetered += h.unmetered;
            b.paid += h.paid;
            b.cost += h.cost;
            b.income += h.income;
            b.sold += h.sold;
        }
    }
    Ok(Energy { has_meter: since(to / 1000 - 1), buckets: buckets.into_values().collect(), total, devices, panels, missed, metered: began })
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

pub fn insights(hub: &Hub, at: DateTime<Local>) -> Result<Vec<Insight>> {
    hub.save_history()?;
    let now = at.timestamp_millis();
    let devices = hub.devices();
    let (rooms, open) = (hub.rooms()?, hub.plan()?.outside());
    let mut out = vec![];
    let mut add = |code, level, d: Option<&Device>, values| out.push(Insight { code, level, device_id: d.map(|d| d.id.clone()), values });
    let num = |d: &Device, k: &str| d.state.get(k).and_then(Value::as_f64);
    let is = |d: &Device, k: &str| d.has(k, true);

    for d in &devices {
        for danger in ["leak", "smoke", "gas_leak"].into_iter().filter(|k| is(d, k)) {
            add(danger, "alarm", Some(d), json!({}));
        }
        if !d.online && d.last_seen.is_some_and(|t| now - t > 3_600_000) {
            add("offline", "warning", Some(d), json!({ "since": d.last_seen }));
        }
        // How full a tank is cannot be told from litres, nor a battery from volts.
        let measured = |cap: &str| d.capabilities.iter().any(|c| c.id == cap && c.unit.as_deref().is_some_and(|u| u != "%"));
        // A robot goes home when it runs low, and is charged there.
        let cells = !["battery", "vacuum", "mower"].contains(&d.kind.as_str());
        if cells && !measured("battery") && num(d, "battery").is_some_and(|b| b <= 15.0) {
            add("battery_low", "warning", Some(d), json!({ "percent": num(d, "battery") }));
        } else if cells && is(d, "battery_low") {
            add("battery_flag", "warning", Some(d), json!({}));
        }
        for (cap, limit, code) in LEVELS {
            // A boiler has its tank full of hot water.
            if !measured(cap)
                && !(*cap == "tank" && d.kind == "boiler")
                && num(d, cap).is_some_and(|v| if *code == "empty_it" { v >= *limit } else { v <= *limit })
            {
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
            // What somebody wants is not what is.
            let wish = |id: &str| d.capabilities.iter().any(|c| c.id == id && (c.setting || c.writable && d.adapter != "demo"));
            // The most of all its channels.
            let air = d.capabilities.iter().filter(|c| channel(&c.id).0 == "co2" && !wish(&c.id) && c.unit.as_deref().is_none_or(|u| u == "ppm"));
            if let Some(ppm) = air.filter_map(|c| num(d, &c.id)).max_by(f64::total_cmp).filter(|v| *v >= 1200.0) {
                add("co2_high", "warning", Some(d), json!({ "ppm": ppm }));
            }
            // Outside it is damp all autumn.
            let humid = day_mean(hub, &d.id, "humidity", now)?;
            let outside = open.contains(&d.id) || !rooms.contains_key(&d.id) && crate::assistant::sounds_outside(&d.name);
            if !outside && !wish("humidity") && humid.is_some_and(|h| h >= 65.0) {
                add("humidity_high", "warning", Some(d), json!({ "percent": humid.map(f64::round) }));
            }
        }
        // An open window in a room that is being heated.
        if d.kind == "contact" && d.online && is(d, "contact") {
            let same_room = |o: &&Device| rooms.get(&o.id).is_some_and(|r| r.is_some() && Some(r) == rooms.get(&d.id));
            let heater = devices.iter().filter(same_room).find(|o| {
                matches!(o.kind.as_str(), "thermostat" | "heater")
                    && (o.each("on").next().is_none() || o.has("on", true))
                    && !o.each("mode").next().and_then(Value::as_str).is_some_and(|m| ["off", "cool", "dry", "fan", "fan_only"].contains(&m))
                    && o.online
                    && num(o, "target_temperature").zip(num(o, "temperature")).is_some_and(|(wanted, now)| wanted > now)
            });
            if heater.is_some() {
                add("open_while_heating", "warning", Some(d), json!({}));
            }
        }
    }

    // What the house draws while everyone sleeps, from the quietest hour of each of the last 7 nights.
    let past = energy(hub, now - 14 * 86_400_000, now, "hour")?.buckets;
    // An hour in which nothing was used is a quiet one too, as long as something was there to tell: half an hour of heating is no base load.
    let heard = quiet_hours(hub, &devices, now)?;
    // And what a few plugs tell while the main meter is silent is not what the house draws.
    let main = !heard.is_empty() && devices.iter().any(|d| d.kind == "meter");
    let mut counted = HashSet::new();
    for d in devices.iter().filter(|d| d.kind == "meter") {
        let c = hub.db.lock();
        let mut q = c.prepare_cached("SELECT t FROM energy WHERE device_id=?1 AND t >= ?2")?;
        for t in q.query_map(params![d.id, now / 1000 - 14 * 86_400], |r| r.get::<_, i64>(0))? {
            counted.insert(t? * 1000);
        }
    }
    let used: Vec<(i64, f64)> =
        past.iter().map(|b| (b.t, b.consumption)).filter(|(t, _)| !main || heard.contains_key(t) || counted.contains(t)).collect();
    let mut hours = heard.clone();
    hours.extend(used.iter().copied());
    hours.retain(|t, kwh| *kwh > 0.0 || heard.contains_key(t));
    // Of the nights before the first reading that is still kept only the hours are left in which something was used.
    hours.retain(|t, _| heard.keys().next().is_none_or(|first| t >= first));
    let mut nights: BTreeMap<i64, f64> = BTreeMap::new();
    for (start, kwh) in hours.into_iter().filter(|(t, _)| now - t < 7 * 86_400_000) {
        let t = Local.timestamp_millis_opt(start).unwrap();
        // The hour that has just begun is no quiet one.
        if (1..5).contains(&t.hour()) && start + 3_600_000 <= now {
            let n = nights.entry(t.num_days_from_ce() as i64).or_insert(f64::MAX);
            *n = n.min(kwh);
        }
    }
    if nights.len() >= 3 {
        let watts = median(nights.into_values().collect()) * 1000.0;
        // It runs at every hour of the week, whatever each of them costs.
        let settings = hub.settings();
        let price = (0..10_080).map(|m| settings.tariff.price_at(at - TimeDelta::minutes(m))).sum::<f64>() / 10_080.0;
        let yearly = watts / 1000.0 * 8766.0 * price;
        if watts >= 50.0 {
            add("base_load", "info", None, json!({ "watts": watts.round(), "yearlyCost": yearly.round() }));
        }
    }

    // Today against the same hours of the previous days.
    let hour_now = at.hour();
    let mut days: BTreeMap<i32, f64> = BTreeMap::new();
    let mut told: BTreeMap<i32, HashSet<u32>> = BTreeMap::new();
    // A day on which nothing was used is a day like any other.
    for (t, kwh) in heard.into_iter().chain(used) {
        let t = Local.timestamp_millis_opt(t).unwrap();
        if t.hour() < hour_now {
            *days.entry(t.num_days_from_ce()).or_default() += kwh;
            told.entry(t.num_days_from_ce()).or_default().insert(t.hour());
        }
    }
    // But not one of which the meter has told much less than of today.
    let hours = |day: i32| told.get(&day).map_or(0, HashSet::len);
    days.retain(|day, _| hours(*day) * 4 >= hours(at.num_days_from_ce()) * 3);
    // Without any reading the meter is silent, not the house.
    if let Some(today) = days.remove(&at.num_days_from_ce())
        && hour_now >= 6
        && let Some(usual) = usual_of(hub, &devices, days)?
    {
        let metered = devices.iter().any(|d| d.kind == "meter");
        // A meter that is away does not tell what is sold either, nor a battery what it takes.
        if usual > 0.5 && today > usual * 1.4 && counted_as_usual(hub, &devices, &["meter", "battery"], false, at)? {
            add("usage_high", "warning", None, json!({ "percent": ((today / usual - 1.0) * 100.0).round(), "kwh": today, "usual": usual }));
        } else if usual > 0.5
            && today < usual * 0.7
            && counted_as_usual(hub, &devices, if metered { &["meter", "battery", "solar"] } else { &[] }, true, at)?
        {
            add("usage_low", "info", None, json!({ "percent": ((1.0 - today / usual) * 100.0).round(), "kwh": today, "usual": usual }));
        }
    }
    let rank = |l: &str| ["alarm", "warning", "info"].iter().position(|x| *x == l);
    out.sort_by_key(|i| rank(i.level));
    Ok(out)
}

/// What is usual on such days, if there are enough of them. Before the main meter came only what measures itself was counted.
fn usual_of(hub: &Hub, devices: &[Device], mut days: BTreeMap<i32, f64>) -> Result<Option<f64>> {
    let mut since: Option<i64> = None;
    for d in devices.iter().filter(|d| d.kind == "meter") {
        let first: Option<i64> = hub.db.lock().query_row("SELECT min(t) FROM energy WHERE device_id=?1", [&d.id], |r| r.get(0))?;
        since = since.into_iter().chain(first).min();
    }
    if let Some(t) = since.and_then(|t| Local.timestamp_opt(t, 0).single()) {
        days.retain(|day, _| *day > t.num_days_from_ce());
    }
    Ok((days.len() >= 5).then(|| median(days.into_values().collect())))
}

/// One of these readings, and not a limit of that name that somebody has set, nor what is not added up.
pub fn measures(c: &crate::model::Capability, of: &[&str]) -> bool {
    let is = channel(&c.id).0;
    !c.setting && !c.writable && of.contains(&is) && (is != "energy" || crate::recorder::in_kwh(c))
}

/// Whether a device has told one of these readings in this period.
pub fn was_heard(hub: &Hub, d: &Device, caps: &[&str], range: &str, at: Option<NaiveDate>, now: NaiveDateTime) -> Result<bool> {
    let p = Period::new(range, at, now)?;
    let c = hub.db.lock();
    let mut q = c.prepare_cached("SELECT 1 FROM samples WHERE device_id=?1 AND cap=?2 AND t >= ?3 AND t < ?4 AND n > 0")?;
    for cap in d.capabilities.iter().filter(|c| measures(c, caps)) {
        if q.exists(params![d.id, cap.id, moment(p.start), moment(p.end)])? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The hours of the last two weeks in which whatever makes up the total was heard, each with nothing used.
fn quiet_hours(hub: &Hub, devices: &[Device], now: i64) -> Result<BTreeMap<i64, f64>> {
    let metered = devices.iter().any(|d| d.kind == "meter");
    let mut hours = BTreeMap::new();
    let c = hub.db.lock();
    let mut q = c.prepare_cached("SELECT t FROM samples WHERE device_id=?1 AND cap=?2 AND t >= ?3 AND n > 0")?;
    for d in devices.iter().filter(|d| !metered || d.kind == "meter") {
        for cap in d.capabilities.iter().filter(|c| measures(c, &["energy", "power"])) {
            for t in q.query_map(params![d.id, cap.id, now / 1000 - 14 * 86_400], |r| r.get::<_, i64>(0))? {
                hours.extend(hours_of(t?).map(|t| (t * 1000, 0.0)));
            }
        }
    }
    Ok(hours)
}

/// Whether whatever makes up the total has been heard today for as many hours as on other days until now, or an outage would look like
/// a saving. One hour may be lacking. `flows`: only devices of these kinds, or all of them where there is none. `whole`: the main
/// meter has to have been there all day. On a bad connection every day lacks some hours, and never the same ones.
fn counted_as_usual(hub: &Hub, devices: &[Device], flows: &[&str], whole: bool, at: DateTime<Local>) -> Result<bool> {
    let (from, to) = (moment(at.date_naive().and_time(NaiveTime::MIN)), hour_start(at.timestamp()));
    for d in devices.iter().filter(|d| flows.is_empty() || flows.contains(&d.kind.as_str())) {
        // Watts tell something about the total only where nothing else counts it. And what is sold tells nothing about what is bought.
        let counted = hub.recorder.counted(&d.id);
        let counts = |of: &str| counted.iter().any(|((_, cap), _)| channel(cap).0 == of);
        let sold: &[&str] = if counts("energy_export") {
            &["energy_export"]
        } else if d.capabilities.iter().any(|c| measures(c, &["power_export"])) {
            &["power_export"]
        } else if counts("energy") && d.kind == "meter" {
            &["power"] // Its watts go below zero then, if it tells them.
        } else {
            &[]
        };
        let bought: &[&str] = match (counts("energy"), sold) {
            (true, _) => &["energy"],
            (_, []) => &["power", "energy", "energy_export"],
            _ => &["power", "energy"],
        };
        let counters = [bought, sold].into_iter().filter(|of| !of.is_empty());
        let c = hub.db.lock();
        for of in counters {
            let mut days: BTreeMap<NaiveDate, HashSet<u32>> = BTreeMap::new();
            let mut hear = |sql: &str, cap: &str| -> Result<()> {
                let mut q = c.prepare_cached(sql)?;
                for t in q.query_map(params![d.id, cap, from - 7 * 86_400, to], |r| r.get::<_, i64>(0))? {
                    let t = Local.timestamp_opt(t?, 0).unwrap();
                    if t.hour() < at.hour() {
                        days.entry(t.date_naive()).or_default().insert(t.hour());
                    }
                }
                Ok(())
            };
            for cap in of.iter().filter(|cap| !cap.starts_with("power")) {
                hear("SELECT t FROM energy WHERE device_id=?1 AND cap=?2 AND t >= ?3 AND t < ?4", cap)?;
            }
            // Where nothing flows nothing is counted either, but it is there.
            for cap in d.capabilities.iter().filter(|c| measures(c, of)) {
                hear("SELECT t FROM samples WHERE device_id=?1 AND cap=?2 AND t >= ?3 AND t < ?4 AND n > 0", &cap.id)?;
            }
            let today = days.remove(&at.date_naive()).map_or(0, |h| h.len());
            let mut before: Vec<usize> = days.into_values().map(|h| h.len()).collect();
            before.sort();
            let away = whole && d.kind == "meter" && today + 1 < at.hour() as usize;
            if before.get(before.len() / 2).is_some_and(|usual| today + 1 < *usual || away) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// Over half-hours, of which a day may lack a few.
fn day_mean(hub: &Hub, device: &str, cap: &str, now: i64) -> Result<Option<f64>> {
    let sql = "SELECT sum(sum)/sum(n) FROM samples WHERE device_id=?1 AND cap=?2 AND t >= ?3 AND n > 0 HAVING count(*) >= 44";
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
    use crate::{db::Db, model::Capability};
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
            last_seen: Some(crate::hub::now_ms()),
            state: state.as_object().cloned().unwrap_or(Map::new()),
        };
        hub.insert_for_test(d);
    }
    fn used(hub: &Hub, id: &str, cap: &str, t: i64, kwh: f64, cost: f64) {
        hub.db.lock().execute("INSERT INTO energy VALUES(?1,?2,?3,?4,?5)", params![id, cap, t, kwh, cost]).unwrap();
    }

    #[tokio::test]
    async fn the_past_of_one_value() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let sql = "INSERT INTO samples VALUES('d', 'temperature', ?1, ?2, ?3, 18, 22)";
        // The second half-hour comes from an older database that kept no count.
        for (t, n, sum) in [(1800, 4, 84.0), (3600, 0, 0.0), (99_000, 1, 20.0)] {
            hub.db.lock().execute(sql, params![t, n, sum]).unwrap();
        }
        for (t, value) in [(5_000_000, "\"heat\""), (6_000_000, "\"off\""), (99_000_000, "\"heat\"")] {
            hub.db.lock().execute("INSERT INTO changes VALUES('d', 'mode', ?1, ?2)", params![t, value]).unwrap();
        }
        let point = |t: i64, avg: f64| json!({ "t": t, "avg": avg, "min": 18.0, "max": 22.0 });
        let temperature = history(&hub, "d", "temperature", 0, 10_000_000).unwrap();
        assert_eq!(temperature, json!({ "points": [point(1_800_000, 21.0), point(3_600_000, 20.0)], "changes": [] }));
        let mode = history(&hub, "d", "mode", 0, 10_000_000).unwrap();
        assert_eq!(mode["changes"], json!([{ "t": 5_000_000, "value": "heat" }, { "t": 6_000_000, "value": "off" }]), "in their order");
    }

    #[tokio::test]
    async fn what_the_owner_is_told() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let now = Local.from_local_datetime(&"2026-06-15T12:30:00".parse().unwrap()).unwrap();
        for (id, kind, state) in [
            ("remote", "other", json!({ "battery": 12 })),
            ("powerwall", "battery", json!({ "battery": 5 })),
            ("fern", "planter", json!({ "soil_moisture": 15, "battery": 60 })),
            ("bowl", "feeder", json!({ "food": 4 })),
            ("robot", "vacuum", json!({ "waste": 96, "status": "docked" })),
            ("oven", "stove", json!({ "status": "error" })),
            ("air", "climate_sensor", json!({ "co2": 600, "co2_2": 1350 })),
            ("bath", "climate_sensor", json!({ "co2": 600, "humidity": 40 })),
            ("yard", "weather", json!({ "humidity": 99 })),
            ("terrace", "climate_sensor", json!({ "humidity": 72 })),
            ("gone", "plug", json!({})),
            ("cellar", "leak", json!({ "leak": true })),
        ] {
            device(&hub, id, kind, state);
        }
        let since = now.timestamp_millis() - 7_200_000;
        hub.edit("gone", |d| (d.online, d.last_seen, d.capabilities) = (false, Some(since), vec![Capability::number("power", "W")])).unwrap();
        // A tank of ten litres, and a radiator that cools in summer beside an open window.
        let litres = json!([{ "id": "water_level", "type": "number", "unit": "m³" }]);
        let cooling = json!({ "mode": "cool", "target_temperature": 26, "temperature": 22 });
        for (id, kind, caps, state) in [
            ("cooler", "ac", litres, json!({ "water_level": 0.01 })),
            ("window", "contact", json!([]), json!({ "contact": true })),
            ("fan coil", "thermostat", json!([]), cooling),
        ] {
            device(&hub, id, kind, state);
            hub.edit(id, |d| d.capabilities = serde_json::from_value(caps).unwrap()).unwrap();
        }
        let mut plan = crate::plan::sample(&[("window", "contact", "r"), ("fan coil", "thermostat", "r"), ("terrace", "climate_sensor", "")]);
        plan["levels"][0]["placements"][2]["roomId"] = Value::Null;
        hub.save_home(0, plan).unwrap();
        for half_hour in 1..=46 {
            // Half a day is not a whole one.
            for id in ["bath", "terrace", "yard", "remote"].into_iter().take(if half_hour > 24 { 3 } else { 4 }) {
                let sql = "INSERT INTO samples VALUES(?1, 'humidity', ?2, 2, 143, 70, 73)";
                hub.db.lock().execute(sql, params![id, now.timestamp() - half_hour * 1800]).unwrap();
            }
        }
        // Eight days alike, each with a quiet night; then a morning that is not.
        let hour = |day: i64, h: i64| hour_start(now.timestamp()) - 12 * 3600 + (h - day * 24) * 3600;
        for day in 1..=8 {
            (0..24).for_each(|h| used(&hub, "gone", "energy", hour(day, h), if h == 3 { 0.1 } else { 0.2 }, 0.0));
        }
        device(&hub, "volts", "contact", json!({ "battery": 3.1 }));
        device(&hub, "flag", "contact", json!({ "battery_low": true, "battery": 20 }));
        device(&hub, "full", "boiler", json!({ "tank": 100 }));
        hub.edit("volts", |d| d.capabilities = vec![Capability::number("battery", "V")]).unwrap();
        hub.edit("air", |d| d.capabilities = ["co2", "co2_2"].map(|id| Capability::number(id, "ppm")).to_vec()).unwrap();
        let told = |hub: &Hub| -> Vec<(&str, &str, String, Value)> {
            insights(hub, now).unwrap().into_iter().map(|i| (i.code, i.level, i.device_id.unwrap_or_default(), i.values)).collect()
        };
        let all = told(&hub);
        let expected = [
            ("leak", "alarm", "cellar", json!({})),
            // And not of the door sensor that tells its battery in volts.
            ("battery_low", "warning", "remote", json!({ "percent": 12.0 })),
            ("battery_flag", "warning", "flag", json!({})),
            ("soil_dry", "warning", "fern", json!({ "percent": 15.0 })),
            ("empty_it", "warning", "robot", json!({ "percent": 96.0 })),
            ("fault", "warning", "oven", json!({})),
            ("co2_high", "warning", "air", json!({ "ppm": 1350.0 })),
            ("humidity_high", "warning", "bath", json!({ "percent": 72.0 })),
            ("offline", "warning", "gone", json!({ "since": since })),
            ("food_low", "info", "bowl", json!({ "percent": 4.0 })),
            // 100 W all year, at 0.30.
            ("base_load", "info", "", json!({ "watts": 100.0, "yearlyCost": 263.0 })),
        ];
        for (code, level, id, values) in &expected {
            assert!(all.contains(&(code, level, id.to_string(), values.clone())), "{code} is missing in {all:?}");
        }
        assert_eq!(all.len(), expected.len(), "{all:?}");
        assert!(all[0].1 == "alarm" && all.last().unwrap().1 == "info", "the worst comes first");
        hub.edit("fan coil", |d| drop(d.state.insert("mode".into(), json!("heat")))).unwrap();
        assert!(told(&hub).iter().any(|i| i.0 == "open_while_heating" && i.2 == "window"));
        // With cheap nights it is the average of all the minutes, 0.204, not the price of the day.
        let night = crate::settings::Zone { name: String::new(), from: "19:30".into(), to: "07:00".into(), days: vec![], price: 0.1 };
        let mut settings = (*hub.settings()).clone();
        settings.tariff.zones.push(night);
        hub.save_settings(settings).unwrap();
        assert!(told(&hub).iter().any(|i| i.0 == "base_load" && i.3["yearlyCost"] == 179.0), "{:?}", told(&hub));
        // What runs only for a part of the night is no base load: the counter was there at four and told nothing new.
        hub.db
            .lock()
            .execute(
                "DELETE FROM energy WHERE device_id='gone' AND t IN (SELECT value FROM json_each(?1))",
                [json!((1..=8).map(|d| hour(d, 4)).collect::<Vec<_>>()).to_string()],
            )
            .unwrap();
        assert!(told(&hub).iter().any(|i| i.0 == "base_load"), "nobody knows about that hour");
        // A small plug that goes on telling in it is not the house.
        device(&hub, "clock", "plug", json!({}));
        let was = hub.device("gone").unwrap().kind;
        hub.edit("gone", |d| d.kind = "meter".into()).unwrap();
        (1..=8).for_each(|day| used(&hub, "clock", "energy", hour(day, 4), 0.002, 0.0));
        assert!(told(&hub).iter().any(|i| i.0 == "base_load" && i.3["watts"] == 100.0), "{:?}", told(&hub));
        hub.edit("gone", |d| d.kind = was).unwrap();
        hub.db.lock().execute("DELETE FROM energy WHERE device_id='clock'", []).unwrap();
        for day in 1..=8 {
            hub.db.lock().execute("INSERT INTO samples VALUES('gone', 'power', ?1, 30, 0, 0, 0)", [hour(day, 4)]).unwrap();
        }
        assert!(told(&hub).iter().all(|i| i.0 != "base_load"));
        hub.db.lock().execute("DELETE FROM samples WHERE device_id='gone'", []).unwrap();
        (1..=8).for_each(|day| used(&hub, "gone", "energy", hour(day, 4), 0.2, 0.0));
        // A meter that has said nothing today does not say that nothing was used.
        assert!(told(&hub).iter().all(|i| i.0 != "usage_low"));
        used(&hub, "gone", "energy", hour(0, 7), 0.46, 0.0);
        assert!(told(&hub).iter().all(|i| i.0 != "usage_low"), "it was counted for one hour only");
        for h in (0..12).filter(|h| *h != 5) {
            let sql = "INSERT INTO samples VALUES('gone', 'power', ?1, 30, 0, 0, 0)";
            hub.db.lock().execute(sql, params![hour(0, h)]).unwrap();
        }
        assert!(told(&hub).iter().any(|i| i.0 == "usage_low" && i.3["percent"] == 80.0), "{:?}", told(&hub));
        // The main meter lacks two hours of today, as it does on every day: in them the car may have been charged.
        let was = hub.device("gone").unwrap().kind;
        hub.edit("gone", |d| d.kind = "meter".into()).unwrap();
        assert!(told(&hub).iter().any(|i| i.0 == "usage_low"));
        for h in [2, 3] {
            hub.db.lock().execute("DELETE FROM samples WHERE device_id='gone' AND t=?1", [hour(0, h)]).unwrap();
        }
        assert!(told(&hub).iter().all(|i| i.0 != "usage_low"));
        for h in [2, 3] {
            hub.db.lock().execute("INSERT INTO samples VALUES('gone', 'power', ?1, 30, 0, 0, 0)", [hour(0, h)]).unwrap();
        }
        hub.edit("gone", |d| d.kind = was).unwrap();
        // Its counter is what is added up: watts alone do not say that it has gone on counting.
        hub.recorder.go_on(vec![(("gone".into(), "energy".into()), (12.0, now.timestamp_millis()))]);
        assert!(told(&hub).iter().all(|i| i.0 != "usage_low"));
        // Nor does what it sells, which goes on telling its zero.
        let two = ["energy", "energy_export"].map(|cap| (("gone".into(), cap.into()), (12.0, now.timestamp_millis())));
        hub.recorder.go_on(two.to_vec());
        hub.edit("gone", |d| d.capabilities.push(Capability::number("energy_export", "kWh"))).unwrap();
        for (day, h) in (0..=8).flat_map(|day| (0..12).map(move |h| (day, h))) {
            let sql = "INSERT INTO samples VALUES('gone', 'energy_export', ?1, 30, 0, 0, 0)";
            hub.db.lock().execute(sql, params![hour(day, h)]).unwrap();
        }
        assert!(told(&hub).iter().all(|i| i.0 != "usage_low"));
        hub.recorder.begin("gone", "energy_export");
        hub.recorder.begin("gone", "energy");
        // An inverter that is silent today, but not on other days, would make the house look thrifty.
        device(&hub, "roof", "solar", json!({}));
        (1..=7).flat_map(|day| [8, 9, 10].map(|h| (day, h))).for_each(|(day, h)| used(&hub, "roof", "energy", hour(day, h), 0.0, 0.0));
        assert!(told(&hub).iter().all(|i| i.0 != "usage_low"));
        used(&hub, "gone", "energy", hour(0, 8), 4.14, 0.0);
        let high = told(&hub).into_iter().find(|i| i.0 == "usage_high").unwrap();
        assert_eq!((high.1, &high.3["percent"], high.3["usual"].as_f64().map(|u| (u * 10.0).round())), ("warning", &json!(100.0), Some(23.0)));
    }

    #[test]
    fn a_new_main_meter_is_not_compared_with_the_plugs_before_it() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let now = Local.from_local_datetime(&"2026-06-15T10:30:00".parse().unwrap()).unwrap();
        let hour = |day: i64, h: i64| hour_start(now.timestamp()) - 10 * 3600 + (h - day * 24) * 3600;
        device(&hub, "fridge", "plug", json!({}));
        (0..=13).flat_map(|day| (0..10).map(move |h| (day, h))).for_each(|(day, h)| used(&hub, "fridge", "energy", hour(day, h), 0.06, 0.0));
        device(&hub, "grid", "meter", json!({}));
        used(&hub, "grid", "energy", hour(1, 20), 0.3, 0.0);
        (0..10).for_each(|h| used(&hub, "grid", "energy", hour(0, h), 0.3, 0.0));
        let high = || insights(&hub, now).unwrap().iter().any(|i| i.code == "usage_high");
        assert!(!high(), "the house uses what it has always used");
        // After a week it knows what is usual.
        (1..=7).flat_map(|day| (0..10).map(move |h| (day, h))).for_each(|(day, h)| used(&hub, "grid", "energy", hour(day, h), 0.1, 0.0));
        assert!(high());
        for (day, h) in (1..=7).flat_map(|day| (0..6).map(move |h| (day, h))) {
            hub.db.lock().execute("DELETE FROM energy WHERE device_id='grid' AND t=?1", [hour(day, h)]).unwrap();
        }
        assert!(!high(), "every night it was away, only this one it was not");
    }

    #[test]
    fn what_the_sun_gives_is_not_used_while_the_meter_is_away() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let now = Local.from_local_datetime(&"2026-06-15T12:30:00".parse().unwrap()).unwrap();
        device(&hub, "grid", "meter", json!({}));
        device(&hub, "pv", "solar", json!({}));
        let hour = |day: i64, h: i64| hour_start(now.timestamp()) - 12 * 3600 + (h - day * 24) * 3600;
        let day = |day: i64| {
            for h in 9..12 {
                used(&hub, "grid", "energy", hour(day, h), 0.3, 0.1);
                used(&hub, "grid", "energy_export", hour(day, h), 2.7, 0.0);
            }
        };
        (0..=7).flat_map(|day| [9, 10, 11].map(|h| (day, h))).for_each(|(day, h)| used(&hub, "pv", "energy", hour(day, h), 3.0, 0.0));
        (1..=7).for_each(day);
        let high = || insights(&hub, now).unwrap().iter().any(|i| i.code == "usage_high");
        assert!(!high(), "9 kWh from the roof, and nobody says where they went");
        day(0);
        used(&hub, "grid", "energy", hour(0, 8), 4.0, 1.0);
        assert!(high());
        // The same with watts alone: what is sold has a reading of its own, and today that one is silent.
        hub.edit("grid", |d| d.capabilities = ["power", "power_export"].map(|id| Capability::number(id, "W")).into()).unwrap();
        let heard = |cap: &str, day: i64| {
            for h in 9..12 {
                hub.db.lock().execute("INSERT INTO samples VALUES('grid', ?1, ?2, 30, 0, 0, 0)", params![cap, hour(day, h)]).unwrap();
            }
        };
        (0..=7).for_each(|day| heard("power", day));
        (1..=7).for_each(|day| heard("power_export", day));
        assert!(!high());
        heard("power_export", 0);
        assert!(high());
    }

    #[test]
    fn a_day_on_which_nothing_was_charged_is_a_usual_one() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let now = Local.from_local_datetime(&"2026-06-15T12:30:00".parse().unwrap()).unwrap();
        device(&hub, "car", "ev_charger", json!({}));
        hub.edit("car", |d| d.capabilities = vec![Capability::number("power", "W")]).unwrap();
        let hour = |day: i64, h: i64| hour_start(now.timestamp()) - 12 * 3600 + (h - day * 24) * 3600;
        for (day, h) in (0..=12).flat_map(|day| (0..12).map(move |h| (day, h))) {
            hub.db.lock().execute("INSERT INTO samples VALUES('car', 'power', ?1, 30, 0, 0, 0)", [hour(day, h)]).unwrap();
        }
        (1..=5).for_each(|day| used(&hub, "car", "energy", hour(day, 7), 10.0, 0.0));
        used(&hub, "car", "energy", hour(0, 7), 3.0, 0.0);
        assert!(insights(&hub, now).unwrap().iter().all(|i| !i.code.starts_with("usage")));
        (6..=12).for_each(|day| used(&hub, "car", "energy", hour(day, 7), 10.0, 0.0));
        assert!(insights(&hub, now).unwrap().iter().any(|i| i.code == "usage_low"));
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
        assert!(!energy(&hub, 0, 3_600_000, "hour").unwrap().has_meter, "the meter came right after this hour");
        // In the night the battery sells what it has got from the grid.
        used(&hub, "grid", "energy_export", 7200, 2.0, 0.16);
        let t = energy(&hub, 0, 100_000_000, "hour").unwrap().total;
        assert_eq!(((t.income * 100.0).round(), t.sold), (26.0, 0.1), "that is no money from the sun");
        assert!(energy(&hub, 0, 100_000_000, "week").is_err());
    }

    /// In the night the grid fills the battery, at noon the sun feeds the house, and in the evening the battery does.
    #[test]
    fn a_day_tells_the_same_as_its_hours() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let start = Local.with_ymd_and_hms(2026, 5, 4, 0, 0, 0).unwrap().timestamp();
        for (id, kind) in [("grid", "meter"), ("pv", "solar"), ("bat", "battery")] {
            device(&hub, id, kind, json!({}));
        }
        for (id, cap, h, kwh) in [("grid", "energy", 2, 3.0), ("bat", "energy", 2, 3.0), ("pv", "energy", 12, 3.0), ("bat", "energy_export", 20, 2.0)]
        {
            used(&hub, id, cap, start + h * 3600, kwh, 0.0);
        }
        for group in ["hour", "day"] {
            let e = energy(&hub, start * 1000, (start + 86_400) * 1000, group).unwrap();
            let sum = |of: fn(&Balance) -> f64| e.buckets.iter().map(of).sum::<f64>();
            let all = [sum(|b| b.consumption), sum(|b| b.from_sun), sum(|b| b.from_battery), sum(|b| b.unmetered)];
            assert_eq!(all, [5.0, 3.0, 2.0, 0.0], "{group}");
        }
    }

    /// Everything comes from the roof, so the meter has nothing to count yet.
    #[test]
    fn a_main_meter_counts_from_its_first_word() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        for (id, kind) in [("grid", "meter"), ("pv", "solar"), ("plug", "plug")] {
            device(&hub, id, kind, json!({}));
        }
        hub.edit("grid", |d| d.capabilities = vec![Capability::number("power", "W")]).unwrap();
        for t in [3600 + 1800, 7200, 7230] {
            hub.db.lock().execute("INSERT INTO samples VALUES('grid', 'power', ?1, 30, 0, 0, 0)", [t]).unwrap();
        }
        used(&hub, "pv", "energy", 7200, 2.0, 0.0);
        used(&hub, "plug", "energy", 7200, 0.2, 0.1);
        let e = energy(&hub, 0, 100_000_000, "hour").unwrap();
        assert_eq!((e.total.consumption, e.total.cost), (2.0, 0.0));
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
        assert_eq!((total().import, total().paid), (3.0, 5.0), "1.50 were paid for all 5, not for the 3 of the meter");
        // Export in one hour must not eat the consumption of another.
        device(&hub, "pv", "solar", json!({}));
        used(&hub, "grid", "energy_export", hour(6), 1.0, 0.1);
        used(&hub, "pv", "energy", hour(7), 1.0, 0.0);
        assert_eq!(total().consumption, 6.0);
        // It is known to have been silent in that hour: then nobody knows where the sun went, but for the plug.
        hub.edit("grid", |d| d.capabilities = vec![Capability::number("power", "W")]).unwrap();
        for h in [5, 6, 8] {
            hub.db.lock().execute("INSERT INTO samples VALUES('grid', 'power', ?1, 30, 0, 0, 0)", [hour(h)]).unwrap();
        }
        assert_eq!((total().consumption, total().own), (5.0, 0.0));
        used(&hub, "plug", "energy", hour(7), 0.4, 0.1);
        assert_eq!((total().consumption, total().own, total().sent), (5.4, 0.4, 0.0), "nor is it said to be sold");
        assert_eq!((total().from_sun, (total().unmetered * 10.0).round()), (0.0, 24.0), "nor where the plug has it from");
        // That nothing is sold is no word about what is bought, but something sold is.
        let both = ["power", "power_export"].map(|id| Capability::number(id, "W"));
        hub.edit("grid", |d| d.capabilities = both.into()).unwrap();
        let sold = |watts: f64| {
            let sql = "INSERT OR REPLACE INTO samples VALUES('grid', 'power_export', ?1, 1, ?2, ?2, ?2)";
            hub.db.lock().execute(sql, params![hour(7), watts]).unwrap();
            total().consumption
        };
        assert_eq!([sold(0.0), sold(300.0)], [5.4, 6.0]);
        hub.db.lock().execute("DELETE FROM samples WHERE cap='power_export'", []).unwrap();
        // Without panels it is no other: what the plug has measured was used.
        hub.remove_device("pv").await.unwrap();
        assert_eq!((total().consumption, total().cost), (5.4, 1.6));
    }

    #[tokio::test]
    async fn a_valve_counts_until_there_is_a_water_meter() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let hour = |h: i64| hour_start(1_800_000_000) + h * 3600;
        let all = |from| {
            volumes(&hub, &[hour(from)], hour(from), hour(48)).unwrap().iter().map(|v| (v.device_id.clone(), v.total)).collect::<BTreeMap<_, _>>()
        };
        for (id, kind) in [("tap", "valve"), ("main", "water_meter")] {
            device(&hub, id, kind, json!({}));
            hub.edit(id, |d| d.capabilities = vec![Capability::number("water", "m³")]).unwrap();
        }
        used(&hub, "tap", "water", hour(1), 20.0, 0.0);
        assert_eq!(all(0), BTreeMap::from([("main".into(), 0.0), ("tap".into(), 20.0)]), "a meter without readings changes nothing");
        used(&hub, "tap", "water", hour(5), 1.0, 0.0);
        used(&hub, "main", "water", hour(5), 1.5, 0.0);
        assert_eq!(all(0), BTreeMap::from([("main".into(), 1.5), ("tap".into(), 20.0)]));
        assert_eq!(all(4), BTreeMap::from([("main".into(), 1.5), ("tap".into(), 0.0)]));
        used(&hub, "tap", "gas", hour(5), 7.0, 0.0);
        let gas: Vec<f64> = volumes(&hub, &[hour(4)], hour(4), hour(48)).unwrap().iter().filter(|v| v.cap == "gas").map(|v| v.total).collect();
        assert_eq!(gas, [7.0], "a water meter does not count the gas of the same box");
        hub.db.lock().execute("DELETE FROM energy WHERE cap='gas'", []).unwrap();
        hub.edit("tap", |d| d.capabilities.push(Capability::number("gas", "kWh"))).unwrap();
        assert!(volumes(&hub, &[hour(4)], hour(4), hour(48)).unwrap().iter().all(|v| v.cap != "gas"), "nobody knows how many m³ that is");
        hub.edit("tap", |d| d.capabilities.clear()).unwrap();
        assert_eq!(all(0), BTreeMap::from([("main".into(), 1.5), ("tap".into(), 20.0)]), "one that counts nothing has taken its place");
    }

    #[tokio::test]
    async fn finds_an_open_window_only_in_the_heated_room() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        device(&hub, "window", "contact", json!({ "contact": true }));
        device(&hub, "heat", "thermostat", json!({ "mode": "heat", "temperature": 19.0, "target_temperature": 21.0 }));
        let home = |room: &str| crate::plan::sample(&[("window", "contact", "bed"), ("heat", "thermostat", room)]);
        hub.save_home(0, home("bed")).unwrap();
        assert!(insights(&hub, Local::now()).unwrap().iter().any(|i| i.code == "open_while_heating"));
        // It has lost the connection, or nobody has set anything.
        let still = |hub: &Hub| insights(hub, Local::now()).unwrap().iter().any(|i| i.code == "open_while_heating");
        hub.set_online("window", false);
        assert!(!still(&hub), "it may have been closed since");
        hub.set_online("window", true);
        hub.set_online("heat", false);
        assert!(!still(&hub));
        hub.edit("heat", |d| (d.online, d.state) = (true, Map::from_iter([("target_temperature".into(), json!(21.0))]))).unwrap();
        assert!(!still(&hub));
        hub.save_home(1, home("kitchen")).unwrap();
        assert!(!insights(&hub, Local::now()).unwrap().iter().any(|i| i.code == "open_while_heating"));
    }

    #[tokio::test]
    async fn says_what_to_refill_and_what_to_empty() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        device(&hub, "pot", "planter", json!({ "soil_moisture": 9.0, "water_level": 60.0 }));
        device(&hub, "robot", "vacuum", json!({ "waste": 97.0, "status": "error", "battery": 12 }));
        device(&hub, "feeder", "feeder", json!({ "food": 40.0 }));
        let codes: Vec<_> = insights(&hub, Local::now()).unwrap().into_iter().map(|i| (i.code, i.device_id.unwrap())).collect();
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
        // Half an hour of this one has gone by, so half of the same one yesterday is what it is compared with.
        device(&hub, "main", "water_meter", json!({}));
        hub.edit("main", |d| d.capabilities = vec![Capability::number("water", "m³")]).unwrap();
        for (id, cap, t, n) in
            [("plug", "energy", "2026-10-25 09:00", 6.0), ("main", "water", "2026-10-24 09:00", 9.0), ("main", "water", "2026-10-25 09:00", 4.0)]
        {
            used(&hub, id, cap, moment(at(t)), n, 0.0);
        }
        let day = report(&hub, "day", None, now).unwrap();
        assert_eq!(((day.before.consumption * 100.0).round(), (day.volumes[0].before * 100.0).round()), (300.0, 200.0));
        assert!(report(&hub, "decade", None, now).is_err());
        assert!(report(&hub, "day", "9999-12-31".parse().ok(), now).is_err());
    }

    #[tokio::test]
    async fn an_outage_of_the_main_meter_is_no_saving() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let start = moment("2026-06-15T00:00:00".parse().unwrap());
        device(&hub, "grid", "meter", json!({}));
        hub.edit("grid", |d| d.capabilities = vec![Capability::number("energy", "kWh")]).unwrap();
        let hears = |h: i64| {
            hub.db.lock().execute("INSERT INTO samples VALUES('grid', 'energy', ?1, 30, 0, 0, 0)", [start + h * 3600]).unwrap();
            used(&hub, "grid", "energy", start + h * 3600, 0.5, 0.0);
        };
        (-48..-2).for_each(hears);
        let day = || report(&hub, "day", None, "2026-06-15T12:30:00".parse().unwrap()).unwrap();
        assert_eq!((day().total.consumption, day().before.consumption), (0.0, 0.0), "nobody knows what was used today");
        (0..11).for_each(hears);
        assert_eq!((day().total.consumption, day().before.consumption), (5.5, 6.25), "one hour may be lacking");
        // It came yesterday evening. Before that only a plug was counted.
        device(&hub, "plug", "plug", json!({}));
        (-72..0).for_each(|h| used(&hub, "plug", "energy", start + h * 3600, 0.1, 0.0));
        hub.db.lock().execute("DELETE FROM energy WHERE device_id='grid' AND t < ?1", [start - 6 * 3600]).unwrap();
        hub.db.lock().execute("DELETE FROM samples WHERE device_id='grid' AND t < ?1", [start - 6 * 3600]).unwrap();
        assert_eq!((day().total.consumption, day().before.consumption), (5.5, 0.0), "the plug was not the whole house");
        // A second one, of the heating, says nothing today: with it something is missing in the sum.
        (-48..-6).for_each(hears);
        assert_eq!(day().before.consumption, 6.25);
        device(&hub, "heating", "meter", json!({}));
        hub.edit("heating", |d| d.capabilities = vec![Capability::number("energy", "kWh")]).unwrap();
        for h in -48..0 {
            hub.db.lock().execute("INSERT INTO samples VALUES('heating', 'energy', ?1, 30, 0, 0, 0)", [start + h * 3600]).unwrap();
        }
        assert_eq!((day().total.consumption, day().before.consumption), (5.5, 0.0));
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
        assert_eq!(october.until, moment("2026-10-27T00:00:00".parse().unwrap()) * 1000);
        // On the last day of a long month all of a shorter one has gone by.
        for (t, kwh) in [("2027-02-27 12:00", 1.0), ("2027-02-28 23:00", 5.0), ("2027-03-01 00:00", 100.0)] {
            used(&hub, "plug", "energy", moment(at(t)), kwh, 0.0);
        }
        let before = |now: &str| report(&hub, "month", now[..10].parse().ok(), at(now)).unwrap().before.consumption;
        assert_eq!((before("2027-03-31 09:00"), before("2027-03-28 09:00")), (6.0, 1.0));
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
        // A sunny Sunday on which the grid pays for what is taken from it.
        used(&hub, "plug", "energy", moment(at("2026-10-04 12:00")), 10.0, -1.0);
        let sunday = csv(&hub, "electricity", "day", "2026-10-04".parse().ok(), "day", false, at("2026-10-26 09:30")).unwrap();
        assert!(sunday.ends_with("\"Cost, EUR\"\r\n2026-10-04,10.000,-1.000\r\n"), "{sunday}");
        // The last week begins in one month and ends in the next.
        device(&hub, "meter", "water_meter", json!({}));
        hub.edit("meter", |d| d.capabilities = vec![Capability::number("water", "m³")]).unwrap();
        for day in ["2026-10-20 12:00", "2026-10-30 12:00", "2026-11-01 12:00"] {
            used(&hub, "meter", "water", moment(at(day)), 2.0, 0.0);
        }
        let week = csv(&hub, "water", "week", None, "month", false, at("2026-11-02 09:30")).unwrap();
        assert!(week.contains("\r\n2026-10,2.000") && week.contains("\r\n2026-11,2.000"), "{week}");
        // The valve that counted until the meter came has a column only where it did.
        device(&hub, "a valve", "valve", json!({}));
        hub.edit("a valve", |d| d.capabilities = vec![Capability::number("water", "m³")]).unwrap();
        used(&hub, "a valve", "water", moment(at("2026-09-05 12:00")), 3.0, 0.0);
        let month = |date: &str| csv(&hub, "water", "month", date.parse().ok(), "month", false, at("2026-11-02 09:30")).unwrap();
        assert!(month("2026-09-01").contains("\"a valve, m³\""));
        assert!(month("2026-10-01").ends_with("\"Time\",\"meter, m³\"\r\n2026-10,4.000\r\n"), "{}", month("2026-10-01"));
        // Of two meters only one has a price: a day on which the other one counted has no known cost.
        device(&hub, "a hot one", "water_meter", json!({}));
        hub.edit("a hot one", |d| (d.capabilities, d.price) = (vec![Capability::number("water", "m³")], Some(3.))).unwrap();
        used(&hub, "a hot one", "water", moment(at("2026-10-29 12:00")), 1.0, 3.0);
        let days = csv(&hub, "water", "month", "2026-10-01".parse().ok(), "day", false, at("2026-11-02 09:30")).unwrap();
        assert!(days.contains("2026-10-29,1.000,0.000,3.000\r\n") && days.contains("2026-10-30,0.000,2.000,\r\n"), "{days}");
    }
}
