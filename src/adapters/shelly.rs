//! Shelly Gen1 HTTP and Gen2+ RPC.
use super::{
    Adapter,
    mqtt::entities::{color, rgb, switched},
};
use crate::{
    hub::Hub,
    model::{Candidate, Capability, Device, Need},
};
use anyhow::{Context, Result, bail, ensure};
use async_trait::async_trait;
use mdns_sd::{ServiceDaemon, ServiceEvent};
use reqwest::{Client, StatusCode, Url, header};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::{Mutex, mpsc::Sender},
    task::AbortHandle,
    time::{Instant, sleep_until, timeout},
};

const ADDRESS: &str = "Enter the Shelly IP address or hostname.";
const CONNECT: &str = "Check the Shelly address and network connection.";
const AUTH: &str = "Check the Shelly password.";
const CHANGED: &str = "Another device answers at this address. Type the new one in the settings of this Shelly.";
const MANUAL: &str = "shelly:manual";

/// People copy addresses from the browser.
pub(super) fn typed(host: &str) -> &str {
    host.trim().strip_prefix("http://").unwrap_or(host.trim()).trim_end_matches('/')
}
pub(super) fn base(host: &str) -> Result<Url> {
    let host = typed(host);
    ensure!(host.len() <= 255 && !host.contains(['@', '/', '\\', '?', '#', '%']), "{ADDRESS}");
    let authority = host.parse::<axum::http::uri::Authority>().ok().context(ADDRESS)?;
    ensure!(!host.ends_with(':') && (!host.contains(':') || host.ends_with(']') || authority.port_u16().is_some()), "{ADDRESS}");
    let mut url = Url::parse("http://localhost/")?;
    url.set_host(Some(authority.host())).ok().context(ADDRESS)?;
    url.set_port(authority.port_u16()).ok().context(ADDRESS)?;
    Ok(url)
}

fn client() -> Result<Client> {
    crate::net::client()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(3))
        .connect_timeout(Duration::from_secs(2))
        .build()
        .ok()
        .context(CONNECT)
}

fn sha(s: String) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}
fn digest(challenge: &str, url: &Url, password: &str) -> Option<String> {
    let (scheme, fields) = challenge.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("digest") || fields.len() > 2048 {
        return None;
    }
    let mut params = HashMap::new();
    for field in fields.split(',') {
        let (key, value) = field.trim().split_once('=')?;
        let value = value.trim().trim_matches('"');
        if value.contains(['"', '\\']) || !value.is_ascii() {
            return None;
        }
        params.insert(key.trim().to_ascii_lowercase(), value);
    }
    if !params.get("algorithm")?.eq_ignore_ascii_case("SHA-256") || *params.get("qop")? != "auth" {
        return None;
    }
    let realm = params.get("realm")?;
    let nonce = params.get("nonce")?;
    let uri = url.query().map_or_else(|| url.path().to_owned(), |q| format!("{}?{q}", url.path()));
    let cnonce = rand::random::<u32>();
    let ha1 = sha(format!("admin:{realm}:{password}"));
    let ha2 = sha(format!("GET:{uri}"));
    let response = sha(format!("{ha1}:{nonce}:00000001:{cnonce}:auth:{ha2}"));
    Some(format!(
        r#"Digest username="admin", realm="{realm}", nonce="{nonce}", uri="{uri}", algorithm=SHA-256, qop=auth, nc=00000001, cnonce="{cnonce}", response="{response}""#
    ))
}

