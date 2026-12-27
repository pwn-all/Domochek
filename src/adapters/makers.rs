//! Devices whose makers publish how to talk to them, in the home network or through the maker's cloud.
//!
//! A `Link` is one address or one account, and everything behind it comes along: all lamps of a bridge, all
//! appliances of an account. A maker is one file in `makers/` that turns documented answers into `Thing`s and
//! commands into requests. Signing in, polling, renewing tokens and finding things is done here, once.

use super::{
    Adapter,
    camera::{
        self,
        sight::{Seen, Sight},
    },
    pins::{self, believing},
};
use crate::{
    hub::{Hub, new_id, now_ms, steady_ms},
    model::{Candidate, Capability, Device, Need},
    recorder::channel,
    settings::MASK,
};
use anyhow::{Context, Result, bail, ensure};
use async_trait::async_trait;
use mdns_sd::{ServiceDaemon, ServiceEvent};
use reqwest::{Client, RequestBuilder, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex, OnceLock, Weak},
    time::Duration,
};
use tokio::{
    net::UdpSocket,
    sync::{Notify, mpsc::Sender, watch},
    task::AbortHandle,
    time::{Instant, sleep, timeout},
};

pub const SILENT: &str = "There is no answer. Check the address and the network.";
pub const SIGN_IN: &str = "The access is not valid any more. Connect it again in Settings.";
const BUSY: &str = "The maker's service was asked too often. It will be tried again later.";
const GONE: &str = "This connection is no longer on the hub.";
const ADDRESS: &str = "Enter an IP address or a name in the network, without anything else.";
const NO_WARMTH: &str = "This mode has no temperature. Choose another mode first.";
const REMOTE: &str = "The appliance refused. Allow remote start on it and close its door.";

/// Every maker the hub can talk to by itself.
pub fn all(hub: &Hub) -> Result<Vec<Arc<Made>>> {
    let list: Vec<Box<dyn Maker>> = vec![
        Box::new(matter::Matter),
        Box::new(hue::Hue),
        Box::new(homeconnect::HomeConnect::default()),
        Box::new(fronius::Fronius),
        Box::new(enphase::Enphase),
        Box::new(homewizard::HomeWizard),
        Box::new(goe::Goe),
        Box::new(sonnen::Sonnen),
        Box::new(ez1::Ez1),
        Box::new(zendure::Zendure),
        Box::new(marstek::Marstek),
        Box::new(electrolux::Electrolux::default()),
        Box::new(liebherr::Liebherr::default()),
        Box::new(lifx::Lifx::default()),
        Box::new(yeelight::Yeelight::default()),
        Box::new(nanoleaf::Nanoleaf),
        Box::new(govee::Govee::default()),
        Box::new(sonoff::Sonoff),
        Box::new(nuki::Nuki::default()),
        Box::new(tedee::Tedee::default()),
        Box::new(somfy::Somfy::default()),
        Box::new(sunspec::SunSpec),
        Box::new(victron::Victron),
        Box::new(keba::Keba::default()),
        Box::new(ocpp::Ocpp::default()),
        Box::new(bravia::Bravia),
        Box::new(webos::WebOs),
        Box::new(heos::Heos),
        Box::new(musiccast::MusicCast),
        Box::new(roku::Roku),
        Box::new(upnp::Upnp::default()),
        Box::new(protect::Protect::default()),
        Box::new(echonet::Echonet::default()),
        Box::<gree::Gree>::default(),
        Box::new(airzone::Airzone),
        Box::new(ecowitt::Ecowitt),
        Box::new(netatmo::Netatmo::default()),
        Box::new(sensibo::Sensibo::default()),
        Box::new(tado::Tado::default()),
        Box::new(daikin::Daikin::default()),
        Box::new(tuya::Tuya::default()),
        Box::new(switchbot::SwitchBot::default()),
        Box::new(yandex::Yandex::default()),
        Box::new(ewelink::EWeLink::default()),
        Box::new(cube::Cube),
        Box::new(atomberg::Atomberg::default()),
        Box::new(smartthings::SmartThings::default()),
        Box::new(thinq::ThinQ::default()),
        Box::new(smarthq::SmartHq::default()),
        Box::new(ecovacs::Ecovacs::default()),
        Box::new(ecoflow::EcoFlow::default()),
        Box::new(foxcloud::FoxCloud::default()),
        Box::new(teslafleet::TeslaFleet::default()),
        Box::new(tibber::Tibber::default()),
        Box::new(easee::Easee::default()),
        Box::new(solaredge::SolarEdge::default()),
        Box::new(soliscloud::SolisCloud::default()),
        Box::new(growattcloud::GrowattCloud::default()),
        Box::new(deyecloud::DeyeCloud::default()),
        Box::new(inexogy::Inexogy::default()),
        Box::new(viessmann::Viessmann::default()),
        Box::new(myuplink::MyUplink::default()),
        Box::new(danfoss::Danfoss::default()),
        Box::new(daikinone::DaikinOne::default()),
        Box::new(gardena::Gardena::default()),
        Box::new(husqvarna::Husqvarna::default()),
        Box::new(rachio::Rachio::default()),
        Box::new(hydrawise::Hydrawise::default()),
        Box::new(opensprinkler::OpenSprinkler),
        Box::new(ttlock::TtLock::default()),
        Box::new(nest::Nest::default()),
        Box::new(anova::Anova::default()),
        Box::new(aqara::Aqara::default()),
        Box::new(imou::Imou::default()),
        Box::new(ezviz::Ezviz::default()),
        Box::new(nukiweb::NukiWeb::default()),
        Box::new(anker::Anker),
        Box::new(inverter::HUAWEI),
        Box::new(inverter::SUNGROW),
        Box::new(inverter::GROWATT),
        Box::new(inverter::GOODWE),
        Box::new(inverter::SOLIS),
        Box::new(inverter::DEYE),
        Box::new(inverter::SIGENERGY),
        Box::new(inverter::FOXESS),
        Box::new(inverter::SMA),
        Box::new(inverter::EASTRON),
        Box::new(iammeter::IamMeter),
        Box::new(openwb::OpenWb),
        Box::new(stiebel::Stiebel),
        Box::new(lambda::Lambda),
        Box::new(judo::Judo::default()),
        Box::new(watercryst::Watercryst::default()),
        Box::new(hubitat::Hubitat),
        Box::new(fibaro::Fibaro),
        Box::new(powerview::PowerView),
        Box::new(lutron::Lutron::default()),
        Box::new(velux::Velux::default()),
        Box::new(knx::Knx::default()),
        Box::new(loxone::Loxone),
        Box::new(gira::Gira::default()),
        Box::new(homematic::Homematic::default()),
        Box::new(ccu::Ccu::default()),
        Box::new(awair::Awair),
        Box::new(airthings::Airthings::default()),
        Box::new(davis::Davis),
        Box::new(ambient::Ambient::default()),
        Box::new(intesis::Intesis::default()),
        Box::new(denon::Denon::default()),
        Box::new(kodi::Kodi::default()),
        Box::new(beo::Beo::default()),
        Box::new(bluos::BluOs::default()),
    ];
    list.into_iter().map(|m| Made::new(hub, m)).collect()
}

pub struct About {
    pub id: &'static str,
    pub name: &'static str,
    /// Through the maker's servers, not in the home network.
    pub cloud: bool,
    /// What most of its devices are; `other` when there is no telling.
    pub kind: &'static str,
    /// Asked before the first contact. An address in the home network is called `host`.
    pub needs: Vec<Need>,
    /// The DNS-SD service by which its devices announce themselves.
    pub mdns: Option<&'static str>,
}

/// An address in the home network, or an account with a maker.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Link {
    pub id: String,
    pub name: String,
    /// What the owner typed.
    pub answers: Map<String, Value>,
    /// What the maker gave in return. `until` is the Unix ms at which it has to be renewed.
    pub keys: Map<String, Value>,
}

impl Link {
    pub fn get(&self, key: &str) -> &str {
        self.keys.get(key).or_else(|| self.answers.get(key)).and_then(Value::as_str).unwrap_or_default().trim()
    }
    /// `http://<host><path>`; the owner may have typed a port, but nothing else.
    pub fn url(&self, scheme: &str, path: &str) -> Result<String> {
        let host = super::shelly::typed(self.get("host"));
        super::shelly::base(host).ok().context(ADDRESS)?;
        Ok(format!("{scheme}://{host}{path}"))
    }
    /// `<host>:<port>`, where the port is the maker's unless the owner typed another.
    pub fn at(&self, port: u16) -> Result<String> {
        let (host, url) = (self.get("host"), super::shelly::base(self.get("host")).ok().context(ADDRESS)?);
        let typed = host.trim_end_matches('/').rsplit_once(':').and_then(|(_, p)| p.parse().ok());
        Ok(format!("{}:{}", url.host_str().context(ADDRESS)?, typed.unwrap_or(port)))
    }
    pub async fn socket(&self, port: u16) -> Result<SocketAddr> {
        tokio::net::lookup_host(self.at(port)?).await.ok().and_then(|mut all| all.find(|a| a.is_ipv4())).context(SILENT)
    }
    /// The address without a port.
    pub fn host(&self) -> String {
        super::shelly::base(self.get("host")).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_default()
    }
    pub async fn ip(&self) -> Result<IpAddr> {
        Ok(self.socket(80).await?.ip())
    }
}

