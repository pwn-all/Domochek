//! Loxone Miniserver over its WebSocket: "Communicating with the Miniserver" and "Structure File", version 16.0,
//! https://www.loxone.com/enen/kb/api/. The type name `IRoomControllerV2`, which the document only calls "Intelligent Room
//! Controller v2", comes from https://github.com/JoDehli/PyLoxone (Apache-2.0); that a token is hashed like the password, and
//! the codes of the two-step verification, from its library https://github.com/JoDehli/pyloxone-api.
use super::*;
use crate::adapters::{
    driven,
    mqtt::entities::{color, color_command, num, rgb},
};
use futures_util::{SinkExt, StreamExt};
use sha1::Sha1;
use tokio_tungstenite::tungstenite::{ClientRequestBuilder, Message};

pub struct Loxone;

const WRONG: &str = "The Miniserver does not know this user name and password.";
const BLOCKED: &str = "The Miniserver blocks sign-ins for a while after too many wrong passwords. Try again later.";
const TWO_STEPS: &str = "This Loxone user has two-step verification. Create a user without it for the hub.";
const FORBIDDEN: &str = "This Loxone user may not do that. Give the user the right to it in Loxone Config.";
/// The Miniserver counts seconds from 2009.
const EPOCH: i64 = 1_230_768_000;

type States = HashMap<String, Value>;

fn hashed(sha256: bool, text: &str) -> String {
    if sha256 { hex::encode_upper(Sha256::digest(text)) } else { hex::encode_upper(Sha1::digest(text)) }
}
/// HMAC (RFC 2104) with the hash that this user's password was stored with.
fn signed(sha256: bool, key: &str, text: &str) -> Result<String> {
    let key = hex::decode(key).ok().filter(|k| k.len() <= 64).context(SILENT)?;
    if sha256 {
        return Ok(hex::encode(hmac_sha256(&key, text.as_bytes())));
    }
    let mut block = [0; 64];
    block[..key.len()].copy_from_slice(&key);
    let inner = Sha1::new().chain_update(block.map(|b| b ^ 0x36)).chain_update(text).finalize();
    Ok(hex::encode(Sha1::new().chain_update(block.map(|b| b ^ 0x5c)).chain_update(inner).finalize()))
}
fn escaped(text: &str) -> String {
    let one = |b: u8| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") };
    text.bytes().map(one).collect()
}

/// What an answer brings, if it is a good one.
fn answered(said: &Value) -> Result<Value> {
    let of = |name: &str| said["LL"].as_object().and_then(|o| o.iter().find(|(k, _)| k.eq_ignore_ascii_case(name))).map(|(_, v)| v.clone());
    let code = of("code").as_ref().and_then(num).context(SILENT)?;
    match code as i64 {
        200 => {
            let value = of("value").unwrap_or_default();
            // Some firmware wraps an object in text.
            Ok(value.as_str().filter(|s| s.starts_with('{')).and_then(|s| serde_json::from_str(s).ok()).unwrap_or(value))
        }
        401 => bail!(SIGN_IN),
        403 => bail!(FORBIDDEN),
        460..=468 => bail!(TWO_STEPS),
        code => bail!("The answer was an error: {code}"),
    }
}

struct Talk {
    ws: Socket,
    /// What the last header announced.
    kind: u8,
}

impl Talk {
    async fn open(link: &Link) -> Result<Self> {
        let url = if link.keys.get("tls") == Some(&json!(true)) { format!("wss://{}", link.at(443)?) } else { format!("ws://{}", link.at(80)?) };
        let url = format!("{url}/ws/rfc6455").parse().ok().context(ADDRESS)?;
        Ok(Self { ws: home_socket(ClientRequestBuilder::new(url).with_sub_protocol("remotecontrol")).await?, kind: 0 })
    }
    /// A connection on which the hub has shown its token.
    async fn enter(link: &Link) -> Result<Self> {
        let mut talk = Self::open(link).await?;
        let shown = talk.shown(link).await?;
        talk.ask(&format!("authwithtoken/{shown}/{}", escaped(link.get("user")))).await?;
        Ok(talk)
    }
    /// The token as it may travel: as it is where the line is encrypted, hashed where it is not.
    async fn shown(&mut self, link: &Link) -> Result<String> {
        if link.keys.get("tls") == Some(&json!(true)) {
            return Ok(link.get("token").into());
        }
        let key = self.ask("jdev/sys/getkey").await?;
        signed(link.get("hash") == "SHA256", key.as_str().context(SILENT)?, link.get("token"))
    }

    async fn send(&mut self, command: &str) -> Result<()> {
        self.ws.send(Message::Text(command.into())).await.ok().context(SILENT)
    }
    /// The next message and what it is: 0 text, 1 a file, 2 numbers, 3 texts, 6 a sign of life.
    async fn next(&mut self) -> Result<(u8, Vec<u8>)> {
        loop {
            match self.ws.next().await.context(SILENT)?.ok().context(SILENT)? {
                Message::Text(t) => return Ok((0, t.as_bytes().to_vec())),
                // Eight bytes announce what comes next, twice if the first time was a guess. No table is that short.
                Message::Binary(b) if b.len() == 8 && b[0] == 3 => match b[1] {
                    5 => bail!(SILENT),
                    6 => return Ok((6, vec![])),
                    kind => self.kind = kind,
                },
                Message::Binary(b) => return Ok((self.kind, b.to_vec())),
                Message::Close(Some(why)) if u16::from(why.code) == 4003 => bail!(BLOCKED),
                Message::Close(_) => bail!(SILENT),
                _ => {}
            }
        }
    }
    async fn hear(&mut self) -> Result<Value> {
        let text = async {
            loop {
                if let (0 | 1, body) = self.next().await? {
                    return serde_json::from_slice(&body).ok().context(SILENT);
                }
            }
        };
        timeout(Duration::from_secs(15), text).await.ok().context(SILENT)?
    }
    async fn ask(&mut self, command: &str) -> Result<Value> {
        self.send(command).await?;
        answered(&self.hear().await?)
    }
    /// Everything there is, and from now on every change.
    async fn follow(&mut self) -> Result<Value> {
        self.send("data/LoxAPP3.json").await?;
        let app = self.hear().await?;
        ensure!(app["controls"].is_object(), "The Miniserver shows this user nothing. Give the user rights in Loxone Config.");
        self.send("jdev/sps/enablebinstatusupdate").await?;
        Ok(app)
    }
    /// All values come at once after that, numbers and texts apart; a second of silence is their end.
    async fn first(&mut self) -> States {
        let mut states = States::new();
        let _ = timeout(Duration::from_secs(6), async {
            while let Ok(Ok((kind, table))) = timeout(Duration::from_secs(1), self.next()).await {
                learn(&mut states, kind, &table);
            }
        })
        .await;
        states
    }
}