async fn get(http: &Client, url: Url, gen2: bool, password: &str) -> Result<Value> {
    let mut response = http.get(url.clone()).send().await.ok().context(CONNECT)?;
    if response.status() == StatusCode::UNAUTHORIZED {
        ensure!(!password.is_empty(), "{AUTH}");
        let mut req = http.get(url.clone());
        if gen2 {
            let challenge = response.headers().get(header::WWW_AUTHENTICATE).and_then(|v| v.to_str().ok()).context(AUTH)?;
            req = req.header(header::AUTHORIZATION, digest(challenge, &url, password).context(AUTH)?);
        } else {
            req = req.basic_auth("admin", Some(password))
        }
        response = req.send().await.ok().context(CONNECT)?;
    }
    ensure!(!matches!(response.status(), StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN), "{AUTH}");
    ensure!(response.status().is_success(), "{CONNECT}");
    let mut bytes = vec![];
    while let Some(chunk) = response.chunk().await.ok().context(CONNECT)? {
        ensure!(bytes.len() + chunk.len() <= 256 * 1024, "Check the Shelly response size.");
        bytes.extend_from_slice(&chunk);
    }
    let v: Value = serde_json::from_slice(&bytes).ok().context(CONNECT)?;
    // A shutter or a dimmer of the second generation that has done what it was told answers `null`.
    ensure!((v.is_object() || gen2 && v.is_null()) && v.get("error").is_none(), "Check the Shelly configuration and try again.");
    Ok(v)
}

