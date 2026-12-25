//! SwitchBot cloud API v1.1: https://github.com/OpenWonderLabs/SwitchBotAPI
//! An account may ask 10,000 times a day, and a status is one question. So only one device is asked at a time, every
//! eleven seconds: 7,900 a day however many there are, and the rest is for commands and for finding devices.
//! That status 0 of the garage door opener is "open" is from Home Assistant's SwitchBot integration.
use super::*;
use crate::adapters::mqtt::entities::{num, rgb};
use base64::{Engine, prelude::BASE64_STANDARD};
use futures_util::StreamExt;

pub struct SwitchBot {
    pub api: String,
    turns: Turns,
    /// What the infrared appliances were told last: they never answer.
    told: Mutex<HashMap<String, Map<String, Value>>>,
}
impl Default for SwitchBot {
    fn default() -> Self {
        Self { api: "https://api.switch-bot.com".into(), turns: Turns::default(), told: Mutex::default() }
    }
}

fn sign(token: &str, secret: &str, t: &str, nonce: &str) -> String {
    BASE64_STANDARD.encode(hmac_sha256(secret.as_bytes(), format!("{token}{t}{nonce}").as_bytes()))
}

const RADIATOR: [&str; 6] = ["schedule", "manual", "off", "eco", "comfort", "boost"];
const PURIFIER: [&str; 5] = ["", "normal", "auto", "sleep", "pet"];
const HUMIDIFIER: [&str; 9] = ["", "level_4", "level_3", "level_2", "level_1", "humidity", "sleep", "auto", "dry"];
const FAN: [&str; 4] = ["direct", "natural", "sleep", "baby"];
const SUCTION: [&str; 4] = ["quiet", "standard", "strong", "turbo"];
const AC: [&str; 6] = ["", "auto", "cool", "dry", "fan_only", "heat"];
const SPEEDS: [&str; 5] = ["", "auto", "low", "medium", "high"];

fn kind(of: &str) -> &'static str {
    let has = |s: &str| of.contains(s);
    match of {
        "Bot" => "switch",
        "Roller Shade" | "Blind Tilt" => "cover",
        "Contact Sensor" => "contact",
        "Motion Sensor" | "Presence Sensor" => "motion",
        "Water Detector" => "leak",
        "Garage Door Opener" => "gate",
        "Smart Radiator Thermostat" => "thermostat",
        "Air Conditioner" => "ac",
        "TV" => "tv",
        "IPTV" | "Streamer" | "Set Top Box" | "DVD" | "Speaker" | "Projector" => "media",
        "Water Heater" => "boiler",
        _ if has("Curtain") => "cover",
        _ if has("Lock") => "lock",
        _ if has("Plug") => "plug",
        _ if has("Relay Switch") => "switch",
        _ if has("Vacuum") || has("K10+") => "vacuum",
        _ if has("Light") || has("Lamp") || has("Bulb") => "light",
        _ if has("Humidifier") || has("Purifier") || has("Fan") => "freshener",
        _ if has("Meter") || has("Sensor") || has("Hub") || has("Panel") || has("Weather") => "climate_sensor",
        _ => "other",
    }
}

/// These take `start` and a suction power, the bigger ones a whole cleaning task.
fn simple(of: &str) -> bool {
    matches!(of, "K10+" | "K10+ Pro" | "Robot Vacuum Cleaner S1" | "Robot Vacuum Cleaner S1 Plus")
}
/// Those that mop take the amount of water as well.
fn cleaning(of: &str) -> Value {
    match of.ends_with("S10") || of.ends_with("S20") || of.ends_with("S30") {
        true => json!({"action": "sweep_mop", "param": {"fanLevel": 2, "waterLevel": 1, "times": 1}}),
        false => json!({"action": "sweep", "param": {"fanLevel": 2, "times": 1}}),
    }
}

fn list(id: &str, words: &[&str]) -> Capability {
    let words: Vec<&str> = words.iter().copied().filter(|w| !w.is_empty()).collect();
    Capability::list(id, "enum", &words).writable()
}

