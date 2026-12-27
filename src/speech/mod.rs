//! Turns what somebody said into words, on this hub. Off until a language has been downloaded. A recording lives in memory
//! until its words are known and is never written down.

use crate::{
    hub::{Hub, steady_ms},
    models,
};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{sync::Mutex as Turn, task::AbortHandle};

mod model;
use model::Model;

/// A model for one or more languages, pinned by content: nobody on the way can put another one in its place, and a copy laid
/// into `models/` by hand works for a hub without internet.
struct Pack {
    id: &'static str,
    name: &'static str,
    languages: &'static [&'static str],
    licence: &'static str,
    source: &'static str,
    url: &'static str,
    sha256: &'static str,
    size: u64,
    /// Which of its answers holds plain letters, and which letters by number; the number after the last one is “nothing new”.
    output: usize,
    letters: &'static str,
}

/// The assistant's rules know these two languages; a third one needs its words in `assistant/words.rs` first.
const PACKS: &[Pack] = &[Pack {
    id: "ru-en",
    name: "GigaAM v4 CTC",
    languages: &["ru", "en"],
    licence: "MIT",
    source: "https://huggingface.co/istupakov/gigaam-v4-onnx",
    url: "https://huggingface.co/istupakov/gigaam-v4-onnx/resolve/8dc5855a691fb7f77081a46bf74c33980647c137/v4_ctc.int8.onnx",
    sha256: "5e186aac1fdd2e3a0e6e94a7f80d3ba827b1c28f3a4a68d7aad96f0cf6a1fef9",
    size: 250_327_515,
    output: 1,
    letters: " 'abcdefghijklmnopqrstuvwxyzабвгдежзийклмнопрстуфхцчшщъыьэюя",
}];

const RATE: usize = 16_000;
/// The page stops after 15 seconds; as raw samples, with room to spare.
pub const LONGEST: usize = 20 * RATE * 2;
const IDLE_MS: i64 = 5 * 60_000;
/// What a model needs while it gets ready; it keeps about half of that.
const MEMORY: u64 = 700 << 20;
const PLENTY: u64 = 1536 << 20;
/// What has to stay free on the card.
const SPACE: u64 = 500 << 20;

enum Work {
    Loading(u64, AbortHandle),
    Failed(String),
}

#[derive(Serialize)]
pub struct Shown {
    id: &'static str,
    name: &'static str,
    languages: &'static [&'static str],
    size: u64,
    licence: &'static str,
    source: &'static str,
    sha256: &'static str,
    state: &'static str,
    got: u64,
    error: Option<String>,
}

const BUSY: &str = "the hub is still listening to somebody else, try again in a moment";

pub struct Speech {
    hub: Arc<Hub>,
    /// Whoever builds the program may offer other models; the tests do.
    packs: &'static [Pack],
    http: reqwest::Client,
    work: Mutex<HashMap<&'static str, Work>>,
    /// One recording at a time: each takes all the hub can give.
    model: Turn<Option<(&'static str, Arc<Model>, i64)>>,
}

impl Speech {
    pub fn new(hub: Arc<Hub>) -> Result<Arc<Self>> {
        // The stores of models send on to another server; what comes from there has to match its fingerprint.
        let away = crate::net::client().https_only(true).connect_timeout(Duration::from_secs(10)).redirect(reqwest::redirect::Policy::limited(5));
        Ok(Self::with(hub, PACKS, away.build()?))
    }
    fn with(hub: Arc<Hub>, packs: &'static [Pack], http: reqwest::Client) -> Arc<Self> {
        Arc::new(Self { hub, packs, http, work: Mutex::default(), model: Turn::default() })
    }

    fn file(&self, p: &Pack) -> PathBuf {
        self.hub.data_dir.join("models").join(format!("speech-{}.onnx", p.id))
    }
    /// Only a file that matched its fingerprint gets this name; it is checked again before it is used.
    fn is_here(&self, p: &Pack) -> bool {
        std::fs::metadata(self.file(p)).is_ok_and(|m| m.len() == p.size)
    }
    fn pack(&self, id: &str) -> Result<&'static Pack> {
        self.packs.iter().find(|p| p.id == id).context("no such language")
    }