/// One device behind a link and what it says right now.
#[derive(Debug, Clone)]
pub struct Thing {
    /// Stays the same for as long as the device exists.
    pub key: String,
    pub name: String,
    pub model: Option<String>,
    pub kind: String,
    pub online: bool,
    pub caps: Vec<Capability>,
    pub state: Map<String, Value>,
    /// What a command needs to know later. Never sent to the browser.
    pub config: Map<String, Value>,
    /// What it was asked about and does not know, and what nobody may go on counting with or believing.
    lacks: Vec<String>,
    /// Nobody has asked about it this time: it stays as it was, and was last heard when it was.
    skipped: bool,
}

impl Thing {
    pub fn new(key: impl Into<String>, name: impl Into<String>, kind: &str) -> Self {
        let (key, name) = (key.into(), name.into());
        let (caps, state, config) = Default::default();
        Self { key, name, model: None, kind: kind.into(), online: true, caps, state, config, lacks: vec![], skipped: false }
    }
    /// One whose turn it is not.
    pub fn skipped(d: &Device) -> Self {
        Self { skipped: true, ..Self::new(&d.key, "", &d.kind) }
    }
    /// A reading, if the device has it: `Null` means that it has not. A lock, a door or an appliance that does not know
    /// passes that on: nobody may go on believing that the door is locked or closed.
    pub fn says(&mut self, cap: Capability, value: impl Into<Value>) {
        let value = value.into();
        if !value.is_null() {
            self.can(cap.clone());
        } else if channel(&cap.id).0 == "status" && cap.options.iter().any(|o| ["done", "playing"].contains(&o.as_str())) {
            // A player or a programme goes on after a moment for which there is no word, and its end must not be missed.
            return;
        }
        self.reads(&cap.id, value);
    }
    /// The same for an ability that has got its name already.
    pub fn reads(&mut self, id: &str, value: Value) {
        match channel(id).0 {
            what if !value.is_null() || ["lock", "position", "status"].contains(&what) => drop(self.state.insert(id.into(), value)),
            "contact" | "power" | "voltage" | "current" => self.lacks.push(id.into()),
            _ => {}
        }
    }
    /// The same for what nobody may go on believing when the device itself does not know, like a closed door. Only where `Null`
    /// means that, and not that a message is about something else.
    pub fn knows(&mut self, cap: Capability, value: impl Into<Value>) {
        let value = value.into();
        self.state.insert(cap.id.clone(), value.clone());
        self.says(cap, value);
    }
    /// Nothing at all.
    pub fn silent(&self) -> bool {
        self.state.values().all(Value::is_null)
    }
    /// Something it can do or measure that has no value right now.
    pub fn can(&mut self, cap: Capability) {
        if !self.caps.iter().any(|c| c.id == cap.id) {
            self.caps.push(cap);
        }
    }
}

/// What came of the first contact.
pub enum Step {
    Done(Map<String, Value>),
    /// The owner has to agree on a page of the maker. With a `code`, that page asks for it and `finish` is called until
    /// it stops saying `None`; without one, the page ends at an address that carries the code `finish` is given.
    Agree {
        url: String,
        code: Option<String>,
        keys: Map<String, Value>,
    },
}

/// Something a maker said without being asked.
pub enum Change {
    Says {
        key: String,
        state: Map<String, Value>,
    },
    /// The same, and it is commanded in another way now, as a thermostat after a change from heating to cooling.
    Is(Thing),
    /// A camera noticed something.
    Saw {
        key: String,
        seen: Seen,
    },
    /// Something is different: ask.
    Look,
    /// Keys for the next connection, also after a restart.
    Keep(Map<String, Value>),
}

#[async_trait]
pub trait Maker: Send + Sync + 'static {
    fn about(&self) -> About;

    /// First contact: check the answers and get what later requests need.
    async fn connect(&self, _http: &Client, _link: &Link) -> Result<Step> {
        Ok(Step::Done(Map::new()))
    }
    /// After `Step::Agree`: the keys, or `None` while the owner has not agreed yet.
    async fn finish(&self, _http: &Client, _link: &Link, _code: &str) -> Result<Option<Map<String, Value>>> {
        bail!(GONE)
    }
    /// New keys instead of those that run out at `keys.until`.
    async fn renew(&self, _http: &Client, _link: &Link) -> Result<Map<String, Value>> {
        bail!(SIGN_IN)
    }

    /// Everything behind the link.
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>>;
    /// The same for the devices that were added, where that takes fewer requests.
    async fn read(&self, http: &Client, link: &Link, _devices: &[Device]) -> Result<Vec<Thing>> {
        self.list(http, link).await
    }
    async fn command(&self, http: &Client, link: &Link, device: &Device, cap: &str, value: &Value) -> Result<()>;

    /// The current picture of a camera, a JPEG.
    async fn snapshot(&self, _http: &Client, _link: &Link, _device: &Device) -> Result<Vec<u8>> {
        bail!("this device has no camera")
    }
    /// Where go2rtc gets the live video of a camera: the best there is, or a small one for recordings.
    async fn video(&self, _http: &Client, _link: &Link, _device: &Device, _small: bool) -> Result<String> {
        bail!("live video is not available for this camera")
    }

    /// Changes as they happen, where the maker sends them. Returns when the connection is lost.
    async fn listen(&self, _http: &Client, _link: &Link, _tx: Sender<Change>) -> Result<()> {
        std::future::pending().await
    }
    /// Talks to a device that called the hub by itself, until one of them hangs up.
    async fn serve(&self, _link: &Link, _socket: axum::extract::ws::WebSocket) {}
    /// What to ask when a device that nobody has set up yet joins through this link; empty if that is done elsewhere.
    fn adds(&self) -> Vec<Need> {
        vec![]
    }
    async fn add(&self, _http: &Client, _link: &Link, _answers: &Map<String, Value>) -> Result<Thing> {
        bail!(GONE)
    }
    /// What silence says about its devices, if they leave the network when they are switched off, as TVs do.
    fn silence(&self) -> Option<Map<String, Value>> {
        None
    }
    /// A setting the maker has no place for, such as how long a zone waters. It lives in the device's state on the hub, and
    /// the value in a `Thing` is only the first one.
    fn keeps(&self) -> Option<&'static str> {
        None
    }
    /// Does `command` know by itself what a mode that was set a moment ago means for the temperatures? Otherwise they wait
    /// until the device has told.
    fn remembers(&self) -> bool {
        false
    }
    /// For those who remember: the device in the mode it was just told, for the limits and choices that has.
    fn becomes(&self, _device: &Device, _mode: &Value) -> Option<Thing> {
        None
    }
    /// Under which key (or `key.key`) `connect` keeps by what the device can be told from another of its kind, if what it says later
    /// comes without that. `connect` is then asked again from time to time, so it must not ask the owner for anything.
    fn tells(&self) -> Option<&'static str> {
        None
    }
    /// How long after an order it may still tell what was before.
    fn settles(&self) -> Duration {
        Duration::from_millis(if self.about().cloud { 1500 } else { 250 })
    }
    /// How often to ask, given how many devices are asked about.
    fn every(&self, _devices: usize) -> Duration {
        Duration::from_secs(if self.about().cloud { 60 } else { 5 })
    }
    /// Addresses in the home network that answer like this maker's devices, each with its name. Runs until it is dropped.
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        match self.about().mdns {
            Some(service) => browse(service, found).await,
            None => Ok(()),
        }
    }
}

// ── For the makers ────────────────────────────────────────────────────────────

pub fn ask(id: &str, label: &str) -> Need {
    Need { id: id.into(), label: label.into(), ..Default::default() }
}
pub fn secret(id: &str, label: &str) -> Need {
    Need { secret: true, ..ask(id, label) }
}
pub fn host() -> Need {
    ask("host", "IP address or hostname")
}
/// HMAC-SHA256 (RFC 2104), with which several clouds want their requests signed.
pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut block = [0; 64];
    match key.len() {
        0..=64 => block[..key.len()].copy_from_slice(key),
        _ => block[..32].copy_from_slice(&Sha256::digest(key)),
    }
    let inner = Sha256::new().chain_update(block.map(|b| b ^ 0x36)).chain_update(data).finalize();
    Sha256::new().chain_update(block.map(|b| b ^ 0x5c)).chain_update(inner).finalize().into()
}

/// Whose turn it is, where a daily or monthly limit allows only one question at a time: the one that waited longest.
#[derive(Default)]
pub struct Turns(Mutex<HashMap<String, i64>>);

impl Turns {
    pub fn next<'a>(&self, all: impl Iterator<Item = &'a str>) -> Option<&'a str> {
        let mut asked = self.0.lock().unwrap();
        let one = all.min_by_key(|k| asked.get(*k).copied().unwrap_or(0))?;
        let at = asked.entry(one.into()).or_default();
        *at = if *at < 0 { *at + 1 } else { now_ms() };
        Some(one)
    }
    /// Whether nobody has asked about it since the start. From now on somebody has.
    pub fn first(&self, key: &str) -> bool {
        let mut asked = self.0.lock().unwrap();
        let before = asked.len();
        asked.entry(key.into()).or_insert_with(now_ms);
        asked.len() > before
    }
    /// It was just told something: the next three questions are about what came of it.
    pub fn hurry(&self, key: &str) {
        self.0.lock().unwrap().insert(key.into(), -2);
    }
}

/// The last picture of each camera, for as long as it is new. Who wants one while it is being taken waits for it.
type Taken = Mutex<HashMap<String, Arc<tokio::sync::Mutex<Option<(i64, Vec<u8>)>>>>>;
type Last = Arc<tokio::sync::Mutex<Option<(Instant, Value)>>>;
/// The state each device was told last, for those that take only a whole one.
#[derive(Default)]
pub struct Sent(Mutex<HashMap<String, Last>>);