/// What every appliance behind an infrared hub can be told.
fn remote(r: &Value, told: &Map<String, Value>) -> Option<Thing> {
    let id = r["deviceId"].as_str().filter(|id| plain(id))?;
    let of = r["remoteType"].as_str()?;
    // Its buttons were named by the owner, and the list does not tell how.
    if of == "Others" {
        return None;
    }
    // "IPTV/Streamer", and "DIY Fan" for a remote control that was taught by hand.
    let of = of.trim_start_matches("DIY ").split('/').next().unwrap_or_default();
    let mut t = Thing::new(id, r["deviceName"].as_str().unwrap_or(of), kind(of));
    t.model = Some(format!("SwitchBot: {of}"));
    t.config.insert("remote".into(), json!(of));
    t.can(Capability::bool("on").writable());
    match of {
        "Air Conditioner" => {
            t.can(Capability { step: Some(1.), ..Capability::number("target_temperature", "°C").writable().range(16., 30.) });
            t.can(list("mode", &AC));
            t.can(list("fan_mode", &SPEEDS));
        }
        "Fan" => t.can(list("fan_mode", &["low", "medium", "high"])),
        "DVD" | "Speaker" => t.can(Capability::list("action", "action", &["previous", "play", "pause", "stop", "next"]).writable()),
        _ => {}
    }
    t.state = told.clone();
    Some(t)
}

