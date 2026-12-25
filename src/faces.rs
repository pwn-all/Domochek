//! Recognises the people of the house on its cameras. Off until the owner switches it on. Pictures are looked at in
//! memory and dropped; all that is stored are the 128 numbers per enrolled photo, and they never leave this hub.

use crate::{
    hub::{Hub, now_ms},
    models, presence,
};
use anyhow::{Context, Result, ensure};
use futures_util::future::join_all;
use image::RgbImage;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use tract_onnx::prelude::*;

/// OpenCV Zoo: YuNet finds faces (MIT), SFace tells them apart (Apache-2.0). Pinned by content, so a copy put into
/// `models/` by hand works for a hub without internet.
const ZOO: &str = "https://media.githubusercontent.com/media/opencv/opencv_zoo/48b10fa505aeb51fbd127fc60a5c660040e823b7/models";
const DETECTOR: (&str, &str) =
    ("face_detection_yunet/face_detection_yunet_2023mar.onnx", "8f2383e4dd3cfbb4553ea8718107fc0423210dc964f9f4280604804ed2552fa4");
const RECOGNISER: (&str, &str) =
    ("face_recognition_sface/face_recognition_sface_2021dec.onnx", "0ba9fbfa01b5270c96627c4ef784da859931e02f04419c829e83484087c34e79");

const SIDE: usize = 640;
const CROP: usize = 112;
/// Where SFace expects the eyes, the nose and the corners of the mouth.
const TEMPLATE: [(f32, f32); 5] = [(38.2946, 51.6963), (73.5318, 51.5014), (56.0252, 71.7366), (41.5493, 92.3655), (70.7299, 92.2041)];
/// OpenCV suggests 0.363. A stranger taken for a resident is worse than a resident missed on one frame.
const SAME_PERSON: f32 = 0.42;
const PHOTOS_PER_PERSON: i64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Sees people who are coming in.
    In,
    /// Sees people who are leaving.
    Out,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FaceSettings {
    pub enabled: bool,
    /// Cameras that may look for faces. The others never do.
    pub cameras: BTreeMap<String, Role>,
}

#[derive(Clone, Serialize)]
#[serde(tag = "status", content = "error", rename_all = "lowercase")]
pub enum Status {
    Off,
    Downloading,
    Ready,
    Failed(String),
}

struct Face {
    score: f32,
    /// left, top, width, height
    area: [f32; 4],
    points: [(f32, f32); 5],
}

type Model = Arc<TypedRunnableModel>;
struct Engine {
    detector: Model,
    recogniser: Model,
}

/// SFace wants red, green, blue; YuNet blue, green, red. Both take plain 0–255 values.
fn tensor(img: &RgbImage, side: usize, channels: [usize; 3]) -> Tensor {
    let (w, h) = (img.width() as usize, img.height() as usize);
    tract_ndarray::Array4::from_shape_fn(
        (1, 3, side, side),
        |(_, c, y, x)| if x < w && y < h { img[(x as u32, y as u32)][channels[c]] as f32 } else { 0.0 },
    )
    .into()
}

impl Engine {
    fn load(dir: &Path) -> Result<Self> {
        let model = |name: &str| -> Result<Model> { tract_onnx::onnx().model_for_path(dir.join(file_name(name)))?.into_optimized()?.into_runnable() };
        Ok(Self { detector: model(DETECTOR.0)?, recogniser: model(RECOGNISER.0)? })
    }

    fn detect(&self, img: &RgbImage) -> Result<Vec<Face>> {
        let scale = (SIDE as f32 / img.width().max(img.height()) as f32).min(1.0);
        let fit = |v: u32| ((v as f32 * scale) as u32).max(1);
        let small = image::imageops::thumbnail(img, fit(img.width()), fit(img.height()));
        let out = self.detector.run(tvec!(tensor(&small, SIDE, [2, 1, 0]).into()))?;
        let values = |i: usize| out[i].to_plain_array_view::<f32>().map(|v| v.iter().copied().collect::<Vec<f32>>());
        let mut found: Vec<Face> = vec![];
        for (i, stride) in [8usize, 16, 32].into_iter().enumerate() {
            let (class, object, area, points) = (values(i)?, values(i + 3)?, values(i + 6)?, values(i + 9)?);
            let columns = SIDE / stride;
            for n in 0..class.len() {
                let score = (class[n].clamp(0.0, 1.0) * object[n].clamp(0.0, 1.0)).sqrt();
                if score < 0.8 {
                    continue;
                }
                let (column, row, stride) = ((n % columns) as f32, (n / columns) as f32, stride as f32 / scale);
                let a = &area[n * 4..n * 4 + 4];
                let (w, h) = (a[2].exp() * stride, a[3].exp() * stride);
                let p = &points[n * 10..n * 10 + 10];
                found.push(Face {
                    score,
                    area: [(column + a[0]) * stride - w / 2.0, (row + a[1]) * stride - h / 2.0, w, h],
                    points: std::array::from_fn(|k| ((column + p[k * 2]) * stride, (row + p[k * 2 + 1]) * stride)),
                });
            }
        }
        // The same face answers from several cells: keep the surest.
        found.sort_by(|a, b| b.score.total_cmp(&a.score));
        let mut faces: Vec<Face> = vec![];
        for f in found {
            if faces.iter().all(|k| overlap(&k.area, &f.area) < 0.3) {
                faces.push(f);
            }
        }
        Ok(faces)
    }