    /// The languages somebody can speak right now.
    pub fn ready(&self) -> Vec<&'static str> {
        let mut all: Vec<_> = self.packs.iter().filter(|p| self.is_here(p)).flat_map(|p| p.languages).copied().collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    pub fn list(&self) -> Vec<Shown> {
        let work = self.work.lock().unwrap();
        let shown = |p: &'static Pack| {
            let (state, got, error) = match work.get(p.id) {
                Some(Work::Loading(got, _)) => ("loading", *got, None),
                _ if self.is_here(p) => ("ready", p.size, None),
                Some(Work::Failed(why)) => ("failed", 0, Some(why.clone())),
                None => ("none", 0, None),
            };
            let Pack { id, name, languages, licence, source, sha256, size, .. } = *p;
            Shown { id, name, languages, size, licence, source, sha256, state, got, error }
        };
        self.packs.iter().map(shown).collect()
    }

    pub fn download(self: &Arc<Self>, id: &str) -> Result<()> {
        let p = self.pack(id)?;
        let mut work = self.work.lock().unwrap();
        if work.values().any(|w| matches!(w, Work::Loading(..))) {
            ensure!(matches!(work.get(p.id), Some(Work::Loading(..))), "another language is being downloaded");
            return Ok(());
        }
        let file = self.file(p);
        let dir = file.parent().context("models")?;
        std::fs::create_dir_all(dir)?;
        // What a power cut has left of the last try must not take the space for this one.
        let _ = std::fs::remove_file(file.with_extension("part"));
        if !self.is_here(p) {
            let _ = std::fs::remove_file(&file);
        }
        ensure!(space(dir)? > p.size + SPACE, "the hub has too little space for this language");
        let me = self.clone();
        let task = tokio::spawn(async move {
            let got = |n| {
                if let Some(Work::Loading(got, _)) = me.work.lock().unwrap().get_mut(p.id) {
                    *got = n;
                }
            };
            let done = models::fetch(&me.http, p.url, p.sha256, p.size, &file, got).await;
            let mut work = me.work.lock().unwrap();
            work.remove(p.id);
            if let Err(e) = done {
                tracing::warn!("{} could not be downloaded: {e:#}", p.name);
                let damaged = e.to_string().contains("the downloaded model is damaged");
                let why = if damaged { "the downloaded model is damaged" } else { "the language could not be downloaded" };
                work.insert(p.id, Work::Failed(why.into()));
            }
        });
        work.insert(p.id, Work::Loading(0, task.abort_handle()));
        Ok(())
    }

    /// Takes a language away, or stops its download.
    pub async fn remove(&self, id: &str) -> Result<()> {
        let p = self.pack(id)?;
        if let Some(Work::Loading(_, task)) = self.work.lock().unwrap().remove(p.id) {
            task.abort();
        }
        let mut model = self.model.lock().await;
        if model.as_ref().is_some_and(|m| m.0 == p.id) {
            *model = None;
            trim();
        }
        for file in [self.file(p), self.file(p).with_extension("part")] {
            match std::fs::remove_file(file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        Ok(())
    }

    /// The words of a recording: 16-bit samples, 16,000 a second, one channel. An empty one only gets the model ready, while
    /// the person is still speaking.
    pub async fn hear(self: &Arc<Self>, lang: &str, sound: &[u8]) -> Result<String> {
        ensure!(sound.len().is_multiple_of(2) && sound.len() <= LONGEST, "this recording is not usable");
        let p = self.packs.iter().find(|p| p.languages.contains(&lang) && self.is_here(p)).context("this language is not downloaded yet")?;
        // A few may wait their turn; everybody else would only fill the memory.
        static WAITING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
        let place = WAITING.try_acquire().ok().context(BUSY)?;
        let samples: Vec<f32> = sound.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b) as f32 / 32768.0).collect();
        // Finishes even when the caller hangs up: a model that is being read cannot be stopped half-way.
        let me = self.clone();
        let turn = async move {
            let _place = place;
            let mut held = me.model.lock().await;
            let model = match held.take() {
                Some((id, model, _)) if id == p.id => model,
                _ => {
                    ensure!(free_memory().is_none_or(|free| free > MEMORY), "the hub has too little free memory for speech");
                    let file = me.file(p);
                    if !models::is(&file, p.sha256).await {
                        // Out of the way, so that it is offered for download again.
                        let _ = std::fs::rename(&file, file.with_extension("part"));
                        let why = "the downloaded model is damaged";
                        me.work.lock().unwrap().insert(p.id, Work::Failed(why.into()));
                        anyhow::bail!(why);
                    }
                    let model = tokio::task::spawn_blocking(move || Model::load(&file, p.output, p.letters)).await??;
                    trim();
                    me.clone().watch();
                    Arc::new(model)
                }
            };
            let same = model.clone();
            let (length, began) = (samples.len() as f64 / RATE as f64, std::time::Instant::now());
            let words = if samples.is_empty() { Ok(String::new()) } else { tokio::task::spawn_blocking(move || same.words(&samples)).await? };
            tracing::debug!("{length:.1} s of speech took {:.1} s", began.elapsed().as_secs_f64());
            *held = Some((p.id, model, steady_ms()));
            words
        };
        tokio::time::timeout(Duration::from_secs(60), tokio::spawn(turn)).await.context(BUSY)??
    }

    /// Getting ready takes seconds, so the model stays for as long as nobody else needs the memory.
    fn watch(self: Arc<Self>) {
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                let mut held = self.model.lock().await;
                let Some((_, _, at)) = *held else { return };
                if steady_ms() - at < IDLE_MS || free_memory().is_none_or(|free| free > PLENTY) {
                    continue;
                }
                *held = None;
                trim();
                return;
            }
        });
    }
}