/// One device out of the list, and its status if it was asked.
fn thing(d: &Value, s: &Value) -> Option<Thing> {
    let id = d["deviceId"].as_str().filter(|id| plain(id))?;
    let of = d["deviceType"].as_str().unwrap_or_default();
    let kind = kind(of);
    let mut t = Thing::new(id, d["deviceName"].as_str().unwrap_or("SwitchBot"), kind);
    t.model = Some(format!("SwitchBot {of}"));
    t.config.insert("type".into(), json!(of));
    t.online = s["online"] != false && s["onlineStatus"] != "offline";
    let (bool, n) = (Capability::bool, Capability::number);
    let is = |v: &Value, word: &str| v.as_str().map(|w| w.eq_ignore_ascii_case(word));
    let read = |k: &str, scale: f64| json!(num(&s[k]).map(|v| (v * scale * 1e4).round() / 1e4));

    for (key, id, unit) in [("temperature", "temperature", "°C"), ("humidity", "humidity", "%"), ("CO2", "co2", "ppm"), ("battery", "battery", "%")]
    {
        t.says(n(id, unit), read(key, 1.));
    }
    t.says(bool("contact"), json!(s["openState"].as_str().map(|w| w != "close")));
    if s["doorState"].is_string() {
        t.says(bool("contact"), json!(s["doorState"].as_str().map(|w| w.to_lowercase().starts_with("open"))));
    }
    t.says(bool("motion"), s["moveDetected"].clone());
    t.says(bool("occupancy"), s["detected"].clone());
    match kind {
        "leak" => t.says(bool("leak"), json!(num(&s["status"]).map(|v| v == 1.))),
        "lock" => {
            // Half locked and stuck are not locked.
            let locked = s["lockState"].as_str().map(|w| matches!(w.to_lowercase().as_str(), "lock" | "locked"));
            t.can(bool("lock").writable());
            t.says(bool("lock").writable(), json!(locked));
        }
        "gate" => {
            let [mut status, action] = crate::adapters::driven(false);
            status.options.truncate(2);
            t.can(status.clone());
            t.says(status, json!(num(&s["doorStatus"]).map(|v| if v == 0. { "open" } else { "closed" })));
            t.can(action);
        }
        "cover" => {
            // All of them count how far they are closed, but blinds how far they are open, upwards or downwards.
            let tilt = of == "Blind Tilt";
            let v = num(&s["slidePosition"]).map(|v| if tilt { v } else { 100. - v });
            let cap = n("position", "%").writable().range(0., 100.);
            t.can(cap.clone());
            t.says(cap, json!(v));
            if of.starts_with("Curtain") {
                t.can(Capability::list("action", "action", &["open", "stop", "close"]).writable());
            }
            if let Some(way) = s["direction"].as_str().filter(|w| matches!(*w, "up" | "down")) {
                t.config.insert("way".into(), json!(way));
            }
        }
        "vacuum" => {
            let word = match s["workingStatus"].as_str().unwrap_or_default() {
                "" => None,
                "Clearing" | "InRemoteControl" => Some("cleaning"),
                "Paused" => Some("paused"),
                "GotoChargeBase" => Some("returning"),
                "Charging" => Some("charging"),
                "ChargeDone" | "InDustCollecting" => Some("docked"),
                "InTrouble" => Some("error"),
                _ => Some("idle"),
            };
            let status = Capability::list("status", "enum", &["docked", "cleaning", "paused", "returning", "charging", "idle", "error"]);
            t.can(status.clone());
            t.says(status, json!(word));
            t.can(Capability::list("action", "action", if simple(of) { &["start", "stop", "dock"] } else { &["start", "pause", "dock"] }).writable());
            if simple(of) {
                t.can(list("fan_mode", &SUCTION));
            }
        }
        "thermostat" => {
            let mode = num(&s["mode"]).and_then(|v| RADIATOR.get(v as usize));
            t.can(list("mode", &RADIATOR));
            t.says(list("mode", &RADIATOR), json!(mode));
            t.can(Capability { step: Some(0.5), ..n("target_temperature", "°C").writable().range(4., 35.) });
        }
        "plug" | "switch" | "light" | "freshener" => {
            let press = s["deviceMode"] == "pressMode";
            if press {
                t.can(Capability::list("action", "action", &["press"]).writable());
            } else if of == "Relay Switch 2PM" {
                for (i, suffix) in [(1, ""), (2, "_2")] {
                    let cap = |id: &str, unit| n(&format!("{id}{suffix}"), unit);
                    let on = bool(&format!("on{suffix}")).writable();
                    t.can(on.clone());
                    t.says(on, json!(num(&s[format!("switch{i}Status")]).map(|v| v == 1.)));
                    t.says(cap("power", "W"), read(&format!("switch{i}Power"), 1.));
                    t.says(cap("voltage", "V"), read(&format!("switch{i}Voltage"), 1.));
                    t.says(cap("current", "A"), read(&format!("switch{i}ElectricCurrent"), 0.001));
                    t.says(cap("energy", "kWh"), read(&format!("switch{i}UsedElectricity"), 1. / 60_000.));
                }
            } else {
                t.can(bool("on").writable());
                // Newer ones say 0 or 1, and `power` is then a number of watts.
                t.says(bool("on"), json!(num(&s["switchStatus"]).map(|v| v == 1.).or(is(&s["power"], "on"))));
            }
            // This one has no meter and says zero.
            if of != "Relay Switch 1" && kind != "freshener" {
                let watts = if s["power"].is_number() { "power" } else { "weight" };
                t.says(n("power", "W"), read(watts, 1.));
                t.says(n("voltage", "V"), read("voltage", 1.));
                t.says(n("current", "A"), read("electricCurrent", 0.001));
                t.says(n("energy", "kWh"), read("usedElectricity", 1. / 60_000.));
            }
        }
        _ => {}
    }
    if kind == "light" {
        t.says(n("brightness", "%").writable().range(1., 100.), read("brightness", 1.));
        if s["colorTemperature"].is_number() {
            // Zero while it shows a color.
            let warmth = n("color_temp", "K").writable().range(2700., 6500.);
            t.can(warmth.clone());
            t.says(warmth, json!(num(&s["colorTemperature"]).filter(|v| *v > 0.)));
        }
        let parts: Vec<u8> = s["color"].as_str().unwrap_or_default().split(':').filter_map(|p| p.trim().parse().ok()).collect();
        t.says(
            Capability { kind: "text".into(), ..n("color", "").writable() },
            json!((parts.len() == 3).then(|| format!("#{}", hex::encode(&parts)))),
        );
    }
    if kind == "freshener" {
        let lock = |t: &mut Thing, writable| {
            let on = s["childLock"].as_bool().or(num(&s["childLock"]).map(|v| v == 1.));
            t.says(Capability { setting: true, writable, ..bool("child_lock") }, json!(on));
        };
        let picked = |words: &[&str]| json!(num(&s["mode"]).and_then(|v| words.get(v as usize)).filter(|w| !w.is_empty()));
        if of == "Humidifier" {
            let word = match num(&s["nebulizationEfficiency"]) {
                _ if s["auto"] == true => Some("auto"),
                Some(v) => Some(if v <= 34. {
                    "low"
                } else if v <= 67. {
                    "medium"
                } else {
                    "high"
                }),
                None => None,
            };
            t.can(list("intensity", &SPEEDS));
            t.says(list("intensity", &SPEEDS), json!(word));
            t.says(Capability { name: Some("Water tank is empty".into()), ..bool("water_empty") }, s["lackWater"].clone());
            lock(&mut t, false);
        } else if of.starts_with("Humidifier") {
            t.can(list("mode", &HUMIDIFIER));
            t.says(list("mode", &HUMIDIFIER), picked(&HUMIDIFIER));
            t.can(n("target_humidity", "%").writable().range(0., 100.));
            lock(&mut t, true);
        } else if of.contains("Purifier") {
            t.can(list("mode", &PURIFIER));
            t.says(list("mode", &PURIFIER), picked(&PURIFIER));
            t.can(list("fan_mode", &["low", "medium", "high"]));
            lock(&mut t, true);
        } else {
            t.can(list("mode", &FAN));
            t.says(list("mode", &FAN), s["mode"].clone());
            t.can(n("speed", "%").writable().range(1., 100.));
            t.says(n("speed", "%"), read("fanSpeed", 1.));
            t.says(list("swing_mode", &["off", "on"]), s["oscillation"].clone());
            let vertical = Capability { name: Some("Vertical swing".into()), ..list("swing_mode_2", &["off", "on"]) };
            t.says(vertical, s["verticalOscillation"].clone());
        }
    }
    (t.caps.iter().any(|c| c.id != "battery")).then_some(t)
}

