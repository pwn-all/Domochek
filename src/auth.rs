//! Local accounts, cookie sessions and what stands in the way of guessing.

use crate::{
    db::Db,
    hub::{new_id, now_ms},
};
use anyhow::{Result, anyhow, ensure};
use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv6Addr},
    sync::Mutex,
    time::{Duration, Instant},
};

const DAY_MS: i64 = 86_400_000;
/// A session ends a year after it began, and earlier when nobody has used it for a month.
const SESSION_DAYS: i64 = 365;
const IDLE_DAYS: i64 = 30;
/// How long a typed password vouches for the person in front of an unlocked screen.
const CONFIRMED_MS: i64 = 10 * 60_000;
/// The 5000 most used passwords that are long enough, from SecLists (MIT, Daniel Miessler).
const COMMON: &str = include_str!("common-passwords.txt");

#[derive(Debug, Clone, Serialize)]
pub struct User {
    pub id: String,
    pub name: String,
    /// Members use the home; admins also change it.
    pub admin: bool,
    /// A guard only watches: the cameras, their recordings, doors and alarms. Never together with `admin`.
    pub guard: bool,
}

/// One browser in which somebody has signed in.
#[derive(Debug, Clone)]
pub struct Session {
    pub user: User,
    /// The start of the token's digest: enough to point at a session, useless for getting in.
    pub id: String,
    confirmed: i64,
}
impl Session {
    /// Has the password been typed here just now?
    pub fn is_confirmed(&self) -> bool {
        // A clock that was set back does not make it fresh again.
        (0..CONFIRMED_MS).contains(&(now_ms() - self.confirmed))
    }
}

fn digest(token: &str) -> String {
    hex::encode(Sha256::digest(token))
}

/// Is it good enough for this account?
pub fn check_new(name: &str, password: &str) -> Result<()> {
    ensure!(password.chars().count() >= 8, "the password needs at least 8 characters");
    ensure!(password.len() <= 256, "the password is too long");
    let plain = password.to_lowercase();
    // What is left when the name is taken out has to be a password of its own.
    let rest = plain.replace(&name.to_lowercase(), "").replace("domochek", "");
    ensure!(
        !COMMON.lines().any(|c| c == plain) && rest.chars().count() >= 6,
        "this password is among the first ones anybody would try, choose another"
    );
    Ok(())
}
fn hash(name: &str, password: &str) -> Result<String> {
    check_new(name, password)?;
    Ok(Argon2::default().hash_password(password.as_bytes()).map_err(|e| anyhow!("{e}"))?.to_string())
}

pub fn has_users(db: &Db) -> Result<bool> {
    Ok(db.lock().query_row("SELECT EXISTS(SELECT 1 FROM users)", [], |r| r.get(0))?)
}