fn identity(info: &Value) -> Result<String> {
    let id = info["mac"].as_str().or_else(|| info["id"].as_str()).context(CONNECT)?.replace(':', "").to_ascii_lowercase();
    ensure!(!id.is_empty() && id.len() <= 128 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'), "{CONNECT}");
    Ok(format!("shelly:{id}"))
}
async fn identify(http: &Client, host: &str) -> Result<Value> {
    let mut url = base(host)?;
    url.set_path("/shelly");
    let info = get(http, url, false, "").await?;
    identity(&info)?;
    Ok(info)
}

fn kind(model: &str, caps: &[Capability]) -> String {
    let m = model.to_lowercase();
    let has = |id: &str| caps.iter().any(|c| c.id == id);
    // Without calibration it has no position, but it moves.
    if has("position") || has("action") || m.contains("cover") {
        "cover"
    } else if has("brightness") || ["bulb", "dimmer", "rgb", "duo", "light", "shdm", "shblb"].iter().any(|w| m.contains(w)) {
        "light"
    } else if m.contains("plug") || m.contains("shplg") {
        "plug"
    } else if has("on") && !["shem", "spem-", "s3em-", "s4em-"].iter().any(|em| m.contains(em)) {
        // Many a meter with clamps has a relay of its own beside them.
        switched(&m)
    } else if has("power") || has("energy") || m.contains("em") || m.contains("pm") {
        "meter"
    } else {
        "switch"
    }
    .into()
}

fn candidate(host: &str, mdns: &str, info: Option<&Value>) -> Result<Candidate> {
    // One that was found is asked for it too: with a password it does not follow its address by itself, and the owner has to.
    let found = (!host.is_empty()).then(|| host.to_string());
    let needs = vec![
        Need { id: "host".into(), label: "IP address or hostname".into(), optional: found.is_some(), value: found, ..Default::default() },
        Need { id: "password".into(), label: "Shelly password".into(), secret: true, optional: true, ..Default::default() },
    ];
    let mut c = Candidate {
        key: MANUAL.into(),
        adapter: "shelly".into(),
        name: "Add Shelly by address".into(),
        model: None,
        kind: "other".into(),
        detail: None,
        capabilities: vec![],
        needs,
        device_id: None,
        config: json!({"host":host,"mdns":mdns}),
    };
    if let Some(info) = info {
        c.key = identity(info)?;
        c.model = info["model"].as_str().or_else(|| info["type"].as_str()).map(|m| m.chars().take(128).collect());
        c.name = info["name"].as_str().or_else(|| info["id"].as_str()).or(c.model.as_deref()).unwrap_or("Shelly").chars().take(128).collect();
        // Whoever looks for a switch must find every relay: only what its own names prove is said before it is asked what it can do.
        let own = format!("{} {}", info["id"].as_str().unwrap_or_default(), c.model.as_deref().unwrap_or_default()).to_lowercase();
        let sure = kind(&own, &[]);
        c.kind = if ["light", "plug"].contains(&sure.as_str()) || sure == "meter" && own.contains("em") { sure } else { "other".into() };
        c.detail = Some(host.into());
        c.config["gen2"] = json!(info["gen"].as_u64().unwrap_or(1) >= 2);
    }
    Ok(c)
}

#[derive(Default)]
struct Status {
    caps: Vec<Capability>,
    state: Map<String, Value>,
    controls: Map<String, Value>,
}
impl Status {
    fn add(&mut self, mut cap: Capability, index: u32, v: &Value, component: &str) {
        if v.is_null() || cap.kind == "bool" && !v.is_boolean() || cap.kind == "number" && !v.is_number() {
            return;
        }
        let mut n = index + 1;
        let base = cap.id.clone();
        let label = base.replace('_', " ");
        loop {
            if n > 1 {
                cap.id = format!("{base}_{n}")
            }
            if !self.caps.iter().any(|c| c.id == cap.id) {
                break;
            }
            n += 1;
        }
        if n > 1 {
            if let Some(c) = self.caps.iter_mut().find(|c| c.id == base) {
                c.name = Some(format!("{label} 1"))
            }
            cap.name = Some(format!("{label} {n}"));
        }
        if cap.writable {
            self.controls.insert(cap.id.clone(), json!({"component":component,"id":index,"field":base}));
        }
        if cap.kind != "action" {
            self.state.insert(cap.id.clone(), v.clone());
        }
        self.caps.push(cap);
    }
    fn meter(&mut self, index: u32, item: &Value, watts: &str, energy: &Value, returned: &Value, divisor: f64) {
        for (field, unit, key) in [("power", "W", watts), ("current", "A", "current"), ("voltage", "V", "voltage")] {
            self.add(Capability::number(field, unit), index, &item[key], "")
        }
        for (field, v) in [("energy", energy), ("energy_export", returned)] {
            if let Some(total) = v.as_f64() {
                self.add(Capability::number(field, "kWh"), index, &json!(total / divisor), "")
            }
        }
    }
    fn parse(status: &Value, gen2: bool) -> Result<Self> {
        let mut out = Self::default();
        let on = || Capability::bool("on").writable();
        let percent = |id: &str| Capability::number(id, "%").range(0., 100.).writable();
        if gen2 {
            for (key, v) in status.as_object().context(CONNECT)?.iter().take(512) {
                let Some((component, index)) = key.split_once(':') else { continue };
                let Ok(i) = index.parse::<u32>() else { continue };
                if i > 255 {
                    continue;
                }
                match component {
                    "switch" | "light" | "cover" | "pm1" => {
                        if matches!(component, "switch" | "light") {
                            out.add(on(), i, &v["output"], component)
                        }
                        if component == "light" {
                            out.add(percent("brightness"), i, &v["brightness"], component)
                        }
                        if component == "cover" {
                            // Without calibration it knows only its ends, and has no position.
                            let state = if v["state"] == "calibrating" { &json!("stopped") } else { &v["state"] };
                            for cap in super::driven(true) {
                                out.add(cap, i, state, component)
                            }
                            out.add(percent("position"), i, &v["current_pos"], component)
                        }
                        out.meter(i, v, "apower", &v["aenergy"]["total"], &v["ret_aenergy"]["total"], 1000.);
                    }
                    "em1" => out.meter(i, v, "act_power", &Value::Null, &Value::Null, 1000.),
                    "em1data" => out.meter(i, v, "", &v["total_act_energy"], &v["total_act_ret_energy"], 1000.),
                    "em" => {
                        out.add(Capability::number("power", "W"), i, &v["total_act_power"], "");
                        for (index, phase) in ["a", "b", "c"].iter().enumerate() {
                            for (id, key, unit) in [("voltage", "voltage", "V"), ("current", "current", "A"), ("phase_power", "act_power", "W")] {
                                out.add(Capability::number(id, unit), i * 3 + index as u32, &v[format!("{phase}_{key}")], "");
                            }
                        }
                    }
                    "emdata" => out.meter(i, v, "", &v["total_act"], &v["total_act_ret"], 1000.),
                    _ => {}
                }
            }
        } else {
            for component in ["relays", "rollers", "lights", "meters", "emeters"] {
                for (i, v) in status[component].as_array().into_iter().flatten().take(64).enumerate() {
                    let i = i as u32;
                    match component {
                        // Each of its two relays alone would let the motor of a shutter run the wrong way.
                        "relays" if status["rollers"].as_array().is_some_and(|all| !all.is_empty()) => {}
                        "relays" => out.add(on(), i, &v["ison"], "relay"),
                        "rollers" => {
                            // Without calibration it does not know where it is.
                            let at = v["current_pos"].as_f64().filter(|at| v["positioning"] != false && (0. ..=100.).contains(at));
                            let state = match (v["state"].as_str(), at) {
                                (Some("open"), _) => "opening",
                                (Some("close"), _) => "closing",
                                (_, Some(0.)) => "closed",
                                (_, Some(100.)) => "open",
                                _ => "stopped",
                            };
                            for cap in super::driven(true) {
                                out.add(cap, i, &json!(state), "roller")
                            }
                            out.add(percent("position"), i, &json!(at), "roller")
                        }
                        "lights" => {
                            let before = out.caps.len();
                            out.add(on(), i, &v["ison"], "light");
                            let level = if v["mode"] == "color" && v["gain"].is_number() { "gain" } else { "brightness" };
                            out.add(percent("brightness"), i, &v[level], "light");
                            let rgb = color("rgbw", &json!([v["red"], v["green"], v["blue"], v["white"]]));
                            let min = if rgb.is_some() { 3000. } else { 2700. };
                            out.add(Capability::number("color_temp", "K").range(min, 6500.).writable(), i, &v["temp"], "light");
                            if let Some(rgb) = rgb {
                                let cap = Capability { kind: "text".into(), ..Capability::number("color", "").writable() };
                                out.add(cap, i, &rgb, "light");
                            }
                            // It goes on telling the colour it had before it shone white, and the other way round.
                            let past = [("white", "color"), ("color", "color_temp")].into_iter().find(|(mode, _)| v["mode"] == *mode);
                            for c in out.caps[before..].iter().filter(|c| past.is_some_and(|(_, id)| crate::recorder::channel(&c.id).0 == id)) {
                                out.state.insert(c.id.clone(), Value::Null);
                            }
                        }
                        // Zeros that mean nothing: the next real total would count its whole life again.
                        _ if v["is_valid"] == false => {}
                        // Gen1 EM/3EM persist Wh. Ordinary Gen1 meters count watt-minutes.
                        "emeters" => out.meter(i, v, "power", &v["total"], &v["total_returned"], 1000.),
                        _ => out.meter(i, v, "power", &v["total"], &Value::Null, 60000.),
                    }
                }
            }
        }
        ensure!(!out.caps.is_empty(), "Check that this Shelly has a supported output or meter.");
        Ok(out)
    }
}

fn control_url(config: &Value, cap: &str, v: &Value) -> Result<Url> {
    let mut url = base(config["host"].as_str().context(ADDRESS)?)?;
    let route = &config["controls"][cap];
    let id = route["id"].as_u64().context(CONNECT)?.to_string();
    let component = route["component"].as_str().context(CONNECT)?;
    let field = route["field"].as_str().context(CONNECT)?;
    let whole = || v.as_f64().map(|n| n.round() as u32).context(CONNECT);
    if config["gen2"] == true {
        url.set_path(match component {
            "switch" => "/rpc/Switch.Set",
            "light" => "/rpc/Light.Set",
            "cover" if field == "action" => match v.as_str() {
                Some("open") => "/rpc/Cover.Open",
                Some("close") => "/rpc/Cover.Close",
                _ => "/rpc/Cover.Stop",
            },
            "cover" => "/rpc/Cover.GoToPosition",
            _ => bail!(CONNECT),
        });
        let mut query = url.query_pairs_mut();
        query.append_pair("id", &id);
        match field {
            "action" => &mut query,
            "on" => query.append_pair("on", if v == true { "true" } else { "false" }),
            "position" => query.append_pair("pos", &whole()?.to_string()),
            // By itself a level does not switch the lamp on, nor does 0 switch it off.
            "brightness" => match whole()? {
                0 => query.append_pair("on", "false"),
                n => query.append_pair("on", "true").append_pair("brightness", &n.to_string()),
            },
            _ => bail!(CONNECT),
        };
    } else {
        url.path_segments_mut().ok().context(ADDRESS)?.push(component).push(&id);
        let mut query = url.query_pairs_mut();
        match field {
            "on" => query.append_pair("turn", if v == true { "on" } else { "off" }),
            "action" => query.append_pair("go", v.as_str().filter(|go| ["open", "close"].contains(go)).unwrap_or("stop")),
            "position" => query.append_pair("go", "to_pos").append_pair("roller_pos", &whole()?.to_string()),
            "brightness" | "color_temp" => {
                let rgb =
                    config["controls"].as_object().is_some_and(|routes| routes.values().any(|r| r["field"] == "color" && r["id"] == route["id"]));
                let n = whole()?.to_string();
                if field == "brightness" && n == "0" {
                    query.append_pair("turn", "off");
                    drop(query);
                    return Ok(url);
                }
                query.append_pair("turn", "on");
                if field == "color_temp" {
                    if rgb {
                        query.append_pair("mode", "white");
                    }
                    query.append_pair("temp", &n)
                } else {
                    if rgb {
                        query.append_pair("gain", &n);
                    }
                    query.append_pair("brightness", &n)
                }
            }
            "color" => {
                let [r, g, b] = rgb(v).context("Use a color such as #ff8000.")?;
                query
                    .append_pair("turn", "on")
                    .append_pair("mode", "color")
                    .append_pair("red", &r.to_string())
                    .append_pair("green", &g.to_string())
                    .append_pair("blue", &b.to_string())
                    .append_pair("white", "0")
            }
            _ => bail!(CONNECT),
        };
    }
    Ok(url)
}

async fn read(http: &Client, config: &Value) -> Result<Status> {
    let gen2 = config["gen2"] == true;
    let mut url = base(config["host"].as_str().context(ADDRESS)?)?;
    url.set_path(if gen2 { "/rpc/Shelly.GetStatus" } else { "/status" });
    Status::parse(&get(http, url, gen2, config["password"].as_str().unwrap_or_default()).await?, gen2)
}

async fn verify(http: &Client, d: &Device) -> Result<()> {
    let info = identify(http, d.config["host"].as_str().context(ADDRESS)?).await?;
    ensure!(identity(&info)? == d.key, "{CHANGED}");
    Ok(())
}

type Addresses = HashMap<String, String>;
#[derive(Default)]
pub struct Shelly {
    tasks: Mutex<HashMap<String, AbortHandle>>,
    addresses: tokio::sync::watch::Sender<Addresses>,
}

pub struct Browser(pub ServiceDaemon);
impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.0.shutdown();
    }
}