impl Sent {
    /// The next change starts from there and not from `config[field]`, which may still be from before it, and waits for the one
    /// that is under way. `send` gives back what holds from now on, or `Null` if only a reading can tell.
    pub async fn after(&self, d: &Device, field: &str, send: impl AsyncFnOnce(Device) -> Result<Value>) -> Result<()> {
        let last = self.0.lock().unwrap().entry(d.key.clone()).or_default().clone();
        let (mut last, mut d) = (last.lock().await, d.clone());
        if let Some((_, state)) = last.as_ref().filter(|(at, state)| at.elapsed() < LAG && !state.is_null()) {
            d.config[field] = state.clone();
        }
        *last = Some((Instant::now(), send(d).await?));
        Ok(())
    }
}

/// Sends a request and reads the JSON answer; errors are sentences for the owner.
pub async fn json(request: RequestBuilder) -> Result<Value> {
    let bytes = bytes(request).await?;
    match bytes.is_empty() {
        true => Ok(Value::Null),
        false => serde_json::from_slice(&bytes).ok().context("The answer makes no sense. Is this the right address?"),
    }
}

pub async fn bytes(request: RequestBuilder) -> Result<Vec<u8>> {
    let (status, body) = answer(request).await?;
    good(status, body)
}

/// The answer as it came, for makers that explain their errors.
pub async fn answer(request: RequestBuilder) -> Result<(StatusCode, Vec<u8>)> {
    let mut response = request.send().await.ok().context(SILENT)?;
    let status = response.status();
    let mut body = vec![];
    while let Some(chunk) = response.chunk().await.ok().context(SILENT)? {
        ensure!(body.len() + chunk.len() <= 8 << 20, "The answer is too long.");
        body.extend_from_slice(&chunk);
    }
    Ok((status, body))
}

pub fn good(status: StatusCode, body: Vec<u8>) -> Result<Vec<u8>> {
    match status {
        s if s.is_success() => Ok(body),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => bail!(SIGN_IN),
        StatusCode::TOO_MANY_REQUESTS => bail!(BUSY),
        _ => {
            tracing::debug!("{status}: {}", String::from_utf8_lossy(&body));
            bail!("The answer was an error: {}", status.as_u16())
        }
    }
}

/// A refusal means that this model lacks it; only silence and a lost access are errors.
pub fn lacking<T: Default>(answer: Result<T>) -> Result<T> {
    match answer {
        Err(e) if ![SILENT, SIGN_IN].contains(&e.to_string().as_str()) => Ok(T::default()),
        other => other,
    }
}

/// An address that a maker's cloud has named, for a request that carries a token or a key: encrypted, and `of` the maker, where
/// its documents say which servers those are.
pub fn theirs<'a>(url: &'a str, api: &str, of: &[&str]) -> Result<&'a str> {
    let at = reqwest::Url::parse(url).ok().context(SILENT)?;
    let host = at.host_str().unwrap_or_default();
    let own = of.is_empty() || of.iter().any(|o| host == *o || host.strip_suffix(o).is_some_and(|rest| rest.ends_with('.')));
    // Only a test has an API without encryption.
    ensure!(matches!(at.scheme(), "https" | "wss") && own || api.starts_with("http://"), SILENT);
    Ok(url)
}

/// Whether a lamp shines in a colour and not in white: by what it was told a moment ago, or else by what it `says` itself.
pub fn colourful(state: &Map<String, Value>, says: bool) -> bool {
    let left = |cap: &str| state.get(cap).is_some_and(Value::is_null);
    left("color_temp") || says && !left("color")
}

/// A temperature that somebody asked for is refused in the words of the hub where the mode does not take it, and not bent.
pub fn within(cap: &str, v: f64, (min, max): (f64, f64)) -> Result<()> {
    // The ends are shown in tenths.
    ensure!((min - 0.1..=max + 0.1).contains(&v), "{v} is out of range for “{cap}”");
    Ok(())
}

/// Volume as the device counts it, from `range[0]` to `range[1]`, in percent.
pub fn percent(raw: &Value, range: &Value) -> Value {
    let (min, max) = ends(range);
    raw.as_f64().map_or(Value::Null, |v| json!(((v - min) * 100. / (max - min)).round().clamp(0., 100.)))
}
/// And back.
pub fn steps(percent: &Value, range: &Value) -> i64 {
    let (min, max) = ends(range);
    (min + percent.as_f64().unwrap_or(0.).clamp(0., 100.) * (max - min) / 100.).round() as i64
}
fn ends(range: &Value) -> (f64, f64) {
    range[0].as_f64().zip(range[1].as_f64()).filter(|(min, max)| max > min).unwrap_or((0., 100.))
}

/// "Artist – Track", or what is known of it.
pub fn playing(who: Option<&str>, what: Option<&str>) -> String {
    [who, what].into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" – ")
}

/// Whether an id can stand in the path of an address as it is.
pub fn plain(id: &str) -> bool {
    !id.is_empty() && id.len() <= 100 && !id.starts_with('.') && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
}

/// A temperature in whatever `unit` it comes, to a tenth of a degree Celsius.
pub fn celsius(v: &Value, unit: &str) -> Option<f64> {
    let v = v.as_f64()?;
    Some((if unit == "F" { (v - 32.) / 1.8 } else { v } * 10.).round() / 10.)
}
/// One degree Fahrenheit: the step of what counts in whole ones, or every other one of them could not be reached.
pub const ONE_F: f64 = 5. / 9.;
/// And back, in the whole degrees Fahrenheit that appliances want.
pub fn fahrenheit(celsius: &Value) -> i64 {
    (celsius.as_f64().unwrap_or_default() * 1.8 + 32.).round() as i64
}

/// Settings that belong to a mode and that a whole answer in another mode does not name any more, as a target while it only
/// blows, or the colour of a lamp that shines white. What is off keeps its last ones. And what the device lacks by now.
fn withdrawn(was: &Map<String, Value>, thing: &Thing) -> Map<String, Value> {
    let now = &thing.state;
    let gone = |(cap, v): &(&String, &Value)| {
        let (what, zone) = channel(cap);
        let says = |other: &str| now.get(&format!("{other}{zone}")).is_some_and(|m| !m.is_null() && *m != "off");
        let left = match what {
            _ if thing.lacks.contains(cap) => true,
            "color" => says("color_temp"),
            "color_temp" => says("color"),
            "fan_mode" | "swing_mode" => says("mode"),
            _ => what.starts_with("target") && says("mode"),
        };
        left && !v.is_null() && !now.contains_key(*cap)
    };
    was.iter().filter(gone).map(|(cap, _)| (cap.clone(), Value::Null)).collect()
}

/// What a message changed, for makers whose messages name one detail: the device before it and after it.
pub fn news(was: &Thing, now: &Thing) -> Vec<Change> {
    // A reading would say that it can be reached. Whether it can is asked.
    if was.online != now.online {
        return vec![Change::Look];
    }
    if !now.online {
        return vec![];
    }
    let mut state: Map<_, _> = now.state.iter().filter(|(k, v)| was.state.get(*k) != Some(v)).map(|(k, v)| (k.clone(), v.clone())).collect();
    state.extend(withdrawn(&was.state, now));
    // Something new it can do, or other limits. What it lacks for a moment it can still do.
    if now.config != was.config || now.caps.iter().any(|c| !was.caps.contains(c)) {
        return vec![Change::Is(Thing { state, ..now.clone() })];
    }
    if state.is_empty() { vec![] } else { vec![Change::Says { key: now.key.clone(), state }] }
}

/// Tokens out of an OAuth answer (RFC 6749), with `until` a little before they run out.
pub fn tokens(answer: &Value) -> Result<Map<String, Value>> {
    let access = answer["access_token"].as_str().context(SIGN_IN)?;
    let mut keys = Map::from_iter([("access".into(), json!(access))]);
    if let Some(r) = answer["refresh_token"].as_str() {
        keys.insert("refresh".into(), json!(r));
    }
    // Some makers write the number as text.
    if let Some(sec) = answer["expires_in"].as_i64().or_else(|| answer["expires_in"].as_str()?.parse().ok()) {
        keys.insert("until".into(), json!(now_ms() + (sec - sec.min(600) / 5) * 1000));
    }
    Ok(keys)
}

/// Asks an OAuth token endpoint: the keys, or `None` while the owner has not agreed yet (RFC 8628).
pub async fn granted(request: RequestBuilder) -> Result<Option<Map<String, Value>>> {
    let (status, body) = answer(request).await?;
    ensure!(!status.is_server_error(), "The answer was an error: {}", status.as_u16());
    ensure!(status != StatusCode::TOO_MANY_REQUESTS, BUSY);
    let answer: Value = serde_json::from_slice(&body).ok().context(SIGN_IN)?;
    match answer["error"].as_str() {
        None => tokens(&answer).map(Some),
        Some("authorization_pending" | "slow_down") => Ok(None),
        Some("access_denied") => bail!("The access was not allowed."),
        Some("expired_token") => bail!("The code has expired. Connect again."),
        Some(_) => bail!(SIGN_IN),
    }
}
/// The same for a refresh token, where there is nothing to wait for.
pub async fn renewed(request: RequestBuilder) -> Result<Map<String, Value>> {
    granted(request).await?.context(SIGN_IN)
}

/// One message of a stream of server-sent events.
#[derive(Debug, Default, PartialEq)]
pub struct Said {
    pub event: String,
    pub id: String,
    pub data: String,
}