pub fn users(db: &Db) -> Result<Vec<User>> {
    let c = db.lock();
    let mut q = c.prepare("SELECT id, name, admin, guard FROM users ORDER BY rowid")?;
    let rows = q.query_map([], |r| Ok(User { id: r.get(0)?, name: r.get(1)?, admin: r.get(2)?, guard: r.get(3)? }))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// `first` creates the owner and only works while there are no accounts at all.
pub fn add_user(db: &Db, name: &str, password: &str, admin: bool, first: bool) -> Result<User> {
    insert_user(db, name, password, (admin, false), first)
}
pub fn add_guard(db: &Db, name: &str, password: &str) -> Result<User> {
    insert_user(db, name, password, (false, true), false)
}
fn insert_user(db: &Db, name: &str, password: &str, (admin, guard): (bool, bool), first: bool) -> Result<User> {
    let name = name.trim();
    ensure!((1..=60).contains(&name.chars().count()), "enter a name of up to 60 characters");
    let (id, hash) = (new_id(), hash(name, password)?);
    let sql = "INSERT OR IGNORE INTO users(id, name, hash, admin, guard) SELECT ?1, ?2, ?3, ?4, ?5 WHERE NOT ?6 OR NOT EXISTS(SELECT 1 FROM users)";
    let c = db.lock();
    ensure!(first || called(&c, name)?.is_none(), "this name is taken");
    let added = c.execute(sql, params![id, name, hash, admin, guard, first])?;
    ensure!(added == 1, if first { "this hub already has an owner" } else { "this name is taken" });
    Ok(User { id, name: name.into(), admin, guard })
}

/// Where a person's own arrangement of the home page is kept.
pub fn widgets_key(user: &str) -> String {
    format!("widgets:{user}")
}

/// How this name is written in its account, if there is one. A phone begins a name with a capital letter, and the database only knows
/// those of the Latin alphabet. Of two accounts from before that differ in nothing else, the one that is written the same comes first.
fn called(c: &rusqlite::Connection, name: &str) -> Result<Option<String>> {
    let all = c.prepare("SELECT name FROM users")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
    let (name, low) = (name.trim(), name.trim().to_lowercase());
    Ok(all.iter().find(|n| *n == name).or_else(|| all.iter().find(|n| n.to_lowercase() == low)).cloned())
}
pub fn known(db: &Db, name: &str) -> Option<String> {
    called(&db.lock(), name).ok()?
}

/// Takes everything along by which this account could still come in: its sessions, and the keys of the phones it has linked.
pub fn remove_user(db: &Db, id: &str) -> Result<()> {
    let c = db.lock();
    let others: i64 = c.query_row("SELECT count(*) FROM users WHERE admin AND id<>?1", [id], |r| r.get(0))?;
    ensure!(others > 0, "the last administrator cannot be removed");
    c.execute("DELETE FROM users WHERE id=?1", [id])?;
    c.execute("DELETE FROM kv WHERE key=?1", [widgets_key(id)])?;
    c.execute("UPDATE people SET json=json_set(json, '$.phone', NULL) WHERE json_extract(json, '$.phone.by')=?1", [id])?;
    Ok(())
}

/// Changing a password signs the user out everywhere.
pub fn set_password(db: &Db, user: &User, password: &str) -> Result<()> {
    let hash = hash(&user.name, password)?;
    let c = db.lock();
    c.execute("UPDATE users SET hash=?2 WHERE id=?1", params![user.id, hash])?;
    c.execute("DELETE FROM sessions WHERE user_id=?1", [&user.id])?;
    Ok(())
}

pub fn check_password(db: &Db, name: &str, password: &str) -> Result<Option<User>> {
    let name = known(db, name).unwrap_or_default();
    let row: Option<(User, String)> = db
        .lock()
        .query_row("SELECT id, name, admin, guard, hash FROM users WHERE name=?1", [name], |r| {
            Ok((User { id: r.get(0)?, name: r.get(1)?, admin: r.get(2)?, guard: r.get(3)? }, r.get(4)?))
        })
        .optional()?;
    let Some((user, hash)) = row else {
        // Spend the same time as a real check, so names cannot be guessed by timing.
        let _ = Argon2::default().hash_password(password.as_bytes());
        return Ok(None);
    };
    let parsed = PasswordHash::new(&hash).map_err(|e| anyhow!("{e}"))?;
    Ok(Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok().then_some(user))
}

/// Returns the token for the cookie; only its digest is stored. `ip` and `agent` let people recognise their devices later.
/// `secure`: it comes in over HTTPS and counts only there.
pub fn open_session(db: &Db, user: &User, ip: &str, agent: &str, secure: bool) -> Result<String> {
    let (token, now) = (hex::encode(rand::random::<[u8; 32]>()), now_ms());
    let agent: String = agent.chars().take(300).collect();
    let sql = "INSERT INTO sessions(token, user_id, expires, created, used, confirmed, ip, agent, secure) VALUES(?1,?2,?3,?4,?4,?4,?5,?6,?7)";
    let c = db.lock();
    c.execute(sql, params![digest(&token), user.id, now + SESSION_DAYS * DAY_MS, now, ip, agent, secure])?;
    // More browsers than anybody has: a script that keeps signing in pushes out only its own.
    c.execute(
        "DELETE FROM sessions WHERE user_id=?1 AND token NOT IN (SELECT token FROM sessions WHERE user_id=?1 ORDER BY used DESC LIMIT 50)",
        [&user.id],
    )?;
    Ok(token)
}

pub fn close_session(db: &Db, token: &str) -> Result<()> {
    db.lock().execute("DELETE FROM sessions WHERE token=?1", [digest(token)])?;
    Ok(())
}

pub fn session(db: &Db, token: &str, secure: bool) -> Option<Session> {
    let (now, key, c) = (now_ms(), digest(token), db.lock());
    let sql = "SELECT u.id, u.name, u.admin, u.guard, s.confirmed, s.used FROM sessions s JOIN users u ON u.id=s.user_id
        WHERE s.token=?1 AND s.expires>?2 AND s.used>?3 AND s.secure=?4";
    let read = |r: &rusqlite::Row| {
        let user = User { id: r.get(0)?, name: r.get(1)?, admin: r.get(2)?, guard: r.get(3)? };
        Ok((Session { user, id: key[..16].into(), confirmed: r.get(4)? }, r.get::<_, i64>(5)?))
    };
    let (session, used) = c.query_row(sql, params![key, now, now - IDLE_DAYS * DAY_MS, secure], read).optional().ok()??;
    // Once an hour is enough, and gentle on an SD card.
    if now - used > 3_600_000 {
        let _ = c.execute("UPDATE sessions SET used=?2 WHERE token=?1", params![key, now]);
    }
    Some(session)
}

/// The password was typed again in this session.
pub fn confirm(db: &Db, token: &str) -> Result<()> {
    db.lock().execute("UPDATE sessions SET confirmed=?2 WHERE token=?1", params![digest(token), now_ms()])?;
    Ok(())
}

/// Where people are signed in: everybody for `None`, otherwise one account.
pub fn sessions(db: &Db, user: Option<&str>) -> Result<Vec<Value>> {
    let c = db.lock();
    let sql = "SELECT substr(s.token, 1, 16), u.name, s.created, s.used, s.ip, s.agent FROM sessions s JOIN users u ON u.id=s.user_id
        WHERE (?1 IS NULL OR u.id=?1) AND s.expires>?2 AND s.used>?3 ORDER BY s.used DESC";
    let now = now_ms();
    let rows = c
        .prepare(sql)?
        .query_map(params![user, now, now - IDLE_DAYS * DAY_MS], |r| {
            Ok(json!({ "id": r.get::<_, String>(0)?, "user": r.get::<_, String>(1)?, "created": r.get::<_, i64>(2)?,
                "used": r.get::<_, i64>(3)?, "ip": r.get::<_, String>(4)?, "agent": r.get::<_, String>(5)? }))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Signs one browser out: any for `None`, otherwise only one of this account.
pub fn end_session(db: &Db, id: &str, user: Option<&str>) -> Result<()> {
    let sql = "DELETE FROM sessions WHERE substr(token, 1, 16)=?1 AND (?2 IS NULL OR user_id=?2)";
    ensure!(db.lock().execute(sql, params![id, user])? > 0, "this device is signed out already");
    Ok(())
}

/// Lets a program in, on behalf of the account it was made for and with no more than a member's rights.
#[derive(Debug, Clone, Serialize)]
pub struct Key {
    pub id: String,
    pub name: String,
    pub user: String,
    /// read | use | doors: only look; also control; also open locks and gates.
    pub can: String,
    pub created: i64,
    /// 0 = never.
    pub used: i64,
}
impl Key {
    /// Who did it, for the journal.
    pub fn signature(&self) -> String {
        format!("{} · {}", self.user, self.name)
    }
}
const KEY: &str = "SELECT k.id, k.name, u.name, k.can, k.created, k.used FROM keys k JOIN users u ON u.id=k.user_id";
fn read_key(r: &rusqlite::Row) -> rusqlite::Result<Key> {
    Ok(Key { id: r.get(0)?, name: r.get(1)?, user: r.get(2)?, can: r.get(3)?, created: r.get(4)?, used: r.get(5)? })
}

/// Returns the key itself, this once; only its digest is stored.
pub fn add_key(db: &Db, user: &User, name: &str, can: &str) -> Result<String> {
    let name = name.trim();
    ensure!((1..=40).contains(&name.chars().count()), "enter a name of up to 40 characters");
    ensure!(["read", "use", "doors"].contains(&can), "unknown right");
    let key = format!("dmk_{}", hex::encode(rand::random::<[u8; 32]>()));
    let sql = "INSERT INTO keys(id, name, hash, user_id, can, created) SELECT ?1,?2,?3,?4,?5,?6 WHERE (SELECT count(*) FROM keys) < 50";
    ensure!(db.lock().execute(sql, params![new_id(), name, digest(&key), user.id, can, now_ms()])? == 1, "there are too many keys already");
    Ok(key)
}
pub fn keys(db: &Db) -> Result<Vec<Key>> {
    let c = db.lock();
    let rows = c.prepare(&format!("{KEY} ORDER BY k.created DESC"))?.query_map([], read_key)?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}
pub fn remove_key(db: &Db, id: &str) -> Result<()> {
    ensure!(db.lock().execute("DELETE FROM keys WHERE id=?1", [id])? > 0, "this key is gone already");
    Ok(())
}
/// Whose key is this?
pub fn key(db: &Db, key: &str) -> Option<Key> {
    let (c, now) = (db.lock(), now_ms());
    let found = c.query_row(&format!("{KEY} WHERE k.hash=?1"), [digest(key)], read_key).optional().ok()??;
    if now - found.used > 3_600_000 {
        let _ = c.execute("UPDATE keys SET used=?2 WHERE id=?1", params![found.id, now]);
    }
    Some(found)
}

pub fn prune(db: &Db) -> Result<()> {
    let now = now_ms();
    db.lock().execute("DELETE FROM sessions WHERE expires<?1 OR used<?2", [now, now - IDLE_DAYS * DAY_MS])?;
    Ok(())
}

/// Over HTTPS the name starts with `__Host-`: browsers then take the cookie from no other machine and no plain page.
const fn cookie_name(secure: bool) -> &'static str {
    if secure { "__Host-domochek" } else { "domochek" }
}
pub fn cookie(token: &str, secure: bool) -> String {
    let age = if token.is_empty() { 0 } else { SESSION_DAYS * 86_400 };
    let name = cookie_name(secure);
    format!("{name}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={age}{}", if secure { "; Secure" } else { "" })
}
/// The token out of one `Cookie` header.
pub fn cookie_token(header: &str, secure: bool) -> Option<&str> {
    header.split(';').find_map(|c| c.trim().strip_prefix(cookie_name(secure))?.strip_prefix('='))
}

// ── Guessing ──────────────────────────────────────────────────────────────────

#[derive(Default)]
struct Knocker {
    busy: bool,
    wrong: u32,
    last: Option<Instant>,
}
/// Who is trying to get in: addresses, and the accounts they try. One attempt at a time per address, and whoever keeps
/// guessing waits longer and longer.
#[derive(Default)]
pub struct Gate(Mutex<HashMap<String, Knocker>>);

/// Wrong passwords an address may type before it has to wait. An account takes more, since anybody can type its name.
const FREE_ADDRESS: u32 = 5;
const FREE_ACCOUNT: u32 = 20;
fn free(key: &str) -> u32 {
    if key.starts_with('@') { FREE_ACCOUNT } else { FREE_ADDRESS }
}
const FORGET: Duration = Duration::from_secs(86_400);

/// Half a minute after the last free attempt, twice as long after each further one, at most a quarter of an hour.
fn pause(wrong: u32, free: u32) -> Duration {
    if wrong < free { Duration::ZERO } else { Duration::from_secs((30 << (wrong - free).min(5)).min(900)) }
}
/// Under what an address is counted. In IPv6 every machine has as many as it likes, so its whole network counts as one.
pub fn address(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(v) => v.to_string(),
        IpAddr::V6(v) => format!("{}/64", Ipv6Addr::from_bits(v.to_bits() >> 64 << 64)),
    }
}
/// Under what the attempts at an account are counted: together wherever they come from, or apart for an address from which
/// it has signed in before. That way nobody can lock the family out by guessing, nor guess freely on the family's own tablet.
pub fn account(name: &str, at_home: Option<&str>) -> String {
    format!("{}@{}", at_home.unwrap_or_default(), name.trim().to_lowercase())
}

impl Gate {
    /// Err: how long to stay away.
    pub fn enter(&self, address: &str, account: Option<&str>) -> Result<(), Duration> {
        let mut all = self.0.lock().unwrap();
        // Somebody else may have the address by now.
        all.retain(|_, k| k.busy || k.last.is_some_and(|t| t.elapsed() < FORGET));
        for key in [Some(address), account].into_iter().flatten() {
            let Some(k) = all.get(key) else { continue };
            let since = k.last.map_or(FORGET, |t| t.elapsed());
            let wait = pause(k.wrong, free(key));
            if since < wait {
                return Err(wait - since);
            }
        }
        let k = all.entry(address.into()).or_default();
        if std::mem::replace(&mut k.busy, true) { Err(Duration::ZERO) } else { Ok(()) }
    }
    pub fn leave(&self, address: &str) {
        let mut all = self.0.lock().unwrap();
        if let Some(k) = all.get_mut(address) {
            k.busy = false;
            if k.wrong == 0 {
                all.remove(address);
            }
        }
    }
    /// Says how the attempt went for the address and for the account.
    pub fn result(&self, address: &str, account: Option<&str>, right: bool) {
        let mut all = self.0.lock().unwrap();
        for key in [Some(address), account].into_iter().flatten() {
            let k = all.entry(key.into()).or_default();
            (k.wrong, k.last) = if right { (0, None) } else { (k.wrong + 1, Some(Instant::now())) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_owner_can_claim_the_hub() {
        let db = Db::memory();
        let owner = add_user(&db, "Anna", "correct horse", true, true).unwrap();
        assert!(add_user(&db, "Eve", "correct horse", true, true).is_err());
        assert!(add_user(&db, "anna", "correct horse", false, false).is_err(), "names differ only in case");
        assert!(remove_user(&db, &owner.id).is_err());
    }

    #[test]
    fn a_removed_account_leaves_no_widgets_and_no_keys_behind() {
        let db = Db::memory();
        add_user(&db, "Anna", "correct horse", true, true).unwrap();
        let ben = add_user(&db, "Ben", "correct horse", false, false).unwrap();
        db.set(&widgets_key(&ben.id), &["energy"]).unwrap();
        let person = |by: &str| json!({ "id": by, "name": by, "phone": { "key": "k", "by": by } });
        [&*ben.id, "anna"].iter().for_each(|by| db.put("people", by, &person(by)).unwrap());
        remove_user(&db, &ben.id).unwrap();
        assert!(db.get::<Vec<String>>(&widgets_key(&ben.id)).unwrap().is_none());
        let phones: Vec<bool> = db.list::<Value>("people").unwrap().iter().map(|p| p["phone"].is_null()).collect();
        assert_eq!(phones, [true, false], "the key of a phone he linked must not open the door any more");
    }

    #[test]
    fn sessions_open_close_and_end_with_a_new_password() {
        let db = Db::memory();
        add_user(&db, "Anna", "correct horse", true, true).unwrap();
        assert!(check_password(&db, "Anna", "wrong horse").unwrap().is_none());
        let u = check_password(&db, "anna", "correct horse").unwrap().unwrap();
        // A phone writes the first letter of a name large, in every alphabet.
        add_user(&db, "мама", "correct horse", false, false).unwrap();
        assert_eq!(check_password(&db, " Мама ", "correct horse").unwrap().unwrap().name, "мама");
        assert!(add_user(&db, "МАМА", "correct horse", false, false).is_err() && known(&db, "Мам").is_none());
        let ben = add_user(&db, "Ben", "correct horse", false, false).unwrap();
        let open = |u: &User| open_session(&db, u, "192.168.1.7", "Safari", false).unwrap();
        let (a, b, c) = (open(&u), open(&u), open(&ben));
        assert!(session(&db, &a, false).unwrap().is_confirmed());
        close_session(&db, &a).unwrap();
        assert!(session(&db, &a, false).is_none());
        // Everybody sees and ends only their own; an administrator any.
        assert_eq!((sessions(&db, Some(&ben.id)).unwrap().len(), sessions(&db, None).unwrap().len()), (1, 2));
        let id = session(&db, &b, false).unwrap().id;
        assert!(end_session(&db, &id, Some(&ben.id)).is_err() && session(&db, &b, false).is_some());
        set_password(&db, &u, "battery staple").unwrap();
        assert!(session(&db, &b, false).is_none() && session(&db, &c, false).is_some());
        end_session(&db, &session(&db, &c, false).unwrap().id, None).unwrap();
        assert!(session(&db, &c, false).is_none());
    }

    #[test]
    fn a_session_nobody_uses_ends() {
        let db = Db::memory();
        let u = add_user(&db, "Anna", "correct horse", true, true).unwrap();
        let t = open_session(&db, &u, "", "", true).unwrap();
        assert!(session(&db, &t, false).is_none(), "it has crossed the network only over HTTPS and stays there");
        let used = |ago: i64| db.lock().execute("UPDATE sessions SET used=?1, confirmed=?1", [now_ms() - ago]).unwrap();
        used(IDLE_DAYS * DAY_MS - 60_000);
        assert!(!session(&db, &t, true).unwrap().is_confirmed(), "the password was typed long ago");
        used(IDLE_DAYS * DAY_MS + 60_000);
        assert!(session(&db, &t, true).is_none());
        prune(&db).unwrap();
        assert!(sessions(&db, None).unwrap().is_empty());
    }

    #[test]
    fn passwords_anybody_would_try_are_refused() {
        let db = Db::memory();
        for bad in ["Password1", "12345678", "anna2026", "Domochek1", "short"] {
            assert!(add_user(&db, "Anna", bad, true, true).is_err(), "{bad}");
        }
        add_user(&db, "Anna", "annas red kettle", true, true).unwrap();
    }

    #[test]
    fn guessing_takes_longer_and_longer() {
        assert_eq!([4, 5, 6, 9, 30].map(|n| pause(n, 5).as_secs()), [0, 30, 60, 480, 900]);
        let gate = Gate::default();
        gate.enter("a", Some("@anna")).unwrap();
        assert_eq!(gate.enter("a", None), Err(Duration::ZERO), "one attempt at a time");
        gate.leave("a");
        for _ in 0..5 {
            gate.result("a", Some("@anna"), false);
        }
        assert!(gate.enter("a", None).is_err_and(|t| t.as_secs() > 20));
        gate.enter("b", Some("@anna")).unwrap();
        for _ in 0..15 {
            gate.result("b", Some("@anna"), false);
        }
        assert!(gate.enter("c", Some("@anna")).is_err(), "many addresses guess at one account");
        gate.enter("d", None).unwrap();
        gate.result("d", Some("@anna"), true);
        gate.enter("c", Some("@anna")).unwrap();
        // Signing in as somebody else in between gives no new attempts at her account on her own tablet.
        let hers = account(" Anna ", Some("tablet"));
        for _ in 0..5 {
            gate.result("tablet", Some(&hers), false);
            gate.result("tablet", Some("tablet@ben"), true);
        }
        assert!(gate.enter("tablet", Some(&hers)).is_err());
        gate.enter("tablet", Some("tablet@ben")).unwrap();
        let ip = |s: &str| address(s.parse().unwrap());
        assert_eq!((ip("192.168.1.7"), ip("fe80::1:2")), ("192.168.1.7".into(), ip("fe80::9")));
    }

    #[test]
    fn a_secure_cookie_goes_by_another_name() {
        assert!(cookie("t", true).starts_with("__Host-domochek=t; Path=/; HttpOnly; SameSite=Strict") && cookie("t", true).ends_with("; Secure"));
        let sent = "a=b; domochek=plain; __Host-domochek=safe";
        assert_eq!((cookie_token(sent, true), cookie_token(sent, false), cookie_token("domochek=plain", true)), (Some("safe"), Some("plain"), None));
    }
}
