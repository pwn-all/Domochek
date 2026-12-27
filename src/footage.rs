//! What cameras notice: a picture of the moment and, where there is live video, a short clip. The files lie beside the database.

use crate::{
    db::Db,
    hub::{Event, Hub, now_ms},
    recorder::channel,
};
use anyhow::{Context, Result, ensure};
use rusqlite::{Row, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::sync::broadcast::{Receiver, error::RecvError};

const CLIP_SEC: u32 = 10;
/// Of a photo in a list, sharp on a phone as well.
const WIDTH: u32 = 400;
/// Whatever a camera sees within a minute is one visit. Looked for on both sides of now: the clock may have been set back since.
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
    file(&hub.data_dir, id, ext)
}
fn file(data: &Path, id: i64, ext: &str) -> PathBuf {
    data.join("footage").join(format!("{id}.{ext}"))
}

/// The first of `SEEN` that is true here, on whichever channel: a camera may watch several zones.
fn rank(state: &Map<String, Value>) -> Option<usize> {
    SEEN.iter().position(|l| state.iter().any(|(k, v)| *v == true && channel(k).0 == *l))
}

/// Called for every change of a camera, before anybody else hears of it: an automation that starts now can already point at the picture.
pub fn notice(hub: &Hub, device: &str, changed: &Map<String, Value>, now: i64) -> Result<()> {
    let Some(rank) = rank(changed) else { return Ok(()) };
    let c = hub.db.lock();
    let sql = format!("SELECT {FIELDS} FROM footage WHERE device_id=?1 AND t>?2 AND t<?3 ORDER BY t DESC");
    let known = c.query_row(&sql, params![device, now - VISIT_MS, now + VISIT_MS], read);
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
    let now = now_ms();
    let recent = find(hub, "t>?1 AND t<?2 ORDER BY t DESC", [now - VISIT_MS, now + VISIT_MS]).ok()?;
    recent.into_iter().find(|f| devices.contains(&f.device_id.as_str()))
}

/// Tidies up and listens from the moment it is called: before the first camera speaks. What it sees after that is not left over.
pub fn run(hub: Arc<Hub>) -> impl Future<Output = ()> + Send {
    let events = hub.events.subscribe();
    if let Err(e) = prune(&hub, i64::MIN, i64::MAX).and_then(|()| sweep(&hub)) {
        tracing::warn!("camera events: {e:#}");
    }
    follow(hub, events)
}