impl Shelly {
    async fn browse(&self) -> Result<()> {
        let browser = Browser(ServiceDaemon::new()?);
        let plus = browser.0.browse("_shelly._tcp.local.")?;
        let legacy = browser.0.browse("_http._tcp.local.")?;
        loop {
            let (event, gen1) = tokio::select! {
                e=plus.recv_async()=>(e?,false),
                e=legacy.recv_async()=>(e?,true),
            };
            match event {
                ServiceEvent::ServiceResolved(info) => {
                    let name = info.get_fullname().to_ascii_lowercase();
                    if gen1 && !name.starts_with("shelly") {
                        continue;
                    }
                    let Some(ip) = info
                        .get_addresses()
                        .iter()
                        .map(|ip| ip.to_ip_addr())
                        .filter(|ip| !ip.is_loopback() && !ip.is_multicast() && !ip.is_unspecified())
                        .min()
                    else {
                        continue;
                    };
                    let host = std::net::SocketAddr::new(ip, info.get_port()).to_string();
                    self.addresses.send_if_modified(|map| {
                        if map.get(&name) == Some(&host) || map.len() >= 512 && !map.contains_key(&name) {
                            return false;
                        }
                        map.insert(name, host);
                        true
                    });
                }
                ServiceEvent::ServiceRemoved(_, name) => {
                    self.addresses.send_if_modified(|map| map.remove(&name.to_ascii_lowercase()).is_some());
                }
                _ => {}
            }
        }
    }
}

