//! Who is home. Signals (a phone on the Wi-Fi, a tap in the app, later a recognised face) become arrivals and departures.

use crate::{
    auth::User,
    hub::{Event, Hub, now_ms, steady_ms},
};
use anyhow::{Context, Result, ensure};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr},
    sync::Arc,
    time::Duration,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    #[serde(default)]
    pub id: String,
    pub name: String,
    /// Index into the UI's palette of people.
    #[serde(default)]
    pub color: u8,
    #[serde(default)]
    pub phone: Option<Phone>,
}

/// Phones show every network a made-up MAC address and may change it, so an address says where a phone is and never whose it is.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Phone {
    /// The secret by which the phone itself tells the hub who it belongs to.
    #[serde(default)]
    pub key: String,
    /// The account that linked it: nobody else gets to see the key.
    #[serde(default)]
    pub by: String,
    /// Where it was when it last did so: enough to notice that it has gone.
    #[serde(default)]
    pub ip: Option<Ipv4Addr>,
    #[serde(default)]
    pub mac: Option<String>,
    /// When it last said "I am here".
    #[serde(default)]
    pub heard: i64,
    /// Whether it was here when it was last looked for, whatever its owner has said by hand since. None: nobody knows yet.
    #[serde(default)]
    pub here: Option<bool>,
}

impl Person {
    pub fn validate(&self) -> Result<()> {
        ensure!((1..=60).contains(&self.name.trim().chars().count()), "enter a name of up to 60 characters");
        Ok(())
    }
}

/// Everyone with their current state, as `viewer` may see it: `home` is null until there has been any signal.
pub fn people(hub: &Hub, viewer: &str) -> Result<Vec<Value>> {
    let people: Vec<Person> = hub.db.list("people")?;
    let c = hub.db.lock();
    let mut q = c.prepare("SELECT home, t, source FROM presence WHERE person_id=?1 ORDER BY t DESC LIMIT 1")?;
    people
        .into_iter()
        .map(|p| {
            let last = q.query_row([&p.id], |r| Ok((r.get::<_, bool>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?))).optional()?;
            let mut v = serde_json::to_value(&p)?;
            // The key stays here: it would let anyone who sees this list speak for the phone.
            v["phone"] = json!(p.phone.as_ref().map(|ph| json!({ "seen": ph.ip.is_some(), "mine": ph.by == viewer })));
            v["faces"] = json!(c.query_row("SELECT count(*) FROM faces WHERE person_id=?1", [&p.id], |r| r.get::<_, i64>(0))?);
            v["home"] = json!(last.as_ref().map(|l| l.0));
            v["since"] = json!(last.as_ref().map(|l| l.1));
            v["source"] = json!(last.map(|l| l.2));
            Ok(v)
        })
        .collect()
}

pub fn anyone_home(hub: &Hub) -> Result<bool> {
    Ok(people(hub, "")?.iter().any(|p| p["home"] == true))
}

/// How long after a phone has shown up in the Wi-Fi its key still opens the doors for an arrival.
const LATE_MS: i64 = 10 * 60_000;

