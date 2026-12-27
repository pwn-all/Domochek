//! SQLite storage. Everything the hub knows lives in one file, so a backup is one file too.

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    path::Path,
    sync::{Mutex, MutexGuard},
};

const MIGRATIONS: &[&str] = &["
CREATE TABLE kv(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE users(id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE COLLATE NOCASE, hash TEXT NOT NULL, admin INTEGER NOT NULL);
CREATE TABLE sessions(token TEXT PRIMARY KEY, user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE, expires INTEGER NOT NULL);
CREATE TABLE devices(id TEXT PRIMARY KEY, adapter TEXT NOT NULL, key TEXT NOT NULL, json TEXT NOT NULL, config TEXT NOT NULL, state TEXT NOT NULL DEFAULT '{}', last_seen INTEGER, UNIQUE(adapter, key));
-- 30-minute buckets; t is the bucket start in unix seconds.
CREATE TABLE samples(device_id TEXT NOT NULL, cap TEXT NOT NULL, t INTEGER NOT NULL, n INTEGER NOT NULL, sum REAL NOT NULL, min REAL NOT NULL, max REAL NOT NULL, PRIMARY KEY(device_id, cap, t)) WITHOUT ROWID;
-- Every change of a non-numeric value (door, motion, lamp); t in unix ms.
CREATE TABLE changes(device_id TEXT NOT NULL, cap TEXT NOT NULL, t INTEGER NOT NULL, value TEXT NOT NULL, PRIMARY KEY(device_id, cap, t)) WITHOUT ROWID;
CREATE INDEX changes_t ON changes(t);
-- Hourly energy, kept forever. cost is fixed at the tariff of that hour.
CREATE TABLE energy(device_id TEXT NOT NULL, cap TEXT NOT NULL, t INTEGER NOT NULL, kwh REAL NOT NULL, cost REAL NOT NULL, PRIMARY KEY(device_id, cap, t)) WITHOUT ROWID;
CREATE TABLE counters(device_id TEXT NOT NULL, cap TEXT NOT NULL, value REAL NOT NULL, t INTEGER NOT NULL, PRIMARY KEY(device_id, cap)) WITHOUT ROWID;
CREATE TABLE people(id TEXT PRIMARY KEY, json TEXT NOT NULL);
CREATE TABLE presence(person_id TEXT NOT NULL, t INTEGER NOT NULL, home INTEGER NOT NULL, source TEXT NOT NULL, PRIMARY KEY(person_id, t)) WITHOUT ROWID;
CREATE TABLE automations(id TEXT PRIMARY KEY, json TEXT NOT NULL);
-- Pauses that are still running, so that a restart does not lose the steps after them. json is the automation as it was started.
CREATE TABLE paused(automation_id TEXT PRIMARY KEY, json TEXT NOT NULL, step INTEGER NOT NULL, due INTEGER NOT NULL);
CREATE TABLE automation_log(automation_id TEXT NOT NULL, t INTEGER NOT NULL, ok INTEGER NOT NULL, detail TEXT NOT NULL);
CREATE INDEX automation_log_t ON automation_log(t);
CREATE TABLE notifications(id INTEGER PRIMARY KEY, t INTEGER NOT NULL, level TEXT NOT NULL, title TEXT NOT NULL, body TEXT NOT NULL, read INTEGER NOT NULL DEFAULT 0);
CREATE TABLE plugins(id TEXT PRIMARY KEY, enabled INTEGER NOT NULL, permissions TEXT NOT NULL, config TEXT NOT NULL DEFAULT '{}');
", "
-- 128 numbers per enrolled photo, never the photo.
CREATE TABLE IF NOT EXISTS faces(id INTEGER PRIMARY KEY, person_id TEXT NOT NULL, data BLOB NOT NULL);
", "
-- What cameras noticed; the pictures and clips are files named after the id, which is never given out twice.
CREATE TABLE footage(id INTEGER PRIMARY KEY AUTOINCREMENT, device_id TEXT NOT NULL, t INTEGER NOT NULL, label TEXT NOT NULL, photo INTEGER NOT NULL DEFAULT 0, clip INTEGER NOT NULL DEFAULT 0, bytes INTEGER NOT NULL DEFAULT 0);
CREATE INDEX footage_t ON footage(t);
ALTER TABLE notifications ADD COLUMN footage INTEGER;
", "
-- used: when the session was last seen; confirmed: when its password was last typed.
ALTER TABLE sessions ADD COLUMN created INTEGER NOT NULL DEFAULT 0;
ALTER TABLE sessions ADD COLUMN used INTEGER NOT NULL DEFAULT 0;
ALTER TABLE sessions ADD COLUMN confirmed INTEGER NOT NULL DEFAULT 0;
ALTER TABLE sessions ADD COLUMN ip TEXT NOT NULL DEFAULT '';
ALTER TABLE sessions ADD COLUMN agent TEXT NOT NULL DEFAULT '';
-- Was it opened over HTTPS? One that has crossed the network readable must never count there.
ALTER TABLE sessions ADD COLUMN secure INTEGER NOT NULL DEFAULT 0;
UPDATE sessions SET created=unixepoch()*1000, used=unixepoch()*1000;
-- Who did what: sign-ins, everything an administrator changes, locks and gates.
CREATE TABLE journal(id INTEGER PRIMARY KEY, t INTEGER NOT NULL, who TEXT NOT NULL, ip TEXT NOT NULL, what TEXT NOT NULL, about TEXT NOT NULL, ok INTEGER NOT NULL);
", "
-- Keys for programs, such as an AI assistant. can: read | use | doors.
CREATE TABLE keys(id TEXT PRIMARY KEY, name TEXT NOT NULL, hash TEXT NOT NULL UNIQUE, user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE, can TEXT NOT NULL, created INTEGER NOT NULL, used INTEGER NOT NULL DEFAULT 0);
", "
-- Guards watch the cameras and nothing else.
ALTER TABLE users ADD COLUMN guard INTEGER NOT NULL DEFAULT 0;
", "
-- What a message is about, so that the page can say where that is and go there. Older messages of the hub itself name the device.
ALTER TABLE notifications ADD COLUMN device_id TEXT;
UPDATE notifications SET device_id=(SELECT CASE count(*) WHEN 1 THEN min(id) END FROM devices WHERE json_extract(json, '$.name')=body)
    WHERE title IN ('Water detected', 'Gas detected', 'Smoke detected', 'The programme has finished');
", "
-- Every Matter server counts its devices from one, so the key names the server too.
UPDATE devices SET key='matter:' || json_extract(config, '$.link') || substr(key, 7) WHERE adapter='matter' AND json_extract(config, '$.link') IS NOT NULL;
"];

pub struct Db(Mutex<Connection>);

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        Self::init(Connection::open(path).with_context(|| format!("open {}", path.display()))?)
    }

    #[cfg(test)]
    pub fn memory() -> Self {
        Self::init(Connection::open_in_memory().unwrap()).unwrap()
    }

    fn init(mut c: Connection) -> Result<Self> {
        // secure_delete: what somebody deletes, a face above all, must not linger in free pages and backups.
        c.execute_batch(
            "PRAGMA secure_delete=ON; PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON; PRAGMA busy_timeout=5000; PRAGMA trusted_schema=OFF;",
        )?;
        let version: usize = c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? as usize;
        anyhow::ensure!(version <= MIGRATIONS.len(), "the database was written by a newer version of Domochek");
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version) {
            let tx = c.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", (i + 1) as i64)?;
            tx.commit()?;
        }
        Ok(Self(Mutex::new(c)))
    }

    /// Queries here take well under a millisecond, so they run on the async threads directly.
    pub fn lock(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// For what must not happen twice: on the disk before this returns. Everything else may lose its last seconds in a power cut.
    pub fn for_sure(&self, sql: &str, p: impl rusqlite::Params) -> Result<()> {
        let c = self.lock();
        c.pragma_update(None, "synchronous", "FULL")?;
        let done = c.execute(sql, p);
        c.pragma_update(None, "synchronous", "NORMAL")?;
        done?;
        Ok(())
    }

    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let text: Option<String> = self.lock().query_row("SELECT value FROM kv WHERE key=?1", [key], |r| r.get(0)).optional()?;
        text.map(|t| serde_json::from_str(&t).with_context(|| format!("stored {key}"))).transpose()
    }

    pub fn set<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        self.lock().execute(
            "INSERT INTO kv VALUES(?1, ?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, serde_json::to_string(value)?],
        )?;
        Ok(())
    }

    /// All rows of a table whose payload is a `json` column.
    pub fn list<T: DeserializeOwned>(&self, table: &'static str) -> Result<Vec<T>> {
        let c = self.lock();
        let mut q = c.prepare(&format!("SELECT json FROM {table} ORDER BY rowid"))?;
        let rows = q.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        rows.iter().map(|t| Ok(serde_json::from_str(t)?)).collect()
    }

    pub fn put<T: Serialize>(&self, table: &'static str, id: &str, value: &T) -> Result<()> {
        self.lock().execute(
            &format!("INSERT INTO {table}(id, json) VALUES(?1, ?2) ON CONFLICT(id) DO UPDATE SET json=excluded.json"),
            params![id, serde_json::to_string(value)?],
        )?;
        Ok(())
    }

    pub fn delete(&self, table: &'static str, id: &str) -> Result<bool> {
        Ok(self.lock().execute(&format!("DELETE FROM {table} WHERE id=?1"), [id])? > 0)
    }

    /// After a restore: nobody stays signed in from back then, no key of that day opens anything and no pause of that day goes on, while the journal is the one
    /// of the database that was replaced, so that a restore wipes no traces. A recording that shares only its number with one of this hub goes.
    pub fn forget_the_past(&self, replaced: &Path) -> Result<()> {
        let c = self.lock();
        c.execute_batch("DELETE FROM sessions; DELETE FROM keys; DELETE FROM paused;")?;
        let kept = || -> rusqlite::Result<()> {
            c.execute("ATTACH ?1 AS replaced", [replaced.to_string_lossy()])?;
            // What was written last goes into the file itself: in the middle of the move the power may go again.
            let _ = c.execute_batch("PRAGMA replaced.wal_checkpoint(TRUNCATE);");
            let copied = c.execute_batch("BEGIN; DELETE FROM journal; INSERT INTO journal SELECT * FROM replaced.journal; COMMIT;");
            if copied.is_err() {
                let _ = c.execute_batch("ROLLBACK;");
            }
            // Every hub counts its recordings from one: under a number that was given out here the files show what this hub has seen.
            let others = "DELETE FROM footage WHERE EXISTS(SELECT 1 FROM replaced.footage r WHERE r.id=footage.id
                AND (r.device_id<>footage.device_id OR r.t<>footage.t))";
            let copied = copied.and(c.execute(others, []).map(drop));
            // And the backup may be from the moment in which a visit was still being recorded.
            let done =
                "UPDATE footage SET (label, photo, clip, bytes) = (r.label, r.photo, r.clip, r.bytes) FROM replaced.footage r WHERE r.id=footage.id";
            let copied = copied.and(c.execute(done, []).map(drop));
            c.execute_batch("DETACH replaced;")?;
            copied
        };
        if replaced.exists()
            && let Err(e) = kept()
        {
            tracing::warn!("the journal and the recordings could not be carried over: {e}");
        }
        Ok(())
    }

    /// A consistent copy of the live database. Years of history take their time, so the hub's own connection stays free meanwhile.
    pub fn backup_to(&self, path: &Path) -> Result<()> {
        let copy = |c: &Connection| c.execute("VACUUM INTO ?1", [path.to_string_lossy()]);
        let c = self.lock();
        // One that is kept in memory has no other connection.
        match c.path().filter(|p| !p.is_empty()).map(String::from) {
            Some(live) => {
                drop(c);
                copy(&Connection::open_with_flags(live, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?)?
            }
            None => copy(&c)?,
        };
        Ok(())
    }
}