    fn describe(&self, img: &RgbImage, face: &Face) -> Result<Vec<f32>> {
        let out = self.recogniser.run(tvec!(tensor(&straighten(img, &face.points), CROP, [0, 1, 2]).into()))?;
        let v: Vec<f32> = out[0].to_plain_array_view::<f32>()?.iter().copied().collect();
        let length = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        ensure!(length.is_finite() && length > 0.0, "the face could not be read");
        Ok(v.into_iter().map(|x| x / length).collect())
    }

    /// Everyone on the picture who is known.
    fn who(&self, jpeg: &[u8], known: &[(String, Vec<f32>)]) -> Result<Vec<String>> {
        let img = decode(jpeg)?;
        let mut out = vec![];
        // A face of fewer pixels carries too little to tell people apart.
        for f in self.detect(&img)?.iter().filter(|f| f.area[2] >= 48.0) {
            let v = self.describe(&img, f)?;
            let best = known.iter().map(|(id, k)| (id, likeness(k, &v))).max_by(|a, b| a.1.total_cmp(&b.1));
            out.extend(best.filter(|(_, s)| *s >= SAME_PERSON).map(|(id, _)| id.clone()));
        }
        // Somebody next to their own reflection was still seen once.
        out.sort();
        out.dedup();
        Ok(out)
    }
}

fn overlap(a: &[f32; 4], b: &[f32; 4]) -> f32 {
    let side = |i: usize| ((a[i] + a[i + 2]).min(b[i] + b[i + 2]) - a[i].max(b[i])).max(0.0);
    let common = side(0) * side(1);
    common / (a[2] * a[3] + b[2] * b[3] - common)
}

