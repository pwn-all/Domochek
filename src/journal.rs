//! Who did what: sign-ins, everything an administrator changes, locks and gates. Only administrators read it, and nobody
//! can change it through the hub. The same lines go to the system's log, which outlives the database.

use crate::{db::Db, hub::now_ms};
use anyhow::Result;
use rusqlite::params;
use serde_json::{Value, json};

/// The oldest entries make room, so that nobody can fill the disk by knocking.
const KEEP: i64 = 20_000;
/// Failed sign-ins and refusals only push each other out, and never what the family did.
const KEEP_KNOCKS: i64 = 2_000;

/// `what` is a word, or the method and the pattern of the address that was called.
pub fn note(db: &Db, who: &str, ip: &str, what: &str, about: &str, ok: bool) {
    let about: String = about.chars().filter(|c| !c.is_control()).take(120).collect();
    let who: String = who.chars().filter(|c| !c.is_control()).take(60).collect();
    tracing::info!(target: "journal", who, ip, what, about, ok);
    let c = db.lock();
    let sql = "INSERT INTO journal(t, who, ip, what, about, ok) VALUES(?1,?2,?3,?4,?5,?6)";
    let kept = c.execute(sql, params![now_ms(), who, ip, what, about, ok]).and_then(|_| {
        let knocks = "FROM journal WHERE NOT ok";
        if !ok {
            c.execute(&format!("DELETE {knocks} AND id NOT IN (SELECT id {knocks} ORDER BY id DESC LIMIT ?1)"), [KEEP_KNOCKS])?;
        }
        c.execute("DELETE FROM journal WHERE id IN (SELECT id FROM journal ORDER BY id DESC LIMIT -1 OFFSET ?1)", [KEEP])
    });
    if let Err(e) = kept {
        tracing::error!("journal: {e}");
    }
}

/// The same line at most once in ten minutes: a player asks for one recording in many parts.
pub fn note_once(db: &Db, who: &str, ip: &str, what: &str, about: &str) {
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = ONE_AT_A_TIME.lock().unwrap();
    let sql = "SELECT EXISTS(SELECT 1 FROM journal WHERE t>?1 AND t<=?6 AND who=?2 AND ip=?3 AND what=?4 AND about=?5)";
    let now = now_ms();
    let known = db.lock().query_row(sql, params![now - 600_000, who, ip, what, about, now], |r| r.get(0)).unwrap_or(false);
    if !known {
        note(db, who, ip, what, about, true);
    }
}

/// Newest first; `before` is the id of the last one already known.
pub fn list(db: &Db, before: Option<i64>, limit: u32) -> Result<Vec<Value>> {
    let c = db.lock();
    let mut q = c.prepare("SELECT id, t, who, ip, what, about, ok FROM journal WHERE ?1 IS NULL OR id<?1 ORDER BY id DESC LIMIT ?2")?;
    let rows = q.query_map(params![before, limit.min(500)], |r| {
        Ok(json!({ "id": r.get::<_, i64>(0)?, "t": r.get::<_, i64>(1)?, "who": r.get::<_, String>(2)?, "ip": r.get::<_, String>(3)?,
            "what": r.get::<_, String>(4)?, "about": r.get::<_, String>(5)?, "ok": r.get::<_, bool>(6)? }))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Has this account signed in from there before? `address` as the brake counts it: with IPv6 a phone keeps changing its own.
pub fn knows(db: &Db, who: &str, address: &str) -> bool {
    let from = || -> rusqlite::Result<Vec<String>> {
        let c = db.lock();
        let mut q = c.prepare("SELECT DISTINCT ip FROM journal WHERE what='login' AND ok AND who=?1 COLLATE NOCASE")?;
        q.query_map([who], |r| r.get(0))?.collect()
    };
    from().unwrap_or_default().iter().filter_map(|ip| ip.parse().ok()).any(|ip| crate::auth::address(ip) == address)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_who_came_from_where() {
        let db = Db::memory();
        note(&db, "Anna", "192.168.1.7", "login", "", true);
        note(&db, "Anna", "192.168.1.66", "login", "", false);
        note(&db, "Anna", "2001:db8:1:2:aaaa::1", "login", "", true);
        let other = |ip: &str| crate::auth::address(ip.parse().unwrap());
        assert!(knows(&db, "Anna", &other("2001:db8:1:2:bbbb::9")) && !knows(&db, "Anna", &other("2001:db8:1:3::1")));
        assert!(knows(&db, "anna", "192.168.1.7") && !knows(&db, "Anna", "192.168.1.66") && !knows(&db, "Ben", "192.168.1.7"));
        for _ in 0..2 {
            note_once(&db, "Gus", "", "footage", "The cam");
        }
        assert_eq!(list(&db, None, 10).unwrap().len(), 4, "once is enough");
        // The clock is set back by two hours: what lies in the future was not just now.
        db.lock().execute("UPDATE journal SET t=t+7200000 WHERE who='Gus'", []).unwrap();
        note_once(&db, "Gus", "", "footage", "The cam");
        assert_eq!(list(&db, None, 10).unwrap().len(), 5);
        db.lock().execute("DELETE FROM journal WHERE who='Gus'", []).unwrap();
        note(&db, "Eve\n2026-12-24 Anna", "", "login", "", false);
        let all = list(&db, None, 10).unwrap();
        assert_eq!((all.len(), &all[0]["who"]), (4, &json!("Eve2026-12-24 Anna")), "a name cannot forge a line of the log");
        assert_eq!(list(&db, all[0]["id"].as_i64(), 2).unwrap()[1]["ip"], "192.168.1.66");
    }
}