async fn follow(hub: Arc<Hub>, mut events: Receiver<Event>) {
    let mut last = find(&hub, "photo OR clip ORDER BY id DESC LIMIT 1", []).ok().and_then(|mut l| l.pop()).map_or(0, |f| f.id);
    loop {
        let device = match events.recv().await {
            Ok(Event::State { device_id, state, .. }) if rank(&state).is_some() => Some(device_id),
            // A full queue may have swallowed what a camera saw, and nobody knows of which one.
            Err(RecvError::Lagged(_)) => None,
            Err(RecvError::Closed) => return,
            Ok(_) => continue,
        };
        // Everything that was opened since.
        for f in find(&hub, "id>?1 AND NOT photo AND NOT clip ORDER BY id", [last]).unwrap_or_default() {
            last = f.id;
            tokio::spawn(record(hub.clone(), f));
        }
        // The visit under way may have got a better name.
        let (sql, now) = ("device_id=?1 AND t>?2 AND t<?3 AND (photo OR clip)", now_ms());
        for footage in find(&hub, sql, params![device, now - VISIT_MS, now + VISIT_MS]).unwrap_or_default() {
            hub.emit(Event::Footage { footage });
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
    let column = if ext == "jpg" { "photo" } else { "clip" };
    let sql = format!("UPDATE footage SET {column}=1, bytes=bytes+?2 WHERE id=?1");
    let entered = match tokio::fs::write(&path, &data).await {
        Ok(()) => hub.db.lock().execute(&sql, params![f.id, data.len() as i64]).map_err(Into::into),
        Err(e) => Err(anyhow::Error::from(e)),
    };
    // The camera was removed meanwhile, or half a file is all that the disk had room for.
    if !matches!(entered, Ok(1..)) {
        let _ = tokio::fs::remove_file(&path).await;
        return entered.map(drop);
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
    // Those of a replaced database that found no place yet.
    if hub.db.get("recordings_to_move")? == Some(true) {
        set_aside(&hub.db, &hub.data_dir)?;
        hub.db.set("recordings_to_move", &false)?;
    }
    strays(&hub.db, &hub.data_dir)?.into_iter().try_for_each(|file| Ok(std::fs::remove_file(file)?))
}

/// Where the recordings go that only a replaced database knows. They stay as long as it does. Among the others, as those may lie on a
/// disk of their own.
pub const REPLACED: &str = "footage/before-restore";
/// `db` is about to take the place of another one. May be called again after a power cut in the middle of it.
pub fn set_aside(db: &Db, data: &Path) -> Result<()> {
    let (to, files) = (data.join(REPLACED), strays(db, data)?);
    if !files.is_empty() {
        std::fs::create_dir_all(&to)?;
    }
    files.into_iter().try_for_each(|file| std::fs::rename(&file, to.join(file.file_name().unwrap_or_default())))?;
    // A backup holds no pictures: what it lists without having them here cannot be shown.
    let c = db.lock();
    let ids: Vec<i64> = c.prepare("SELECT id FROM footage")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for id in ids {
        let [photo, clip] = ["jpg", "mp4"].map(|ext| file(data, id, ext).exists());
        if !(photo && clip) {
            c.execute("UPDATE footage SET photo=photo AND ?2, clip=clip AND ?3 WHERE id=?1", params![id, photo, clip])?;
        }
    }
    Ok(())
}

fn strays(db: &Db, data: &Path) -> Result<Vec<PathBuf>> {
    // First the files, then what is known: a visit that is being recorded right now has its entry before its picture.
    let files: Vec<_> = std::fs::read_dir(data.join("footage")).into_iter().flatten().flatten().collect();
    let kept: HashSet<i64> = db.lock().prepare("SELECT id FROM footage")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let stray = |file: &std::fs::DirEntry| {
        let id = file.file_name().to_str().and_then(|n| n.split('.').next()?.parse().ok());
        id.is_some_and(|id| !kept.contains(&id))
    };
    Ok(files.into_iter().filter(stray).map(|f| f.path()).collect())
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
        // Several stretches at once: whoever asks for them takes the whole file too.
        (_, None) if !to.trim().is_empty() => return None,
        (None, _) if !from.trim().is_empty() => return None,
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
        saw(now - 90_000, json!({ "motion_2": true }));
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
        set_aside(&hub.db, &dir).unwrap();
        assert!(dir.join(REPLACED).join("999.jpg").exists(), "only the replaced database knows it");
        std::fs::write(path(&hub, 999, "jpg"), "nobody's").unwrap();
        sweep(&hub).unwrap();
        assert!(!path(&hub, 999, "jpg").exists() && path(&hub, new, "jpg").exists());
        assert!(dir.join(REPLACED).join("999.jpg").exists(), "that one stays as long as the replaced database");
        let more = "INSERT INTO footage(id, device_id, t, label, photo, bytes) VALUES(?1, 'cam', ?2, 'person', 1, ?3)";
        for (id, bytes) in [(1000, KEEP_BYTES - 1), (1001, 1)] {
            hub.db.lock().execute(more, params![id, now, bytes]).unwrap();
        }
        prune(&hub, 0, now).unwrap();
        assert_eq!(ids(Want::default()), [1001, 1000]);
        assert!(!path(&hub, new, "jpg").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    struct Cam;
    #[async_trait::async_trait]
    impl crate::adapters::Adapter for Cam {
        fn id(&self) -> &str {
            "cam"
        }
        fn transport(&self) -> &str {
            "cam"
        }
        async fn discover(&self, _: &Arc<Hub>, _: Option<&str>, _: tokio::sync::mpsc::Sender<crate::model::Candidate>) -> Result<()> {
            Ok(())
        }
        async fn command(&self, _: &Arc<Hub>, _: &crate::model::Device, _: &str, _: &Value) -> Result<()> {
            Ok(())
        }
        async fn snapshot(&self, _: &Arc<Hub>, d: &crate::model::Device) -> Result<Vec<u8>> {
            ensure!(d.id == "door", "the lens is covered");
            let mut jpeg = vec![];
            image::codecs::jpeg::JpegEncoder::new(&mut jpeg).encode_image(&image::RgbImage::new(800, 600))?;
            Ok(jpeg)
        }
        async fn clip(&self, _: &Arc<Hub>, d: &crate::model::Device, _: u32) -> Result<Vec<u8>> {
            Ok(if d.id == "door" { b"\0\0\0\x18ftypmp42".to_vec() } else { b"<html>sign in</html>".to_vec() })
        }
    }

    #[tokio::test]
    async fn whoever_comes_to_the_door_is_recorded() {
        let dir = std::env::temp_dir().join(format!("footage-{}", crate::hub::new_id()));
        let hub = Hub::new(Db::memory(), dir.clone()).unwrap();
        hub.add_adapter(Arc::new(Cam));
        for id in ["door", "yard"] {
            hub.insert_for_test(crate::model::Device {
                id: id.into(),
                name: id.into(),
                kind: "camera".into(),
                adapter: "cam".into(),
                model: None,
                key: id.into(),
                config: Value::Null,
                capabilities: ["motion", "person"].map(crate::model::Capability::bool).into(),
                price: None,
                online: true,
                last_seen: None,
                state: Default::default(),
            });
        }
        let mut events = hub.events.subscribe();
        tokio::spawn(run(hub.clone()));
        let sees = |id: &str, what: &str| hub.report(id, serde_json::Map::from_iter([(what.to_string(), json!(true))]));
        let mut next = async || loop {
            if let Event::Footage { footage } = tokio::time::timeout(Duration::from_secs(5), events.recv()).await.unwrap().unwrap() {
                return footage;
            }
        };
        sees("door", "motion");
        let (first, second) = (next().await, next().await);
        assert!(first.id == second.id && second.photo && second.clip && second.label == "motion", "{second:?}");
        assert!(path(&hub, second.id, "jpg").exists() && path(&hub, second.id, "mp4").exists());
        // While they stand there it turns out who it is.
        sees("door", "person");
        assert_eq!((next().await.label.as_str(), list(&hub, &Want::default()).unwrap().len()), ("person", 1));

        // So much at once that the hub cannot follow: the visitor in it is not forgotten.
        notice(&hub, "door", json!({ "motion": true }).as_object().unwrap(), now_ms() + 2 * VISIT_MS).unwrap();
        for _ in 0..1100 {
            let _ = hub.events.send(Event::Automations);
        }
        for _ in 0..200 {
            if find(&hub, "photo AND clip", []).unwrap().len() == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(find(&hub, "photo AND clip", []).unwrap().len(), 2);

        // A camera that gives neither a picture nor a video leaves no empty entry.
        sees("yard", "motion");
        for _ in 0..200 {
            if find(&hub, "1", []).unwrap().len() == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(find(&hub, "1", []).unwrap().iter().all(|f| f.device_id == "door"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn a_clock_that_was_set_back_hides_no_visitor() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let saw = |t: i64| notice(&hub, "cam", json!({ "person": true }).as_object().unwrap(), t).unwrap();
        let now = now_ms();
        saw(now + 3_600_000);
        saw(now);
        saw(now - 500);
        let all = find(&hub, "1 ORDER BY id", []).unwrap();
        assert_eq!(all.len(), 2, "a clock that is a little late makes no new visit");
        assert_eq!(current(&hub, &["cam"]).unwrap().id, all[1].id);
    }

    #[test]
    fn a_sweep_leaves_alone_what_is_being_recorded() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let _guard = rt.enter();
        let dir = std::env::temp_dir().join(format!("footage-{}", crate::hub::new_id()));
        std::fs::create_dir_all(dir.join("footage")).unwrap();
        let hub = Hub::new(Db::memory(), dir.clone()).unwrap();
        let cameras = std::thread::spawn({
            let hub = hub.clone();
            move || {
                for id in 1..=400 {
                    let sql = "INSERT INTO footage(id, device_id, t, label, photo) VALUES(?1, 'cam', ?1, 'person', 1)";
                    hub.db.lock().execute(sql, [id]).unwrap();
                    std::fs::write(path(&hub, id, "jpg"), "x").unwrap();
                }
            }
        });
        while !cameras.is_finished() {
            sweep(&hub).unwrap();
        }
        cameras.join().unwrap();
        assert_eq!((1..=400).filter(|id| !path(&hub, *id, "jpg").exists()).count(), 0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Two hubs count from one each, and a backup brings a list without pictures.
    #[tokio::test]
    async fn a_restored_list_shows_only_what_was_seen_here() {
        let dir = std::env::temp_dir().join(format!("footage-{}", crate::hub::new_id()));
        std::fs::create_dir_all(dir.join("footage")).unwrap();
        let open = |name: &str| Db::open(&dir.join(name)).unwrap();
        let saw = |db: &Db, id: i64, device: &str| {
            let sql = "INSERT INTO footage(id, device_id, t, label, photo, clip) VALUES(?1, ?2, ?1, 'person', 1, 1)";
            db.lock().execute(sql, params![id, device]).unwrap();
        };
        let (here, backup) = (open("domochek.db"), open("restore.db"));
        saw(&here, 1, "cam");
        saw(&here, 2, "cam");
        saw(&here, 3, "cam");
        saw(&backup, 1, "cam");
        // At the moment of the backup it was still being recorded.
        backup.lock().execute("UPDATE footage SET photo=0, clip=0 WHERE id=1", []).unwrap();
        saw(&backup, 2, "garden of another hub");
        saw(&backup, 9, "cam");
        for id in 1..=3 {
            std::fs::write(dir.join(format!("footage/{id}.jpg")), id.to_string()).unwrap();
        }
        drop((here, backup));
        // The power has gone when only the old database was out of the way.
        std::fs::rename(dir.join("domochek.db"), dir.join("before-restore.db")).unwrap();
        // And there is no place for the pictures of that one yet: until there is, they stay where they are.
        std::fs::write(dir.join(REPLACED), "in the way").unwrap();
        assert!(crate::db::restore(&dir).unwrap());
        let hub = Hub::new(open("domochek.db"), dir.clone()).unwrap();
        drop(run(hub.clone()));
        assert!(path(&hub, 2, "jpg").exists() && path(&hub, 3, "jpg").exists());
        std::fs::remove_file(dir.join(REPLACED)).unwrap();
        drop(run(hub.clone()));
        let shown = list(&hub, &Want::default()).unwrap();
        assert_eq!(shown.iter().map(|f| (f.id, f.photo, f.clip)).collect::<Vec<_>>(), [(1, true, false)]);
        let files = |folder: &str| {
            let mut all: Vec<_> = std::fs::read_dir(dir.join(folder)).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
            all.sort();
            all
        };
        assert_eq!((files("footage"), files(REPLACED)), (vec!["1.jpg".into(), "before-restore".into()], vec!["2.jpg".into(), "3.jpg".into()]));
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
        assert_eq!(range(Some("bytes=10-19,40-49"), 100), None);
        assert_eq!(range(Some("bytes=oops-10"), 100), None);
    }
}