/// Puts a table of numbers or texts into what is known.
fn learn(states: &mut States, kind: u8, table: &[u8]) {
    let uuid = |b: &[u8]| {
        let half = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
        format!("{:08x}-{:04x}-{:04x}-{}", u32::from_le_bytes([b[0], b[1], b[2], b[3]]), half(4), half(6), hex::encode(&b[8..16]))
    };
    // The largest houses have some thousand of them.
    let mut keep = |id: String, v: Value| {
        if states.len() < 50_000 || states.contains_key(&id) {
            states.insert(id, v);
        }
    };
    let mut rest = table;
    while kind == 2 && rest.len() >= 24 {
        keep(uuid(rest), json!(f64::from_le_bytes(rest[16..24].try_into().unwrap())));
        rest = &rest[24..];
    }
    while kind == 3 && rest.len() >= 36 {
        let len = u32::from_le_bytes(rest[32..36].try_into().unwrap()) as usize;
        let Some(text) = len.checked_add(36).and_then(|end| rest.get(36..end)) else { break };
        if len <= 4096 {
            keep(uuid(rest), json!(String::from_utf8_lossy(text)));
        }
        rest = rest.get(36 + len.next_multiple_of(4)..).unwrap_or_default();
    }
}

/// What a number is, by the unit in the owner's format such as "%.1f°C". `id` and `name` are for units that say too little.
fn quantity(format: &Value, v: Option<f64>, id: &str, name: &str) -> (Capability, Value) {
    let after = format.as_str().unwrap_or_default().split_once('%').map_or("", |(_, f)| f);
    let unit = after.split_once(|c: char| c.is_ascii_alphabetic()).map_or("", |(_, unit)| unit).trim().replace("%%", "%");
    let (cap, unit, by) = match unit.as_str() {
        "°C" => ("temperature", "°C", 1.),
        "°F" => return (Capability::number("temperature", "°C"), json!(v.and_then(|v| celsius(&json!(v), "F")))),
        "W" => ("power", "W", 1.),
        "kW" => ("power", "W", 1000.),
        "Wh" => ("energy", "kWh", 0.001),
        "kWh" => ("energy", "kWh", 1.),
        "MWh" => ("energy", "kWh", 1000.),
        "lx" | "Lx" | "lux" => ("illuminance", "lx", 1.),
        "ppm" => ("co2", "ppm", 1.),
        "V" => ("voltage", "V", 1.),
        "A" => ("current", "A", 1.),
        _ => return (Capability { name: Some(name.into()), ..Capability::number(id, &unit) }, json!(v)),
    };
    (Capability::number(cap, unit), json!(v.map(|v| v * by)))
}

/// "hsv(120,50,80)" and "temp(80,2700)", which was "lumitech" once: the word and its numbers.
fn shade(text: &str) -> Option<(&str, Vec<f64>)> {
    let (word, rest) = text.split_once('(')?;
    let numbers: Vec<f64> = rest.trim_end_matches(')').split(',').filter_map(|n| n.trim().parse().ok()).collect();
    (numbers.len() == if word == "hsv" { 3 } else { 2 }).then_some((word, numbers))
}