/// `{command, parameter}` for one change. `state` is what the device showed or was told last.
fn request(d: &Device, state: &Map<String, Value>, cap: &str, value: &Value) -> Result<(String, Value)> {
    let of = d.config["type"].as_str().unwrap_or_default();
    let word = value.as_str().unwrap_or_default();
    let at = |words: &[&str]| words.iter().position(|w| *w == word).context(GONE);
    let whole = value.as_f64().unwrap_or(0.).round() as i64;
    let done = |command: &str, parameter: Value| Ok((command.to_string(), parameter));
    let plainly = |command: &str| Ok((command.to_string(), json!("default")));

    if let Some(remote) = d.config["remote"].as_str() {
        if remote == "Air Conditioner" {
            // One message carries everything, so what is not changed is what was told before.
            let now = |k: &str| if k == cap { Some(value) } else { state.get(k) };
            let index = |k: &str, words: &[&str], usual| now(k).and_then(|v| words.iter().position(|w| v == w)).unwrap_or(usual);
            let degrees = now("target_temperature").and_then(Value::as_f64).unwrap_or(24.).round();
            let on = if cap == "on" { value == true } else { true };
            let all = format!("{degrees},{},{},{}", index("mode", &AC, 1), index("fan_mode", &SPEEDS, 1), if on { "on" } else { "off" });
            return done("setAll", json!(all));
        }
        return plainly(match (cap, word) {
            ("on", _) => {
                if value == true {
                    "turnOn"
                } else {
                    "turnOff"
                }
            }
            ("fan_mode", "low") => "lowSpeed",
            ("fan_mode", "medium") => "middleSpeed",
            ("fan_mode", _) => "highSpeed",
            ("action", "previous") => "Previous",
            ("action", "play") => "Play",
            ("action", "pause") => "Pause",
            ("action", "stop") => "Stop",
            ("action", "next") => "Next",
            _ => bail!(GONE),
        });
    }
    let switch = if value == true { "turnOn" } else { "turnOff" };
    match (cap, word) {
        ("on", _) if of == "Relay Switch 2PM" => done(switch, json!("1")),
        ("on_2", _) => done(switch, json!("2")),
        ("on", _) => plainly(switch),
        ("lock", _) => plainly(if value == true { "lock" } else { "unlock" }),
        ("action", "press") => plainly("press"),
        ("action", "open") => plainly("turnOn"),
        ("action", "close") => plainly("turnOff"),
        ("action", "stop") if of.starts_with("Curtain") => plainly("pause"),
        ("action", "start") if !simple(of) => done("startClean", cleaning(of)),
        ("action", "start" | "stop" | "pause" | "dock") => plainly(word),
        ("position", _) if of == "Blind Tilt" => {
            // It takes even numbers only.
            done("setPosition", json!(format!("{};{}", d.config["way"].as_str().unwrap_or("up"), whole / 2 * 2)))
        }
        ("position", _) if of.starts_with("Curtain") => done("setPosition", json!(format!("0,ff,{}", 100 - whole))),
        ("position", _) => done("setPosition", json!((100 - whole).to_string())),
        ("brightness", _) => done("setBrightness", json!(whole.to_string())),
        ("color_temp", _) => done("setColorTemperature", json!(whole.to_string())),
        ("color", _) => {
            let [r, g, b] = rgb(value).context("Use a color such as #ff8000.")?;
            done("setColor", json!(format!("{r}:{g}:{b}")))
        }
        ("child_lock", _) if of.starts_with("Humidifier") => done("setChildLock", value.clone()),
        ("child_lock", _) => done("setChildLock", json!(i32::from(value == true))),
        ("intensity", _) => {
            let ours = ["", "auto", "101", "102", "103"][at(&SPEEDS)?];
            done("setMode", json!(ours))
        }
        ("target_humidity", _) => done("setMode", json!({"mode": 5, "targetHumidify": whole})),
        ("target_temperature", _) => done("setManualModeTemperature", json!(value.to_string())),
        ("speed", _) => done("setWindSpeed", json!(whole.to_string())),
        ("swing_mode", _) => done("setOscillation", value.clone()),
        ("swing_mode_2", _) => done("setVerticalOscillation", value.clone()),
        ("fan_mode", _) if of.contains("Purifier") => done("setMode", json!({"mode": 1, "fanGear": at(&["low", "medium", "high"])? + 1})),
        ("fan_mode", _) => done("PowLevel", json!(at(&SUCTION)?.to_string())),
        ("mode", _) if of == "Smart Radiator Thermostat" => done("setMode", json!(at(&RADIATOR)?.to_string())),
        ("mode", "normal") => done("setMode", json!({"mode": 1, "fanGear": 2})),
        ("mode", _) if of.contains("Purifier") => done("setMode", json!({"mode": at(&PURIFIER)?})),
        ("mode", _) if of.starts_with("Humidifier") => {
            let wish = state.get("target_humidity").and_then(Value::as_f64).unwrap_or(50.);
            done("setMode", json!({"mode": at(&HUMIDIFIER)?, "targetHumidify": wish.round() as i64}))
        }
        ("mode", _) => done("setWindMode", value.clone()),
        _ => bail!(GONE),
    }
}