/// Takes the complete messages out of what has arrived so far.
fn said(buffer: &mut String) -> Vec<Said> {
    let mut out = vec![];
    while let Some((at, len)) = ["\n\n", "\r\n\r\n"].iter().filter_map(|end| Some((buffer.find(end)?, end.len()))).min() {
        let mut one = Said::default();
        for line in buffer[..at].lines() {
            let (field, value) = line.split_once(':').unwrap_or((line, ""));
            let value = value.strip_prefix(' ').unwrap_or(value);
            match field {
                "event" => one.event = value.into(),
                "id" => one.id = value.into(),
                "data" if one.data.is_empty() => one.data = value.into(),
                "data" => one.data = format!("{}\n{value}", one.data),
                _ => {}
            }
        }
        buffer.drain(..at + len);
        out.push(one);
    }
    out
}

/// Listens to server-sent events until the connection is lost or nothing was heard for `quiet`, and passes on what
/// `heard` makes of them.
pub async fn stream(request: RequestBuilder, quiet: Duration, tx: &Sender<Change>, mut heard: impl FnMut(Said) -> Vec<Change> + Send) -> Result<()> {
    let request = request.header("accept", "text/event-stream").timeout(Duration::from_secs(86_400));
    let mut response = timeout(Duration::from_secs(20), request.send()).await.context(SILENT)?.ok().context(SILENT)?;
    ensure!(response.status() != StatusCode::UNAUTHORIZED, SIGN_IN);
    ensure!(response.status().is_success(), "The answer was an error: {}", response.status().as_u16());
    let (mut buffer, mut bytes) = (String::new(), vec![]);
    while let Some(chunk) = timeout(quiet, response.chunk()).await.context(SILENT)?? {
        bytes.extend_from_slice(&chunk);
        // A letter of several bytes may be cut in two.
        let whole = match std::str::from_utf8(&bytes) {
            Ok(_) => bytes.len(),
            Err(e) if e.error_len().is_none() => e.valid_up_to(),
            Err(_) => bail!(SILENT),
        };
        buffer.push_str(&String::from_utf8_lossy(&bytes[..whole]));
        bytes.drain(..whole);
        ensure!(buffer.len() < 1 << 20, "The answer is too long.");
        for one in said(&mut buffer) {
            for change in heard(one) {
                tx.send(change).await?;
            }
        }
    }
    Ok(())
}

/// Asks by UDP again and again, because packets get lost, until `heard` makes something of an answer.
pub async fn shout<T>(socket: &UdpSocket, to: SocketAddr, question: &[u8], mut heard: impl FnMut(IpAddr, &[u8]) -> Option<T>) -> Result<T> {
    socket.set_broadcast(true)?;
    let mut again = tokio::time::interval(Duration::from_millis(700));
    let mut buffer = [0; 2048];
    loop {
        tokio::select! {
            _ = again.tick() => { socket.send_to(question, to).await.ok().context(SILENT)?; }
            answer = socket.recv_from(&mut buffer) => {
                let (n, from) = answer?;
                if let Some(v) = heard(from.ip(), &buffer[..n]) {
                    return Ok(v);
                }
            }
        }
    }
}

/// Passes on every address once, however often it answers.
pub fn once(found: Sender<(String, String)>) -> impl FnMut(String, String) + Send {
    let mut known = HashSet::new();
    move |host, name| {
        if !known.contains(&host) && found.try_send((host.clone(), name)).is_ok() {
            known.insert(host);
        }
    }
}

pub type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

fn limits() -> Option<tokio_tungstenite::tungstenite::protocol::WebSocketConfig> {
    let most = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default();
    Some(most.max_message_size(Some(16 << 20)).max_frame_size(Some(16 << 20)))
}
/// A WebSocket to a maker's cloud.
pub async fn cloud_socket(request: impl tokio_tungstenite::tungstenite::client::IntoClientRequest + Unpin) -> Result<Socket> {
    let socket = tokio_tungstenite::connect_async_with_config(request, limits(), false);
    Ok(timeout(Duration::from_secs(15), socket).await.ok().and_then(Result::ok).context(SILENT)?.0)
}
/// A WebSocket to a device at home. Takes an address, or a request where the device wants headers.
pub async fn home_socket(request: impl tokio_tungstenite::tungstenite::client::IntoClientRequest + Unpin) -> Result<Socket> {
    let connector = tokio_tungstenite::Connector::Rustls(Arc::new(believing()?));
    let socket = tokio_tungstenite::connect_async_tls_with_config(request, limits(), false, Some(connector));
    match timeout(Duration::from_secs(3), socket).await.ok().context(SILENT)? {
        Ok((socket, _)) => Ok(socket),
        Err(tokio_tungstenite::tungstenite::Error::Http(r)) if matches!(r.status().as_u16(), 401 | 403) => bail!(SIGN_IN),
        Err(_) => bail!(SILENT),
    }
}

/// The next text a device sends. After a long silence it makes sure that the other side is still there.
pub async fn message(socket: &mut Socket) -> Result<String> {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let mut asked = false;
    loop {
        match timeout(Duration::from_secs(60), socket.next()).await {
            Ok(said) => match said.context(SILENT)?.ok().context(SILENT)? {
                Message::Text(text) => return Ok(text.to_string()),
                Message::Close(_) => bail!(SILENT),
                _ => asked = false,
            },
            Err(_) if asked => bail!(SILENT),
            Err(_) => {
                socket.send(Message::Ping(Default::default())).await.ok().context(SILENT)?;
                asked = true;
            }
        }
    }
}

/// An answer to a search over SSDP.
#[derive(Debug, PartialEq)]
pub struct Heard {
    pub ip: String,
    /// Where it describes itself.
    pub location: String,
    pub usn: String,
}

fn heard(answer: &str, st: &str, from: IpAddr) -> Option<Heard> {
    let get = |name: &str| {
        let mut fields = answer.lines().skip(1).filter_map(|l| l.split_once(':'));
        fields.find(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string())
    };
    let (ip, location) = (from.to_string(), get("location")?);
    // Nobody may send the hub to somebody else.
    let own = reqwest::Url::parse(&location).ok()?.host_str() == Some(&ip);
    (answer.starts_with("HTTP/1.1 200") && own && get("st")? == st).then_some(Heard { ip, location, usn: get("usn")? })
}

/// Asks the home network over SSDP who is an `st`, again and again until the receiver is gone.
pub async fn ssdp(st: &str, found: Sender<Heard>) -> Result<()> {
    const EVERYONE: &str = "239.255.255.250:1900";
    let search = format!("M-SEARCH * HTTP/1.1\r\nHOST: {EVERYONE}\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\nST: {st}\r\n\r\n");
    let socket = UdpSocket::bind("0.0.0.0:0").await?;
    let (mut seen, mut buffer) = (HashSet::new(), [0; 2048]);
    let mut again = tokio::time::interval(Duration::from_secs(2));
    while seen.len() < 512 {
        tokio::select! {
            _ = again.tick() => drop(socket.send_to(search.as_bytes(), EVERYONE).await?),
            got = socket.recv_from(&mut buffer) => {
                let (n, from) = got?;
                if let Some(one) = heard(&String::from_utf8_lossy(&buffer[..n]), st, from.ip())
                    && seen.insert((one.ip.clone(), one.usn.clone()))
                    && found.send(one).await.is_err()
                {
                    break;
                }
            }
        }
    }
    Ok(())
}

/// Finds a DNS-SD service in the home network until the receiver is gone.
async fn browse(service: &str, found: Sender<(String, String)>) -> Result<()> {
    const NONE: &str = "The network cannot be searched.";
    static DAEMON: OnceLock<Option<ServiceDaemon>> = OnceLock::new();
    // Several makers answer to this one, and a daemon tells only whoever asked it last.
    let own = if service == "_http._tcp.local." { Some(super::shelly::Browser(ServiceDaemon::new().ok().context(NONE)?)) } else { None };
    let daemon = match &own {
        Some(own) => &own.0,
        None => DAEMON.get_or_init(|| ServiceDaemon::new().ok()).as_ref().context(NONE)?,
    };
    let events = daemon.browse(service)?;
    while let Ok(event) = events.recv_async().await {
        let ServiceEvent::ServiceResolved(info) = event else { continue };
        let ip =
            info.get_addresses().iter().map(|ip| ip.to_ip_addr()).filter(|ip| ip.is_ipv4() && !ip.is_loopback() && crate::net::at_home(*ip)).min();
        let name = info.get_fullname().trim_end_matches(service).trim_end_matches('.').to_string();
        if let Some(ip) = ip
            && found.send((ip.to_string(), name)).await.is_err()
        {
            break;
        }
    }
    Ok(())
}

// ── The one adapter behind all makers ─────────────────────────────────────────

/// When a setting was told, what was shown then, and its new value.
type Told = (Instant, Option<Value>, Value);

struct Live {
    link: Mutex<Link>,
    /// Two renewals at once would make each other's tokens useless.
    renewing: tokio::sync::Mutex<()>,
    wake: Notify,
    error: Mutex<Option<String>>,
    task: Mutex<Option<AbortHandle>>,
    /// Modes that were set and when, by device and ability, until an answer has told what they mean for the other settings.
    another_mode: Mutex<HashMap<(String, String), (Instant, Value)>>,
    /// The other settings that were just told, by device and ability.
    told: Mutex<HashMap<(String, String), Told>>,
    /// Another device answers at the address, as after a router has given two of them each other's.
    stranger: watch::Sender<bool>,
    /// When it was last asked who it is.
    known: Mutex<Option<Instant>>,
}
/// So long a cloud may go on telling the mode before. A device that still does so after that has not taken the new one.
const LAG: Duration = Duration::from_secs(30);
/// So often a device that is away is searched for in the network, and one that answers is asked who it is.
const AGAIN: Duration = Duration::from_secs(5 * 60);
/// So long a maker may take to tell what there is, one appliance after the other.
const LISTING: Duration = Duration::from_secs(25);