fn control(c: &Value, app: &Value, states: &States, room: &str, light: bool, out: &mut Vec<Thing>) {
    let Some(uuid) = c["uuidAction"].as_str().filter(|u| u.split('/').all(plain)) else { return };
    // Only to be shown inside another one.
    let limits = c["restrictions"].as_i64().unwrap_or(0);
    if limits & 1 != 0 {
        return;
    }
    let room = app["rooms"][c["room"].as_str().unwrap_or_default()]["name"].as_str().unwrap_or(room);
    let own = c["name"].as_str().unwrap_or("Loxone");
    let name = if own.to_lowercase().contains(&room.to_lowercase()) { own.to_string() } else { format!("{room} {own}") };
    let light = light || app["cats"][c["cat"].as_str().unwrap_or_default()]["type"] == "lights";
    let state = |name: &str| c["states"][name].as_str().and_then(|uuid| states.get(uuid)).unwrap_or(&Value::Null);
    let n = |name: &str| num(state(name));
    let yes = |name: &str| json!(n(name).map(|v| v != 0.));
    let up = |name: &str, open: bool| json!(n(name).map(|p| (if open { p } else { 1. - p } * 100.).round().clamp(0., 100.)));
    let fahrenheit = app["msInfo"]["tempUnit"] == 1;
    let warm = |name: &str| json!(n(name).filter(|t| *t > -100.).and_then(|t| celsius(&json!(t), if fahrenheit { "F" } else { "C" })));
    let (details, on) = (&c["details"], Capability::bool("on").writable());
    let word = c["type"].as_str().unwrap_or_default();

    let mut t = Thing::new(format!("loxone:{uuid}"), name, "other");
    t.model = Some(word.to_string());
    let percent = |id: &str| Capability::number(id, "%").writable().range(0., 100.);
    let target = || Capability { step: Some(0.5), ..Capability::number("target_temperature", "°C") };
    let run = |up: bool, down: bool, position: &Value| match (up, down, position.as_f64()) {
        (true, ..) => json!("opening"),
        (_, true, _) => json!("closing"),
        (.., p) => json!(p.map(|p| if p > 0. { "open" } else { "closed" })),
    };
    match word {
        "LightController" | "LightControllerV2" => {
            for sub in c["subControls"].as_object().into_iter().flat_map(|s| s.values()).take(100) {
                control(sub, app, states, room, true, out);
            }
        }
        "Switch" => {
            t.kind = if light { "light" } else { "switch" }.into();
            t.can(on.clone());
            t.says(on, yes("active"));
        }
        "TimedSwitch" => {
            t.kind = if light || details["isStairwayLs"] == true { "light" } else { "switch" }.into();
            t.can(on.clone());
            t.says(on, yes("deactivationDelay"));
        }
        "Dimmer" => {
            t.kind = "light".into();
            let (min, max) = n("min").zip(n("max")).filter(|(a, b)| a < b).unwrap_or((0., 100.));
            t.can(on.clone());
            t.says(on, yes("position"));
            t.can(percent("brightness"));
            t.says(percent("brightness"), super::percent(&json!(n("position")), &json!([min, max])));
            t.config.insert("range".into(), json!([min, max]));
        }
        "ColorPickerV2" | "ColorPicker" => {
            t.kind = "light".into();
            let picker = details["pickerType"].as_str().unwrap_or_default();
            let paint = Capability { kind: "text".into(), ..Capability::number("color", "").writable() };
            let ends = |name: &str, or: f64| num(&details[name]).filter(|k| (1000. ..=20_000.).contains(k)).unwrap_or(or);
            let white = Capability::number("color_temp", "K").writable().range(ends("minKelvin", 2700.), ends("maxKelvin", 6500.));
            t.can(on.clone());
            t.can(percent("brightness"));
            if picker != "TunableWhite" {
                t.can(paint.clone());
            }
            if word == "ColorPickerV2" || picker == "Lumitech" {
                t.can(white.clone());
            }
            match state("color").as_str().and_then(shade) {
                Some(("hsv", v)) => {
                    t.says(paint, json!(color("hs", &json!([v[0], v[1]]))));
                    t.says(on, v[2] > 0.);
                    t.says(percent("brightness"), v[2].clamp(0., 100.));
                }
                Some((_, v)) => {
                    // White has a warmth and no colour, and the next order about brightness keeps it.
                    if picker != "TunableWhite" {
                        t.knows(paint, Value::Null);
                    }
                    t.says(white, v[1]);
                    t.says(on, v[0] > 0.);
                    t.says(percent("brightness"), v[0].clamp(0., 100.));
                }
                None => {}
            }
        }
        "Jalousie" => {
            t.kind = "cover".into();
            let [status, action] = driven(true);
            let position = up("position", false);
            t.can(percent("position"));
            t.can(action);
            t.says(status, run(yes("up") == true, yes("down") == true, &position));
            t.says(percent("position"), position);
        }
        "Gate" | "Window" => {
            let gate = word == "Gate";
            t.kind = if gate { "gate" } else { "cover" }.into();
            let [status, action] = driven(true);
            let (position, moves) = (up("position", true), n(if gate { "active" } else { "direction" }).unwrap_or(0.));
            t.can(action);
            t.says(status, run(moves > 0., moves < 0., &position));
            let cap = if gate { Capability::number("position", "%") } else { percent("position") };
            t.can(cap.clone());
            t.says(cap, position);
        }
        "IRoomControllerV2" | "IRoomController" => {
            t.kind = "thermostat".into();
            t.says(Capability::number("temperature", "°C"), warm("tempActual"));
            if word == "IRoomController" {
                // The document names its commands but not how their two values are written.
                t.says(target(), warm("tempTarget"));
            } else {
                t.can(target().writable().range(5., 35.));
                t.says(target().writable().range(5., 35.), warm("tempTarget"));
                t.says(Capability::number("humidity", "%"), json!(n("humidityActual").filter(|h| *h > 0.)));
                t.says(Capability::number("co2", "ppm"), json!(n("co2").filter(|c| *c > 0.)));
                // What the room can do decides which words make sense: bit 0 heating, bit 1 cooling.
                let can = details["possibleCapabilities"].as_i64().unwrap_or(1) & 3;
                let by_hand: &[&str] = match can {
                    2 => &["cool"],
                    3 => &["heat_cool", "heat", "cool"],
                    _ => &["heat"],
                };
                let mode = match n("operatingMode").map(|m| m as i64) {
                    Some(-1) => json!("off"),
                    Some(0..=2) => json!("auto"),
                    Some(m @ 3..=5) => json!(by_hand[if can == 3 { m as usize - 3 } else { 0 }]),
                    _ => Value::Null,
                };
                t.says(Capability::list("mode", "enum", &[&["auto"], by_hand, &["off"]].concat()).writable(), mode);
                // Heating and cooling, only heating, only cooling; the same three by hand come after them.
                t.config.insert("auto".into(), json!([1, 1, 2, 0][can as usize]));
                t.config.insert("fahrenheit".into(), json!(fahrenheit));
            }
        }
        "ACControl" => {
            t.kind = "ac".into();
            t.can(on.clone());
            t.says(on, yes("status"));
            t.says(Capability::number("temperature", "°C"), warm("temperature"));
            let (min, max) = warm("minTemp").as_f64().zip(warm("maxTemp").as_f64()).filter(|(a, b)| a < b).unwrap_or((16., 30.));
            t.says(target().writable().range(min, max), warm("targetTemperature"));
            t.config.insert("fahrenheit".into(), json!(fahrenheit));
        }
        "InfoOnlyAnalog" => {
            let (cap, v) = quantity(&details["format"], n("value"), "value", "Value");
            t.kind = match cap.id.as_str() {
                "temperature" | "illuminance" | "co2" => "climate_sensor",
                "power" | "energy" => "meter",
                _ => "other",
            }
            .into();
            t.can(cap.clone());
            t.says(cap, v);
        }
        "InfoOnlyDigital" => {
            t.can(Capability::bool("on"));
            t.says(Capability::bool("on"), yes("active"));
        }
        "Meter" | "Wallbox2" => {
            t.kind = if word == "Meter" { "meter" } else { "ev_charger" }.into();
            let (now, v) = quantity(&details["actualFormat"], n("actual"), "actual", "Now");
            t.can(now.clone());
            t.says(now, v);
            let (sum, v) = quantity(&details["totalFormat"], n("total"), "total", "Total");
            if sum.id == "energy" {
                let (cap, back) = quantity(details.get("totalFormatNeg").unwrap_or(&details["totalFormat"]), n("totalNeg"), "", "");
                if cap.id == "energy" {
                    t.says(Capability::number("energy_export", "kWh"), back);
                }
            }
            t.can(sum.clone());
            t.says(sum, v);
            if word == "Wallbox2" {
                t.can(on.clone());
                t.says(on, yes("enabled"));
                let status = match (yes("active") == true, n("connected")) {
                    (true, _) => json!("charging"),
                    (_, Some(c)) => json!(if c != 0. { "ready" } else { "idle" }),
                    _ => Value::Null,
                };
                t.says(Capability::list("status", "enum", &["idle", "ready", "charging"]), status);
            }
        }
        "PresenceDetector" => {
            t.kind = "motion".into();
            t.can(Capability::bool("occupancy"));
            t.says(Capability::bool("occupancy"), yes("active"));
        }
        "SmokeAlarm" => {
            // Bits: 1 smoke, 2 water, 4 heat. Heat in a fire alarm means fire.
            let (all, now) = (details["availableAlarms"].as_i64().unwrap_or(0), n("alarmCause").unwrap_or(0.) as i64);
            let alarm = n("level").map(|l| l > 0.);
            for (id, bits) in [("leak", 2), ("smoke", 5)].into_iter().filter(|(_, bits)| all & bits != 0) {
                t.kind = id.into();
                t.can(Capability::bool(id));
                t.says(Capability::bool(id), json!(alarm.map(|a| a && now & bits != 0)));
            }
        }
        "WindowMonitor" => {
            let now: Vec<Option<u32>> = state("windowStates").as_str().unwrap_or_default().split(',').map(|s| s.trim().parse().ok()).collect();
            for (i, w) in details["windows"].as_array().into_iter().flatten().take(200).enumerate() {
                let Some(id) = w["uuid"].as_str() else { continue };
                let room = app["rooms"][w["room"].as_str().unwrap_or_default()]["name"].as_str().unwrap_or(room);
                let place = [Some(room), w["installPlace"].as_str(), w["name"].as_str()].into_iter().flatten().filter(|s| !s.is_empty());
                let mut t = Thing::new(format!("loxone:{id}"), place.collect::<Vec<_>>().join(" "), "contact");
                // Bits: 1 closed, 2 tilted, 4 open, 8 locked, 16 unlocked; nothing when the sensor is silent.
                let bits = now.get(i).copied().flatten().unwrap_or(0);
                t.can(Capability::bool("contact"));
                t.knows(Capability::bool("contact"), json!((bits & 7 != 0).then_some(bits & 6 != 0)));
                t.says(Capability::bool("lock"), json!((bits & 24 != 0).then_some(bits & 8 != 0)));
                out.push(t);
            }
        }
        "Irrigation" => {
            t.kind = "sprinkler".into();
            t.can(on.clone());
            t.says(on, json!(n("currentZone").map(|z| z >= 0.)));
        }
        "Pushbutton" => t.can(Capability::list("action", "action", &["press"]).writable()),
        _ => {}
    }
    // Bit 1: this user may only look. A secured one asks for a password of its own that the hub does not have.
    if c["isSecured"] == true || limits & 2 != 0 {
        t.caps.retain(|c| c.kind != "action");
        t.caps.iter_mut().for_each(|c| c.writable = false);
    }
    if !t.caps.is_empty() {
        t.config.extend([("uuid".into(), json!(uuid)), ("type".into(), json!(word))]);
        out.push(t);
    }
}