/// Is this file a healthy Domochek database that this version can open?
pub fn check_backup(path: &Path) -> Result<()> {
    let ours = || -> rusqlite::Result<bool> {
        let c = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let healthy: String = c.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
        let version: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        // The hub makes neither: they could bring a removed account back again and again. Looked for before anything is asked of them.
        let traps: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type IN ('trigger', 'view'))", [], |r| r.get(0))?;
        let owned = || c.query_row("SELECT EXISTS(SELECT 1 FROM users WHERE admin)", [], |r| r.get(0));
        Ok(healthy == "ok" && (1..=MIGRATIONS.len() as i64).contains(&version) && !traps && owned()?)
    };
    anyhow::ensure!(ours().unwrap_or(false), "this file is not a Domochek backup, or it comes from a newer version");
    Ok(())
}

/// Puts a checked backup in the place of the database. If the power goes out on the way, the next start finishes it: the backup
/// takes its place only when it has forgotten everything, and the database it replaces is never the one that gets deleted.
pub fn restore(dir: &Path) -> Result<bool> {
    let [new, live, kept] = ["restore.db", "domochek.db", "before-restore.db"].map(|name| dir.join(name));
    if !new.exists() {
        return Ok(false);
    }
    let replaced = if live.exists() { &live } else { &kept };
    let db = Db::open(&new)?;
    db.forget_the_past(replaced)?;
    let first = live.exists();
    if first {
        drop_recordings(dir);
    }
    // The write-ahead log goes along: after a power cut it holds the latest changes.
    for suffix in ["-wal", "-shm", ""] {
        let (old, kept) = (dir.join(format!("domochek.db{suffix}")), dir.join(format!("before-restore.db{suffix}")));
        if first {
            let _ = std::fs::remove_file(&kept);
        }
        if old.exists() {
            std::fs::rename(old, kept)?;
        }
    }
    // Before the backup is in its place: from then on, files that it does not know are swept away.
    let moved = crate::footage::set_aside(&db, dir).inspect_err(|e| tracing::warn!("camera events: {e:#}"));
    db.set("recordings_to_move", &moved.is_err())?;
    drop(db);
    std::fs::rename(new, live)?;
    Ok(true)
}