async fn poll(hub: &Hub, http: &Client, d: &Device, addresses: &Addresses) -> Result<()> {
    let mut config = d.config.clone();
    if verify(http, d).await.is_err() {
        let name = config["mdns"].as_str().unwrap_or_default();
        let mac = d.key.strip_prefix("shelly:").context(CONNECT)?;
        let suffix = mac.get(mac.len().saturating_sub(6)..).unwrap_or(mac);
        let (name, host) = addresses
            .iter()
            .find(|(k, _)| *k == name || name.is_empty() && k.split('.').next().is_some_and(|id| id.ends_with(mac) || id.ends_with(suffix)))
            .context(CONNECT)?;
        ensure!(config["host"] != *host && identity(&identify(http, host).await?)? == d.key, "{CHANGED}");
        // Anybody can answer with the name and number of a device. First-generation ones take the password in the clear, and what the
        // others get is enough to guess it at home: never to an address nobody has confirmed. What opens a way in or raises an alarm
        // waits for the owner too.
        ensure!(config["password"].as_str().is_none_or(str::is_empty), "{CHANGED}");
        ensure!(!super::makers::watches_over(d), "{CHANGED}");
        config["mdns"] = json!(name);
        config["host"] = json!(host);
    }
    let mut status = read(http, &config).await?;
    // A shutter that is calibrated after it was added knows its position from then on, until it has to be calibrated again.
    let new: Vec<_> = status.caps.iter().filter(|c| d.capabilities.iter().all(|old| old.id != c.id)).cloned().collect();
    let mut old = d.capabilities.clone();
    let mut another = false;
    if let Some(controls) = config["controls"].as_object_mut() {
        // Two relays that became one shutter, or the other way round: either of them alone would run its motor.
        let part = |r: &Value| r["component"].clone();
        if status.controls.values().any(|now| controls.values().all(|was| part(was) != part(now))) {
            // A shutter says in words what it does, and relays do not.
            old.retain(|c| status.controls.contains_key(&c.id) || !c.writable && status.caps.iter().any(|now| now.id == c.id));
            controls.clear();
            another = true;
        }
        controls.extend(status.controls)
    }
    let caps = [old, new].concat();
    // It was added without calibration, or used for something else, and a meter would stand for the whole home.
    let now = kind("", &caps);
    if ["meter", "switch"].contains(&d.kind.as_str()) && now == "cover" || another && d.kind == "cover" && now != "cover" {
        hub.edit(&d.id, |d| d.kind = now)?;
    }
    if d.config != config || caps.len() != d.capabilities.len() {
        hub.redefine(&d.id, (another || caps.len() != d.capabilities.len()).then_some(caps), Some(config))?
    }
    for c in d.capabilities.iter().filter(|c| c.kind != "action") {
        status.state.entry(c.id.clone()).or_insert(Value::Null);
    }
    hub.report(&d.id, status.state);
    Ok(())
}