fn things(app: &Value, states: &States) -> Vec<Thing> {
    let mut out = vec![];
    for c in app["controls"].as_object().into_iter().flat_map(|c| c.values()).take(3000) {
        control(c, app, states, "", false, &mut out);
    }
    out.iter_mut().for_each(|t| t.name = t.name.trim().to_string());
    out
}

/// The commands for one control, in this order.
fn orders(d: &Device, cap: &str, value: &Value) -> Result<Vec<String>> {
    let kind = d.config["type"].as_str().unwrap_or_default();
    let number = || value.as_f64().context("a number is needed");
    let degrees = || Ok::<_, anyhow::Error>(if d.config["fahrenheit"] == true { number()? * 1.8 + 32. } else { number()? });
    let one = |s: &str| Ok(vec![s.to_string()]);
    match (kind, cap, value.as_str().unwrap_or_default()) {
        ("ColorPicker" | "ColorPickerV2", ..) => {
            let known = |id: &str| d.state.get(id).unwrap_or(&Value::Null);
            let bright = known("brightness").as_f64().filter(|b| *b >= 1.).unwrap_or(100.);
            // A brightness alone keeps what the light shows now: white with its warmth, or a colour.
            let warmth = known("color_temp").as_f64().filter(|_| known("color").is_null() || *known("color") == "#ffffff");
            let (bright, warmth, paint) = match cap {
                "on" => (if value == true { bright } else { 0. }, warmth, known("color")),
                "brightness" => (number()?, warmth, known("color")),
                "color_temp" => (bright, Some(number()?), known("color")),
                "color" => (bright, None, value),
                _ => bail!("the device cannot do that"),
            };
            if let Some(kelvin) = warmth {
                return Ok(vec![format!("{}({:.0},{kelvin:.0})", if kind == "ColorPicker" { "lumitech" } else { "temp" }, bright.clamp(0., 100.))]);
            }
            let hs = color_command("hs", rgb(paint).unwrap_or([255; 3]));
            Ok(vec![format!("hsv({:.0},{:.0},{:.0})", hs["h"].as_f64().unwrap_or(0.), hs["s"].as_f64().unwrap_or(0.), bright.clamp(0., 100.))])
        }
        ("Wallbox2", "on", _) => one(if value == true { "allow/on" } else { "allow/off" }),
        ("Irrigation", "on", _) => one(if value == true { "start" } else { "stop" }),
        (_, "on", _) => one(if value == true { "on" } else { "off" }),
        ("Dimmer", "brightness", _) => one(&steps(value, &d.config["range"]).to_string()),
        ("Jalousie", "position", _) => Ok(vec![format!("manualPosition/{}", 100. - number()?.clamp(0., 100.))]),
        ("Window", "position", _) => Ok(vec![format!("moveToPosition/{}", number()?.clamp(0., 100.))]),
        ("Jalousie", "action", "open") => one("FullUp"),
        ("Jalousie", "action", "close") => one("FullDown"),
        ("Window", "action", "open") => one("fullopen"),
        ("Window", "action", "close") => one("fullclose"),
        ("Gate", "action", what @ ("open" | "close")) => one(what),
        (_, "action", "stop") => one("stop"),
        (_, "action", "press") => one("pulse"),
        ("ACControl", "target_temperature", _) => Ok(vec![format!("setTarget/{}", degrees()?)]),
        ("IRoomControllerV2", "target_temperature" | "mode", mode) => {
            let auto = d.config["auto"].as_i64().unwrap_or(1);
            let (set, by_hand) = (|m: i64| format!("setOperatingMode/{m}"), auto + 3);
            Ok(match mode {
                "off" => vec![set(-1)],
                "auto" => vec![set(auto)],
                "heat_cool" => vec![set(3)],
                "heat" => vec![set(4)],
                "cool" => vec![set(5)],
                "" => {
                    // The schedule would not let go of its own temperature: one set by hand counts until "auto" is chosen.
                    let warm = format!("setManualTemperature/{}", degrees()?);
                    let manual = d.state.get("mode").and_then(Value::as_str).is_some_and(|m| !["auto", "off"].contains(&m));
                    if manual { vec![warm] } else { vec![warm, set(by_hand)] }
                }
                _ => bail!("unknown mode"),
            })
        }
        _ => bail!("the device cannot do that"),
    }
}

/// The token and when to ask for a new one: halfway, so that a hub that was off for a week still gets in.
fn token(said: &Value) -> Result<Map<String, Value>> {
    let token = said["token"].as_str().context(SIGN_IN)?;
    let left = num(&said["validUntil"]).map_or(0, |s| (s as i64).saturating_add(EPOCH).saturating_mul(1000).saturating_sub(now_ms()));
    let until = now_ms() + (left / 2).clamp(3_600_000, 14 * 86_400_000);
    Ok(Map::from_iter([("token".into(), json!(token)), ("until".into(), json!(until))]))
}

#[async_trait]
impl Maker for Loxone {
    fn about(&self) -> About {
        let needs = vec![host(), ask("user", "User name"), secret("password", "Password")];
        About { id: "loxone", name: "Loxone", cloud: false, kind: "other", needs, mdns: None }
    }

    // shortcut: a first-generation Miniserver has no TLS, so the token it gives crosses the home network readable (the password never
    // does), add the document's own command encryption (RSA and AES-CBC) if that is not enough
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        // An object inside a text, in quotes of its own.
        let info =
            String::from_utf8_lossy(&bytes(http.get(format!("http://{}/jdev/cfg/apiKey", link.at(80)?))).await?).replace(['\'', '"', '\\', ' '], "");
        let version = info.split_once("version:").context("There is no Loxone Miniserver at this address.")?.1;
        let mut parts = version.split(|c: char| !c.is_ascii_digit()).map(|n| n.parse::<u32>().unwrap_or(0));
        ensure!((parts.next(), parts.next()) >= (Some(11), Some(2)), "The Miniserver needs version 11.2 or newer. Update it in Loxone Config.");
        let mut link = link.clone();
        link.keys.insert("tls".into(), json!(info.contains("httpsStatus:1") && link.at(443)?.ends_with(":443")));