/// `source`: phone | wifi | manual | face. A phone that only shows up in the Wi-Fi under its last address is `wifi`: anybody
/// can wear that address, so doors open only once the phone has said its key (`phone`).
pub fn signal(hub: &Hub, person: &str, home: bool, source: &str) -> Result<()> {
    let p: Person = hub.db.list::<Person>("people")?.into_iter().find(|p| p.id == person).context("no such person")?;
    let again;
    let (first, others, t) = {
        let c = hub.db.lock();
        let sql = "SELECT home, source, t FROM presence WHERE person_id=?1 ORDER BY t DESC LIMIT 1";
        let last: Option<(bool, String, i64)> = c.query_row(sql, [person], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
        // The latest entry is where somebody is, also after the clock was set back.
        let now = now_ms();
        let came = last.as_ref().map_or(0, |l| l.2);
        let mut t = last.as_ref().map_or(now, |l| now.max(l.2 + 1));
        // Of two who come at the same moment one is still the first.
        while c.query_row("SELECT EXISTS(SELECT 1 FROM presence WHERE t=?1)", [t], |r| r.get(0))? {
            t += 1;
        }
        again = home && source == "phone" && last.as_ref().is_some_and(|(home, by, _)| *home && by == "wifi");
        match &last {
            Some((_, _, t)) if again => c.execute("UPDATE presence SET source='phone' WHERE person_id=?1 AND t=?2", params![person, t])?,
            Some((now, ..)) if *now == home => return Ok(()),
            _ => c.execute("INSERT OR REPLACE INTO presence VALUES(?1,?2,?3,?4)", params![person, t, home, source])?,
        };
        // By now they are long inside, and nobody waits at the gate any more.
        if again && now - came > LATE_MS {
            return Ok(());
        }
        // Counted together with the write: two people arriving at once must not both look like the second one. And whoever was the
        // first to come still is when the phone says so a moment after somebody else has come as well.
        let sql =
            "SELECT count(*) FROM people WHERE id<>?1 AND (SELECT home FROM presence WHERE person_id=people.id AND t<?2 ORDER BY t DESC LIMIT 1)";
        let until = if again { came } else { i64::MAX };
        (last.is_none(), c.query_row(sql, params![person, until], |r| r.get(0))?, t)
    };
    hub.emit(Event::Presence { person_id: p.id, name: p.name, home, source: source.into(), t, first, again, others });
    Ok(())
}

pub fn log(hub: &Hub, limit: u32) -> Result<Vec<Value>> {
    let c = hub.db.lock();
    let mut q = c.prepare("SELECT person_id, t, home, source FROM presence ORDER BY t DESC LIMIT ?1")?;
    let rows = q.query_map([limit.min(1000)], |r| {
        Ok(json!({ "personId": r.get::<_, String>(0)?, "t": r.get::<_, i64>(1)?, "home": r.get::<_, bool>(2)?, "source": r.get::<_, String>(3)? }))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn remove(hub: &Hub, id: &str) -> Result<()> {
    hub.db.delete("people", id)?;
    hub.db.lock().execute("DELETE FROM presence WHERE person_id=?1", [id])?;
    hub.db.lock().execute("DELETE FROM faces WHERE person_id=?1", [id])?;
    hub.emit(Event::People);
    Ok(())
}

/// The kernel's neighbour table: address → MAC of machines that answered recently.
fn neighbours(table: &str) -> HashMap<Ipv4Addr, String> {
    table
        .lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let (ip, flags, mac) = (f.first()?, f.get(2)?, f.get(3)?);
            (*flags != "0x0" && *mac != "00:00:00:00:00:00").then(|| Some((ip.parse().ok()?, mac.to_lowercase())))?
        })
        .collect()
}

/// None where the system does not tell.
fn read_neighbours() -> Option<HashMap<Ipv4Addr, String>> {
    std::fs::read_to_string("/proc/net/arp").ok().map(|t| neighbours(&t))
}

/// Address of the router, from the kernel's routing table.
fn gateway(routes: &str) -> Option<Ipv4Addr> {
    let fields = routes.lines().skip(1).map(|l| l.split_whitespace().collect::<Vec<_>>());
    let hex = fields.filter(|f| f.get(1) == Some(&"00000000")).find_map(|f| u32::from_str_radix(f.get(2)?, 16).ok())?;
    Some(Ipv4Addr::from(hex.to_le_bytes()))
}

/// The MAC address of a machine in the same network. Whoever comes in through a VPN has none, or shows the one of the router.
fn seat(ip: IpAddr, table: &HashMap<Ipv4Addr, String>, router: Option<Ipv4Addr>) -> Option<(Ipv4Addr, String)> {
    let IpAddr::V4(ip) = ip else { return None };
    let mac = table.get(&ip)?;
    (router.and_then(|r| table.get(&r)) != Some(mac)).then(|| (ip, mac.clone()))
}

pub fn seat_of(ip: IpAddr) -> Option<(Ipv4Addr, String)> {
    seat(ip, &read_neighbours()?, gateway(&std::fs::read_to_string("/proc/net/route").unwrap_or_default()))
}

/// Changes one person in a single step, so that nothing written meanwhile is lost.
pub fn edit<T>(hub: &Hub, id: &str, change: impl FnOnce(&mut Person) -> T) -> Result<T> {
    let c = hub.db.lock();
    let json: Option<String> = c.query_row("SELECT json FROM people WHERE id=?1", [id], |r| r.get(0)).optional()?;
    let mut p: Person = serde_json::from_str(&json.context("no such person")?)?;
    let out = change(&mut p);
    c.execute("UPDATE people SET json=?2 WHERE id=?1", params![id, serde_json::to_string(&p)?])?;
    Ok(out)
}

/// The key for a person's own phone. It stays the same until the phone is unlinked, and only the account that has linked
/// the phone gets it: with the key of somebody else one could come home in their name. Also says whether it is a new one.
pub fn link_phone(hub: &Hub, id: &str, user: &str) -> Result<(String, bool)> {
    ensure!(!cfg!(target_os = "android"), "A hub on Android cannot see which phones are in the Wi-Fi.");
    edit(hub, id, |p| {
        let new = p.phone.is_none();
        let phone = p.phone.get_or_insert_with(|| Phone { key: hex::encode(rand::random::<[u8; 16]>()), by: user.into(), ..Default::default() });
        (phone.by == user).then(|| (phone.key.clone(), new))
    })?
    .context("this phone was linked from another account")
}

/// Members speak for themselves and for those who have no phone here; an administrator for everybody.
pub fn may_speak_for(hub: &Hub, id: &str, user: &User) -> Result<()> {
    let p = hub.db.list::<Person>("people")?.into_iter().find(|p| p.id == id).context("no such person")?;
    ensure!(user.admin || p.phone.is_none_or(|ph| ph.by == user.id), "this phone was linked from another account");
    Ok(())
}

/// Whose phone has this key?
pub fn owner(hub: &Hub, key: &str) -> Result<Option<Person>> {
    let people: Vec<Person> = hub.db.list("people")?;
    Ok(people.into_iter().find(|p| p.phone.as_ref().is_some_and(|ph| !key.is_empty() && ph.key == key)))
}

/// The phone says that it is here, from the app or from an automation of its own that runs when it joins the Wi-Fi.
/// Whatever address it wears today is the one to watch from now on.
pub fn arrive(hub: &Hub, person: &str, (ip, mac): (Ipv4Addr, String)) -> Result<()> {
    edit(hub, person, |p| {
        if let Some(phone) = &mut p.phone {
            // Here also for a hub that starts anew before the next round: it has to notice them leave.
            (phone.ip, phone.mac, phone.heard, phone.here) = (Some(ip), Some(mac), now_ms(), Some(true));
        }
    })?;
    signal(hub, person, true, "phone")?;
    hub.emit(Event::People);
    Ok(())
}

/// Any packet makes the kernel ask "who has this address?"; phones answer that even when asleep.
async fn poke(addresses: impl Iterator<Item = Ipv4Addr>) {
    let Ok(s) = tokio::net::UdpSocket::bind("0.0.0.0:0").await else { return };
    for ip in addresses {
        let _ = s.send_to(&[0], (ip, 9)).await;
    }
}

/// Remembers the phone's new address. False when the phone has spoken for itself, or was unlinked, in the meantime.
fn follow_phone(hub: &Hub, id: &str, old: &Phone, next: &Phone) -> bool {
    // Asked every 20 seconds, and an SD card does not like to be written for nothing.
    if old == next {
        return hub.db.list::<Person>("people").is_ok_and(|all| all.iter().any(|p| p.id == id && p.phone.as_ref() == Some(old)));
    }
    let same = |p: &mut Person| {
        let same = p.phone.as_ref() == Some(old);
        if same {
            p.phone = Some(next.clone());
        }
        same
    };
    edit(hub, id, same).unwrap_or(false)
}

/// What a phone was last seen doing: when it last answered, and whether it counts as here. None: nobody knows yet.
type Trace = (i64, Option<bool>);

/// Only changes speak: a phone that simply stays on the Wi-Fi must not overrule a face at the door or a tap in the app.
fn phone_says((last, here): Trace, found: bool, now: i64, away_after: i64) -> (Trace, Option<bool>) {
    if found {
        // A phone that was only asleep has nothing new to say.
        return ((now, Some(true)), (here != Some(true)).then_some(true));
    }
    let gone = here != Some(false) && now - last > away_after;
    ((last, if gone { Some(false) } else { here }), gone.then_some(false))
}

pub async fn run(hub: Arc<Hub>) {
    let mut seen: HashMap<String, Trace> = HashMap::new();
    let mut swept = 0;
    let mut tick = tokio::time::interval(Duration::from_secs(20));
    loop {
        tick.tick().await;
        let settings = hub.settings();
        if !settings.presence.enabled {
            seen.clear();
            continue;
        }
        let Ok(people) = hub.db.list::<Person>("people") else { continue };
        // The clock may be set in the meantime: that is no quarter of an hour without a phone.
        let now = steady_ms();
        let phones: Vec<_> = people.iter().filter_map(|p| Some((p, p.phone.clone()?.ip?, p.phone.clone()?))).collect();
        poke(phones.iter().map(|(_, ip, _)| *ip)).await;
        // DHCP may have moved a phone: look for its MAC across the subnet, but not on every round.
        let missing = phones.iter().filter(|(p, ..)| seen.get(&p.id).is_none_or(|(t, _)| now - t > 120_000));
        if now - swept > 120_000 {
            swept = now;
            let nets: std::collections::HashSet<[u8; 3]> = missing.map(|(_, ip, _)| ip.octets()).map(|[a, b, c, _]| [a, b, c]).collect();
            poke(nets.into_iter().flat_map(|[a, b, c]| (1..255).map(move |d| Ipv4Addr::new(a, b, c, d)))).await;
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
        // Android shows nobody who else is there: that is no home everybody has left.
        let Some(table) = read_neighbours() else { continue };
        for (p, ip, ph) in phones {
            let found = match &ph.mac {
                Some(mac) => table.iter().find(|(_, m)| *m == mac).map(|(ip, _)| *ip),
                None => table.contains_key(&ip).then_some(ip),
            };
            let next = found.map_or(ph.clone(), |ip| Phone { ip: Some(ip), mac: table.get(&ip).cloned(), ..ph.clone() });
            // It has just come back under another address: what the old one does says nothing any more.
            if !follow_phone(&hub, &p.id, &ph, &next) {
                continue;
            }
            // A short visit between two rounds has to end as well.
            let heard = ph.heard - now_ms() + steady_ms();
            // The clock begins with the start, so a reboot never looks like everyone leaving, nor like everyone coming home.
            let mut before = seen.get(&p.id).copied().unwrap_or((now, ph.here));
            if (before.0 + 1..=now).contains(&heard) {
                before = (heard, Some(true));
            }
            let (trace, change) = phone_says(before, found.is_some(), now, settings.presence.away_after_min as i64 * 60_000);
            seen.insert(p.id.clone(), trace);
            if trace.1 != ph.here {
                let _ = edit(&hub, &p.id, |p| p.phone.iter_mut().filter(|now| now.key == ph.key).for_each(|now| now.here = trace.1));
            }
            if let Some(home) = change {
                let _ = signal(&hub, &p.id, home, if home { "wifi" } else { "phone" });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    #[test]
    fn reads_the_neighbour_table() {
        let t = "IP address       HW type     Flags       HW address            Mask     Device
192.168.1.20     0x1         0x2         A4:83:E7:00:11:22     *        eth0
192.168.1.21     0x1         0x0         00:00:00:00:00:00     *        eth0
";
        let n = neighbours(t);
        assert_eq!(n.len(), 1);
        assert_eq!(n[&"192.168.1.20".parse::<Ipv4Addr>().unwrap()], "a4:83:e7:00:11:22");
    }

    #[tokio::test]
    async fn a_phone_with_a_new_address_is_still_the_same_phone() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        hub.db.put("people", "a", &Person { id: "a".into(), name: "Anna".into(), color: 0, phone: None }).unwrap();
        let (key, new) = link_phone(&hub, "a", "anna").unwrap();
        assert_eq!((key.len(), new, link_phone(&hub, "a", "anna").unwrap()), (32, true, (key.clone(), false)));
        assert!(link_phone(&hub, "a", "ben").is_err(), "the key of somebody else's phone");
        let user = |id: &str, admin| User { id: id.into(), name: String::new(), admin, guard: false };
        assert!(may_speak_for(&hub, "a", &user("ben", false)).is_err());
        assert!(may_speak_for(&hub, "a", &user("anna", false)).is_ok() && may_speak_for(&hub, "a", &user("owner", true)).is_ok());
        assert!(owner(&hub, "").unwrap().is_none() && owner(&hub, "guess").unwrap().is_none());
        let at = |ip: &str, mac: &str| (ip.parse().unwrap(), mac.to_string());
        let phone = || owner(&hub, &key).unwrap().unwrap().phone.unwrap();
        arrive(&hub, "a", at("192.168.1.20", "da:01")).unwrap();
        let old = phone();
        assert_eq!(old.here, Some(true), "also for a hub that starts anew right now");
        arrive(&hub, "a", at("192.168.1.35", "da:02")).unwrap();
        assert_eq!((phone().ip, phone().mac.as_deref()), (Some("192.168.1.35".parse().unwrap()), Some("da:02")));
        assert!(!follow_phone(&hub, "a", &old, &old), "the old address must not come back, nor say that she left");
        assert_eq!(log(&hub, 10).unwrap().len(), 1, "she has been home all the time");
        let shown = people(&hub, "ben").unwrap()[0].to_string();
        assert!(shown.contains("\"seen\":true") && shown.contains("\"mine\":false") && !shown.contains(&key) && !shown.contains("da:02"), "{shown}");
    }

    #[tokio::test]
    async fn who_left_is_away_also_after_the_clock_was_set_back() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        hub.db.put("people", "a", &Person { id: "a".into(), name: "Anna".into(), color: 0, phone: None }).unwrap();
        hub.db.lock().execute("INSERT INTO presence VALUES('a', ?1, 1, 'manual')", [now_ms() + 3_600_000]).unwrap();
        assert!(anyone_home(&hub).unwrap());
        signal(&hub, "a", false, "manual").unwrap();
        assert!(!anyone_home(&hub).unwrap());
    }

    #[test]
    fn only_a_phone_in_the_same_network_counts() {
        let routes = "Iface Destination Gateway Flags
eth0 0000A8C0 00000000 0001
eth0 00000000 0100A8C0 0003
";
        let ip = |s: &str| s.parse::<Ipv4Addr>().unwrap();
        assert_eq!((gateway(routes), gateway("")), (Some(ip("192.168.0.1")), None));
        let table = HashMap::from([(ip("192.168.0.1"), "aa".into()), (ip("192.168.0.7"), "bb".into()), (ip("192.168.0.201"), "aa".into())]);
        let home = |s: &str| seat(s.parse().unwrap(), &table, gateway(routes)).is_some();
        assert!(home("192.168.0.7"));
        assert!(!home("192.168.0.201"), "a VPN of the router answers with the router's own address");
        assert!(!home("10.8.0.2") && !home("8.8.8.8") && !home("fe80::1"));
    }

    #[test]
    fn a_phone_speaks_only_when_something_changes() {
        const MIN: i64 = 60_000;
        let mut trace = (0, None);
        let mut step = |found, minute: i64| {
            let (t, says) = phone_says(trace, found, minute * MIN, 10 * MIN);
            trace = t;
            says
        };
        assert_eq!(step(true, 0), Some(true));
        assert_eq!(step(true, 1), None, "a face at the door may have said “left” meanwhile");
        assert_eq!((step(false, 5), step(false, 11)), (None, None));
        assert_eq!((step(false, 12), step(false, 13)), (Some(false), None), "someone else may have marked them as home");
        assert_eq!(step(true, 60), Some(true));
        assert_eq!((step(false, 61), step(true, 64)), (None, None), "it was only asleep");
    }

    #[test]
    fn a_restart_is_neither_an_arrival_nor_a_departure() {
        let after_a_restart = |stored: Option<bool>, rounds: &[(i64, bool)]| {
            let (mut trace, mut said) = ((0, stored), vec![]);
            for (minute, found) in rounds {
                let (next, says) = phone_says(trace, *found, minute * 60_000, 600_000);
                (trace, said) = (next, said.into_iter().chain(says).collect());
            }
            said
        };
        let (home, nothing) = (Some(true), Vec::<bool>::new());
        assert_eq!(after_a_restart(home, &[(0, true), (1, true)]), nothing, "everybody is at home, before and after");
        assert_eq!(after_a_restart(home, &[(0, false), (5, true), (6, true)]), nothing, "the phone was asleep during the first look");
        assert_eq!(after_a_restart(home, &[(0, false), (11, false), (12, true)]), [false, true], "gone while the hub was off");
        assert_eq!(after_a_restart(Some(false), &[(0, false), (2, true), (30, true)]), [true], "comes home two minutes after the restart");
        assert_eq!(after_a_restart(Some(false), &[(0, false), (30, false)]), nothing, "was away already");
        assert_eq!(after_a_restart(None, &[(0, false), (2, true)]), [true], "nobody knew");
        assert_eq!(after_a_restart(None, &[(0, false), (11, false)]), [false]);
    }

    /// Nobody answers at this address. The clock of the runtime runs as fast as it can.
    #[tokio::test(start_paused = true)]
    async fn a_phone_that_does_not_answer_has_left() {
        let db = Db::memory();
        let mut settings = crate::settings::Settings::default();
        // Less than anybody may choose, so that the test does not take minutes.
        (settings.presence.enabled, settings.presence.away_after_min) = (true, 0);
        db.set("settings", &settings).unwrap();
        let phone =
            Phone { key: "k".into(), by: "anna".into(), ip: Some("127.0.0.9".parse().unwrap()), mac: Some("da:01".into()), ..Default::default() };
        for (id, phone) in [("a", Some(phone)), ("b", None)] {
            db.put("people", id, &Person { id: id.into(), name: id.into(), color: 0, phone }).unwrap();
            db.lock().execute("INSERT INTO presence VALUES(?1, 1, 1, 'manual')", [id]).unwrap();
        }
        let hub = Hub::new(db, std::env::temp_dir()).unwrap();
        let mut events = hub.events.subscribe();
        tokio::spawn(run(hub.clone()));
        let Event::Presence { person_id, home, source, .. } = events.recv().await.unwrap() else { panic!("something else has happened") };
        assert_eq!((&*person_id, home, &*source), ("a", false, "phone"));
        tokio::time::sleep(Duration::from_secs(300)).await;
        assert_eq!(log(&hub, 10).unwrap().len(), 3, "said once; and who has no phone here is where they said");
        let last_seen = || hub.db.list::<Person>("people").unwrap()[0].phone.as_ref().unwrap().here;
        assert_eq!(last_seen(), Some(false), "also after a restart, whatever has been said by hand");
        // Switched off, nobody is looked for.
        signal(&hub, "a", true, "manual").unwrap();
        hub.save_settings(Default::default()).unwrap();
        tokio::time::sleep(Duration::from_secs(300)).await;
        assert_eq!(people(&hub, "").unwrap()[0]["home"], true);
    }

    #[tokio::test]
    async fn repeated_signals_are_one_event() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        hub.db.put("people", "a", &Person { id: "a".into(), name: "Anna".into(), color: 0, phone: None }).unwrap();
        for home in [true, true, false, false] {
            signal(&hub, "a", home, "manual").unwrap();
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        assert_eq!(log(&hub, 10).unwrap().len(), 2);
        assert!(!anyone_home(&hub).unwrap());
        assert!(signal(&hub, "nobody", true, "manual").is_err());
    }

    #[test]
    fn arrivals_know_who_else_is_home() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let _guard = rt.enter();
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        for id in ["a", "b"] {
            hub.db.put("people", id, &Person { id: id.into(), name: id.into(), color: 0, phone: None }).unwrap();
            signal(&hub, id, false, "phone").unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }
        let mut events = hub.events.subscribe();
        signal(&hub, "a", true, "phone").unwrap();
        signal(&hub, "b", true, "phone").unwrap();
        let mut others = vec![];
        while let Ok(Event::Presence { others: n, first, .. }) = events.try_recv() {
            others.push((n, first));
        }
        assert_eq!(others, [(0, false), (1, false)]);

        // Both come together, and the phones say so one after the other: only the first has found the house empty.
        for (id, home, by) in [("a", false, "phone"), ("b", false, "phone"), ("a", true, "wifi"), ("b", true, "wifi")] {
            signal(&hub, id, home, by).unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }
        while events.try_recv().is_ok() {}
        let mut confirmed = vec![];
        for id in ["a", "b"] {
            signal(&hub, id, true, "phone").unwrap();
            let Ok(Event::Presence { others, again, .. }) = events.try_recv() else { panic!("{id} was not heard") };
            confirmed.push((others, again));
        }
        assert_eq!(confirmed, [(0, true), (1, true)]);
        // No two of them at the same moment, or both would be the first.
        for (id, home) in [("a", false), ("b", false), ("a", true), ("b", true)] {
            signal(&hub, id, home, "wifi").unwrap();
        }
        let twice: u32 = hub.db.lock().query_row("SELECT count(*) - count(DISTINCT t) FROM presence", [], |r| r.get(0)).unwrap();
        assert_eq!(twice, 0);
        while events.try_recv().is_ok() {}
        // Hours later nobody stands at the gate.
        hub.db.lock().execute("UPDATE presence SET source='wifi', t=t-3600000 WHERE person_id='a'", []).unwrap();
        signal(&hub, "a", true, "phone").unwrap();
        assert!(events.try_recv().is_err());
    }
}