#[async_trait]
impl Adapter for Shelly {
    fn id(&self) -> &str {
        "shelly"
    }
    fn transport(&self) -> &str {
        "network"
    }

    async fn run(self: Arc<Self>, _: Arc<Hub>) {
        loop {
            let _ = self.browse().await;
            tokio::time::sleep(Duration::from_secs(30)).await
        }
    }
    async fn discover(&self, _: &Arc<Hub>, kind: Option<&str>, found: Sender<Candidate>) -> Result<()> {
        if kind.is_some_and(|k| !matches!(k, "switch" | "plug" | "meter" | "light" | "cover" | "valve" | "other")) {
            return Ok(());
        }
        let mut manual = candidate("", "", None)?;
        if let Some(k) = kind {
            manual.kind = k.into()
        }
        found.send(manual).await?;
        let mut addresses = self.addresses.subscribe();
        let http = client()?;
        let mut seen = HashSet::new();
        let mut jobs = tokio::task::JoinSet::new();
        let deadline = Instant::now() + Duration::from_secs(6);
        loop {
            let list = addresses.borrow_and_update().clone();
            for (name, host) in list {
                if jobs.len() >= 8 || seen.len() >= 128 {
                    break;
                }
                if !seen.insert(host.clone()) {
                    continue;
                }
                let http = http.clone();
                jobs.spawn(async move {
                    let info = identify(&http, &host).await.ok()?;
                    candidate(&host, &name, Some(&info)).ok()
                });
            }
            tokio::select! {
                _=sleep_until(deadline)=>break,
                _=addresses.changed()=>{},
                Some(result)=jobs.join_next(),if !jobs.is_empty()=>{
                    if let Ok(Some(c))=result{found.send(c).await?}
                }
            }
        }
        Ok(())
    }
    async fn pair(&self, _: &Arc<Hub>, c: Candidate, answers: Map<String, Value>) -> Result<Candidate> {
        let host = answers.get("host").and_then(Value::as_str).map(str::trim).filter(|h| !h.is_empty());
        let host = host.or(c.config["host"].as_str().filter(|_| c.key != MANUAL)).context(ADDRESS)?;
        let http = client()?;
        let info = identify(&http, host).await?;
        ensure!(c.key == MANUAL || c.key == identity(&info)?, "{CHANGED}");
        let mut paired = candidate(host, c.config["mdns"].as_str().unwrap_or_default(), Some(&info))?;
        let password = answers.get("password").and_then(Value::as_str).unwrap_or_default();
        ensure!(password.len() <= 1024, "{AUTH}");
        paired.config["password"] = json!(password);
        let status = read(&http, &paired.config).await?;
        paired.capabilities = status.caps;
        paired.config["controls"] = Value::Object(status.controls);
        paired.kind = kind(&format!("{} {}", paired.name, paired.model.as_deref().unwrap_or_default()), &paired.capabilities);
        paired.needs.clear();
        Ok(paired)
    }
    async fn attach(&self, hub: &Arc<Hub>, d: &Device) -> Result<()> {
        let http = client()?;
        let hub = hub.clone();
        let id = d.id.clone();
        let addresses = self.addresses.subscribe();
        let task = tokio::spawn(async move {
            let mut misses = 0u32;
            while let Some(d) = hub.device(&id) {
                let next = Instant::now() + Duration::from_millis(rand::random_range(4750..=5250));
                let list = addresses.borrow().clone();
                if matches!(timeout(Duration::from_millis(4600), poll(&hub, &http, &d, &list)).await, Ok(Ok(()))) {
                    misses = 0
                } else {
                    misses = misses.saturating_add(1);
                    if misses >= 3 {
                        hub.set_online(&id, false)
                    }
                }
                sleep_until(next).await
            }
        });
        if let Some(old) = self.tasks.lock().await.insert(d.id.clone(), task.abort_handle()) {
            old.abort()
        }
        Ok(())
    }
    async fn detach(&self, _: &Arc<Hub>, d: &Device) {
        if let Some(task) = self.tasks.lock().await.remove(&d.id) {
            task.abort()
        }
    }
    async fn command(&self, hub: &Arc<Hub>, d: &Device, cap: &str, v: &Value) -> Result<()> {
        let http = client()?;
        verify(&http, d).await?;
        let url = control_url(&d.config, cap, v)?;
        get(&http, url, d.config["gen2"] == true, d.config["password"].as_str().unwrap_or_default()).await?;
        if let Ok(status) = read(&http, &d.config).await {
            hub.report(&d.id, status.state)
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
