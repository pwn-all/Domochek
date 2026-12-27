//! Cameras by ONVIF or by address. Only the hub and go2rtc receive source addresses.
mod auth;
mod brands;
mod onvif;
mod reolink;
pub mod sight;
#[cfg(test)]
mod tests;
mod xml;

use super::Adapter;
use crate::{
    hub::Hub,
    model::{Candidate, Capability, Device, Need},
};
use anyhow::{Context, Result, ensure};
use async_trait::async_trait;
use brands::REFUSED;
use reolink::Reolink;
use reqwest::{Client, Response, StatusCode, Url};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use sight::Sight;
use std::{
    collections::{HashMap, HashSet},
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use tokio::{
    net::TcpStream,
    sync::{Mutex, mpsc::Sender},
    task::AbortHandle,
    time::{Instant, sleep, timeout},
};

const CAMERA: &str = "Check the camera address, credentials and clock.";
const GO: &str = "Start go2rtc and check its address in Settings.";
const JPEG: &str = "Use a camera snapshot that returns a JPEG of 5 MiB or less.";
const UNKNOWN: &str = "The hub does not know this maker. Enter the address of the camera's RTSP stream.";

#[derive(Default)]
pub struct Camera {
    tasks: Mutex<HashMap<String, AbortHandle>>,
    frames: Mutex<HashMap<String, Arc<Mutex<Option<Frame>>>>>,
    reolinks: Mutex<HashMap<String, Arc<Reolink>>>,
    #[cfg(test)]
    target: Option<SocketAddr>,
}

struct Frame {
    at: Instant,
    data: Result<Vec<u8>, String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Credentials {
    username: String,
    password: String,
}

fn client() -> Result<Client> {
    crate::net::client()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(4))
        .build()
        .map_err(|_| anyhow::anyhow!("Check the hub network settings."))
}

/// For what makers offer beside ONVIF. `quiet`: how long an answer may pause.
fn home(quiet: Duration) -> Result<Client> {
    let limits = Client::builder().connect_timeout(Duration::from_secs(2)).read_timeout(quiet);
    let client = limits.no_proxy().redirect(reqwest::redirect::Policy::none()).tls_backend_preconfigured(super::pins::believing()?).build();
    client.map_err(|_| anyhow::anyhow!("Check the hub network settings."))
}

/// By its address, and by its port as well where another one that is here already has that address.
fn key_of(hub: &Hub, url: &Url) -> String {
    let (host, port) = (url.host_str().unwrap_or_default(), url.port_or_known_default());
    let [plain, whole] = [format!("camera:{host}"), format!("camera:{host}:{}", port.unwrap_or_default())];
    let here = |key: &str| hub.device_by_key("camera", key);
    let other = here(&plain).and_then(|d| Url::parse(d.config["onvif"].as_str()?).ok()).is_some_and(|u| u.port_or_known_default() != port);
    if other || here(&whole).is_some() { whole } else { plain }
}

fn candidate(onvif: Option<(&Url, String)>) -> Candidate {
    let (onvif, key) = onvif.unzip();
    let need = |id: &str, label: &str, secret, optional| Need { id: id.into(), label: label.into(), secret, optional, ..Default::default() };
    let needs = vec![
        match onvif {
            Some(url) => Need { value: Some(url.to_string()), ..need("address", "ONVIF address", false, false) },
            None => need("url", "Camera IP address, RTSP stream or HTTP snapshot URL", true, false),
        },
        need("username", "Username", false, onvif.is_none()),
        need("password", "Password", true, true),
    ];
    let host = onvif.and_then(Url::host_str);
    Candidate {
        key: key.unwrap_or("camera:manual".into()),
        adapter: "camera".into(),
        name: host.map_or_else(|| "Add a camera by address".into(), |h| format!("Camera {h}")),
        model: host.map(|_| "ONVIF".into()),
        kind: "camera".into(),
        detail: None,
        capabilities: vec![Capability { kind: "stream".into(), ..Capability::number("stream", "") }],
        needs,
        device_id: None,
        config: json!({"onvif":onvif.map(Url::as_str)}),
    }
}

fn parse_url(s: &str, schemes: &[&str]) -> Result<Url> {
    ensure!(s.len() <= 4096 && !s.contains(['\\', '\r', '\n', '\0']), CAMERA);
    let u = Url::parse(s).map_err(|_| anyhow::anyhow!(CAMERA))?;
    ensure!(schemes.contains(&u.scheme()) && u.host_str().is_some_and(|h| !h.is_empty()) && u.fragment().is_none(), CAMERA);
    ensure!(u.username().is_empty() && u.password().is_none(), "Enter the username and password in their separate fields.");
    Ok(u)
}

async fn body(mut r: Response, limit: usize, error: &'static str) -> Result<Vec<u8>> {
    ensure!(r.status().is_success() && r.content_length().is_none_or(|n| n <= limit as u64), error);
    let mut bytes = Vec::new();
    while let Some(chunk) = r.chunk().await.map_err(|_| anyhow::anyhow!(error))? {
        ensure!(chunk.len() <= limit - bytes.len(), error);
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// This address, if there is a picture.
async fn shows(client: &Client, url: Url, cred: &Credentials) -> Option<Url> {
    let r = auth::get(client, url.clone(), cred).await.ok()?;
    jpeg(r).await.is_ok().then_some(url)
}
async fn jpeg(r: Response) -> Result<Vec<u8>> {
    ensure!(r.status().is_success(), CAMERA);
    picture(body(r, 5 * 1024 * 1024, JPEG).await?)
}

pub fn picture(bytes: Vec<u8>) -> Result<Vec<u8>> {
    ensure!(bytes.len() >= 6 && bytes.starts_with(&[255, 216, 255]) && bytes.ends_with(&[255, 217]), JPEG);
    Ok(bytes)
}

fn api(base: &str, path: &str, src: &str) -> Result<Url> {
    let mut url = Url::parse(base).map_err(|_| anyhow::anyhow!(GO))?;
    ensure!(matches!(url.scheme(), "http" | "https") && url.host().is_some(), GO);
    url.path_segments_mut().map_err(|_| anyhow::anyhow!(GO))?.pop_if_empty().push("api").push(path);
    url.set_query(None);
    url.query_pairs_mut().append_pair("src", src);
    // The installer locks go2rtc with a password, so plugins with network access cannot use it. reqwest sends it as Basic.
    if matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
        && let Ok(password) = std::env::var("DOMOCHEK_GO2RTC_PASSWORD")
    {
        url.set_username("hub").and(url.set_password(Some(&password))).map_err(|_| anyhow::anyhow!(GO))?;
    }
    Ok(url)
}

/// go2rtc hands a stream to any local program that knows its name, so the name is not guessable from the device id.
fn stream_name(d: &Device, sub: bool) -> String {
    let secret = Sha256::digest(format!("{}{}", d.id, d.config));
    format!("domochek_{}{}", hex::encode(&secret[..12]), if sub { "_sub" } else { "" })
}

fn credentials(config: &Value) -> Result<Credentials> {
    serde_json::from_value(config["credentials"].clone()).map_err(|_| anyhow::anyhow!(CAMERA))
}

async fn register(client: &Client, base: &str, d: &Device, sub: bool) -> Result<()> {
    let Some(source) = d.config[if sub { "sub" } else { "stream" }].as_str() else { return Ok(()) };
    let mut source = parse_url(source, &["rtsp", "rtsps"])?;
    let cred = credentials(&d.config)?;
    if !cred.username.is_empty() {
        source.set_username(&cred.username.replace('%', "%25")).map_err(|_| anyhow::anyhow!(CAMERA))?;
        source.set_password(Some(&cred.password.replace('%', "%25"))).map_err(|_| anyhow::anyhow!(CAMERA))?;
    }
    put(client, base, &stream_name(d, sub), &source).await
}

async fn put(client: &Client, base: &str, name: &str, source: &Url) -> Result<()> {
    let mut url = api(base, "streams", source.as_str())?;
    url.query_pairs_mut().append_pair("name", name);
    let r = client.put(url).send().await.map_err(|_| anyhow::anyhow!(GO))?;
    // go2rtc also refuses when it cannot write the stream to its config file, which is read-only on purpose: the
    // address carries the camera's password. The stream itself is there all the same.
    ensure!(r.status().is_success() || knows(client, base, name).await?, GO);
    Ok(())
}
async fn knows(client: &Client, base: &str, name: &str) -> Result<bool> {
    let all = client.get(api(base, "streams", "")?).send().await.map_err(|_| anyhow::anyhow!(GO))?;
    Ok(all.json::<Value>().await.map_err(|_| anyhow::anyhow!(GO))?.get(name).is_some())
}
/// Tells go2rtc about a camera again if it has restarted: it keeps its streams in memory only.
async fn remind(hub: &Hub, d: &Device) -> Result<()> {
    let (client, base) = (client()?, hub.settings().go2rtc_url.clone());
    for (sub, source) in [(false, "stream"), (true, "sub")] {
        if d.config[source].is_string() && !knows(&client, &base, &stream_name(d, sub)).await? {
            register(&client, &base, d, sub).await?;
        }
    }
    Ok(())
}

async fn unregister(client: &Client, base: &str, d: &Device) {
    for sub in [false, true] {
        if let Ok(url) = api(base, "streams", &stream_name(d, sub)) {
            let _ = client.delete(url).send().await;
        }
    }
}

// ── Also for the cameras of a maker's console (`makers.rs`), whose addresses come from there ──

/// Tells go2rtc where the video of a camera comes from.
pub async fn provide(hub: &Hub, d: &Device, sub: bool, source: &str) -> Result<()> {
    put(&client()?, &hub.settings().go2rtc_url, &stream_name(d, sub), &parse_url(source, &["rtsp", "rtsps", "rtspx", "https"])?).await
}

pub async fn withdraw(hub: &Hub, d: &Device) {
    if let Ok(client) = client() {
        unregister(&client, &hub.settings().go2rtc_url, d).await;
    }
}

pub async fn film(hub: &Hub, d: &Device, sub: bool, sec: u32) -> Result<Vec<u8>> {
    let mut url = api(&hub.settings().go2rtc_url, "stream.mp4", &stream_name(d, sub))?;
    url.query_pairs_mut().append_pair("duration", &sec.to_string());
    let r = client()?.get(url).timeout(Duration::from_secs(sec as u64 + 15)).send().await.map_err(|_| anyhow::anyhow!(GO))?;
    body(r, 40 * 1024 * 1024, GO).await
}

pub async fn live(hub: &Hub, d: &Device, offer: String) -> Result<String> {
    ensure!(offer.len() <= 256 * 1024, "Send a smaller video offer.");
    let url = api(&hub.settings().go2rtc_url, "webrtc", &stream_name(d, false))?;
    let response = client()?.post(url).header("Content-Type", "application/sdp").body(offer).send().await.map_err(|_| anyhow::anyhow!(GO))?;
    String::from_utf8(body(response, 256 * 1024, GO).await?).map_err(|_| anyhow::anyhow!(GO))
}

async fn reachable(url: &Url) -> bool {
    let Some(host) = url.host_str() else { return false };
    let port = url.port_or_known_default().unwrap_or(if url.scheme() == "rtsps" { 322 } else { 554 });
    matches!(timeout(Duration::from_secs(3), TcpStream::connect((host.trim_matches(['[', ']']), port))).await, Ok(Ok(_)))
}

async fn fetch(hub: &Hub, d: &Device) -> Result<Vec<u8>> {
    if let Some(s) = d.config["snapshot"].as_str() {
        let r = auth::get(&home(Duration::from_secs(4))?, parse_url(s, &["http", "https"])?, &credentials(&d.config)?).await?;
        return jpeg(r).await;
    }
    remind(hub, d).await?;
    let client = client()?;
    let url = api(&hub.settings().go2rtc_url, "frame.jpeg", &stream_name(d, false))?;
    // It waits for the next whole picture in the video, which some cameras send only every few seconds.
    let r = client.get(url).timeout(Duration::from_secs(9)).send().await.map_err(|_| anyhow::anyhow!(GO))?;
    jpeg(r).await
}

/// Hears what the camera notices, for as long as it is connected.
async fn watch(hub: Arc<Hub>, d: Device, reolink: Option<Arc<Reolink>>) {
    let (events, brand) = (d.config["events"].is_string(), d.config["brand"].is_string());
    // One that tells nothing by itself may be watched by Frigate, and what that saw before a restart has to fade as well.
    let sight = Sight::new(&hub, std::slice::from_ref(&d));
    let heard = std::sync::Mutex::new(HashSet::new());
    let onvif = async {
        if events {
            let listen = || async {
                let end = onvif::listen(&sight, &d, &heard).await;
                if end.is_err() {
                    let labels = std::mem::take(&mut *heard.lock().unwrap());
                    // From here on the questions to the camera tell what is still there.
                    if reolink.is_some() {
                        sight.silent(&labels);
                    }
                }
                end
            };
            keep(&d.name, listen).await
        }
    };
    let own = async {
        match &reolink {
            Some(r) => keep(&d.name, || r.watch(&sight, &d, &heard)).await,
            None if brand => keep(&d.name, || brands::listen(&sight, &d)).await,
            None => {}
        }
    };
    tokio::join!(sight.fade(), onvif, own);
}

/// Listens again whenever the connection is lost, and waits longer each time nothing comes of it.
async fn keep<F: Future<Output = Result<()>>>(name: &str, listen: impl Fn() -> F) {
    let mut pause = 5;
    loop {
        let started = Instant::now();
        let Err(e) = listen().await else { continue };
        tracing::debug!("{name}: {e:#}");
        pause = match started.elapsed().as_secs() {
            // Many cameras lock an account that is refused too often.
            _ if e.to_string() == REFUSED => 1800,
            0..60 => (pause * 2).min(120),
            _ => 1,
        };
        sleep(Duration::from_secs(pause)).await;
    }
}

#[async_trait]
impl Adapter for Camera {
    fn id(&self) -> &str {
        "camera"
    }
    fn transport(&self) -> &str {
        "network"
    }

    async fn discover(&self, hub: &Arc<Hub>, kind: Option<&str>, found: Sender<Candidate>) -> Result<()> {
        if kind.is_some_and(|k| k != "camera") {
            return Ok(());
        }
        found.send(candidate(None)).await?;
        let target = SocketAddr::from((Ipv4Addr::new(239, 255, 255, 250), 3702));
        #[cfg(test)]
        let target = self.target.unwrap_or(target);
        onvif::discover(hub, target, found).await.map_err(|_| anyhow::anyhow!("Check the network or enter the camera address manually."))
    }

    async fn pair(&self, hub: &Arc<Hub>, mut c: Candidate, answers: Map<String, Value>) -> Result<Candidate> {
        let answer = |k: &str| answers.get(k).and_then(Value::as_str).unwrap_or_default();
        let cred = Credentials { username: answer("username").into(), password: answer("password").into() };
        ensure!(cred.username.len() <= 256 && cred.password.len() <= 1024, CAMERA);
        let client = home(Duration::from_secs(4))?;
        // Whoever connects a camera vouches for it. One that is connected again may get another key, and is not its own neighbour.
        let again = c.device_id.as_ref().and_then(|id| hub.device(id));
        let vouched = |host: &str, key: &str| super::pins::vouched(hub, host, again.as_ref().map_or(key, |d| &d.key));
        let (mut events, mut others) = (None, vec![]);
        let (mut found, mut address) = (None, None);
        // Whoever asks for encryption gets nothing less.
        let web = |at: &str, safe: bool| ["https", "http"][..if safe { 1 } else { 2 }].iter().map(|s| format!("{s}://{at}")).collect::<Vec<_>>();
        // The camera works without what its maker adds.
        let more = |bases| async { timeout(Duration::from_secs(10), brands::find(bases, &cred)).await.ok()?.ok()? };
        let at = |url: &Url, host: &str| url.port().map_or(host.to_string(), |p| format!("{host}:{p}"));
        let (stream, sub, snapshot) = if c.config["onvif"].is_string() {
            let url = parse_url(answer("address").trim(), &["http", "https"])?;
            let host = url.host_str().context(CAMERA)?.to_string();
            c.key = key_of(hub, &url);
            address = Some(url.to_string());
            vouched(&host, &c.key);
            let profiles = onvif::profiles(&client, url.clone(), &cred).await?;
            found = more([web(&host, url.scheme() == "https"), vec![format!("{}://{}", url.scheme(), at(&url, &host))]].concat()).await;
            (events, others) = (profiles.events, profiles.others);
            (Some(profiles.stream), profiles.sub, profiles.snapshot)
        } else {
            let typed = answer("url").trim();
            let whole = typed.contains("://");
            let url = parse_url(&if whole { typed.into() } else { format!("https://{typed}") }, &["rtsp", "rtsps", "http", "https"])?;
            let host = url.host_str().context(CAMERA)?.to_string();
            c.key = format!("camera:{}", hex::encode(Sha256::digest(url.as_str())));
            c.name = format!("Camera {host}");
            vouched(&host, &c.key);
            if !matches!(url.scheme(), "http" | "https") {
                ensure!(reachable(&url).await, CAMERA);
                if !cred.username.is_empty() {
                    found = more(web(&host, url.scheme() == "rtsps")).await;
                }
                (Some(url), None, None)
            } else if url.path() == "/" && url.query().is_none() {
                let at = at(&url, &host);
                c.key = format!("camera:{at}");
                found = brands::find(if whole { vec![format!("{}://{at}", url.scheme())] } else { web(&at, false) }, &cred).await?;
                let (stream, sub, snapshot) = brands::addresses(found.as_ref().context(UNKNOWN)?)?;
                ensure!(reachable(&stream).await, "Switch on RTSP in the settings of the camera.");
                let snapshot = match snapshot {
                    None => None,
                    Some(url) => {
                        let r = auth::get(&client, url.clone(), &cred).await?;
                        ensure!(r.status() != StatusCode::NO_CONTENT, "Allow this user to “watch always” in the DoorBird app.");
                        jpeg(r).await.is_ok().then_some(url)
                    }
                };
                (Some(stream), sub, snapshot)
            } else {
                jpeg(auth::get(&client, url.clone(), &cred).await?).await?;
                (None, None, Some(url))
            }
        };
        c.config = json!({"stream":stream.as_ref().map(Url::as_str),"sub":sub.as_ref().map(Url::as_str),
            "snapshot":snapshot.as_ref().map(Url::as_str),"events":events.as_ref().map(Url::as_str),"others":others,"onvif":address,"credentials":cred});
        if let Some(found) = found {
            // Two sources would tell everything twice; only Reolink's own one takes turns with ONVIF.
            if found.brand != "reolink" {
                c.config["events"] = Value::Null;
            }
            c.capabilities.extend(brands::doors(&found.relays));
            c.model = found.model.or(c.model);
            (c.config["brand"], c.config["base"], c.config["relays"]) = (json!(found.brand), json!(found.base.as_str()), json!(found.relays));
        }
        Ok(c)
    }

    async fn attach(&self, hub: &Arc<Hub>, d: &Device) -> Result<()> {
        let client = client()?;
        let address = d.config["stream"].as_str().or_else(|| d.config["snapshot"].as_str()).context(CAMERA)?;
        let address = parse_url(address, &["http", "https", "rtsp", "rtsps"])?;
        let mut settings = hub.settings_changed();
        let mut base = settings.borrow_and_update().go2rtc_url.clone();
        let (a, b) = tokio::join!(register(&client, &base, d, false), register(&client, &base, d, true));
        let mut retry = a.is_err() || b.is_err();
        let (h, dev) = (hub.clone(), d.clone());
        let mut reolink = None;
        if d.config["brand"] == "reolink" {
            let camera = Arc::new(Reolink::new(brands::base(d)?, credentials(&d.config)?, brands::channel(d))?);
            self.reolinks.lock().await.insert(d.id.clone(), camera.clone());
            reolink = Some(camera);
        }
        let task = tokio::spawn(async move {
            let mut listening = tokio::task::JoinSet::new();
            listening.spawn(watch(h.clone(), dev.clone(), reolink));
            loop {
                tokio::select! {
                    _ = sleep(Duration::from_secs(30)) => {},
                    changed = settings.changed() => {
                        if changed.is_err() { break; }
                        let next = settings.borrow_and_update().go2rtc_url.clone();
                        if base == next { continue; }
                        unregister(&client, &base, &dev).await;
                        base = next;
                        retry = true;
                    }
                }
                h.set_online(&dev.id, reachable(&address).await);
                if retry {
                    let (a, b) = tokio::join!(register(&client, &base, &dev, false), register(&client, &base, &dev, true));
                    retry = a.is_err() || b.is_err();
                }
            }
        });
        if let Some(old) = self.tasks.lock().await.insert(d.id.clone(), task.abort_handle()) {
            old.abort();
        }
        Ok(())
    }

    async fn detach(&self, hub: &Arc<Hub>, d: &Device) {
        if let Some(handle) = self.tasks.lock().await.remove(&d.id) {
            handle.abort();
        }
        self.frames.lock().await.remove(&d.id);
        let reolink = self.reolinks.lock().await.remove(&d.id);
        if let Some(camera) = reolink {
            camera.sign_out().await;
        }
        withdraw(hub, d).await;
        super::pins::camera_left(hub, d);
    }

    async fn snapshot(&self, hub: &Arc<Hub>, d: &Device) -> Result<Vec<u8>> {
        let frame = self.frames.lock().await.entry(d.id.clone()).or_default().clone();
        let mut slot = frame.lock().await;
        if let Some(f) = slot.as_ref().filter(|f| f.at.elapsed() < Duration::from_secs(1)) {
            return f.data.clone().map_err(anyhow::Error::msg);
        }
        let reolink = self.reolinks.lock().await.get(&d.id).cloned();
        let result = match reolink {
            Some(camera) if d.config["snapshot"].is_null() => camera.snapshot().await,
            _ => fetch(hub, d).await,
        };
        // One slow picture does not make a camera offline; the probe in `attach` decides that.
        if result.is_ok() {
            hub.set_online(&d.id, true);
        }
        *slot = Some(Frame { at: Instant::now(), data: result.as_ref().cloned().map_err(ToString::to_string) });
        result
    }

    async fn clip(&self, hub: &Arc<Hub>, d: &Device, sec: u32) -> Result<Vec<u8>> {
        ensure!(d.config["stream"].is_string(), "Add an RTSP stream to use live video.");
        remind(hub, d).await?;
        // The small stream spares the disk; the photo beside it has the detail.
        film(hub, d, d.config["sub"].is_string(), sec).await
    }

    async fn webrtc(&self, hub: &Arc<Hub>, d: &Device, offer: String) -> Result<String> {
        ensure!(d.config["stream"].is_string(), "Add an RTSP stream to use live video.");
        remind(hub, d).await?;
        live(hub, d, offer).await
    }

    async fn command(&self, _: &Arc<Hub>, d: &Device, cap: &str, _: &Value) -> Result<()> {
        brands::open(d, cap).await
    }
}