impl Live {
    fn new(link: Link) -> Arc<Self> {
        Arc::new(Self {
            link: Mutex::new(link),
            renewing: Default::default(),
            wake: Notify::new(),
            error: Mutex::default(),
            task: Mutex::default(),
            another_mode: Mutex::default(),
            told: Mutex::default(),
            stranger: Default::default(),
            known: Mutex::default(),
        })
    }
    fn link(&self) -> Link {
        self.link.lock().unwrap().clone()
    }
}

fn at_home() -> Result<Client> {
    let timeouts = Client::builder().timeout(Duration::from_secs(5)).connect_timeout(Duration::from_secs(3));
    Ok(timeouts.no_proxy().redirect(reqwest::redirect::Policy::none()).tls_backend_preconfigured(believing()?).build()?)
}

pub struct Made {
    maker: Box<dyn Maker>,
    id: &'static str,
    http: Client,
    live: Mutex<Vec<Arc<Live>>>,
    /// Links whose owner is still on the maker's page.
    waiting: Mutex<HashMap<String, Link>>,
    saving: Mutex<()>,
}

/// Does it let people in, or tell when something is wrong? Then nobody else may speak in its name.
pub fn watches_over(d: &Device) -> bool {
    const ALARMS: [&str; 8] = ["lock", "smoke", "gas_leak", "leak", "contact", "motion", "co", "alarm"];
    d.kind == "gate" || d.capabilities.iter().any(|c| ALARMS.contains(&c.id.as_str()))
}

impl Made {
    pub fn new(hub: &Hub, maker: Box<dyn Maker>) -> Result<Arc<Self>> {
        let about = maker.about();
        let links: Vec<Link> = hub.db.get(&format!("links:{}", about.id))?.unwrap_or_default();
        Ok(Arc::new(Self {
            id: about.id,
            http: if about.cloud { hub.http.clone() } else { at_home()? },
            maker,
            live: Mutex::new(links.into_iter().map(Live::new).collect()),
            waiting: Mutex::default(),
            saving: Mutex::default(),
        }))
    }

    fn all(&self) -> Vec<Arc<Live>> {
        self.live.lock().unwrap().clone()
    }
    fn of(&self, d: &Device) -> Result<Arc<Live>> {
        self.all().into_iter().find(|l| d.config["link"] == l.link().id).context(GONE)
    }
    fn mine(&self, hub: &Hub, link: &str) -> Vec<Device> {
        hub.devices().into_iter().filter(|d| d.adapter == self.id && d.config["link"] == link).collect()
    }
    fn save(&self, hub: &Hub) -> Result<()> {
        // Otherwise an older list could be written over a newer one, and with it a token that works only once.
        let _one_at_a_time = self.saving.lock().unwrap();
        let links: Vec<Link> = self.all().iter().map(|l| l.link()).collect();
        hub.db.set(&format!("links:{}", self.id), &links)
    }

    /// The link with keys that still work.
    async fn fresh(&self, hub: &Hub, live: &Live) -> Result<Link> {
        let _one = live.renewing.lock().await;
        let link = live.link();
        if link.keys.get("until").and_then(Value::as_i64).is_none_or(|t| now_ms() < t) {
            return Ok(link);
        }
        let new = self.maker.renew(&self.http, &link).await?;
        {
            let keys = &mut live.link.lock().unwrap().keys;
            // Not every maker says for how long they work.
            keys.remove("until");
            keys.extend(new);
        }
        // Most makers give a new token only once: on disk first, used afterwards.
        self.save(hub)?;
        Ok(live.link())
    }

    /// Asks about everything that was added, and passes on what came back.
    async fn look(&self, hub: &Hub, live: &Live) -> Result<()> {
        let link = self.fresh(hub, live).await?;
        let changed = live.another_mode.lock().unwrap().clone();
        let devices = self.mine(hub, &link.id);
        let read = timeout(Duration::from_secs(30 + 2 * devices.len() as u64), self.maker.read(&self.http, &link, &devices)).await;
        let mut things = match read.context(SILENT).flatten() {
            Ok(things) => things,
            Err(e) => {
                // Whoever answers next may be somebody else.
                *live.known.lock().unwrap() = None;
                return Err(e);
            }
        };
        let mut other = self.others(&devices, &things);
        if !other && live.known.lock().unwrap().is_none_or(|at| at.elapsed() >= AGAIN) {
            other = self.another(&link).await;
            *live.known.lock().unwrap() = (!other).then(Instant::now);
        }
        live.stranger.send_replace(other);
        ensure!(!other, SILENT);
        for d in &devices {
            // Another device may have taken its place while the question was on its way.
            let same = |now: &Device| now.adapter == d.adapter && now.key == d.key && now.config["link"] == d.config["link"];
            let Some(now) = hub.device(&d.id).filter(same) else { continue };
            match things.iter_mut().find(|t| t.key == d.key) {
                Some(t) if t.skipped => {}
                Some(t) if t.online => {
                    // As long as it tells the old mode, its temperature is that of the old mode as well.
                    let clear = |mode: &str, set: &(Instant, Value)| t.state.get(mode).is_none_or(|m| *m == set.1) || set.0.elapsed() >= LAG;
                    let settled: Vec<_> = changed.iter().filter(|((id, mode), set)| *id == d.id && clear(mode, set)).collect();
                    let gone = withdrawn(&d.state, t);
                    t.state.extend(gone);
                    // What was heard meanwhile is newer than the answer.
                    t.state.retain(|k, _| now.state.get(k) == d.state.get(k));
                    t.config.retain(|k, _| now.config.get(k) == d.config.get(k));
                    for c in now.capabilities.iter().filter(|c| !d.capabilities.contains(c)) {
                        t.caps.iter_mut().filter(|old| old.id == c.id).for_each(|old| *old = c.clone());
                    }
                    if let Some(kept) = self.maker.keeps().filter(|k| d.state.contains_key(*k)) {
                        t.state.remove(kept);
                    }
                    tell(hub, &now, t);
                    live.another_mode.lock().unwrap().retain(|of, set| !settled.contains(&(of, set)));
                }
                _ => hub.set_online(&d.id, false),
            }
        }
        Ok(())
    }