fn likeness(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

pub fn decode(jpeg: &[u8]) -> Result<RgbImage> {
    let mut r = image::ImageReader::with_format(std::io::Cursor::new(jpeg), image::ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(8192), Some(8192), Some(256 << 20));
    r.limits(limits);
    Ok(r.decode().context("this picture cannot be read")?.into_rgb8())
}

/// Turns, scales and moves the face so that its features land on the template (least squares, no distortion).
fn straighten(img: &RgbImage, points: &[(f32, f32); 5]) -> RgbImage {
    let mean = |p: &[(f32, f32); 5]| (p.iter().map(|p| p.0).sum::<f32>() / 5.0, p.iter().map(|p| p.1).sum::<f32>() / 5.0);
    let ((mx, my), (tx, ty)) = (mean(points), mean(&TEMPLATE));
    let (mut a, mut b, mut size) = (0.0, 0.0, 0.0);
    for ((x, y), (u, v)) in points.iter().zip(&TEMPLATE) {
        let (x, y, u, v) = (x - mx, y - my, u - tx, v - ty);
        (a, b, size) = (a + x * u + y * v, b + x * v - y * u, size + x * x + y * y);
    }
    (a, b) = (a / size, b / size);
    let k = a * a + b * b;
    RgbImage::from_fn(CROP as u32, CROP as u32, |u, v| {
        let (u, v) = (u as f32 - tx, v as f32 - ty);
        let (x, y) = ((a * u + b * v) / k + mx, (a * v - b * u) / k + my);
        image::imageops::interpolate_bilinear(img, x, y).unwrap_or(image::Rgb([0; 3]))
    })
}

/// Turns single sightings into "came" and "left".
#[derive(Default)]
struct Sightings {
    last: HashMap<(String, String), i64>,
    decided: HashMap<String, (bool, i64)>,
}
impl Sightings {
    fn add(&mut self, camera: &str, person: &str, home: bool, now: i64) -> bool {
        let before = self.last.insert((camera.into(), person.into()), now);
        // One frame may be a mistake; two within a few seconds hardly are.
        if before.is_none_or(|t| now - t > 15_000) {
            return false;
        }
        // Whoever has just left may turn round in front of the other camera without coming back.
        if self.decided.get(person).is_some_and(|(h, t)| *h != home && now - t < 60_000) {
            return false;
        }
        self.decided.insert(person.into(), (home, now));
        true
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap()
}

pub struct Faces {
    hub: Arc<Hub>,
    engine: Mutex<Option<Arc<Engine>>>,
    status: Mutex<Status>,
}

impl Faces {
    pub fn new(hub: Arc<Hub>) -> Arc<Self> {
        Arc::new(Self { hub, engine: Mutex::default(), status: Mutex::new(Status::Off) })
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }

    async fn prepare(&self) -> Result<Arc<Engine>> {
        let dir = self.hub.data_dir.join("models");
        std::fs::create_dir_all(&dir)?;
        for (path, sha256) in [DETECTOR, RECOGNISER] {
            let done = models::fetch(&self.hub.http, &format!("{ZOO}/{path}"), sha256, 64 << 20, &dir.join(file_name(path)), |_| ()).await;
            done.context("the recognition models could not be downloaded")?;
        }
        Ok(Arc::new(tokio::task::spawn_blocking(move || Engine::load(&dir)).await??))
    }

    /// Learns a face from one photo. The photo itself is not kept.
    pub async fn learn(&self, person: String, jpeg: Vec<u8>) -> Result<()> {
        let engine = self.engine.lock().unwrap().clone().context("switch on face recognition first")?;
        let v = tokio::task::spawn_blocking(move || {
            let img = decode(&jpeg)?;
            let faces = engine.detect(&img)?;
            ensure!(!faces.is_empty(), "no face was found on this photo");
            ensure!(faces.len() == 1, "there must be only one face on the photo");
            ensure!(faces[0].area[2] >= 80.0, "the face is too small, come closer");
            engine.describe(&img, &faces[0])
        })
        .await??;
        let data: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
        {
            let c = self.hub.db.lock();
            let known: bool = c.query_row("SELECT count(*) FROM people WHERE id=?1", [&person], |r| r.get(0))?;
            ensure!(known, "no such person");
            let count: i64 = c.query_row("SELECT count(*) FROM faces WHERE person_id=?1", [&person], |r| r.get(0))?;
            ensure!(count < PHOTOS_PER_PERSON, "ten photos are enough");
            c.execute("INSERT INTO faces(person_id, data) VALUES(?1, ?2)", params![person, data])?;
        }
        self.hub.emit(crate::hub::Event::People);
        Ok(())
    }

    fn known(&self) -> Result<Vec<(String, Vec<f32>)>> {
        let c = self.hub.db.lock();
        let mut q = c.prepare_cached("SELECT person_id, data FROM faces")?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get::<_, Vec<u8>>(1)?)))?;
        rows.map(|r| r.map(|(id, d)| (id, d.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect())).map_err(Into::into)).collect()
    }

    pub async fn run(self: Arc<Self>) {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let (mut seen, mut moved, mut due) = (Sightings::default(), HashMap::<String, i64>::new(), HashMap::<String, i64>::new());
        let mut retry_at = 0;
        loop {
            tick.tick().await;
            let settings = self.hub.settings();
            if !settings.faces.enabled {
                *self.engine.lock().unwrap() = None;
                *self.status.lock().unwrap() = Status::Off;
                (retry_at, seen) = (0, Sightings::default());
                continue;
            }
            let ready = self.engine.lock().unwrap().clone();
            let engine = match ready {
                Some(e) => e,
                None if now_ms() < retry_at => continue,
                None => {
                    *self.status.lock().unwrap() = Status::Downloading;
                    match self.prepare().await {
                        Ok(e) => {
                            *self.engine.lock().unwrap() = Some(e);
                            *self.status.lock().unwrap() = Status::Ready;
                            // The download took a while: start over with the settings as they are now.
                            continue;
                        }
                        Err(e) => {
                            tracing::warn!("faces: {e:#}");
                            *self.status.lock().unwrap() = Status::Failed(e.to_string());
                            retry_at = now_ms() + 60_000;
                            continue;
                        }
                    }
                }
            };
            let Ok(known) = self.known().map(Arc::new) else { continue };
            if known.is_empty() {
                continue;
            }
            let now = now_ms();
            let mut look = vec![];
            for (id, role) in &settings.faces.cameras {
                let Some(d) = self.hub.device(id).filter(|d| d.online) else { continue };
                if d.state.get("motion").and_then(|v| v.as_bool()) == Some(true) {
                    moved.insert(id.clone(), now);
                }
                // shortcut: a camera that does not report motion is looked at every 3 s; add motion detection of our own if that proves too heavy for the Pi.
                let senses = d.capabilities.iter().any(|c| c.id == "motion");
                let active = !senses || moved.get(id).is_some_and(|t| now - t < 15_000);
                if active && due.get(id).is_none_or(|t| now >= *t) {
                    due.insert(id.clone(), now + if senses { 1000 } else { 3000 });
                    look.push((d, *role));
                }
            }
            let hub = &self.hub;
            let pictures = join_all(look.into_iter().map(|(d, role)| async move {
                let a = hub.adapter(&d.adapter)?;
                let jpeg = tokio::time::timeout(Duration::from_secs(8), a.snapshot(hub, &d)).await.ok()?.ok()?;
                Some((d.id, role, jpeg))
            }))
            .await;
            for (camera, role, jpeg) in pictures.into_iter().flatten() {
                let (engine, known) = (engine.clone(), known.clone());
                let Ok(Ok(people)) = tokio::task::spawn_blocking(move || engine.who(&jpeg, &known)).await else { continue };
                for p in people {
                    // Switched off or removed while the picture was being looked at.
                    if self.hub.settings().faces.enabled && seen.add(&camera, &p, role == Role::In, now_ms()) {
                        let _ = presence::signal(&self.hub, &p, role == Role::In, "face");
                    }
                }
            }
        }
    }
}