impl SwitchBot {
    async fn call(&self, http: &Client, link: &Link, path: &str, body: Option<Value>) -> Result<Value> {
        let (t, nonce) = (now_ms().to_string(), new_id());
        let url = format!("{}/v1.1/{path}", self.api);
        let mut r = match body {
            Some(b) => http.post(url).header("content-type", "application/json; charset=utf8").body(b.to_string()),
            None => http.get(url),
        };
        r = r.header("authorization", link.get("token")).header("sign", sign(link.get("token"), link.get("secret"), &t, &nonce));
        // Beyond the daily limit it says "Unauthorized" as well.
        let mut answer = json(r.header("t", t).header("nonce", nonce)).await.map_err(|e| match e.to_string() {
            s if s == SIGN_IN => anyhow::anyhow!("Check the token and the secret. If they are right, today's 10,000 requests are used up."),
            _ => e,
        })?;
        match answer["statusCode"].as_i64() {
            Some(100) => Ok(answer["body"].take()),
            Some(161) => bail!(AWAY),
            Some(171) => bail!("The SwitchBot hub is not connected."),
            Some(152) => bail!("SwitchBot does not know this device any more."),
            Some(151 | 160) => bail!("This device cannot do that."),
            _ => bail!("SwitchBot refused. Try again later."),
        }
    }
    fn told(&self, id: &str) -> Map<String, Value> {
        self.told.lock().unwrap().get(id).cloned().unwrap_or_default()
    }
}
const AWAY: &str = "The device is not connected.";