    /// Are these things of somebody else, and none of these devices?
    fn others(&self, devices: &[Device], things: &[Thing]) -> bool {
        let mine = |t: &Thing| devices.iter().any(|d| d.key == t.key);
        !self.maker.about().cloud && !devices.is_empty() && !things.is_empty() && !things.iter().any(mine)
    }
    /// Does somebody else than at the first contact answer there? Whoever does not say may still be the same.
    async fn another(&self, link: &Link) -> bool {
        let Some(name) = self.maker.tells() else { return false };
        let own = |keys: &Map<String, Value>| {
            let (first, rest) = name.split_once('.').map_or((name, None), |(first, rest)| (first, Some(rest)));
            let said = keys.get(first)?;
            rest.map_or(said, |rest| &said[rest]).as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from)
        };
        let Some(was) = own(&link.keys) else { return false };
        match timeout(Duration::from_secs(5), self.maker.connect(&self.http, link)).await {
            Ok(Ok(Step::Done(keys))) => own(&keys).is_some_and(|now| now != was),
            _ => false,
        }
    }

    fn start(self: &Arc<Self>, hub: &Arc<Hub>, live: &Arc<Live>) {
        let (me, hub, one) = (self.clone(), hub.clone(), live.clone());
        let task = tokio::spawn(async move {
            let (tx, mut changes) = tokio::sync::mpsc::channel(64);
            let sight = Sight::new(&hub, &me.mine(&hub, &one.link().id));
            // Another bridge of the same maker does not speak for these devices.
            let mine = |key: &str| hub.device_by_key(me.id, key).filter(|d| d.config["link"] == one.link().id && !*one.stranger.borrow());
            tokio::select! {
                _ = sight.fade() => {}
                _ = me.tend(&hub, &one) => {}
                _ = me.hear(&hub, &one, tx) => {}
                _ = async {
                    while let Some(c) = changes.recv().await {
                        match c {
                            Change::Look => one.wake.notify_one(),
                            Change::Says { key, state } => if let Some(d) = mine(&key) { hub.report(&d.id, state) },
                            Change::Is(t) => if let Some(d) = mine(&t.key) { tell(&hub, &d, &t) },
                            Change::Saw { key, seen } => if let Some(d) = mine(&key) { sight.says(&d.id, seen) },
                            Change::Keep(keys) => {
                                one.link.lock().unwrap().keys.extend(keys);
                                let _ = me.save(&hub);
                            }
                        }
                    }
                } => {}
            }
        });
        if let Some(old) = live.task.lock().unwrap().replace(task.abort_handle()) {
            old.abort();
        }
    }

    async fn tend(&self, hub: &Hub, live: &Live) {
        let mut misses = 0u32;
        let (mut elsewhere, mut searched) = (None, None::<Instant>);
        loop {
            let id = live.link().id;
            let n = self.mine(hub, &id).len();
            if n == 0 {
                live.wake.notified().await;
                // Several devices are often added in a row.
                sleep(Duration::from_millis(300)).await;
                continue;
            }
            let mut failed = self.look(hub, live).await.err().map(|e| format!("{e:#}"));
            if failed.is_some() && pins::refused(&live.link().host()) {
                failed = Some(pins::CHANGED.into());
            }
            misses = if failed.is_some() { misses + 1 } else { 0 };
            // The address answers, only for somebody else.
            let other = *live.stranger.borrow();
            let here = !other && elsewhere.is_none();
            let mut asleep = self.maker.silence().filter(|_| here && failed.as_ref().is_some_and(|f| f.starts_with(SILENT)));
            // What was switched off may come back at another address much later.
            if misses >= 3 && searched.is_none_or(|at| at.elapsed() >= AGAIN) {
                searched = Some(Instant::now());
                for d in self.mine(hub, &id) {
                    match &asleep {
                        Some(state) => hub.report(&d.id, state.clone()),
                        None => hub.set_online(&d.id, false),
                    }
                }
                elsewhere = self.follow(hub, live).await;
                // Not switched off, only moved.
                if elsewhere.is_some() && asleep.take().is_some() {
                    self.mine(hub, &id).iter().for_each(|d| hub.set_online(&d.id, false));
                }
            }
            if misses == 0 {
                (elsewhere, searched) = (None, None);
            } else if let Some(host) = &elsewhere {
                failed = Some(format!("It seems to be at another address now: {host}. Connect it again there."));
            } else if other {
                failed = None;
            }
            if failed.as_deref() == Some(SIGN_IN) {
                // Refused before its time: worth one renewal.
                let keys = &mut live.link.lock().unwrap().keys;
                if keys.contains_key("until") || keys.contains_key("refresh") {
                    keys.insert("until".into(), json!(0));
                }
            }
            let pause = self.maker.every(n) * if asleep.is_some() || other { 1 } else { 1 << misses.saturating_sub(2).min(5) };
            *live.error.lock().unwrap() = failed.filter(|_| asleep.is_none());
            tokio::select! {
                _ = sleep(pause.min(Duration::from_secs(3600).max(self.maker.every(n)))) => {}
                _ = live.wake.notified() => sleep(self.maker.settles()).await,
            }
        }
    }

    async fn hear(&self, hub: &Hub, live: &Live, tx: Sender<Change>) {
        let mut pause = 5;
        loop {
            let started = steady_ms();
            if self.mine(hub, &live.link().id).is_empty() || *live.stranger.borrow() {
                sleep(Duration::from_secs(2)).await;
                continue;
            }
            if let Ok(link) = self.fresh(hub, live).await {
                let mut stranger = live.stranger.subscribe();
                tokio::select! {
                    _ = self.maker.listen(&self.http, &link, tx.clone()) => {}
                    _ = stranger.wait_for(|s| *s) => {}
                    // Nobody is left whose news anybody wants.
                    _ = async {
                        while !self.mine(hub, &link.id).is_empty() {
                            sleep(Duration::from_secs(60)).await
                        }
                    } => {}
                }
            }
            pause = if steady_ms() - started > 120_000 { 5 } else { (pause * 2).min(600) };
            sleep(Duration::from_secs(pause)).await;
            let _ = tx.send(Change::Look).await;
        }
    }

    /// Could somebody who only uses its name in the network gain something? A password, or a say about doors and alarms.
    fn may_follow(&self, hub: &Hub, link: &Link) -> bool {
        let typed = self.maker.about().needs.iter().any(|n| n.secret && !link.get(&n.id).is_empty());
        // Or a key that the device itself has given.
        let given = link.keys.keys().any(|k| ["token", "key", "username"].iter().any(|w| k.contains(w)));
        pins::can_tell(&link.host()) || !typed && !given && !self.mine(hub, &link.id).iter().any(watches_over)
    }

    /// A router may give a device another address; its name in the network stays. Anybody can use that name, so a link with
    /// something to lose moves only if the certificate proves the device; otherwise the new address is for the owner to see.
    async fn follow(&self, hub: &Hub, live: &Live) -> Option<String> {
        let link = live.link();
        let (tx, mut rx) = tokio::sync::mpsc::channel(16);
        let search = async {
            while let Some((host, name)) = rx.recv().await {
                if name == link.name && host != link.get("host") {
                    return Some(host);
                }
            }
            None
        };
        let host = tokio::select! {
            host = search => host,
            _ = async { let _ = timeout(Duration::from_secs(8), self.maker.find(tx)).await; std::future::pending::<()>().await } => None,
            _ = sleep(Duration::from_secs(9)) => None,
        };
        let host = host?;
        let mut next = link.clone();
        next.answers.insert("host".into(), json!(host));
        // The address may be one that a certificate is already known for, only without its port.
        let known = pins::knows(&next.host());
        if !self.may_follow(hub, &link) || !pins::moved(&link.host(), &next.host()) {
            return Some(host);
        }
        // Whoever only uses its name does not get to replace the address that is known.
        let there = timeout(Duration::from_secs(20), self.maker.list(&self.http, &next)).await;
        let devices = self.mine(hub, &link.id);
        if !matches!(there, Ok(Ok(things)) if !self.others(&devices, &things)) || self.another(&next).await {
            if !known {
                pins::forget(&next.host());
            }
            return Some(host);
        }
        live.link.lock().unwrap().answers.insert("host".into(), json!(host));
        let _ = self.save(hub);
        // Whoever gets the old address next is somebody else.
        pins::left(hub, &link.host(), &link.id);
        live.wake.notify_one();
        None
    }

    /// Asked every time: the owner may have made the maker forget the address, and go2rtc forgets it when it restarts.
    async fn provide(&self, hub: &Hub, d: &Device, small: bool) -> Result<()> {
        let live = self.of(d)?;
        let source = self.maker.video(&self.http, &self.fresh(hub, &live).await?, d, small).await?;
        camera::provide(hub, d, small, &source).await
    }

    fn candidate(&self, link: &Link, t: Thing, several: bool) -> Candidate {
        let mut config = t.config;
        config.insert("link".into(), json!(link.id));
        Candidate {
            key: t.key,
            adapter: self.id.into(),
            name: t.name,
            model: t.model,
            kind: t.kind,
            detail: Some(if several { link.name.clone() } else { self.maker.about().name.into() }),
            capabilities: t.caps,
            needs: vec![],
            device_id: None,
            config: Value::Object(config),
        }
    }

    // ── What Settings can do ──────────────────────────────────────────────────

    pub fn describe(&self) -> Value {
        let about = self.maker.about();
        let links: Vec<Value> = self
            .all()
            .iter()
            .map(|l| {
                let (link, error) = (l.link(), l.error.lock().unwrap().clone());
                let shown = about.needs.iter().map(|n| match link.get(&n.id) {
                    "" => (n.id.clone(), json!("")),
                    v => (n.id.clone(), json!(if n.secret { MASK } else { v })),
                });
                json!({"id": link.id, "name": link.name, "answers": Map::from_iter(shown), "error": error})
            })
            .collect();
        json!({"id": about.id, "name": about.name, "cloud": about.cloud, "needs": about.needs, "links": links})
    }

    /// Connects an address or an account, or an existing one anew. Returns its id and, if the owner has to agree first, where.
    pub async fn connect(self: &Arc<Self>, hub: &Arc<Hub>, id: Option<String>, given: Map<String, Value>) -> Result<Value> {
        let about = self.maker.about();
        let old = id.as_ref().and_then(|id| self.all().iter().map(|l| l.link()).find(|l| l.id == *id));
        ensure!(id.is_none() || old.is_some(), GONE);
        let answers = answered(&about.needs, &old.as_ref().map(|l| l.answers.clone()).unwrap_or_default(), &given)?;
        let host = answers.get("host").and_then(Value::as_str).unwrap_or_default().to_string();
        ensure!(
            host.is_empty() || !self.all().iter().map(|l| l.link()).any(|l| l.get("host") == host && Some(&l.id) != id.as_ref()),
            "This address is connected already."
        );
        let name = [given.get("name"), given.get("host")].into_iter().flatten().filter_map(Value::as_str).find(|n| !n.is_empty() && n.len() < 200);
        let name = old.map(|l| l.name).or(name.map(String::from)).unwrap_or_else(|| about.name.into());
        let link = Link { id: id.unwrap_or_else(new_id), name, answers, keys: Map::new() };
        let trial = pins::Trial::default();
        trial.run(self.attempt(hub, link, &trial)).await
    }

    async fn attempt(self: &Arc<Self>, hub: &Arc<Hub>, mut link: Link, trial: &pins::Trial) -> Result<Value> {
        // Whoever connects a device vouches for it.
        pins::vouched(hub, &link.host(), &link.id);
        // Not the client of the others: an open connection is not asked for its certificate again.
        let http = if self.maker.about().cloud { self.http.clone() } else { at_home()? };
        match timeout(Duration::from_secs(25), self.maker.connect(&http, &link)).await.context(SILENT)?? {
            Step::Done(mut keys) => {
                // What answered the search last time and not now, or the other way round, goes on under the name it was added by.
                if let Some(old) = self.all().iter().map(|l| l.link()).find(|l| l.id == link.id) {
                    if old.get("udn").is_empty() {
                        keys.remove("udn");
                    } else if !keys.contains_key("udn") {
                        keys.extend(["udn", "name", "model"].iter().filter_map(|k| Some((k.to_string(), old.keys.get(*k)?.clone()))));
                    }
                }
                link.keys = keys;
                self.accept(hub, link, &http, trial).await
            }
            Step::Agree { url, code, keys } => {
                ensure!(url.starts_with("https://") || cfg!(test), SILENT);
                link.keys = keys;
                let id = link.id.clone();
                let mut waiting = self.waiting.lock().unwrap();
                if waiting.len() > 20 {
                    waiting.clear();
                }
                waiting.insert(id.clone(), link);
                Ok(json!({"id": id, "url": url, "code": code}))
            }
        }
    }

    /// Called with the code the maker's page gave, or again and again until the owner has agreed there.
    pub async fn finish(self: &Arc<Self>, hub: &Arc<Hub>, id: &str, code: &str) -> Result<Value> {
        let mut link = self.waiting.lock().unwrap().get(id).cloned().context(GONE)?;
        // People paste the whole address they ended up at.
        let code = code.trim();
        let page: Option<HashMap<String, String>> = reqwest::Url::parse(code).ok().map(|u| u.query_pairs().into_owned().collect());
        // Otherwise any web page could put its own account in the place of the owner's.
        ensure!(page.as_ref().is_none_or(|p| p.get("state") == Some(&link.id)), "This page belongs to another attempt. Connect it again.");
        let mut page = page.unwrap_or_default();
        page.remove("state");
        let inside = page.remove("code");
        // What else that page said, such as the region of the account; never instead of what is known already.
        for (k, v) in page {
            if !link.answers.contains_key(&k) {
                link.keys.entry(k).or_insert(json!(v));
            }
        }
        let said = timeout(Duration::from_secs(20), self.maker.finish(&self.http, &link, inside.as_deref().unwrap_or(code))).await;
        // While the owner is still typing the code at the maker's, a bad moment of the network does not end it.
        let bad = |e: &anyhow::Error| [SILENT, BUSY].contains(&e.to_string().as_str()) || e.to_string().starts_with("The answer was an error");
        match said.context(SILENT).flatten().or_else(|e| if code.is_empty() && bad(&e) { Ok(None) } else { Err(e) })? {
            None => Ok(json!({"id": id, "waiting": true})),
            Some(keys) => {
                link.keys = keys;
                self.waiting.lock().unwrap().remove(id);
                self.accept(hub, link, &self.http, &Default::default()).await
            }
        }
    }

    /// Nothing is kept until it has answered once.
    async fn accept(self: &Arc<Self>, hub: &Arc<Hub>, link: Link, http: &Client, trial: &pins::Trial) -> Result<Value> {
        let things = timeout(LISTING, self.maker.list(http, &link)).await.context(SILENT)??;
        let id = link.id.clone();
        let live = Live::new(link);
        {
            let mut all = self.live.lock().unwrap();
            if let Some(i) = all.iter().position(|l| l.link().id == id)
                && let Some(task) = all.remove(i).task.lock().unwrap().take()
            {
                task.abort();
            }
            all.push(live.clone());
        }
        self.save(hub)?;
        trial.accepted(hub, &id);
        self.start(hub, &live);
        Ok(json!({"id": id, "found": things.len()}))
    }

    /// Its devices stay on the hub, but nothing speaks for them any more.
    pub fn disconnect(&self, hub: &Hub, id: &str) -> Result<()> {
        let gone = {
            let mut all = self.live.lock().unwrap();
            let i = all.iter().position(|l| l.link().id == id).context(GONE)?;
            let one = all.remove(i);
            if let Some(task) = one.task.lock().unwrap().take() {
                task.abort();
            }
            one.link()
        };
        self.save(hub)?;
        pins::left(hub, &gone.host(), id);
        self.mine(hub, id).iter().for_each(|d| hub.set_online(&d.id, false));
        Ok(())
    }
}