/// The allocator would keep hundreds of megabytes for later.
fn trim() {
    #[cfg(target_env = "gnu")]
    unsafe {
        libc::malloc_trim(0);
    }
}

fn space(dir: &Path) -> Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let dir = std::ffi::CString::new(dir.as_os_str().as_bytes())?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    ensure!(unsafe { libc::statvfs(dir.as_ptr(), &mut s) } == 0, std::io::Error::last_os_error());
    Ok(s.f_bavail as u64 * s.f_frsize as u64)
}
fn free_memory() -> Option<u64> {
    let all = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = all.lines().find_map(|l| l.strip_prefix("MemAvailable:"))?;
    Some(line.trim().trim_end_matches(" kB").parse::<u64>().ok()? << 10)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    const TINY: &[Pack] = &[Pack {
        id: "xx",
        name: "Tiny",
        languages: &["xx"],
        licence: "MIT",
        source: "",
        url: "TINY",
        sha256: "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08", // "test"
        size: 4,
        output: 0,
        letters: " ab",
    }];

    #[tokio::test]
    async fn only_the_very_file_that_was_meant_is_taken() {
        let dir = std::env::temp_dir().join(format!("domochek-speech-{}", crate::hub::new_id()));
        let hub = Hub::new(Db::memory(), dir.clone()).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}", listener.local_addr().unwrap());
        let app = axum::Router::new()
            .route("/good", axum::routing::get(|| async { "test" }))
            .route("/bad", axum::routing::get(|| async { "tEst" }))
            // The line breaks after a few letters.
            .route(
                "/torn",
                axum::routing::get(|| async {
                    let pieces = [Ok("te"), Err(std::io::Error::other("gone"))];
                    axum::body::Body::from_stream(futures_util::stream::iter(pieces))
                }),
            );
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let after = async |path: &str| {
            let packs = vec![Pack { url: format!("{at}{path}").leak(), ..TINY[0] }];
            let s = Speech::with(hub.clone(), packs.leak(), reqwest::Client::new());
            s.download("xx").unwrap();
            while s.list()[0].state == "loading" {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            s
        };
        let s = after("/bad").await;
        assert_eq!((s.list()[0].state, s.list()[0].error.as_deref(), s.ready().len()), ("failed", Some("the downloaded model is damaged"), 0));
        assert_eq!(std::fs::read_dir(dir.join("models")).unwrap().count(), 0, "nothing of it stays");
        let s = after("/torn").await;
        assert_eq!((s.list()[0].state, s.list()[0].error.as_deref()), ("failed", Some("the language could not be downloaded")));
        assert_eq!(std::fs::read_dir(dir.join("models")).unwrap().count(), 0, "nor of one that broke off: the next try needs the space");
        let s = after("/good").await;
        assert_eq!((s.list()[0].state, s.ready()), ("ready", vec!["xx"]));
        assert_eq!(s.hear("ru", &[0; 2]).await.unwrap_err().to_string(), "this language is not downloaded yet");
        assert_eq!(s.hear("xx", &[0; 3]).await.unwrap_err().to_string(), "this recording is not usable");
        std::fs::write(dir.join("models/speech-xx.onnx"), "tesT").unwrap();
        assert_eq!(s.hear("xx", &[0; 2]).await.unwrap_err().to_string(), "the downloaded model is damaged", "looked at again before it is used");
        assert_eq!((s.list()[0].state, s.ready().len()), ("failed", 0), "and offered for download again");
        s.remove("xx").await.unwrap();
        assert_eq!((s.list()[0].state, s.download("nn").is_err()), ("none", true));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn a_downloaded_language_is_understood() {
        use sha2::{Digest, Sha256};
        let dir = std::env::temp_dir().join(format!("domochek-speech-{}", crate::hub::new_id()));
        std::fs::create_dir_all(dir.join("models")).unwrap();
        let hub = Hub::new(Db::memory(), dir.clone()).unwrap();
        let file = model::tests::listener();
        std::fs::write(dir.join("models/speech-xx.onnx"), &file).unwrap();
        let packs = vec![Pack { sha256: hex::encode(Sha256::digest(&file)).leak(), size: file.len() as u64, ..TINY[0] }];
        let s = Speech::with(hub, packs.leak(), reqwest::Client::new());
        assert_eq!(s.ready(), ["xx"]);
        let sound = |word| model::tests::said(word).iter().flat_map(|x| ((x * 32767.0) as i16).to_le_bytes()).collect::<Vec<u8>>();
        assert_eq!(s.hear("xx", &[]).await.unwrap(), "", "only got ready");
        // Held in memory now, so the file does not matter any more.
        std::fs::write(dir.join("models/speech-xx.onnx"), vec![0; file.len()]).unwrap();
        assert_eq!(s.hear("xx", &sound("ab-b")).await.unwrap(), "abb");
        s.remove("xx").await.unwrap();
        assert!(s.hear("xx", &sound("ab")).await.is_err() && s.model.lock().await.is_none(), "a language that was taken away is not kept");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// `DOMOCHEK_SPEECH=<model.onnx>:<folder with 16 kHz WAV files> cargo test --release real_recordings -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a model and recordings"]
    fn real_recordings() {
        let given = std::env::var("DOMOCHEK_SPEECH").unwrap();
        let (file, folder) = given.split_once(':').unwrap();
        let began = std::time::Instant::now();
        let p = PACKS.iter().find(|p| p.size == std::fs::metadata(file).unwrap().len()).unwrap();
        let model = Model::load(Path::new(file), p.output, p.letters).unwrap();
        println!("ready after {:.1} s", began.elapsed().as_secs_f64());
        let mut all: Vec<_> = std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().path()).collect();
        all.sort();
        for f in all {
            let wav = std::fs::read(&f).unwrap();
            let sound: Vec<f32> = wav[44..].as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b) as f32 / 32768.0).collect();
            let began = std::time::Instant::now();
            let words = model.words(&sound).unwrap();
            println!(
                "{}\t{:.1} s\t{:.2} s\t{words}",
                f.file_name().unwrap().display(),
                sound.len() as f64 / RATE as f64,
                began.elapsed().as_secs_f64()
            );
        }
    }
}