        let (mut talk, user) = (Talk::open(&link).await?, escaped(link.get("user")));
        let said = talk.ask(&format!("jdev/sys/getkey2/{user}")).await?;
        let (key, salt) = said["key"].as_str().zip(said["salt"].as_str()).context(SILENT)?;
        let sha256 = said["hashAlg"] == "SHA256";
        let password = hashed(sha256, &format!("{}:{salt}", link.get("password")));
        let hash = signed(sha256, key, &format!("{}:{password}", link.get("user")))?;
        let mut me = hex::encode(rand::random::<[u8; 16]>());
        [18, 13, 8].iter().for_each(|at| me.insert(*at, '-'));
        // 4: a token that lasts for weeks.
        match talk.ask(&format!("jdev/sys/getjwt/{hash}/{user}/4/{me}/My%20Home")).await {
            Err(e) if e.to_string() == SIGN_IN => bail!(WRONG),
            said => link.keys.extend(token(&said?)?),
        }
        link.keys.insert("hash".into(), json!(if sha256 { "SHA256" } else { "SHA1" }));
        Ok(Step::Done(link.keys))
    }
    async fn renew(&self, _: &Client, link: &Link) -> Result<Map<String, Value>> {
        let mut talk = Talk::enter(link).await?;
        let shown = talk.shown(link).await?;
        let mut said = talk.ask(&format!("jdev/sys/refreshjwt/{shown}/{}", escaped(link.get("user")))).await?;
        // Some firmware gives no new token, only more time for the one it was shown.
        if said["token"].is_null() && num(&said["validUntil"]).is_some() {
            said["token"] = json!(link.get("token"));
        }
        token(&said)
    }

    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        let mut talk = Talk::enter(link).await?;
        Ok(things(&talk.follow().await?, &talk.first().await))
    }

    async fn command(&self, _: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let uuid = d.config["uuid"].as_str().filter(|u| u.split('/').all(plain)).context(GONE)?;
        let orders = orders(d, cap, value)?;
        let mut talk = Talk::enter(link).await?;
        for order in orders {
            talk.ask(&format!("jdev/sps/io/{uuid}/{order}")).await?;
        }
        Ok(())
    }

    async fn listen(&self, _: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let mut talk = Talk::enter(link).await?;
        // Half of them would say that nobody knows whether the windows are shut.
        let (app, mut states) = (talk.follow().await?, talk.first().await);
        let mut was: HashMap<String, Thing> = HashMap::new();
        let (mut alive, mut heard) = (tokio::time::interval(Duration::from_secs(60)), tokio::time::Instant::now());
        loop {
            // shortcut: every message goes through all controls, index them by state when a house has thousands
            for now in things(&app, &states) {
                let old = was.insert(now.key.clone(), now.clone()).unwrap_or_else(|| Thing::new(now.key.clone(), "", ""));
                for change in news(&old, &now) {
                    tx.send(change).await?;
                }
            }
            loop {
                tokio::select! {
                    _ = alive.tick() => {
                        ensure!(heard.elapsed() < Duration::from_secs(150), SILENT);
                        talk.send("keepalive").await?;
                    }
                    said = talk.next() => {
                        let (kind, table) = said?;
                        heard = tokio::time::Instant::now();
                        if matches!(kind, 2 | 3) {
                            learn(&mut states, kind, &table);
                            break;
                        }
                    }
                }
            }
        }
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(3600)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            lifx::tests::{added, link},
            tests::state,
        },
        *,
    };
    use axum::{Router, extract::ws, routing::get};

    const ROOM: &str = "0a000000-0000-0001-ffff000000000001";
    /// A state called by one number, and how it is written in a table.
    fn id(n: u8) -> String {
        format!("0b0000{n:02x}-0102-0304-ffeeddccbbaa0099")
    }
    fn raw(n: u8) -> Vec<u8> {
        [&[n, 0, 0, 0x0b, 2, 1, 4, 3][..], &[0xff, 0xee, 0xdd, 0xcc, 0xbb, 0xaa, 0, 0x99]].concat()
    }
    fn number(n: u8, v: f64) -> Vec<u8> {
        [raw(n), v.to_le_bytes().to_vec()].concat()
    }
    fn text(n: u8, s: &str) -> Vec<u8> {
        let padding = vec![0; s.len().next_multiple_of(4) - s.len()];
        [raw(n), vec![0; 16], (s.len() as u32).to_le_bytes().to_vec(), s.as_bytes().to_vec(), padding].concat()
    }

    fn house() -> Value {
        let c = |uuid: &str, name: &str, kind: &str, details: Value, states: Value| json!({"uuidAction": uuid, "name": name, "type": kind, "room": ROOM, "isSecured": false, "details": details, "states": states});
        let mut secured = c("c9", "Safe", "Switch", json!({}), json!({"active": id(1)}));
        secured["isSecured"] = json!(true);
        json!({"msInfo": {"tempUnit": 0}, "rooms": {ROOM: {"name": "Kitchen"}}, "cats": {}, "controls": {
            "c0": {"uuidAction": "c0", "name": "Lights", "type": "LightControllerV2", "room": ROOM, "subControls": {
                "c0/AI1": {"uuidAction": "c0/AI1", "name": "Table", "type": "Dimmer", "states": {"position": id(2), "min": id(3), "max": id(4)}},
                "c0/AI2": {"uuidAction": "c0/AI2", "name": "Strip", "type": "ColorPickerV2", "details": {"pickerType": "Rgb"}, "states": {"color": id(5)}}
            }},
            "c1": c("c1", "Kitchen blind", "Jalousie", json!({}), json!({"up": id(6), "down": id(7), "position": id(8)})),
            "c2": c("c2", "Climate", "IRoomControllerV2", json!({"possibleCapabilities": 1}),
                json!({"tempActual": id(9), "tempTarget": id(10), "operatingMode": id(11)})),
            "c3": c("c3", "Meter", "Meter", json!({"actualFormat": "%.3fkW", "totalFormat": "%.1f kWh"}), json!({"actual": id(12), "total": id(13)})),
            "c4": c("c4", "Windows", "WindowMonitor", json!({"windows": [{"uuid": "w1", "name": "left", "room": ROOM}, {"uuid": "w2", "name": "right"}]}),
                json!({"windowStates": id(14)})),
            "c5": c("c5", "Alarm", "SmokeAlarm", json!({"availableAlarms": 3}), json!({"level": id(15), "alarmCause": id(16)})),
            "c9": secured,
            "odd": c("../x", "Odd", "Switch", json!({}), json!({})),
            "new": c("cx", "New", "Teleporter", json!({}), json!({"active": 7}))
        }})
    }
    fn numbers() -> Vec<u8> {
        let all = [(1, 1.), (2, 5.), (3, 0.), (4, 10.), (6, 0.), (7, 1.), (8, 0.25), (9, 20.94), (10, 21.5), (11, 1.), (12, 1.5), (13, 640.5)];
        all.iter().chain(&[(15, 2.), (16, 1.)]).flat_map(|(n, v)| number(*n, *v)).collect()
    }
    fn all() -> Vec<Thing> {
        let mut states = States::new();
        learn(&mut states, 2, &numbers());
        learn(&mut states, 3, &[text(5, "hsv(120,100,40)"), text(14, "4,9")].concat());
        things(&house(), &states)
    }

    #[test]
    fn controls_become_devices() {
        let all = all();
        let is = |key: &str, name: &str, kind: &str, state: Value| {
            let t = all.iter().find(|t| t.key == key).unwrap_or_else(|| panic!("{key}"));
            assert_eq!((t.name.as_str(), t.kind.as_str(), Value::Object(t.state.clone())), (name, kind, state));
        };
        is("loxone:c0/AI1", "Kitchen Table", "light", json!({"on": true, "brightness": 50.0}));
        is("loxone:c0/AI2", "Kitchen Strip", "light", json!({"on": true, "brightness": 40.0, "color": "#00ff00"}));
        is("loxone:c1", "Kitchen blind", "cover", json!({"position": 75.0, "status": "closing"}));
        is("loxone:c2", "Kitchen Climate", "thermostat", json!({"temperature": 20.9, "target_temperature": 21.5, "mode": "auto"}));
        is("loxone:c3", "Kitchen Meter", "meter", json!({"power": 1500.0, "energy": 640.5}));
        is("loxone:w1", "Kitchen left", "contact", json!({"contact": true, "lock": null}));
        is("loxone:w2", "Kitchen right", "contact", json!({"contact": false, "lock": true}));
        is("loxone:c5", "Kitchen Alarm", "smoke", json!({"leak": false, "smoke": true}));
        is("loxone:c9", "Kitchen Safe", "switch", json!({"on": true}));
        assert!(!all.iter().find(|t| t.key == "loxone:c9").unwrap().caps[0].writable, "it wants a password of its own");
        assert_eq!(all.len(), 9);
        // Tables that were cut off.
        let mut states = States::new();
        learn(&mut states, 2, &numbers()[..30]);
        learn(&mut states, 3, &text(5, "hsv(120,100,40)")[..40]);
        assert_eq!(states.len(), 1);
    }

    #[test]
    fn commands_in_the_words_of_the_controls() {
        let all = all();
        let say = |key: &str, cap: &str, v: Value| orders(&added(all.iter().find(|t| t.key == key).unwrap()), cap, &v).unwrap().join(" ");
        assert_eq!(say("loxone:c0/AI1", "brightness", json!(30)), "3");
        assert_eq!(say("loxone:c0/AI2", "brightness", json!(70)), "hsv(120,100,70)");
        assert_eq!(say("loxone:c0/AI2", "color_temp", json!(3000)), "temp(40,3000)");
        assert_eq!(say("loxone:c0/AI2", "on", json!(false)), "hsv(120,100,0)");
        assert_eq!(say("loxone:c1", "position", json!(100)), "manualPosition/0");
        assert_eq!(say("loxone:c1", "action", json!("close")), "FullDown");
        assert_eq!(say("loxone:c2", "target_temperature", json!(22.5)), "setManualTemperature/22.5 setOperatingMode/4");
        assert_eq!(say("loxone:c2", "mode", json!("auto")), "setOperatingMode/1");
    }

    #[test]
    fn both_hashes() {
        // RFC 2202 and RFC 4231, test case 2.
        let (key, text) = (hex::encode("Jefe"), "what do ya want for nothing?");
        assert_eq!(signed(false, &key, text).unwrap(), "effcdf6ae5eb2fa2d27416d5f184df9c259a7c79");
        assert_eq!(answered(&json!({"LL": {"value": "", "code": 468}})).unwrap_err().to_string(), TWO_STEPS);
        assert!(signed(true, &key, text).unwrap().starts_with("5bdcc146bf60754e") && signed(true, "odd", text).is_err());
    }

    #[tokio::test]
    async fn the_hub_signs_in_listens_and_switches() {
        let (tx, mut told) = tokio::sync::mpsc::channel(4);
        let serve = move |mut s: ws::WebSocket| {
            let tx = tx.clone();
            async move {
                while let Some(Ok(ws::Message::Text(ask))) = s.recv().await {
                    let parts: Vec<&str> = ask.split('/').collect();
                    let ll = |code: u16, value: Value| json!({"LL": {"control": "x", "value": value, "Code": code.to_string()}});
                    let answer = match parts[..] {
                        ["jdev", "sys", "getkey2", "j%C3%B6rg"] => ll(200, json!({"key": "4142", "salt": "aa", "hashAlg": "SHA256"})),
                        ["jdev", "sys", "getjwt", hash, "j%C3%B6rg", "4", uuid, "My%20Home"] => {
                            let right = signed(true, "4142", &format!("jörg:{}", hashed(true, "sesame:aa"))).unwrap();
                            assert_eq!((uuid.len(), uuid.matches('-').count()), (35, 3));
                            if hash == right { ll(200, json!({"token": "t0k", "validUntil": 900_000_000})) } else { ll(401, json!("")) }
                        }
                        ["jdev", "sys", "getkey"] => ll(200, json!("4344")),
                        ["authwithtoken", hash, _] if hash == signed(true, "4344", "t0k").unwrap() => ll(200, json!("")),
                        ["jdev", "sys", "refreshjwt", _, "old"] => ll(200, json!({"validUntil": 900_000_000, "unsecurePass": false})),
                        ["jdev", "sys", "refreshjwt", _, "nobody"] => ll(200, json!("")),
                        ["jdev", "sys", "refreshjwt", ..] => ll(200, json!({"token": "t1k", "validUntil": 900_000_000})),
                        ["data", "LoxAPP3.json"] => house(),
                        ["jdev", "sps", "enablebinstatusupdate"] => ll(200, json!("1")),
                        ["jdev", "sps", "io", ..] => {
                            tx.send(ask.to_string()).await.unwrap();
                            ll(200, json!("1"))
                        }
                        ["keepalive"] => continue,
                        _ => ll(401, json!("")),
                    };
                    s.send(ws::Message::Binary(vec![3, 0, 1, 0, 9, 0, 0, 0].into())).await.unwrap();
                    s.send(ws::Message::Text(answer.to_string().into())).await.unwrap();
                    if ask.ends_with("enablebinstatusupdate") {
                        s.send(ws::Message::Binary(vec![3, 2, 0, 0, 0, 0, 0, 0].into())).await.unwrap();
                        s.send(ws::Message::Binary(numbers().into())).await.unwrap();
                        s.send(ws::Message::Binary(vec![3, 3, 0, 0, 0, 0, 0, 0].into())).await.unwrap();
                        s.send(ws::Message::Binary(text(14, "4,9").into())).await.unwrap();
                    }
                }
            }
        };
        let app = Router::new()
            .route(
                "/jdev/cfg/apiKey",
                get(|| async { r#"{"LL": {"value": "{'snr': '00:11', 'version':'14.5.12.7', 'httpsStatus':0}", "Code": "200"}}"# }),
            )
            .route("/ws/rfc6455", get(|up: ws::WebSocketUpgrade| async { up.protocols(["remotecontrol"]).on_upgrade(serve) }));
        let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut one = link(tcp.local_addr().unwrap(), &[]);
        tokio::spawn(async move { axum::serve(tcp, app).await.unwrap() });

        let http = Client::new();
        one.answers.extend([("user".into(), json!("jörg")), ("password".into(), json!("wrong"))]);
        assert_eq!(Loxone.connect(&http, &one).await.err().unwrap().to_string(), WRONG);
        one.answers.insert("password".into(), json!("sesame"));
        let Step::Done(keys) = Loxone.connect(&http, &one).await.unwrap() else { panic!() };
        assert!(keys["until"].as_i64().unwrap() > now_ms());
        one.keys = keys;
        assert_eq!(Loxone.renew(&http, &one).await.unwrap()["token"], "t1k");
        let as_user = |user: &str| Link {
            answers: Map::from_iter([("host".into(), one.answers["host"].clone()), ("user".into(), json!(user))]),
            ..one.clone()
        };
        let longer = Loxone.renew(&http, &as_user("old")).await.unwrap();
        assert!(longer["token"] == "t0k" && longer["until"].as_i64().unwrap() > now_ms() + 3_600_000, "the same token for longer: {longer:?}");
        assert_eq!(Loxone.renew(&http, &as_user("nobody")).await.unwrap_err().to_string(), SIGN_IN);
        let blind = Loxone.list(&http, &one).await.unwrap().into_iter().find(|t| t.key == "loxone:c1").unwrap();
        assert_eq!(blind.state["position"], 75.0);
        Loxone.command(&http, &one, &added(&blind), "action", &json!("open")).await.unwrap();
        assert_eq!(told.recv().await.unwrap(), "jdev/sps/io/c1/FullUp");
        let (tx, mut rx) = tokio::sync::mpsc::channel(32);
        let listening = tokio::spawn(async move { Loxone.listen(&http, &one, tx).await });
        let mut heard = async |which: &str| {
            loop {
                match rx.recv().await {
                    Some(Change::Says { key, state } | Change::Is(Thing { key, state, .. })) if key == which => return state,
                    _ => {}
                }
            }
        };
        let (watts, window) = timeout(Duration::from_secs(5), async { (heard("loxone:c3").await, heard("loxone:w1").await) }).await.unwrap();
        assert_eq!((&watts["power"], &window["contact"]), (&json!(1500.0), &json!(true)), "and not first that nobody knows");
        listening.abort();
    }

    /// One control in a house without rooms, with its states by their names.
    fn alone(degrees: u8, kind: &str, details: Value, states: Value) -> Thing {
        let names: Map<String, Value> = states.as_object().unwrap().keys().map(|k| (k.clone(), json!(k))).collect();
        let c = json!({"uuidAction": "c1", "name": "It", "type": kind, "details": details, "states": names});
        things(&json!({"msInfo": {"tempUnit": degrees}, "controls": {"c1": c}}), &serde_json::from_value(states).unwrap()).remove(0)
    }

    #[test]
    fn every_other_control_with_its_readings() {
        for (kind, details, states, ours, says) in [
            ("TimedSwitch", json!({"isStairwayLs": true}), json!({"deactivationDelay": -1}), "light", json!({"on": true})),
            ("TimedSwitch", json!({}), json!({"deactivationDelay": 0}), "switch", json!({"on": false})),
            (
                "ColorPicker",
                json!({"pickerType": "Lumitech"}),
                json!({"color": "lumitech(80,2700)"}),
                "light",
                json!({"on": true, "color": null, "color_temp": 2700.0, "brightness": 80.0}),
            ),
            (
                "ColorPickerV2",
                json!({"pickerType": "TunableWhite"}),
                json!({"color": "temp(0,4000)"}),
                "light",
                json!({"on": false, "color_temp": 4000.0, "brightness": 0.0}),
            ),
            ("ColorPicker", json!({"pickerType": "Rgb"}), json!({"color": "nonsense"}), "light", json!({})),
            ("Jalousie", json!({}), json!({"up": 1, "position": 1}), "cover", json!({"status": "opening", "position": 0.0})),
            ("Jalousie", json!({}), json!({"up": 0, "position": 1}), "cover", json!({"status": "closed", "position": 0.0})),
            ("Gate", json!({}), json!({"active": 1, "position": 0.5}), "gate", json!({"status": "opening", "position": 50.0})),
            ("Gate", json!({}), json!({"active": -1, "position": 0.5}), "gate", json!({"status": "closing", "position": 50.0})),
            ("Window", json!({}), json!({"direction": 0, "position": 0.2}), "cover", json!({"status": "open", "position": 20.0})),
            (
                "IRoomController",
                json!({}),
                json!({"tempActual": 19.5, "tempTarget": 21}),
                "thermostat",
                json!({"temperature": 19.5, "target_temperature": 21.0}),
            ),
            (
                "IRoomControllerV2",
                json!({"possibleCapabilities": 2}),
                json!({"operatingMode": 4, "co2": 700, "humidityActual": 0}),
                "thermostat",
                json!({"mode": "cool", "co2": 700.0}),
            ),
            (
                "IRoomControllerV2",
                json!({"possibleCapabilities": 3}),
                json!({"operatingMode": 3, "tempActual": -1000}),
                "thermostat",
                json!({"mode": "heat_cool"}),
            ),
            ("IRoomControllerV2", json!({"possibleCapabilities": 3}), json!({"operatingMode": 4}), "thermostat", json!({"mode": "heat"})),
            ("IRoomControllerV2", json!({"possibleCapabilities": 2}), json!({"operatingMode": 5}), "thermostat", json!({"mode": "cool"})),
            ("IRoomControllerV2", json!({}), json!({"operatingMode": -1}), "thermostat", json!({"mode": "off"})),
            ("IRoomControllerV2", json!({}), json!({"operatingMode": 99}), "thermostat", json!({})),
            (
                "ACControl",
                json!({}),
                json!({"status": 1, "temperature": 23, "targetTemperature": 22, "minTemp": 17, "maxTemp": 28}),
                "ac",
                json!({"on": true, "temperature": 23.0, "target_temperature": 22.0}),
            ),
            ("InfoOnlyAnalog", json!({"format": "%.1f°C"}), json!({"value": 21.5}), "climate_sensor", json!({"temperature": 21.5})),
            ("InfoOnlyAnalog", json!({"format": "%.1f°F"}), json!({"value": 68}), "climate_sensor", json!({"temperature": 20.0})),
            ("InfoOnlyAnalog", json!({"format": "%.0f lx"}), json!({"value": 300}), "climate_sensor", json!({"illuminance": 300.0})),
            ("InfoOnlyAnalog", json!({"format": "%.0fppm"}), json!({"value": 800}), "climate_sensor", json!({"co2": 800.0})),
            ("InfoOnlyAnalog", json!({"format": "%.0fW"}), json!({"value": 60}), "meter", json!({"power": 60.0})),
            ("InfoOnlyAnalog", json!({"format": "%.0fWh"}), json!({"value": 1500}), "meter", json!({"energy": 1.5})),
            ("InfoOnlyAnalog", json!({"format": "%.2fMWh"}), json!({"value": 1.5}), "meter", json!({"energy": 1500.0})),
            ("InfoOnlyAnalog", json!({"format": "%.0fV"}), json!({"value": 230}), "other", json!({"voltage": 230.0})),
            ("InfoOnlyAnalog", json!({"format": "%.1fA"}), json!({"value": 6}), "other", json!({"current": 6.0})),
            ("InfoOnlyAnalog", json!({"format": "%.0f%%"}), json!({"value": 40}), "other", json!({"value": 40.0})),
            ("InfoOnlyDigital", json!({}), json!({"active": 0}), "other", json!({"on": false})),
            (
                "Wallbox2",
                json!({"actualFormat": "%.1fkW", "totalFormat": "%.0fkWh", "totalFormatNeg": "%.0fkWh"}),
                json!({"actual": 11, "total": 70, "totalNeg": 2, "enabled": 1, "active": 1, "connected": 1}),
                "ev_charger",
                json!({"power": 11_000.0, "energy": 70.0, "energy_export": 2.0, "on": true, "status": "charging"}),
            ),
            (
                "Meter",
                json!({"actualFormat": "%.1fkW", "totalFormat": "%.0fkWh", "totalFormatNeg": "%.0fpulses"}),
                json!({"actual": 1, "total": 70, "totalNeg": 2000}),
                "meter",
                json!({"power": 1000.0, "energy": 70.0}),
            ),
            ("Wallbox2", json!({}), json!({"enabled": 0, "active": 0, "connected": 0}), "ev_charger", json!({"on": false, "status": "idle"})),
            ("PresenceDetector", json!({}), json!({"active": 1}), "motion", json!({"occupancy": true})),
            ("Irrigation", json!({}), json!({"currentZone": -1}), "sprinkler", json!({"on": false})),
            ("Pushbutton", json!({}), json!({"active": 0}), "other", json!({})),
        ] {
            let t = alone(0, kind, details, states.clone());
            assert_eq!((t.kind.as_str(), state(&t)), (ours, says), "{kind} {states}");
        }
        // A Miniserver set to Fahrenheit, a gate that is no blind, and a control that only another one shows.
        let ac = alone(1, "ACControl", json!({}), json!({"targetTemperature": 68, "minTemp": 62.6, "maxTemp": 86}));
        let target = ac.caps.iter().find(|c| c.id == "target_temperature").unwrap();
        assert_eq!((state(&ac), target.min, target.max), (json!({"target_temperature": 20.0}), Some(17.), Some(30.)));
        assert!(!alone(0, "Gate", json!({}), json!({})).caps.iter().any(|c| c.id == "position" && c.writable));
        let mut hidden = house()["controls"]["c1"].clone();
        hidden["restrictions"] = json!(1);
        assert!(things(&json!({"controls": {"c1": hidden}}), &States::new()).is_empty());
    }

    #[test]
    fn every_other_command() {
        let say = |degrees: u8, kind: &str, details: Value, cap: &str, v: Value| {
            orders(&added(&alone(degrees, kind, details, json!({}))), cap, &v).map(|o| o.join(" ")).map_err(|e| e.to_string())
        };
        let no = json!({});
        for (kind, cap, value, order) in [
            ("Wallbox2", "on", json!(true), "allow/on"),
            ("Wallbox2", "on", json!(false), "allow/off"),
            ("Irrigation", "on", json!(true), "start"),
            ("Irrigation", "on", json!(false), "stop"),
            ("Switch", "on", json!(true), "on"),
            ("Dimmer", "on", json!(false), "off"),
            ("Window", "position", json!(20), "moveToPosition/20"),
            ("Window", "action", json!("open"), "fullopen"),
            ("Window", "action", json!("close"), "fullclose"),
            ("Window", "action", json!("stop"), "stop"),
            ("Jalousie", "action", json!("open"), "FullUp"),
            ("Gate", "action", json!("close"), "close"),
            ("Pushbutton", "action", json!("press"), "pulse"),
            ("ACControl", "target_temperature", json!(21.5), "setTarget/21.5"),
            ("IRoomControllerV2", "mode", json!("off"), "setOperatingMode/-1"),
            ("IRoomControllerV2", "mode", json!("heat"), "setOperatingMode/4"),
            ("IRoomControllerV2", "mode", json!("cool"), "setOperatingMode/5"),
            ("ColorPickerV2", "color", json!("#0000ff"), "hsv(240,100,100)"),
            ("ColorPicker", "color_temp", json!(3000), "lumitech(100,3000)"),
        ] {
            assert_eq!(say(0, kind, no.clone(), cap, value.clone()), Ok(order.to_string()), "{kind} {cap} {value}");
        }
        assert_eq!(say(1, "ACControl", no.clone(), "target_temperature", json!(20)), Ok("setTarget/68".into()));
        assert_eq!(say(0, "IRoomControllerV2", json!({"possibleCapabilities": 3}), "mode", json!("heat_cool")), Ok("setOperatingMode/3".into()));
        for (kind, cap, value) in [
            ("IRoomControllerV2", "mode", json!("dance")),
            ("ColorPicker", "speed", json!(1)),
            ("Switch", "speed", json!(1)),
            ("Window", "position", json!("up")),
        ] {
            assert!(say(0, kind, no.clone(), cap, value).is_err(), "{kind} {cap}");
        }
    }

    /// Signs of life and pings are not answers, and a Miniserver that hangs up says why.
    #[tokio::test]
    async fn what_comes_instead_of_an_answer() {
        let app = Router::new().route(
            "/ws/rfc6455",
            get(|up: ws::WebSocketUpgrade| async {
                up.protocols(["remotecontrol"]).on_upgrade(|mut s| async move {
                    while let Some(Ok(ws::Message::Text(ask))) = s.recv().await {
                        let header = |kind: u8| ws::Message::Binary(vec![3, kind, 0, 0, 0, 0, 0, 0].into());
                        let close = |code| ws::Message::Close(Some(ws::CloseFrame { code, reason: "".into() }));
                        let all = match ask.as_str() {
                            "slow" => vec![
                                header(6),
                                ws::Message::Ping("".into()),
                                header(0),
                                ws::Message::Text(r#"{"LL": {"value": "{\"a\": 1}", "code": "200"}}"#.into()),
                            ],
                            "forbidden" => vec![ws::Message::Text(r#"{"LL": {"value": "", "Code": "403"}}"#.into())],
                            "broken" => vec![ws::Message::Text(r#"{"LL": {"value": "", "Code": "500"}}"#.into())],
                            "update" => vec![header(5)],
                            "wrong" => vec![close(4003)],
                            _ => vec![close(1000)],
                        };
                        for one in all {
                            s.send(one).await.unwrap();
                        }
                    }
                })
            }),
        );
        let at = crate::adapters::makers::tests::served(app).await.replace("http://", "");
        let ask = async |what: &str| Talk::open(&link(&at, &[])).await.unwrap().ask(what).await.map_err(|e| e.to_string());
        assert_eq!(ask("slow").await, Ok(json!({"a": 1})));
        for (what, says) in
            [("forbidden", FORBIDDEN), ("broken", "The answer was an error: 500"), ("update", SILENT), ("wrong", BLOCKED), ("bye", SILENT)]
        {
            assert_eq!(ask(what).await, Err(says.to_string()), "{what}");
        }
    }
}