/// What a backup or a restore has left behind when the power went. `main` calls it before anybody can start a new one.
pub fn sweep(dir: &Path) {
    for file in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        if ["restore-", "backup-"].iter().any(|s| name.starts_with(s)) && name.contains(".tmp") {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

/// The database that a restore has replaced holds old secrets and faces, so it does not stay for ever.
pub fn drop_replaced(dir: &Path, after: std::time::Duration) {
    let age = |p: &Path| std::fs::metadata(p).ok()?.modified().ok()?.elapsed().ok();
    if age(&dir.join("before-restore.db")).is_some_and(|a| a > after) {
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(dir.join(format!("before-restore.db{suffix}")));
        }
        drop_recordings(dir);
    }
}

/// Also from where versions up to 0.1.1 put them.
fn drop_recordings(dir: &Path) {
    for old in [crate::footage::REPLACED, "before-restore-footage"] {
        let _ = std::fs::remove_dir_all(dir.join(old));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_power_cut_has_left_behind_is_swept_up() {
        let dir = std::env::temp_dir().join(format!("domochek-sweep-{}", crate::hub::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["restore-a1.tmp", "backup-b2.tmp", "backup-b2.tmp-journal", "restore.db", "domochek.db", "before-restore.db"] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        sweep(&dir);
        let mut left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["before-restore.db", "domochek.db", "restore.db"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_restore_brings_no_sessions_and_no_traps_and_keeps_the_journal() {
        let dir = std::env::temp_dir().join(format!("domochek-restore-{}", crate::hub::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (before, backup) = (dir.join("before-restore.db"), dir.join("backup.db"));
        let old = Db::open(&before).unwrap();
        let anna = crate::auth::add_user(&old, "Anna", "correct horse", true, true).unwrap();
        crate::auth::open_session(&old, &anna, "", "", false).unwrap();
        crate::auth::add_key(&old, &anna, "Claude", "use").unwrap();
        old.lock().execute("INSERT INTO paused VALUES('gate', '{}', 1, 0)", []).unwrap();
        old.backup_to(&backup).unwrap();
        crate::journal::note(&old, "Eve", "", "POST /restore", "", true);

        check_backup(&backup).unwrap();
        let restored = Db::open(&backup).unwrap();
        restored.forget_the_past(&before).unwrap();
        drop(old);
        let count = |t: &str| restored.lock().query_row(&format!("SELECT count(*) FROM {t}"), [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(["users", "sessions", "keys", "paused", "journal"].map(count), [1, 0, 0, 0, 1]);
        restored.lock().execute_batch("CREATE TRIGGER ghost AFTER DELETE ON users BEGIN INSERT INTO users VALUES('g','Ghost','x',1); END;").unwrap();
        drop(restored);
        assert!(check_backup(&backup).is_err(), "a trigger brings a removed account back");

        // Puts it in place, also after a power cut in the middle of it, and never loses what was there.
        let live = dir.join("domochek.db");
        let names =
            |path: &Path| Db::open(path).unwrap().lock().query_row("SELECT group_concat(name) FROM users", [], |r| r.get::<_, String>(0)).unwrap();
        let ben = || {
            let _ = std::fs::remove_file(dir.join("restore.db"));
            let db = Db::open(&dir.join("restore.db")).unwrap();
            crate::auth::add_user(&db, "Ben", "battery staple", true, true).unwrap();
        };
        std::fs::remove_file(&before).unwrap();
        crate::auth::add_user(&Db::open(&live).unwrap(), "Anna", "correct horse", true, true).unwrap();
        ben();
        // The power goes while the old database is in use: its log is still there, with an account and what the journal says last.
        let cut = Db::open(&live).unwrap();
        crate::journal::note(&cut, "Anna", "", "POST /restore", "", true);
        assert!(std::fs::metadata(dir.join("domochek.db-wal")).unwrap().len() > 0);
        std::mem::forget(cut);
        Db::open(&dir.join("restore.db")).unwrap().forget_the_past(&live).unwrap();
        assert_eq!(std::fs::metadata(dir.join("domochek.db-wal")).map_or(0, |m| m.len()), 0, "the log is in the database before anything moves");
        assert!(restore(&dir).unwrap() && !restore(&dir).unwrap());
        assert_eq!((names(&live), names(&before)), ("Ben".into(), "Anna".into()));
        std::fs::remove_file(&live).unwrap();
        ben();
        assert!(restore(&dir).unwrap());
        assert_eq!((names(&live), names(&before)), ("Ben".into(), "Anna".into()), "the old one had been set aside already");

        drop_replaced(&dir, std::time::Duration::from_secs(60));
        assert!(before.exists());
        drop_replaced(&dir, std::time::Duration::ZERO);
        assert!(!before.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