#[async_trait]
impl Maker for SwitchBot {
    fn about(&self) -> About {
        let needs = vec![secret("token", "Token"), secret("secret", "Secret Key")];
        About { id: "switchbot", name: "SwitchBot", cloud: true, kind: "other", needs, mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = self.call(http, link, "devices", None).await?;
        let few = |k: &str| all[k].as_array().into_iter().flatten().take(200).cloned().collect::<Vec<_>>();
        let asked = futures_util::stream::iter(few("deviceList")).map(|d| async move {
            let id = d["deviceId"].as_str().filter(|id| plain(id))?;
            let status = match kind(d["deviceType"].as_str()?) != "other" {
                true => self.call(http, link, &format!("devices/{id}/status"), None).await.unwrap_or_default(),
                false => Value::Null,
            };
            thing(&d, &status)
        });
        let mut out: Vec<Thing> = asked.buffered(8).filter_map(|t| async { t }).collect().await;
        out.extend(few("infraredRemoteList").iter().filter_map(|r| remote(r, &self.told(r["deviceId"].as_str()?))));
        Ok(out)
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let same = |d: &Device| Thing { online: d.online, ..Thing::new(&d.key, "", &d.kind) };
        let mut out: Vec<Thing> = vec![];
        for d in devices.iter().filter(|d| d.config["remote"].is_string()) {
            out.push(Thing { online: true, state: self.told(&d.key), ..same(d) });
        }
        let turn = self.turns.next(devices.iter().filter(|d| !d.config["remote"].is_string()).map(|d| d.key.as_str()));
        for d in devices.iter().filter(|d| !d.config["remote"].is_string()) {
            if Some(d.key.as_str()) != turn {
                out.push(same(d));
                continue;
            }
            let known = json!({"deviceId": d.key, "deviceType": d.config["type"]});
            match self.call(http, link, &format!("devices/{}/status", d.key), None).await {
                Ok(s) => out.extend(thing(&known, &s)),
                Err(e) if e.to_string() == AWAY => {}
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }
    /// Sent once: a lock is never told twice.
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let mut state = d.state.clone();
        state.extend(self.told(&d.key));
        let (command, parameter) = request(d, &state, cap, value)?;
        let body = json!({"command": command, "parameter": parameter, "commandType": "command"});
        self.call(http, link, &format!("devices/{}/commands", d.key), Some(body)).await?;
        if d.config["remote"].is_string() {
            if cap != "action" {
                // Whatever an infrared appliance is told also switches it on.
                state.insert("on".into(), json!(cap != "on" || value == true));
                state.insert(cap.into(), value.clone());
            }
            self.told.lock().unwrap().insert(d.key.clone(), state);
        } else {
            self.turns.hurry(&d.key);
        }
        Ok(())
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(11)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(of: &str, status: Value) -> (Thing, Value) {
        let t = thing(&json!({"deviceId": "500291B269BE", "deviceName": "It", "deviceType": of}), &status).unwrap();
        let s = Value::Object(t.state.clone());
        (t, s)
    }
    fn device(t: &Thing) -> Device {
        let d = json!({"id": "d", "name": "", "kind": t.kind, "adapter": "switchbot", "key": t.key, "config": t.config, "capabilities": t.caps, "state": t.state});
        serde_json::from_value(d).unwrap()
    }

    #[test]
    fn readings() {
        let (t, s) = state("Meter", json!({"deviceId": "C271111EC0AB", "deviceType": "Meter", "humidity": 52, "temperature": 26.1}));
        assert_eq!((t.kind.as_str(), s), ("climate_sensor", json!({"humidity": 52.0, "temperature": 26.1})));
        // Percent closed, sometimes as text.
        assert_eq!(state("Curtain3", json!({"slidePosition": "30", "battery": 100})).1, json!({"position": 70.0, "battery": 100.0}));
        assert_eq!(state("Blind Tilt", json!({"slidePosition": 30, "direction": "down"})).1, json!({"position": 30.0}));
        for (word, locked) in [("lock", true), ("LOCKED", true), ("locked", true), ("unlock", false), ("jammed", false), ("latchBoltLocked", false)] {
            assert_eq!(
                state("Smart Lock Pro", json!({"lockState": word, "doorState": "opened"})).1,
                json!({"lock": locked, "contact": true}),
                "{word}"
            );
        }
        let plug = json!({"power": "ON", "voltage": 229.5, "weight": 12.5, "electricCurrent": 300, "usedElectricity": 6000});
        assert_eq!(state("Plug Mini (EU)", plug).1, json!({"on": true, "power": 12.5, "voltage": 229.5, "current": 0.3, "energy": 0.1}));
        let relay = json!({"switchStatus": 1, "power": 40.0, "voltage": 0, "electricCurrent": 0, "usedElectricity": 0});
        assert_eq!(state("Relay Switch 1", relay.clone()).1, json!({"on": true}));
        assert_eq!(state("Relay Switch 1PM", relay).1["power"], 40.0);
        let two = json!({"switch1Status": 0, "switch2Status": 1, "switch2Power": 5.5, "online": false});
        let (t, s) = state("Relay Switch 2PM", two);
        assert_eq!((t.online, s), (false, json!({"on": false, "on_2": true, "power_2": 5.5})));
        assert_eq!(state("Garage Door Opener", json!({"doorStatus": 0})).1, json!({"status": "open"}));
        let robot = json!({"workingStatus": "GotoChargeBase", "onlineStatus": "online", "battery": 40});
        assert_eq!(state("K10+", robot).1, json!({"status": "returning", "battery": 40.0}));
        let lamp = json!({"power": "on", "brightness": 70, "color": "122:80:20", "colorTemperature": 0});
        assert_eq!(state("Color Bulb", lamp).1, json!({"on": true, "brightness": 70.0, "color": "#7a5014"}));
        assert_eq!(state("Water Detector", json!({"status": 1, "battery": 90})).1, json!({"leak": true, "battery": 90.0}));
        // A hub without a thermometer has nothing to say, and odd answers do no harm.
        assert!(thing(&json!({"deviceId": "a", "deviceType": "Hub Mini"}), &json!({"temperature": [], "color": 7})).is_none());
        assert!(thing(&json!({"deviceId": "../x", "deviceType": "Bot"}), &Value::Null).is_none());
    }

    #[test]
    fn commands() {
        let told = |of: &str, status: Value, cap: &str, value: Value| {
            let d = device(&state(of, status).0);
            request(&d, &d.state, cap, &value).map(|(c, p)| format!("{c} {}", p.as_str().map(String::from).unwrap_or(p.to_string()))).unwrap()
        };
        let nothing = || json!({});
        assert_eq!(told("Smart Lock", nothing(), "lock", json!(true)), "lock default");
        assert_eq!(told("Smart Lock", nothing(), "lock", json!(false)), "unlock default");
        assert_eq!(told("Curtain", nothing(), "position", json!(100)), "setPosition 0,ff,0");
        assert_eq!(told("Roller Shade", nothing(), "position", json!(25)), "setPosition 75");
        assert_eq!(told("Blind Tilt", json!({"direction": "down"}), "position", json!(49)), "setPosition down;48");
        assert_eq!(told("Relay Switch 2PM", nothing(), "on_2", json!(false)), "turnOff 2");
        assert_eq!(told("Color Bulb", nothing(), "color", json!("#7a5014")), "setColor 122:80:20");
        let sweep = r#"startClean {"action":"sweep_mop","param":{"fanLevel":2,"times":1,"waterLevel":1}}"#;
        assert_eq!(told("Robot Vacuum Cleaner S10", nothing(), "action", json!("start")), sweep);
        assert_eq!(told("K10+", nothing(), "fan_mode", json!("turbo")), "PowLevel 3");
        assert_eq!(told("Humidifier", nothing(), "intensity", json!("medium")), "setMode 102");
        assert_eq!(told("Air Purifier VOC", nothing(), "fan_mode", json!("high")), r#"setMode {"fanGear":3,"mode":1}"#);

        // An air conditioner behind an infrared hub: what is not changed stays as it was told.
        let r = json!({"deviceId": "02-202008110034-13", "deviceName": "Bedroom", "remoteType": "Air Conditioner", "hubDeviceId": "FA7310762361"});
        let d = device(&remote(&r, &Map::new()).unwrap());
        let before = json!({"target_temperature": 26, "mode": "auto", "fan_mode": "medium"});
        let all = |cap: &str, value: Value| request(&d, before.as_object().unwrap(), cap, &value).unwrap();
        assert_eq!(all("on", json!(true)), ("setAll".into(), json!("26,1,3,on")));
        assert_eq!(all("mode", json!("cool")).1, "26,2,3,on");
        assert_eq!(all("on", json!(false)).1, "26,1,3,off");
    }

    /// One question a round, in turn; after a command three about the device that was told something.
    #[test]
    fn everybody_has_a_turn() {
        let turns = Turns::default();
        let next = || {
            std::thread::sleep(Duration::from_millis(2));
            turns.next(["a", "b", "c"].into_iter()).unwrap()
        };
        assert_eq!([next(), next(), next(), next()], ["a", "b", "c", "a"]);
        turns.hurry("c");
        assert_eq!([next(), next(), next(), next()], ["c", "c", "c", "b"]);
    }
}
