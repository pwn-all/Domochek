//! What cameras notice: a picture of the moment and, where there is live video, a short clip. The files lie beside the database.

use crate::hub::{Event, Hub, now_ms};
use anyhow::{Context, Result, ensure};
use rusqlite::{Row, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{collections::HashSet, path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::broadcast::error::RecvError;

const CLIP_SEC: u32 = 10;
/// Of a photo in a list, sharp on a phone as well.
const WIDTH: u32 = 400;
/// Whatever a camera sees within a minute is one visit.
const VISIT_MS: i64 = 60_000;
/// shortcut: a fixed share of the disk, make it a setting if somebody wants to keep more
const KEEP_BYTES: i64 = 2 << 30;
/// What cameras can tell apart. The first one that is true names the visit.
pub const SEEN: [&str; 7] = ["person", "vehicle", "animal", "package", "doorbell", "motion", "occupancy"];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Footage {
    pub id: i64,
    pub device_id: String,
    pub t: i64,
    /// One of `SEEN`.
    pub label: String,
    pub photo: bool,
    pub clip: bool,
}

const FIELDS: &str = "id, device_id, t, label, photo, clip";
fn read(r: &Row) -> rusqlite::Result<Footage> {
    Ok(Footage { id: r.get(0)?, device_id: r.get(1)?, t: r.get(2)?, label: r.get(3)?, photo: r.get(4)?, clip: r.get(5)? })
}

pub fn path(hub: &Hub, id: i64, ext: &str) -> PathBuf {
    hub.data_dir.join("footage").join(format!("{id}.{ext}"))
}

/// Called for every change of a camera, before anybody else hears of it: an automation that starts now can already point at the picture.
pub fn notice(hub: &Hub, device: &str, changed: &Map<String, Value>, now: i64) -> Result<()> {
    let Some(rank) = SEEN.iter().position(|l| changed.get(*l) == Some(&Value::Bool(true))) else { return Ok(()) };
    let c = hub.db.lock();
    let known =
        c.query_row(&format!("SELECT {FIELDS} FROM footage WHERE device_id=?1 AND t>?2 ORDER BY t DESC"), params![device, now - VISIT_MS], read);
    match known {
        // First something moves, a moment later the camera knows what it was.
        Ok(f) if SEEN.iter().position(|l| *l == f.label).is_some_and(|was| rank < was) => {
            c.execute("UPDATE footage SET label=?2 WHERE id=?1", params![f.id, SEEN[rank]])?;
        }
        Ok(_) => {}
        Err(rusqlite::Error::QueryReturnedNoRows) => {
            c.execute("INSERT INTO footage(device_id, t, label) VALUES(?1,?2,?3)", params![device, now, SEEN[rank]])?;
        }
        Err(e) => return Err(e.into()),
    }
    Ok(())
}

fn find(hub: &Hub, sql: &str, args: impl rusqlite::Params) -> Result<Vec<Footage>> {
    let c = hub.db.lock();
    let mut q = c.prepare(&format!("SELECT {FIELDS} FROM footage WHERE {sql}"))?;
    Ok(q.query_map(args, read)?.collect::<rusqlite::Result<_>>()?)
}

/// Which visits somebody wants to see. A list of many thousands is asked for in parts, and searched here, not in the page.
#[derive(Debug, Default, Deserialize)]
pub struct Want {
    device: Option<String>,
    /// The id of the last one already known.
    before: Option<i64>,
    limit: Option<u32>,
    /// One day, by the clock of whoever asks.
    from: Option<i64>,
    to: Option<i64>,
    /// `["<device> person", …]`: what the words somebody typed stand for. The page knows names, rooms and languages, the hub does not.
    pairs: Option<String>,
}

/// Newest first.
pub fn list(hub: &Hub, w: &Want) -> Result<Vec<Footage>> {
    if let Some(p) = &w.pairs {
        serde_json::from_str::<Vec<String>>(p).context("pairs must be a list of texts")?;
    }
    // Named only when it is asked for: with it the database goes by time and sorts, without it the newest are simply the last ones.
    let day = if w.from.is_some() || w.to.is_some() { "AND t>=coalesce(?4, 0) AND t<coalesce(?5, 9e18)" } else { "" };
    let sql = format!(
        "(photo OR clip) AND (?1 IS NULL OR device_id=?1) AND (?2 IS NULL OR id<?2) {day}
            AND (?6 IS NULL OR device_id || ' ' || label IN (SELECT value FROM json_each(?6))) ORDER BY id DESC LIMIT ?3"
    );
    find(hub, &sql, params![w.device, w.before, w.limit.unwrap_or(100).min(200), w.from, w.to, w.pairs])
}

pub fn one(hub: &Hub, id: i64) -> Option<Footage> {
    find(hub, "id=?1", [id]).ok()?.pop()
}

/// The visit one of these devices is seeing right now.
pub fn current(hub: &Hub, devices: &[&str]) -> Option<Footage> {
    let recent = find(hub, "t>?1 ORDER BY t DESC", [now_ms() - VISIT_MS]).ok()?;
    recent.into_iter().find(|f| devices.contains(&f.device_id.as_str()))
}

pub async fn run(hub: Arc<Hub>) {
    let mut events = hub.events.subscribe();
    if let Err(e) = prune(&hub, i64::MIN, now_ms()).and_then(|()| sweep(&hub)) {
        tracing::warn!("camera events: {e:#}");
    }
    let mut last = find(&hub, "photo OR clip ORDER BY id DESC LIMIT 1", []).ok().and_then(|mut l| l.pop()).map_or(0, |f| f.id);
    loop {
        match events.recv().await {
            Ok(Event::State { device_id, state, .. }) if SEEN.iter().any(|l| state.get(*l) == Some(&Value::Bool(true))) => {
                // Everything that was opened since: also what a full queue has swallowed.
                for f in find(&hub, "id>?1 AND NOT photo AND NOT clip ORDER BY id", [last]).unwrap_or_default() {
                    last = f.id;
                    tokio::spawn(record(hub.clone(), f));
                }
                // The visit under way may have got a better name.
                let sql = "device_id=?1 AND t>?2 AND (photo OR clip)";
                for footage in find(&hub, sql, params![device_id, now_ms() - VISIT_MS]).unwrap_or_default() {
                    hub.emit(Event::Footage { footage });
                }
            }
            Err(RecvError::Closed) => return,
            _ => {}
        }
    }
}

async fn record(hub: Arc<Hub>, f: Footage) {
    let Some(d) = hub.device(&f.device_id) else { return };
    let Some(a) = hub.adapter(&d.adapter) else { return };
    let photo = async {
        let jpeg = tokio::time::timeout(Duration::from_secs(10), a.snapshot(&hub, &d)).await.context("no answer")??;
        keep(&hub, &f, "jpg", jpeg).await?;
        // So that nobody has to wait for it later.
        small(&hub, f.id).await;
        Ok(())
    };
    let clip = async {
        let mp4 = tokio::time::timeout(Duration::from_secs(CLIP_SEC as u64 + 20), a.clip(&hub, &d, CLIP_SEC)).await.context("no answer")??;
        ensure!(mp4.get(4..8) == Some(b"ftyp"), "not a video");
        keep(&hub, &f, "mp4", mp4).await
    };
    let (photo, clip): (Result<()>, Result<()>) = tokio::join!(photo, clip);
    if let (Err(p), Err(c)) = (&photo, &clip) {
        tracing::info!("{} noticed something but gave no picture: {p:#}; {c:#}", d.name);
        let _ = hub.db.lock().execute("DELETE FROM footage WHERE id=?1", [f.id]);
    }
    tidy(&hub);
}

/// Lets go of what is older than the owner wants to keep.
pub fn tidy(hub: &Hub) {
    let day = 86_400_000;
    if let Err(e) = prune(hub, now_ms() - hub.settings().history_days as i64 * day, now_ms() - VISIT_MS) {
        tracing::warn!("camera events: {e:#}");
    }
}

async fn keep(hub: &Hub, f: &Footage, ext: &str, data: Vec<u8>) -> Result<()> {
    let path = path(hub, f.id, ext);
    tokio::fs::create_dir_all(path.parent().unwrap()).await?;
    tokio::fs::write(&path, &data).await?;
    let column = if ext == "jpg" { "photo" } else { "clip" };
    let sql = format!("UPDATE footage SET {column}=1, bytes=bytes+?2 WHERE id=?1");
    if hub.db.lock().execute(&sql, params![f.id, data.len() as i64])? == 0 {
        tokio::fs::remove_file(&path).await?; // the camera was removed meanwhile
        return Ok(());
    }
    if let Some(footage) = find(hub, "id=?1", [f.id])?.pop() {
        hub.emit(Event::Footage { footage });
    }
    Ok(())
}

const FILES: [&str; 3] = ["jpg", SMALL, "mp4"];

/// Lets go of what is older than `cut`, of entries before `settled` that never got a picture, and of the oldest when all together take
/// more than their share of the disk.
pub fn prune(hub: &Hub, cut: i64, settled: i64) -> Result<()> {
    let mut gone: Vec<i64> = vec![];
    {
        let mut c = hub.db.lock();
        let tx = c.transaction()?;
        let old = "DELETE FROM footage WHERE t<?1 OR (t<?2 AND NOT photo AND NOT clip) RETURNING id";
        for id in tx.prepare(old)?.query_map([cut, settled], |r| r.get(0))? {
            gone.push(id?);
        }
        let mut over = tx.query_row("SELECT coalesce(sum(bytes), 0) FROM footage", [], |r| r.get::<_, i64>(0))? - KEEP_BYTES;
        if over > 0 {
            let mut q = tx.prepare("SELECT id, bytes FROM footage ORDER BY id")?;
            let mut rows = q.query([])?;
            while over > 0
                && let Some(r) = rows.next()?
            {
                gone.push(r.get(0)?);
                over -= r.get::<_, i64>(1)?;
            }
            for id in &gone {
                tx.execute("DELETE FROM footage WHERE id=?1", [id])?;
            }
        }
        tx.commit()?;
    }
    for file in gone.iter().flat_map(|id| FILES.map(|ext| path(hub, *id, ext))) {
        match std::fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    Ok(())
}

/// Removes files that belong to nothing any more. Looks at every one of them, so only at the start and when a camera goes.
pub fn sweep(hub: &Hub) -> Result<()> {
    let kept: HashSet<i64> = hub.db.lock().prepare("SELECT id FROM footage")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for file in std::fs::read_dir(hub.data_dir.join("footage")).into_iter().flatten().flatten() {
        let id = file.file_name().to_str().and_then(|n| n.split('.').next()?.parse().ok());
        if id.is_some_and(|id| !kept.contains(&id)) {
            std::fs::remove_file(file.path())?;
        }
    }
    Ok(())
}

const SMALL: &str = "small.jpg";
/// The photo in the size a list needs: a camera's own can weigh a megabyte. Made once, and only for as long as somebody waits for it.
pub async fn small(hub: &Arc<Hub>, id: i64) -> PathBuf {
    // One at a time: a photo takes tens of megabytes of memory while it is being read, and a list asks for dozens at once.
    static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let to = path(hub, id, SMALL);
    if to.exists() {
        return to;
    }
    let _turn = ONE_AT_A_TIME.lock().await;
    let hub = hub.clone();
    let full = path(&hub, id, "jpg");
    let make = move || -> Result<PathBuf> {
        if to.exists() {
            return Ok(to);
        }
        let img = crate::faces::decode(&std::fs::read(path(&hub, id, "jpg"))?)?;
        ensure!(img.width() > WIDTH, "small already");
        let small = image::imageops::thumbnail(&img, WIDTH, (img.height() * WIDTH / img.width()).max(1));
        let mut jpeg = vec![];
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 75).encode_image(&small)?;
        // Whoever asks meanwhile sees all of it or nothing.
        let part = path(&hub, id, "part");
        std::fs::write(&part, &jpeg)?;
        std::fs::rename(&part, &to)?;
        if hub.db.lock().execute("UPDATE footage SET bytes=bytes+?2 WHERE id=?1", params![id, jpeg.len() as i64])? == 0 {
            std::fs::remove_file(&to)?; // the camera was removed meanwhile
        }
        Ok(to)
    };
    tokio::task::spawn_blocking(make).await.ok().and_then(Result::ok).unwrap_or(full)
}

/// The bytes a `Range` header asks for, both ends included. None: the whole file. Players on phones insist on this.
pub fn range(header: Option<&str>, len: u64) -> Option<Result<(u64, u64), ()>> {
    let (from, to) = header?.strip_prefix("bytes=")?.split_once('-')?;
    let last = len.checked_sub(1);
    let ends = match (from.trim().parse::<u64>().ok(), to.trim().parse::<u64>().ok()) {
        (Some(a), b) => last.map(|l| (a, b.unwrap_or(l).min(l))),
        (None, Some(tail)) => last.filter(|_| tail > 0).map(|l| (len.saturating_sub(tail), l)),
        _ => return None,
    };
    Some(ends.filter(|(a, b)| a <= b).ok_or(()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use serde_json::json;

    #[tokio::test]
    async fn one_visit_is_one_entry_with_the_best_name_and_goes_with_its_files() {
        let dir = std::env::temp_dir().join(format!("footage-{}", crate::hub::new_id()));
        let hub = Hub::new(Db::memory(), dir.clone()).unwrap();
        let saw = |t: i64, what: Value| notice(&hub, "cam", what.as_object().unwrap(), t).unwrap();
        let now = now_ms();
        saw(now - 90_000, json!({ "motion": false }));
        saw(now - 90_000, json!({ "motion": true }));
        saw(now - 3000, json!({ "motion": true }));
        saw(now - 2000, json!({ "person": true, "motion": true }));
        saw(now - 1000, json!({ "vehicle": true }));
        assert!(list(&hub, &Want::default()).unwrap().is_empty(), "nothing to show before there is a picture");
        let all = find(&hub, "1 ORDER BY id", []).unwrap();
        assert_eq!(all.iter().map(|f| f.label.as_str()).collect::<Vec<_>>(), ["motion", "person"]);
        assert_eq!((current(&hub, &["cam"]).map(|f| f.id), current(&hub, &["other"]).map(|f| f.id)), (Some(all[1].id), None));
        for f in &all {
            keep(&hub, f, "jpg", vec![1, 2, 3]).await.unwrap();
        }
        let ids = |w: Want| list(&hub, &w).unwrap().iter().map(|f| f.id).collect::<Vec<_>>();
        let (old, new) = (all[0].id, all[1].id);
        assert_eq!(ids(Want { device: Some("cam".into()), before: Some(new), ..Default::default() }), [old]);
        assert_eq!(ids(Want { limit: Some(1), ..Default::default() }), [new]);
        assert_eq!(ids(Want { to: Some(now - 60_000), ..Default::default() }), [old]);
        assert_eq!(ids(Want { from: Some(now - 60_000), to: Some(now), ..Default::default() }), [new]);
        assert_eq!(ids(Want { pairs: Some(r#"["cam motion", "other person"]"#.into()), ..Default::default() }), [old]);
        assert!(ids(Want { pairs: Some("[]".into()), ..Default::default() }).is_empty());
        assert!(list(&hub, &Want { pairs: Some("no list".into()), ..Default::default() }).is_err());

        // What is no picture is shown as it is; a real one gets a small copy that goes with it.
        assert_eq!(small(&hub, old).await, path(&hub, old, "jpg"));
        let mut jpeg = vec![];
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg).encode_image(&image::RgbImage::new(1600, 900)).unwrap();
        std::fs::write(path(&hub, old, "jpg"), jpeg).unwrap();
        let copy = small(&hub, old).await;
        assert_eq!((image::image_dimensions(&copy).unwrap(), &copy), ((400, 225), &path(&hub, old, SMALL)));
        prune(&hub, now - 60_000, now).unwrap();
        assert!(!path(&hub, old, "jpg").exists() && !copy.exists() && path(&hub, new, "jpg").exists());

        // Too much for the disk: the oldest go, the newest stay.
        std::fs::write(path(&hub, 999, "jpg"), "nobody's").unwrap();
        sweep(&hub).unwrap();
        assert!(!path(&hub, 999, "jpg").exists() && path(&hub, new, "jpg").exists());
        let more = "INSERT INTO footage(id, device_id, t, label, photo, bytes) VALUES(?1, 'cam', ?2, 'person', 1, ?3)";
        for (id, bytes) in [(1000, KEEP_BYTES - 1), (1001, 1)] {
            hub.db.lock().execute(more, params![id, now, bytes]).unwrap();
        }
        prune(&hub, 0, now).unwrap();
        assert_eq!(ids(Want::default()), [1001, 1000]);
        assert!(!path(&hub, new, "jpg").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn parts_of_a_file() {
        assert_eq!(range(None, 100), None);
        assert_eq!(range(Some("bytes=0-1"), 100), Some(Ok((0, 1))));
        assert_eq!(range(Some("bytes=90-"), 100), Some(Ok((90, 99))));
        assert_eq!(range(Some("bytes=-10"), 100), Some(Ok((90, 99))));
        assert_eq!(range(Some("bytes=100-"), 100), Some(Err(())));
        assert_eq!(range(Some("bytes=0-"), 0), Some(Err(())));
    }
}