/// What the owner answered this time, on top of the time before. A stored secret goes back only to the address it was
/// given for, and the address is asked first.
pub fn answered(needs: &[Need], old: &Map<String, Value>, given: &Map<String, Value>) -> Result<Map<String, Value>> {
    let (mut answers, mut moved) = (Map::new(), false);
    for n in needs {
        let was = old.get(&n.id).and_then(Value::as_str).unwrap_or_default();
        let mut now = given.get(&n.id).and_then(Value::as_str).unwrap_or(if n.secret { MASK } else { was }).trim();
        if n.secret && now == MASK {
            ensure!(!moved || was.is_empty(), "enter “{}” again", n.label);
            now = was;
        }
        ensure!(n.optional || !now.is_empty(), "“{}” is required", n.label);
        ensure!(now.len() <= 16384, "“{}” is too long", n.label);
        moved |= now != was;
        answers.insert(n.id.clone(), json!(now));
    }
    Ok(answers)
}

/// The device and the ability that says in which mode this setting counts.
fn mode_of(d: &Device, cap: &str) -> (String, String) {
    // The second zone may have a mode of its own.
    let own = format!("mode{}", channel(cap).1);
    (d.id.clone(), if d.capabilities.iter().any(|c| c.id == own) { own } else { "mode".into() })
}

/// Nothing in a home can do more than this.
const MOST_CAPS: usize = 200;
fn tell(hub: &Hub, d: &Device, t: &Thing) {
    describe(hub, d, t);
    hub.report(&d.id, t.state.clone());
}
/// A device may learn new things (a programme started, a sensor was plugged in), but it never forgets any.
fn describe(hub: &Hub, d: &Device, t: &Thing) {
    let mut caps = t.caps.clone();
    let kept: Vec<_> = d.capabilities.iter().filter(|c| !t.caps.iter().any(|n| n.id == c.id)).cloned().collect();
    let known = d.capabilities.iter().filter(|c| caps.contains(c)).count() + kept.len() == d.capabilities.len()
        && caps.len() + kept.len() == d.capabilities.len();
    let room = MOST_CAPS.saturating_sub(caps.len());
    caps.extend(kept.into_iter().take(room));
    let mut config = d.config.clone();
    if let Some(c) = config.as_object_mut() {
        c.extend(t.config.clone());
    }
    if !known || config != d.config {
        let _ = hub.redefine(&d.id, (!known).then_some(caps), Some(config));
    }
}

#[async_trait]
impl Adapter for Made {
    fn id(&self) -> &str {
        self.id
    }
    fn transport(&self) -> &str {
        if self.maker.about().cloud { "internet" } else { "network" }
    }
    async fn run(self: Arc<Self>, hub: Arc<Hub>) {
        for live in self.all() {
            self.start(&hub, &live);
        }
    }

    async fn discover(&self, hub: &Arc<Hub>, _: Option<&str>, found: Sender<Candidate>) -> Result<()> {
        let about = self.maker.about();
        let links = self.all();
        let of = async |live: &Arc<Live>| {
            let list = async { self.maker.list(&self.http, &self.fresh(hub, live).await?).await };
            let link = live.link();
            let mut trouble = None;
            match timeout(LISTING, list).await.unwrap_or_else(|_| bail!(SILENT)) {
                Ok(things) => {
                    for t in things {
                        let c = self.candidate(&link, t, links.len() > 1);
                        found.send(c).await?;
                    }
                }
                Err(e) => trouble = Some(format!("{}: {e:#}", about.name)),
            }
            let needs = self.maker.adds();
            if !needs.is_empty() {
                let mut t = Thing::new(format!("{}:{}:manual", self.id, link.id), format!("Add a {} device by its code", about.name), about.kind);
                t.model = Some(about.name.into());
                found.send(Candidate { needs, ..self.candidate(&link, t, links.len() > 1) }).await?;
            }
            trouble.map_or(Ok(()), |e| bail!(e))
        };
        // All at once: one that is slow does not take the time of the others.
        let known = async { futures_util::future::join_all(links.iter().map(of)).await.into_iter().collect::<Result<()>>() };
        let (tx, mut hosts) = tokio::sync::mpsc::channel::<(String, String)>(16);
        let new = async {
            while let Some((host, name)) = hosts.recv().await {
                if links.iter().any(|l| l.link().get("host") == host || l.link().name == name) {
                    continue;
                }
                let mut needs = about.needs.clone();
                needs.iter_mut().filter(|n| n.id == "host").for_each(|n| n.value = Some(host.clone()));
                // An address, not a device yet: the browser connects it first and then shows what is behind it.
                let c = Candidate {
                    key: format!("{}:host:{host}", self.id),
                    adapter: self.id.into(),
                    name: if name.is_empty() { about.name.into() } else { name },
                    model: Some(about.name.into()),
                    kind: about.kind.into(),
                    detail: Some(host),
                    capabilities: vec![],
                    needs,
                    device_id: None,
                    config: json!({}),
                };
                if found.send(c).await.is_err() {
                    break;
                }
            }
        };
        let search = async {
            // Until the hub stops waiting, or six quiet seconds are over.
            let _ = timeout(Duration::from_secs(6), self.maker.find(tx)).await;
        };
        tokio::join!(known, search, new).0
    }

    fn searches(&self) -> Duration {
        LISTING + Duration::from_secs(5)
    }