pub fn forget(hub: &Hub, person: &str) -> Result<()> {
    hub.db.lock().execute("DELETE FROM faces WHERE person_id=?1", [person])?;
    hub.emit(crate::hub::Event::People);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tilted_face_is_put_upright() {
        // The template turned by 30°, twice as large and moved: straightening must bring every mark back.
        let (sin, cos) = 30f32.to_radians().sin_cos();
        let place = |(x, y): (f32, f32)| (2.0 * (x * cos - y * sin) + 150.0, 2.0 * (x * sin + y * cos) + 20.0);
        let mut img = RgbImage::new(420, 420);
        for p in TEMPLATE {
            let (x, y) = place(p);
            for (dx, dy) in (-3i32..=3).flat_map(|a| (-3i32..=3).map(move |b| (a, b))) {
                img.put_pixel((x as i32 + dx) as u32, (y as i32 + dy) as u32, image::Rgb([255; 3]));
            }
        }
        let out = straighten(&img, &TEMPLATE.map(place));
        for (x, y) in TEMPLATE {
            assert!(out[(x.round() as u32, y.round() as u32)][0] > 200, "{x} {y}");
        }
        assert_eq!(out[(5, 5)][0], 0);
    }

    #[test]
    fn one_frame_proves_nothing_and_leaving_is_not_undone_by_a_glance_back() {
        let mut s = Sightings::default();
        assert!(!s.add("hall", "a", false, 0));
        assert!(!s.add("hall", "a", false, 20_000), "too long ago");
        assert!(s.add("hall", "a", false, 21_000));
        assert!(!s.add("street", "a", true, 25_000));
        assert!(!s.add("street", "a", true, 26_000), "just left");
        assert!(!s.add("street", "b", true, 26_000), "people are counted apart");
        assert!(!s.add("street", "a", true, 90_000));
        assert!(s.add("street", "a", true, 91_000));
    }

    /// Needs the models and three photos (a1, a2: one person; b: that person among others or someone else):
    /// `DOMOCHEK_TEST_FACES=<dir> cargo test faces -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn tells_people_apart() {
        let dir = std::path::PathBuf::from(std::env::var("DOMOCHEK_TEST_FACES").unwrap());
        let e = Engine::load(&dir).unwrap();
        let read = |n: &str| decode(&std::fs::read(dir.join(n)).unwrap()).unwrap();
        let (a1, a2, b) = (read("a1.jpg"), read("a2.jpg"), read("b.jpg"));
        let first = |img: &RgbImage| e.describe(img, &e.detect(img).unwrap()[0]).unwrap();
        let start = std::time::Instant::now();
        let v = first(&a1);
        println!("one picture: {:?}", start.elapsed());
        println!("faces: {} {} {}", e.detect(&a1).unwrap().len(), e.detect(&a2).unwrap().len(), e.detect(&b).unwrap().len());
        println!("same person {:.3}", likeness(&v, &first(&a2)));
        for f in e.detect(&b).unwrap() {
            println!("in b: {:.0?} {:.2} -> {:.3}", f.area, f.score, likeness(&v, &e.describe(&b, &f).unwrap()));
        }
        assert!(likeness(&v, &first(&a2)) >= SAME_PERSON);
    }
}