    async fn pair(&self, _: &Arc<Hub>, c: Candidate, answers: Map<String, Value>) -> Result<Candidate> {
        ensure!(!c.key.starts_with(&format!("{}:host:", self.id)), "Connect it first, then choose the device.");
        if c.needs.is_empty() {
            return Ok(c);
        }
        let link = self.all().iter().map(|l| l.link()).find(|l| c.config["link"] == l.id.as_str()).context(GONE)?;
        let thing = self.maker.add(&self.http, &link, &answers).await?;
        Ok(self.candidate(&link, thing, false))
    }
    fn patience(&self) -> Duration {
        // A new device may have to be found over Bluetooth and brought into the Wi-Fi first.
        Duration::from_secs(if self.maker.adds().is_empty() { 30 } else { 180 })
    }
    async fn attach(&self, _: &Arc<Hub>, d: &Device) -> Result<()> {
        if let Ok(live) = self.of(d) {
            live.wake.notify_one();
        }
        Ok(())
    }
    /// "Heating, 22 degrees" in one scene: many makers keep a temperature for each mode, and it must not go to the old one.
    async fn ready(&self, hub: &Arc<Hub>, d: &Device, cap: &str, _: &Value) -> Result<()> {
        let (what, live) = (channel(cap).0, self.of(d)?);
        let of = mode_of(d, cap);
        let waiting = || live.another_mode.lock().unwrap().contains_key(&of);
        if what == "mode" || self.maker.keeps() == Some(cap) || self.maker.remembers() || !waiting() {
            return Ok(());
        }
        // What belongs to the mode it is in waits: before that it would change, or bring back, the old one.
        let waits = what.starts_with("target");
        let ask = async {
            loop {
                self.look(hub, &live).await?;
                if !waits || !waiting() {
                    return anyhow::Ok(());
                }
                sleep(Duration::from_secs(2)).await;
            }
        };
        let asked = timeout(Duration::from_secs(6), ask).await.context(SILENT);
        if waits && waiting() {
            asked??;
            bail!(SILENT);
        }
        Ok(())
    }
    async fn command(&self, hub: &Arc<Hub>, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let live = self.of(d)?;
        if self.maker.keeps() == Some(cap) {
            hub.report(&d.id, Map::from_iter([(cap.into(), value.clone())]));
            hub.set_online(&d.id, d.online);
            return Ok(());
        }
        ensure!(!*live.stranger.borrow(), SILENT);
        let (mut now, of) = (d.clone(), mode_of(d, cap));
        let what = channel(cap).0;
        let wanted = || live.another_mode.lock().unwrap().get(&of).map(|set| set.1.clone()).filter(|_| !self.maker.remembers());
        if let Some(mode) = wanted() {
            // It may still show the mode before. What it was told last counts, and nothing about it is right already.
            now.config["changing"] = mode.clone();
            now.state.insert(of.1.clone(), mode);
        }
        // "30 %, red" in one scene: many a message carries more along than what changes, and nobody has read the first one back yet.
        for ((id, k), (at, shown, v)) in live.told.lock().unwrap().iter() {
            if *id == d.id && at.elapsed() < LAG && now.state.get(k) == shown.as_ref() {
                now.state.insert(k.clone(), v.clone());
            }
        }
        let link = self.fresh(hub, &live).await?;
        let done = self.maker.command(&self.http, &link, &now, cap, value).await;
        if done.is_err() && self.maker.remembers() {
            // It may have taken a part of it, and the next order depends on that.
            live.wake.notify_one();
        }
        done?;
        {
            let shown = hub.device(&d.id).unwrap_or(now).state;
            let mut told = live.told.lock().unwrap();
            // Another mode has temperatures of its own.
            told.retain(|(id, _), (at, ..)| at.elapsed() < LAG && (what != "mode" || *id != d.id));
            // Both lamps of one device shine in white or both in a colour.
            let turned = [("color", "color_temp"), ("color_temp", "color")].into_iter().find(|(lit, _)| *lit == what);
            if let Some((lit, _)) = turned.filter(|(lit, _)| *lit != cap) {
                told.remove(&(d.id.clone(), lit.to_string()));
            }
            let mut holds = |k: &str, v: Value| told.insert((d.id.clone(), k.into()), (Instant::now(), shown.get(k).cloned(), v));
            if what != "mode" {
                holds(cap, value.clone());
            }
            if let Some((_, dark)) = turned {
                holds(dark, Value::Null);
            }
        }
        if what == "mode" {
            // The next order may come before the next reading.
            if let (Some(mut t), Some(d)) = (self.maker.becomes(d, value), hub.device(&d.id)) {
                t.caps.retain(|c| c.id != cap);
                describe(hub, &d, &Thing { config: Map::new(), ..t });
            }
            live.another_mode.lock().unwrap().insert((d.id.clone(), cap.into()), (Instant::now(), value.clone()));
        }
        // Whoever is asked this rarely tells its changes by itself.
        if self.maker.every(1) < Duration::from_secs(3600) {
            live.wake.notify_one();
        }
        Ok(())
    }
    async fn detach(&self, hub: &Arc<Hub>, d: &Device) {
        if d.kind == "camera" {
            camera::withdraw(hub, d).await;
        }
    }
    async fn snapshot(&self, hub: &Arc<Hub>, d: &Device) -> Result<Vec<u8>> {
        let live = self.of(d)?;
        camera::picture(self.maker.snapshot(&self.http, &self.fresh(hub, &live).await?, d).await?)
    }
    async fn clip(&self, hub: &Arc<Hub>, d: &Device, sec: u32) -> Result<Vec<u8>> {
        self.provide(hub, d, true).await?;
        camera::film(hub, d, true, sec).await
    }
    async fn webrtc(&self, hub: &Arc<Hub>, d: &Device, offer: String) -> Result<String> {
        self.provide(hub, d, false).await?;
        camera::live(hub, d, offer).await
    }
}

/// One part of a plant whose maker tells about all of it at once: `solar`, `battery` or `meter`, in watts and kWh with the
/// hub's signs. A total of 0 is left out: a cloud that mislays one for a moment would have all of it counted again.
pub fn part(id: &str, name: &str, kind: &str, watts: Option<f64>, totals: [Option<f64>; 2]) -> Thing {
    let mut t = Thing::new(format!("{id}:{kind}"), format!("{name} {kind}"), kind);
    // Adding 0 makes 0 out of -0.
    t.says(Capability::number("power", "W"), json!(watts.map(|w| (w * 10.).round() / 10. + 0.)));
    for (cap, kwh) in ["energy", "energy_export"].into_iter().zip(totals) {
        t.says(Capability::number(cap, "kWh"), json!(kwh.filter(|n| *n > 0.)));
    }
    t
}

/// The maker's server for the region the owner typed, or the one a test put there.
pub fn server(test: &Option<String>, link: &Link, regions: &[(&str, &str)]) -> Result<String> {
    let typed = link.get("region").to_lowercase();
    let known = regions.iter().find(|r| r.0 == typed).map(|r| r.1.to_string());
    test.clone().or(known).context("There is no such region. Enter one of those that are named next to the field.")
}

mod airthings;
mod airzone;
mod ambient;
mod anker;
mod anova;
mod aqara;
mod atomberg;
mod awair;
mod beo;
mod bluos;
mod bravia;
mod ccu;
mod cube;
mod daikin;
mod daikinone;
mod danfoss;
mod davis;
mod denon;
mod deyecloud;
mod easee;
mod echonet;
mod ecoflow;
mod ecovacs;
mod ecowitt;
mod electrolux;
mod enphase;
mod ewelink;
mod ez1;
mod ezviz;
mod fibaro;
mod foxcloud;
mod fronius;
mod gardena;
mod gira;
mod goe;
mod govee;
mod gree;
mod growattcloud;
mod heos;
mod homeconnect;
mod homematic;
mod homewizard;
mod hubitat;
mod hue;
mod husqvarna;
mod hydrawise;
mod iammeter;
mod imou;
mod inexogy;
mod intesis;
mod inverter;
mod judo;
mod keba;
mod knx;
mod kodi;
mod lambda;
mod liebherr;
mod lifx;
mod lines;
mod loxone;
mod lutron;
mod marstek;
mod matter;
mod modbus;
mod musiccast;
mod myuplink;
mod nanoleaf;
mod nest;
mod netatmo;
mod nuki;
mod nukiweb;
mod ocpp;
mod opensprinkler;
mod openwb;
mod powerview;
mod protect;
mod rachio;
mod roku;
mod sensibo;
mod smarthq;
mod smartthings;
mod solaredge;
mod soliscloud;
mod somfy;
mod sonnen;
mod sonoff;
mod stiebel;
mod sunspec;
mod switchbot;
mod tado;
mod tedee;
mod teslafleet;
mod thinq;
mod tibber;
mod ttlock;
mod tuya;
mod upnp;
mod velux;
mod victron;
mod viessmann;
mod watercryst;
mod webos;
mod yandex;
mod yeelight;
mod zendure;

/// One zone or valve that waters, with the seconds that are left and the most minutes it can be told. Its maker says that
/// it `keeps` the duration.
pub fn sprinkler(key: impl Into<String>, name: impl Into<String>, on: Option<bool>, left: Option<f64>, most: f64) -> Thing {
    let mut t = Thing::new(key, name, "sprinkler");
    // Also while nobody has said yet whether it waters.
    t.can(Capability::bool("on").writable());
    t.can(Capability::number("remaining", "min"));
    t.says(Capability::bool("on").writable(), on);
    t.says(Capability::number("remaining", "min"), on.map(|on| if on { (left.unwrap_or(0.).max(0.) / 60.).ceil() } else { 0. }));
    t.says(Capability { step: Some(1.), setting: true, ..Capability::number("duration", "min").writable().range(1., most) }, 10);
    t
}
/// The seconds for which it is to water now.
pub fn lasting(d: &Device) -> u64 {
    d.state.get("duration").and_then(Value::as_f64).unwrap_or(10.).clamp(1., 1440.) as u64 * 60
}

/// The one connection of each link, where a device allows only a few: `listen` keeps it for as long as it runs, and the
/// others borrow it. Not for other settings than it was opened with: these are still to be tried.
pub struct Held<T>(Mutex<HashMap<String, Lent<T>>>);
type Lent<T> = (Link, Weak<tokio::sync::Mutex<T>>);

impl<T> Default for Held<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}
impl<T> Held<T> {
    pub fn keep(&self, link: &Link, one: T) -> Arc<tokio::sync::Mutex<T>> {
        let one = Arc::new(tokio::sync::Mutex::new(one));
        self.0.lock().unwrap().insert(link.id.clone(), (link.clone(), Arc::downgrade(&one)));
        one
    }
    pub fn borrow(&self, link: &Link) -> Option<Arc<tokio::sync::Mutex<T>>> {
        let all = self.0.lock().unwrap();
        all.get(&link.id).filter(|(of, _)| (&of.answers, &of.keys) == (&link.answers, &link.keys))?.1.upgrade()
    }
}

#[cfg(test)]
pub mod link_tests;
#[cfg(test)]
pub mod tests;
