//! eWeLink / SONOFF cloud API v2: https://github.com/CoolKit-Technologies/eWeLink-API (APICenterV2, OAuth2.0, UIIDProtocol)
//! A free app may send 50,000 requests a month: changes come through a WebSocket, and the list is asked every five minutes.
//! What a device says depends on its number of a kind, the UIID.
use super::*;
use crate::adapters::mqtt::entities::{color, color_command, num, rgb, tap};
use base64::{Engine, prelude::BASE64_STANDARD};
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

#[derive(Default)]
pub struct EWeLink {
    /// Instead of the region's address, for the test.
    pub api: Option<String>,
}

fn sign(secret: &str, text: &str) -> String {
    BASE64_STANDARD.encode(hmac_sha256(secret.as_bytes(), text.as_bytes()))
}

fn data(mut answer: Value) -> Result<Value> {
    match answer["error"].as_i64() {
        Some(0) => Ok(answer["data"].take()),
        Some(401 | 402) => bail!(SIGN_IN),
        Some(405) => bail!("The code has expired. Connect again."),
        Some(403 | 407) => bail!("eWeLink does not allow this. Check the App ID, the App Secret and the role of the app."),
        Some(412) => bail!("This month's requests to eWeLink are used up. They start again next month."),
        Some(4002 | 30022) => bail!("The device is not connected."),
        _ => bail!("eWeLink refused. Try again later."),
    }
}

// ── What the numbers of a kind mean ───────────────────────────────────────────

/// How many of the listed channels are real: a single plug may list four.
fn channels(uiid: i64) -> usize {
    match uiid {
        // 138 and further also by https://github.com/AlexxIT/SonoffLAN.
        77 | 78 | 81 | 107 | 112 | 138 | 160 | 182 | 209 | 268 | 276 | 283 | 294 | 1256 | 7004 | 7032 | 7054 => 1,
        2 | 7 | 29 | 82 | 113 | 126 | 133 | 139 | 161 | 165 | 210 | 275 | 278 | 289 | 2256 | 7029 => 2,
        3 | 8 | 30 | 83 | 114 | 140 | 162 | 211 | 3256 | 7030 => 3,
        _ => 4,
    }
}

fn kind(uiid: i64) -> &'static str {
    match uiid {
        1..=5 | 32 | 77 | 82..=84 | 107 | 138..=141 | 294 | 1009 => "plug",
        17 | 19 | 34 => "freshener",
        18 | 1770 => "climate_sensor",
        22 | 33 | 36 | 52 | 57 | 59 | 103 | 104 | 135 | 136 | 1257 | 1258 | 3258 => "light",
        102 | 154 | 3026 | 7003 => "contact",
        2026 | 7002 => "motion",
        4026 => "leak",
        5026 => "smoke",
        // The water valve SWV, by https://github.com/AlexxIT/SonoffLAN: the maker's own list lacks it.
        7027 => "valve",
        _ => "switch",
    }
}

// shortcut: eWeLink does not say what the ends of its colour temperature are in kelvins, ask the owner if a lamp is far off
const WARM: (f64, f64) = (2700., 6500.);
const STEPS: [&str; 4] = ["", "low", "medium", "high"];
const SPEEDS: [(&str, &str); 3] = [("slow", "low"), ("moderate", "medium"), ("fast", "high")];

/// 25 to 255 as 1 to 100 %, and back.
fn percent(v: &Value, low: f64) -> Value {
    json!(num(v).map(|v| (1. + (v - low) / (255. - low) * 99.).round().clamp(1., 100.)))
}
fn level(v: f64, low: f64) -> String {
    (low + (v - 1.) / 99. * (255. - low)).round().clamp(low, 255.).to_string()
}
fn hex(r: &Value, g: &Value, b: &Value) -> Value {
    let part = |v: &Value| num(v).map(|v| v.clamp(0., 255.) as u8);
    json!(part(r).zip(part(g)).zip(part(b)).map(|((r, g), b)| format!("#{r:02x}{g:02x}{b:02x}")))
}

/// What `params` say, all of them or the few that have changed.
fn says(uiid: i64, p: &Value) -> Vec<(Capability, Value)> {
    let mut out = vec![];
    let mut put = |cap: Capability, v: Value| out.push((cap, v));
    let (bool, n) = (Capability::bool, Capability::number);
    let named = |name: &str, cap: Capability| Capability { name: Some(name.into()), ..cap };
    let list = |id: &str, words: &[&str]| Capability::list(id, "enum", words).writable();
    let on = |v: &Value| json!(v.as_str().filter(|w| matches!(*w, "on" | "off")).map(|w| w == "on"));
    let yes = |v: &Value| json!(num(v).map(|v| v == 1.));
    let hundredth = |v: &Value| json!(num(v).map(|v| v / 100.));
    let light = kind(uiid) == "light";
    let outlet = |i: usize| p["switches"].as_array()?.iter().find(|s| s["outlet"] == i).map(|s| on(&s["switch"]));

    match uiid {
        102 | 154 => put(bool("contact"), on(&p["switch"])),
        34 => {
            put(named("Light", bool("light").writable()), json!(outlet(0)));
            // One that stands still needs no speed.
            let speed = |i: usize| outlet(i).or_else(|| outlet(1).filter(|run| *run == false));
            if let (Some(run), Some(mid), Some(high)) = (outlet(1), speed(2), speed(3)) {
                let word = if run != true {
                    "off"
                } else if high == true {
                    "high"
                } else if mid == true {
                    "medium"
                } else {
                    "low"
                };
                put(list("fan_mode", &["off", "low", "medium", "high"]), json!(word));
            }
        }
        _ if p["switches"].is_array() => {
            for i in 0..channels(uiid) {
                let id = if i == 0 { "on".into() } else { format!("on_{}", i + 1) };
                put(bool(&id).writable(), json!(outlet(i)));
            }
        }
        17 => {
            put(bool("on").writable(), on(&p["fan"]));
            put(list("fan_mode", &["low", "medium", "high"]), json!(SPEEDS.iter().find(|(w, _)| p["speed"] == *w).map(|(_, ours)| ours)));
            put(list("mode", &["normal", "natural", "sleep"]), p["mode"].clone());
            put(list("swing_mode", &["off", "on"]), p["shake"].clone());
        }
        _ => put(bool("on").writable(), if p["switch"].is_string() { on(&p["switch"]) } else { on(&p["state"]) }),
    }
    match uiid {
        5 | 32 => {
            for (id, unit, key) in [("power", "W", "power"), ("voltage", "V", "voltage"), ("current", "A", "current")] {
                put(n(id, unit), json!(num(&p[key])));
            }
        }
        283 | 294 => {
            for (id, unit, key) in [("power", "W", "power"), ("voltage", "V", "voltage"), ("current", "A", "current"), ("energy", "kWh", "totalKwh")]
            {
                put(n(id, unit), hundredth(&p[key]));
            }
            // Only this one measures in both directions.
            put(n("energy_export", "kWh"), if uiid == 294 { hundredth(&p["totalReverseKwh"]) } else { Value::Null });
        }
        19 => {
            let word = num(&p["state"]).and_then(|v| STEPS.get(v as usize).copied()).filter(|w| !w.is_empty());
            put(list("intensity", &["low", "medium", "high"]), json!(word));
            put(named("Water tank is empty", bool("water_empty")), json!(num(&p["water"]).map(|v| v == 0.)));
        }
        1770 => {
            put(n("temperature", "°C"), hundredth(&p["temperature"]));
            put(n("humidity", "%"), hundredth(&p["humidity"]));
        }
        2026 | 7002 => put(bool("motion"), yes(&p["motion"])),
        3026 | 7003 => put(bool("contact"), yes(&p["lock"])),
        4026 => put(bool("leak"), yes(&p["water"])),
        5026 => put(bool("smoke"), yes(&p["smoke"])),
        _ => {}
    }
    if matches!(uiid, 15 | 18 | 19) {
        put(n("temperature", "°C"), json!(num(&p["currentTemperature"]).or(num(&p["temperature"]))));
        put(n("humidity", "%"), json!(num(&p["currentHumidity"]).or(num(&p["humidity"]))));
    }
    if uiid >= 1000 {
        put(n("battery", "%"), json!(num(&p["battery"])));
    }
    if light {
        let shown = lit(p).unwrap_or("white");
        let (brightness, tint) = match uiid {
            22 if num(&p["zyx_mode"]) == Some(1.) => (Value::Null, json!("#ffffff")),
            22 => (Value::Null, hex(&p["channel2"], &p["channel3"], &p["channel4"])),
            33 | 59 => (json!(num(&p["bright"])), hex(&p["colorR"], &p["colorG"], &p["colorB"])),
            36 => (json!(num(&p["bright"])), Value::Null),
            52 => (percent(&p["channel0"], 10.), Value::Null),
            57 => (percent(&p["channel0"], 25.), Value::Null),
            // It goes on telling its last colour. A scene is white or has a colour of its own.
            103 | 104 | 135 | 136 => (json!(num(&p[shown]["br"])), hex(&p[shown]["r"], &p[shown]["g"], &p[shown]["b"])),
            3258 => {
                // A message about nothing else does not say in which of the two it shines.
                let rgb = p["colorMode"] == "rgb" || p["colorMode"].is_null() && p["cctBrightness"].is_null();
                let key = if rgb { "rgbBrightness" } else { "cctBrightness" };
                // In white it goes on telling the colour it had, and the other way round.
                let hs = if p["colorMode"] == "cct" { Value::Null } else { json!([p["hue"], p["saturation"]]) };
                (json!(num(&p[key])), color("hs", &hs).unwrap_or_default())
            }
            _ => (json!(num(&p["brightness"])), Value::Null),
        };
        put(n("brightness", "%").writable().range(if uiid == 36 { 10. } else { 1. }, 100.), brightness);
        put(Capability { kind: "text".into(), ..n("color", "").writable() }, tint);
        // One counts how warm it is, the others how cold.
        let cold = match uiid {
            52 => num(&p["channel1"]).map(|v| 1. - v / 255.),
            3258 if p["colorMode"] == "rgb" => None,
            _ => num(&p["colorTemp"]).map(|v| v / 100.),
        };
        let kelvins = cold.map(|c| (WARM.0 + c.clamp(0., 1.) * (WARM.1 - WARM.0)).round());
        put(n("color_temp", "K").writable().range(WARM.0, WARM.1), json!(kelvins));
    }
    out
}

/// The changed `params` for one change.
fn request(d: &Device, cap: &str, value: &Value) -> Result<Value> {
    let c = &d.config;
    let uiid = c["uiid"].as_i64().unwrap_or_default();
    let on = if value == true { "on" } else { "off" };
    let v = value.as_f64().unwrap_or(0.);
    let bright = d.state.get("brightness").and_then(Value::as_f64).unwrap_or(100.).round() as i64;
    let word = value.as_str().unwrap_or_default();
    let outlets = |all: &[(usize, bool)]| -> Value {
        let all: Vec<Value> = all.iter().map(|(i, on)| json!({"switch": if *on { "on" } else { "off" }, "outlet": i})).collect();
        json!({"switches": all})
    };
    let colored = colourful(&d.state, c["mode"] == "color" || c["mode"] == "rgb");
    Ok(match (uiid, cap) {
        (34, "light") => outlets(&[(0, value == true)]),
        // The first of the three starts the fan, the others make it faster.
        (34, "fan_mode") => outlets(&[(1, word != "off"), (2, word == "medium"), (3, word == "high")]),
        (17, "on") => json!({"fan": on}),
        (17, "fan_mode") => json!({"speed": SPEEDS.iter().find(|(_, ours)| *ours == word).context(GONE)?.0}),
        (17, "mode") => json!({"mode": word}),
        (17, "swing_mode") => json!({"shake": word}),
        (19, "intensity") => json!({"state": STEPS.iter().position(|w| *w == word).context(GONE)?}),
        (22 | 52 | 57, "on") => json!({"state": on}),
        (_, id) if channel(id).0 == "on" => match c["many"] == true {
            true => outlets(&[(channel(id).1, value == true)]),
            false => json!({"switch": on}),
        },
        (52, "brightness") => json!({"channel0": level(v, 10.)}),
        (57, "brightness") => json!({"channel0": level(v, 25.)}),
        (33 | 59, "brightness") => json!({"mode": 1, "bright": v.round() as i64}),
        (36, "brightness") => json!({"bright": v.max(10.).round() as i64}),
        (103 | 104 | 135 | 136, "brightness") => {
            let mut all = json!({"switch": "on", "ltype": if colored { "color" } else { "white" }});
            all[if colored { "color" } else { "white" }] = match colored {
                true => {
                    let [r, g, b] = d.state.get("color").and_then(rgb).unwrap_or([255; 3]);
                    json!({"br": v.round() as i64, "r": r, "g": g, "b": b})
                }
                false => json!({"br": v.round() as i64, "ct": num(&c["ct"]).unwrap_or(128.) as i64}),
            };
            all
        }
        (3258, "brightness") if colored => json!({"switch": "on", "rgbBrightness": v.round() as i64}),
        (3258, "brightness") => json!({"switch": "on", "cctBrightness": v.round() as i64}),
        (_, "brightness") => json!({"switch": "on", "brightness": v.round() as i64}),
        (_, "color_temp") => {
            let cold = ((v - WARM.0) / (WARM.1 - WARM.0)).clamp(0., 1.);
            match uiid {
                52 => json!({"channel1": ((1. - cold) * 255.).round().to_string()}),
                3258 => json!({"switch": "on", "colorMode": "cct", "cctBrightness": bright, "colorTemp": (cold * 100.).round() as i64}),
                _ => json!({"switch": "on", "colorTemp": (cold * 100.).round() as i64}),
            }
        }
        (_, "color") => {
            let all = rgb(value).context("Use a color such as #ff8000.")?;
            let [r, g, b] = all;
            match uiid {
                // White has lamps of its own.
                22 if all == [255; 3] => {
                    json!({"channel0": "255", "channel1": "255", "channel2": "0", "channel3": "0", "channel4": "0", "zyx_mode": 1, "type": "middle"})
                }
                22 => {
                    let [r, g, b] = all.map(|v| v.to_string());
                    json!({"channel0": "0", "channel1": "0", "channel2": r, "channel3": g, "channel4": b, "zyx_mode": 2, "type": "middle"})
                }
                33 | 59 => json!({"mode": 1, "light_type": 1, "colorR": r, "colorG": g, "colorB": b}),
                3258 => {
                    let hs = color_command("hs", all);
                    let part = |k: &str| hs[k].as_f64().unwrap_or(0.).round() as i64;
                    json!({"switch": "on", "colorMode": "rgb", "rgbBrightness": bright, "hue": part("h").min(359), "saturation": part("s")})
                }
                _ => json!({"switch": "on", "ltype": "color", "color": {"br": bright, "r": r, "g": g, "b": b}}),
            }
        }
        _ => bail!(GONE),
    })
}
/// `on_3` is the third channel, which eWeLink calls 2.
fn channel(id: &str) -> (&str, usize) {
    match id.rsplit_once('_').and_then(|(base, n)| Some((base, n.parse::<usize>().ok()?))) {
        Some((base, n)) => (base, n.saturating_sub(1)),
        None => (id, 0),
    }
}

/// In which way a lamp shines. A message about nothing else does not say so, but it is about that one.
fn lit(p: &Value) -> Option<&str> {
    p["ltype"].as_str().or(p["colorMode"].as_str()).or(match (p["white"]["br"].is_null(), p["color"]["br"].is_null()) {
        (true, false) => Some("color"),
        (false, true) => Some("white"),
        _ => None,
    })
}
/// How a lamp shines, which an order for its brightness has to say again. An update may have only one of them, or none.
fn shines(p: &Value) -> impl Iterator<Item = (String, Value)> {
    // A scene of the app is white too, or has a colour of its own.
    let scene = lit(p).filter(|way| p[*way].is_object() && !["white", "color"].contains(way));
    let mode = scene.map(|way| if p[way]["r"].is_null() { "white" } else { "color" }).or(lit(p));
    let ct = scene.map(|way| &p[way]["ct"]).filter(|ct| !ct.is_null()).unwrap_or(&p["white"]["ct"]);
    [("mode", json!(mode)), ("ct", ct.clone())].into_iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.into(), v))
}

/// What it does not shine with, and goes on telling.
fn unlit(config: &Map<String, Value>) -> Option<&'static str> {
    match config.get("mode")?.as_str()? {
        "cct" | "white" => Some("color"),
        "rgb" | "color" => Some("color_temp"),
        _ => None,
    }
}

/// A probe that was pulled out: its last word is not how warm it is now.
fn pulled(p: &Value) -> impl Iterator<Item = (String, Value)> {
    let of = [("temperature", "currentTemperature"), ("humidity", "currentHumidity")];
    of.into_iter().filter(|(_, key)| p[*key] == "unavailable").map(|(id, _)| (id.into(), Value::Null))
}

fn thing(item: &Value) -> Option<Thing> {
    // The third type is a group, whose members are listed as well.
    if !matches!(item["itemType"].as_i64(), Some(1 | 2)) {
        return None;
    }
    let (d, p) = (&item["itemData"], &item["itemData"]["params"]);
    let uiid = d["extra"]["uiid"].as_i64()?;
    let mut t = Thing::new(d["deviceid"].as_str()?, d["name"].as_str().unwrap_or("eWeLink"), kind(uiid));
    if t.kind == "valve" {
        t.kind = tap(&t.name).into()
    }
    let model = format!("{} {}", d["brandName"].as_str().unwrap_or_default(), d["productModel"].as_str().unwrap_or_default());
    t.model = Some(model.trim().to_string()).filter(|m| !m.is_empty());
    t.online = d["online"] == true;
    for (cap, value) in says(uiid, p) {
        // A lamp says nothing of its colours while it shines white, and nothing of its white while it shines in colour.
        if matches!((uiid, cap.id.as_str()), (22 | 33 | 59 | 104 | 136 | 3258, "color") | (3258, "color_temp")) {
            t.can(cap.clone());
        }
        t.says(cap, value);
    }
    t.config = Map::from_iter([("uiid".into(), json!(uiid)), ("many".into(), json!(p["switches"].is_array()))]);
    t.config.extend(shines(p));
    t.state.extend(pulled(p));
    if let Some(unlit) = unlit(&t.config).filter(|cap| t.caps.iter().any(|c| c.id == *cap)) {
        t.state.insert(unlit.into(), Value::Null);
    }
    (!t.caps.is_empty()).then_some(t)
}

/// A message of the WebSocket.
fn heard(kinds: &HashMap<String, i64>, message: &Value) -> Option<Change> {
    let key = message["deviceid"].as_str()?;
    match message["action"].as_str()? {
        "update" => {
            let mut state: Map<_, _> =
                says(*kinds.get(key)?, &message["params"]).into_iter().filter(|(_, v)| !v.is_null()).map(|(c, v)| (c.id, v)).collect();
            let config = Map::from_iter(shines(&message["params"]));
            state.extend(pulled(&message["params"]));
            if let Some(unlit) = unlit(&config) {
                state.insert(unlit.into(), Value::Null);
            }
            if !config.is_empty() {
                return Some(Change::Is(Thing { state, config, ..Thing::new(key, "", "") }));
            }
            // Half of what makes the speed of a fan says nothing by itself, also not beside its lamp.
            let outlets = message["params"]["switches"].as_array();
            let turns = kinds.get(key) == Some(&34) && outlets.into_iter().flatten().any(|s| s["outlet"] != 0) && !state.contains_key("fan_mode");
            let half = turns || state.is_empty() && outlets.is_some();
            if half { Some(Change::Look) } else { (!state.is_empty()).then(|| Change::Says { key: key.into(), state }) }
        }
        "sysmsg" => message["params"]["online"].is_boolean().then_some(Change::Look),
        _ => None,
    }
}

impl EWeLink {
    fn at(&self, link: &Link, what: &str) -> Result<String> {
        let region = link.get("region");
        ensure!(matches!(region, "cn" | "as" | "us" | "eu"), "Paste the whole address of the page you ended up at.");
        let end = if region == "cn" { "cn" } else { "cc" };
        Ok(self.api.clone().unwrap_or(format!("https://{region}-{what}.coolkit.{end}")))
    }
    async fn send(&self, http: &Client, link: &Link, path: &str, body: Value) -> Result<Value> {
        let (url, body) = (format!("{}{path}", self.at(link, "apia")?), body.to_string());
        // Without a token yet, or with an old one, it is the app that asks.
        let who = if path.starts_with("/v2/user/") {
            format!("Sign {}", sign(link.get("secret"), &body))
        } else {
            format!("Bearer {}", link.get("access"))
        };
        let r = http.post(url).header("x-ck-appid", link.get("client")).header("authorization", who).header("content-type", "application/json");
        data(json(r.body(body)).await?)
    }
    async fn things(&self, http: &Client, link: &Link) -> Result<Vec<Value>> {
        let (url, mut all) = (self.at(link, "apia")?, vec![]);
        // Where to go on is not how many there were, but the number of a thing in the app's order, which may be below zero.
        let mut from = String::new();
        for _ in 0..20 {
            let r = http.get(format!("{url}/v2/device/thing?num=30{from}")).bearer_auth(link.get("access"));
            let answer = data(json(r.header("x-ck-appid", link.get("client"))).await?)?;
            let some = answer["thingList"].as_array().cloned().unwrap_or_default();
            let (full, last) = (some.len() == 30, some.last().and_then(|t| t["index"].as_i64()));
            let before = all.len();
            for t in some {
                let same = |o: &Value| o["index"] == t["index"] && o["itemData"]["deviceid"] == t["itemData"]["deviceid"];
                if !all.iter().any(same) {
                    all.push(t)
                }
            }
            let Some(last) = last.filter(|_| full && all.len() > before) else { break };
            from = format!("&beginIndex={last}");
            // Twice a second is the most that is allowed.
            sleep(Duration::from_millis(600)).await;
        }
        Ok(all)
    }
}

#[async_trait]
impl Maker for EWeLink {
    fn about(&self) -> About {
        let needs = vec![ask("client", "App ID"), secret("secret", "App Secret"), ask("redirect", "Return address")];
        About { id: "ewelink", name: "eWeLink / SONOFF", cloud: true, kind: "switch", needs, mdns: None }
    }
    async fn connect(&self, _: &Client, link: &Link) -> Result<Step> {
        let (client, seq) = (link.get("client"), now_ms().to_string());
        let nonce: String = new_id().chars().filter(char::is_ascii_alphanumeric).take(8).collect();
        let query = [
            ("state", link.id.as_str()),
            ("clientId", client),
            ("authorization", &sign(link.get("secret"), &format!("{client}_{seq}"))),
            ("seq", &seq),
            ("redirectUrl", link.get("redirect")),
            ("nonce", &nonce),
            ("grantType", "authorization_code"),
            ("showQRCode", "false"),
        ];
        let url = reqwest::Url::parse_with_params("https://c2ccdn.coolkit.cc/oauth/index.html", query)?.to_string();
        Ok(Step::Agree { url, code: None, keys: Map::new() })
    }
    async fn finish(&self, http: &Client, link: &Link, code: &str) -> Result<Option<Map<String, Value>>> {
        if code.is_empty() {
            return Ok(None);
        }
        let body = json!({"code": code, "redirectUrl": link.get("redirect"), "grantType": "authorization_code"});
        let v = self.send(http, link, "/v2/user/oauth/token", body).await?;
        let (access, refresh) = (v["accessToken"].as_str().context(SIGN_IN)?, v["refreshToken"].as_str().context(SIGN_IN)?);
        let until = v["atExpiredTime"].as_i64().unwrap_or(now_ms() + 30 * 86_400_000).saturating_sub(86_400_000);
        Ok(json!({"access": access, "refresh": refresh, "until": until, "region": link.get("region")}).as_object().cloned())
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        let v = self.send(http, link, "/v2/user/refresh", json!({"rt": link.get("refresh")})).await?;
        tokens(&json!({"access_token": v["at"], "refresh_token": v["rt"], "expires_in": 29 * 86_400}))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        Ok(self.things(http, link).await?.iter().filter_map(thing).collect())
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let body = json!({"type": 1, "id": d.key, "params": request(d, cap, value)?});
        self.send(http, link, "/v2/device/thing/status", body).await.map(drop)
    }
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        // Not at the same moment as the first question for the states.
        sleep(Duration::from_secs(2)).await;
        let kinds = |all: &[Value]| {
            let one = |i: &Value| Some((i["itemData"]["deviceid"].as_str()?.to_string(), i["itemData"]["extra"]["uiid"].as_i64()?));
            all.iter().filter_map(one).collect::<HashMap<_, _>>()
        };
        let all = self.things(http, link).await?;
        let (mut known, mut asked) = (kinds(&all), now_ms());
        // shortcut: the account's own key is only known from a device of its own, whoever has only shared ones waits for the next question
        let me = all.iter().find(|i| i["itemType"] == 1).and_then(|i| i["itemData"]["apikey"].as_str()).context(GONE)?;
        let api = self.at(link, "dispa")?;
        let server = json(http.get(format!("{api}/dispatch/app")).bearer_auth(link.get("access"))).await?;
        let (domain, port) = (server["domain"].as_str().unwrap_or_default(), server["port"].as_u64().unwrap_or(443));
        let url = format!("{}://{domain}:{port}/api/ws", if api.starts_with("http://") { "ws" } else { "wss" });
        // It is about to get the token.
        let mut ws = cloud_socket(theirs(&url, &api, &["coolkit.cc", "coolkit.cn"])?).await?;
        let now = now_ms();
        let nonce: String = new_id().chars().filter(char::is_ascii_alphanumeric).take(8).collect();
        let hello = json!({
            "action": "userOnline", "version": 8, "ts": now / 1000, "at": link.get("access"), "userAgent": "app",
            "apikey": me, "appid": link.get("client"), "nonce": nonce, "sequence": now.to_string()
        });
        ws.send(Message::text(hello.to_string())).await?;
        // It wants a ping that often, whatever else is said.
        let (mut pause, mut pinged) = (90, tokio::time::Instant::now());
        loop {
            let message = match tokio::time::timeout_at(pinged + Duration::from_secs(pause), ws.next()).await {
                Err(_) => {
                    ws.send(Message::text("ping")).await?;
                    pinged = tokio::time::Instant::now();
                    // Whoever does not answer a ping is gone.
                    timeout(Duration::from_secs(20), ws.next()).await.context(SILENT)?
                }
                Ok(m) => m,
            };
            let Message::Text(text) = message.context(SILENT)?? else { continue };
            let Ok(said) = serde_json::from_str::<Value>(&text) else { continue };
            if let Some(seconds) = said["config"]["hbInterval"].as_u64() {
                pause = seconds.clamp(20, 600) + 7;
            }
            ensure!(said["error"].as_i64().is_none_or(|e| e == 0), SIGN_IN);
            // Bought since then.
            if said["deviceid"].as_str().is_some_and(|id| !known.contains_key(id)) && now_ms() - asked > 600_000 {
                (known, asked) = (kinds(&self.things(http, link).await?), now_ms());
            }
            if let Some(change) = heard(&known, &said) {
                tx.send(change).await?;
            }
        }
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(300)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            link_tests::{add, given, until},
            tests::served,
        },
        *,
    };
    use axum::{
        Json,
        extract::ws::{Message as Said, WebSocketUpgrade},
        http::{HeaderMap, Uri},
        routing::get,
    };

    #[test]
    fn what_a_refusal_means() {
        assert_eq!(data(json!({"error": 0, "data": {"at": "t"}})).unwrap(), json!({"at": "t"}));
        for (code, says) in [
            (401, SIGN_IN),
            (402, SIGN_IN),
            (405, "expired"),
            (407, "App Secret"),
            (412, "next month"),
            (4002, "not connected"),
            (500, "Try again later"),
        ] {
            assert!(data(json!({"error": code})).unwrap_err().to_string().contains(says), "{code}");
        }
    }

    #[tokio::test]
    async fn an_answer_that_is_no_object_holds_no_devices() {
        for nonsense in [json!([]), json!("busy"), json!(7), json!({"error": 0, "data": []}), json!({"error": 0, "data": "busy"})] {
            let refused = nonsense["error"].is_null();
            let api = served(axum::Router::new().fallback(move || async move { Json(nonsense) })).await;
            let link = Link { keys: given(&[("region", "eu")]), ..Default::default() };
            let found = EWeLink { api: Some(api) }.list(&Client::new(), &link).await.map(|all| all.len()).ok();
            assert_eq!(found, (!refused).then_some(0));
        }
    }

    #[test]
    fn every_number_of_a_kind_is_shown_as_what_it_is() {
        let switches = || json!({"switches": [{"switch": "on", "outlet": 0}, {"switch": "on", "outlet": 1}, {"switch": "on", "outlet": 2}, {"switch": "on", "outlet": 3}]});
        for (uiid, params, what, state) in [
            (3, switches(), "plug", json!({"on": true, "on_2": true, "on_3": true})),
            (4, switches(), "plug", json!({"on": true, "on_2": true, "on_3": true, "on_4": true})),
            (34, switches(), "freshener", json!({"light": true, "fan_mode": "high"})),
            (
                17,
                json!({"fan": "on", "speed": "moderate", "mode": "natural", "shake": "off"}),
                "freshener",
                json!({"on": true, "fan_mode": "medium", "mode": "natural", "swing_mode": "off"}),
            ),
            (19, json!({"switch": "on", "state": 3, "water": 0}), "freshener", json!({"on": true, "intensity": "high", "water_empty": true})),
            (18, json!({"temperature": "21", "humidity": "40"}), "climate_sensor", json!({"temperature": 21.0, "humidity": 40.0})),
            (102, json!({"switch": "on"}), "contact", json!({"contact": true})),
            (2026, json!({"motion": 1, "battery": 90}), "motion", json!({"motion": true, "battery": 90.0})),
            (4026, json!({"water": 1, "battery": 90}), "leak", json!({"leak": true, "battery": 90.0})),
            (5026, json!({"smoke": 0, "battery": 90}), "smoke", json!({"smoke": false, "battery": 90.0})),
            (
                294,
                json!({"switches": [], "power": 1, "voltage": 23_000, "current": 5, "totalKwh": 100, "totalReverseKwh": 250}),
                "plug",
                json!({"power": 0.01, "voltage": 230.0, "current": 0.05, "energy": 1.0, "energy_export": 2.5}),
            ),
            (22, json!({"state": "on", "zyx_mode": 1}), "light", json!({"on": true, "color": "#ffffff"})),
            (
                22,
                json!({"state": "on", "zyx_mode": 2, "channel2": "255", "channel3": "128", "channel4": "0"}),
                "light",
                json!({"on": true, "color": "#ff8000"}),
            ),
            (
                59,
                json!({"switch": "on", "bright": 40, "colorR": 0, "colorG": 0, "colorB": 255}),
                "light",
                json!({"on": true, "brightness": 40.0, "color": "#0000ff"}),
            ),
            (36, json!({"switch": "on", "bright": 40}), "light", json!({"on": true, "brightness": 40.0})),
            (57, json!({"state": "on", "channel0": "25"}), "light", json!({"on": true, "brightness": 1.0})),
            (
                3258,
                json!({"switch": "on", "colorMode": "rgb", "rgbBrightness": 70, "hue": 120, "saturation": 100}),
                "light",
                json!({"on": true, "brightness": 70.0, "color": "#00ff00", "color_temp": null}),
            ),
            (
                3258,
                json!({"switch": "on", "colorMode": "cct", "cctBrightness": 60, "colorTemp": 0}),
                "light",
                json!({"on": true, "brightness": 60.0, "color_temp": 2700.0, "color": null}),
            ),
        ] {
            let (now, d) = made(uiid, params);
            assert_eq!((d.kind.as_str(), &now), (what, &state), "{uiid}");
        }
        // In white it goes on telling the colour it had, and says so when it changes.
        let both = |mode: &str| json!({"switch": "on", "colorMode": mode, "cctBrightness": 70, "rgbBrightness": 20, "colorTemp": 50, "hue": 0, "saturation": 100});
        let tells = |now: &Map<String, Value>| ["color", "color_temp"].map(|k| now.get(k).is_some_and(|v| !v.is_null()));
        let full = |mode: &str| made(3258, both(mode)).0.as_object().map(tells);
        assert_eq!((full("cct"), full("rgb")), (Some([false, true]), Some([true, false])));
        let kinds = HashMap::from([("d".to_string(), 3258)]);
        let Some(Change::Is(t)) = heard(&kinds, &json!({"action": "update", "deviceid": "d", "params": both("cct")})) else { panic!() };
        assert_eq!((&t.state["color"], t.state["brightness"].as_f64()), (&Value::Null, Some(70.)));
        let short = json!({"action": "update", "deviceid": "d", "params": {"switch": "on", "rgbBrightness": 25}});
        let Some(Change::Says { state, .. }) = heard(&kinds, &short) else { panic!() };
        let dimmed = json!({"action": "update", "deviceid": "lamp", "params": {"color": {"br": 25, "r": 255, "g": 0, "b": 0}}});
        let Some(Change::Is(Thing { state: red, config, .. })) = heard(&HashMap::from([("lamp".to_string(), 104)]), &dimmed) else { panic!() };
        assert_eq!((&red["brightness"], &red["color"]), (&json!(25.0), &json!("#ff0000")));
        // And its brightness is that of the colour from now on.
        assert_eq!(config["mode"], "color");
        assert_eq!(state["brightness"], 25.);
        let slow =
            |second: &str| json!({"switches": [{"switch": "on", "outlet": 1}, {"switch": second, "outlet": 2}, {"switch": "off", "outlet": 3}]});
        assert_eq!(["off", "on"].map(|w| made(34, slow(w)).0["fan_mode"].clone()), ["low", "medium"]);
    }

    #[test]
    fn what_each_lamp_and_fan_is_told() {
        let sent = |uiid: i64, params: Value, cap: &str, value: Value| request(&made(uiid, params).1, cap, &value);
        let fan = || json!({"fan": "on"});
        for (uiid, params, cap, value, order) in [
            (34, json!({"switches": [{"switch": "off", "outlet": 0}]}), "light", json!(true), json!({"switches": [{"switch": "on", "outlet": 0}]})),
            (17, fan(), "on", json!(false), json!({"fan": "off"})),
            (17, fan(), "fan_mode", json!("high"), json!({"speed": "fast"})),
            (17, fan(), "mode", json!("sleep"), json!({"mode": "sleep"})),
            (17, fan(), "swing_mode", json!("on"), json!({"shake": "on"})),
            (19, json!({"switch": "on"}), "intensity", json!("medium"), json!({"state": 2})),
            (52, json!({"state": "on"}), "brightness", json!(1), json!({"channel0": "10"})),
            (52, json!({"state": "on"}), "color_temp", json!(2700), json!({"channel1": "255"})),
            (59, json!({"switch": "on"}), "brightness", json!(30), json!({"mode": 1, "bright": 30})),
            (59, json!({"switch": "on"}), "color", json!("#010203"), json!({"mode": 1, "light_type": 1, "colorR": 1, "colorG": 2, "colorB": 3})),
            (36, json!({"switch": "on"}), "brightness", json!(1), json!({"bright": 10})),
            (1258, json!({"switch": "on"}), "brightness", json!(30), json!({"switch": "on", "brightness": 30})),
            (3258, json!({"switch": "on", "colorMode": "rgb"}), "brightness", json!(30), json!({"switch": "on", "rgbBrightness": 30})),
            (3258, json!({"switch": "on", "colorMode": "cct"}), "brightness", json!(30), json!({"switch": "on", "cctBrightness": 30})),
            (
                3258,
                json!({"switch": "on", "colorMode": "cct", "cctBrightness": 40}),
                "color_temp",
                json!(6500),
                json!({"switch": "on", "colorMode": "cct", "cctBrightness": 40, "colorTemp": 100}),
            ),
            (
                3258,
                json!({"switch": "on", "colorMode": "cct", "cctBrightness": 40}),
                "color",
                json!("#00ff00"),
                json!({"switch": "on", "colorMode": "rgb", "rgbBrightness": 40, "hue": 120, "saturation": 100}),
            ),
            (
                22,
                json!({"state": "on"}),
                "color",
                json!("#ffffff"),
                json!({"channel0": "255", "channel1": "255", "channel2": "0", "channel3": "0", "channel4": "0", "zyx_mode": 1, "type": "middle"}),
            ),
            (
                22,
                json!({"state": "on"}),
                "color",
                json!("#ff8000"),
                json!({"channel0": "0", "channel1": "0", "channel2": "255", "channel3": "128", "channel4": "0", "zyx_mode": 2, "type": "middle"}),
            ),
        ] {
            assert_eq!(sent(uiid, params, cap, value).unwrap(), order, "{uiid} {cap}");
        }
        assert_eq!(sent(1, json!({"switch": "on"}), "volume", json!(3)).unwrap_err().to_string(), GONE);
        assert!(sent(104, json!({"switch": "on"}), "color", json!("reddish")).unwrap_err().to_string().contains("#ff8000"));
    }

    /// An account with a lamp behind thirty groups: signing in, the list in pages, what the lamp says by itself, and an order.
    #[tokio::test]
    async fn an_account_from_the_first_page_to_an_order() {
        let orders = Arc::new(Mutex::new(vec![]));
        let seen = orders.clone();
        let post = move |uri: Uri, headers: HeaderMap, body: String| async move {
            assert_eq!(headers["x-ck-appid"], "app");
            let who = headers["authorization"].to_str().unwrap().to_string();
            let v: Value = serde_json::from_str(&body).unwrap();
            Json(match uri.path() {
                "/v2/user/oauth/token" => {
                    assert_eq!(who, format!("Sign {}", sign("s3cret", &body)));
                    assert_eq!(v, json!({"code": "c0de", "redirectUrl": "https://return.example/", "grantType": "authorization_code"}));
                    json!({"error": 0, "data": {"accessToken": "old", "refreshToken": "r1", "atExpiredTime": 1}})
                }
                "/v2/user/refresh" => {
                    assert_eq!((who, &v["rt"]), (format!("Sign {}", sign("s3cret", &body)), &json!("r1")));
                    json!({"error": 0, "data": {"at": "new", "rt": "r2"}})
                }
                "/v2/device/thing/status" => {
                    assert_eq!(who, "Bearer new");
                    seen.lock().unwrap().push(v);
                    json!({"error": 0, "data": {}})
                }
                other => panic!("{other}"),
            })
        };
        let list = |uri: Uri| async move {
            let lamp = json!({"itemType": 1, "itemData": {"name": "Desk", "deviceid": "1000000001", "apikey": "me", "extra": {"uiid": 104}, "online": true,
                "params": {"switch": "on", "ltype": "white", "white": {"br": 50, "ct": 10}}}});
            let group = |i: i64| json!({"itemType": 3, "index": i});
            let some = match uri.query().unwrap() {
                "num=30" => (-5..25).map(group).collect(),
                "num=30&beginIndex=24" => vec![group(24), lamp],
                other => panic!("{other}"),
            };
            Json(json!({"error": 0, "data": {"thingList": some}}))
        };
        let talk = |up: WebSocketUpgrade| async move {
            up.on_upgrade(|mut ws| async move {
                let Some(Ok(Said::Text(hello))) = ws.recv().await else { panic!() };
                let hello: Value = serde_json::from_str(&hello).unwrap();
                assert_eq!((&hello["action"], &hello["at"], &hello["apikey"]), (&json!("userOnline"), &json!("new"), &json!("me")));
                let red = json!({"action": "update", "deviceid": "1000000001", "params": {"ltype": "color", "color": {"br": 20, "r": 255, "g": 0, "b": 0}}});
                for said in ["pong".into(), json!({"error": 0, "config": {"hbInterval": 90}}).to_string(), red.to_string()] {
                    ws.send(Said::Text(said.into())).await.unwrap();
                }
                std::future::pending::<()>().await
            })
        };
        let at = Arc::new(OnceLock::new());
        let named = at.clone();
        let dispatch = move || async move { Json(json!({"domain": "127.0.0.1", "port": named.get().unwrap()})) };
        let app = axum::Router::new()
            .route("/v2/device/thing", get(list))
            .route("/dispatch/app", get(dispatch))
            .route("/api/ws", get(talk))
            .fallback(axum::routing::post(post));
        let api = served(app).await;
        at.set(reqwest::Url::parse(&api).unwrap().port().unwrap()).unwrap();

        let hub = Hub::new(crate::db::Db::memory(), std::env::temp_dir()).unwrap();
        let made = Made::new(&hub, Box::new(EWeLink { api: Some(api) })).unwrap();
        hub.add_adapter(made.clone());
        let answers = [("client", "app"), ("secret", "s3cret"), ("redirect", "https://return.example/")];
        let page = made.connect(&hub, None, given(&answers)).await.unwrap();
        let id = page["id"].as_str().unwrap();
        let agree: HashMap<String, String> = reqwest::Url::parse(page["url"].as_str().unwrap()).unwrap().query_pairs().into_owned().collect();
        assert_eq!((agree["state"].as_str(), agree["redirectUrl"].as_str()), (id, "https://return.example/"));
        assert_eq!(agree["authorization"], sign("s3cret", &format!("app_{}", agree["seq"])));
        assert_eq!(made.finish(&hub, id, "").await.unwrap()["waiting"], true);
        assert!(made.finish(&hub, id, "c0de").await.unwrap_err().to_string().contains("whole address"), "only the page knows the region");
        let back = format!("https://return.example/?code=c0de&region=eu&state={id}");
        assert_eq!(made.finish(&hub, id, &back).await.unwrap()["found"], 1);

        let id = add(&hub, "ewelink", "1000000001").await.id;
        let lamp = until(&hub, &id, |d| d.state.contains_key("color")).await;
        assert_eq!((&lamp.state["color"], &lamp.state["brightness"], &lamp.state["on"]), (&json!("#ff0000"), &json!(20.0), &json!(true)));
        // It has turned red by itself, so its brightness is now that of the colour.
        hub.command(&id, "brightness", json!(80)).await.unwrap();
        let order =
            json!({"type": 1, "id": "1000000001", "params": {"switch": "on", "ltype": "color", "color": {"br": 80, "r": 255, "g": 0, "b": 0}}});
        assert_eq!(std::mem::take(&mut *orders.lock().unwrap()), [order]);
        // The cloud still calls it white. A colour and a brightness right after each other are both for the colour.
        until(&hub, &id, |d| d.config["mode"] == "white").await;
        hub.command(&id, "color", json!("#00ff00")).await.unwrap();
        hub.command(&id, "brightness", json!(30)).await.unwrap();
        let last = orders.lock().unwrap().pop().unwrap();
        assert_eq!(last["params"], json!({"switch": "on", "ltype": "color", "color": {"br": 30, "r": 0, "g": 255, "b": 0}}));
    }

    /// The examples of the documentation.
    #[test]
    fn requests_are_signed_as_published() {
        assert_eq!(sign("abc", "ABC_123"), "v1+mfNY2ukxswM8sZOTg99srZsVnUVv9DGXeav1096M=");
        let body = r#"{"email":"1234@gmail.com","password":"12345678","countryCode":"+1"}"#;
        assert_eq!(sign("OdPuCZ4PkPPi0rVKRVcGmll2NM6vVk0c", body), "ttZ/gluzqrafvGonjMD20p4//arW6KoZKbo1SOMEzCA=");
    }

    fn made(uiid: i64, params: Value) -> (Value, Device) {
        let item =
            json!({"itemType": 1, "itemData": {"name": "It", "deviceid": "1000000001", "extra": {"uiid": uiid}, "online": true, "params": params}});
        let t = thing(&item).unwrap();
        let d = json!({"id": "d", "name": "", "kind": t.kind, "adapter": "ewelink", "key": t.key, "config": t.config, "capabilities": t.caps, "state": t.state});
        (Value::Object(t.state), serde_json::from_value(d).unwrap())
    }

    #[test]
    fn readings() {
        let is = |uiid: i64, params: Value, state: Value| assert_eq!(made(uiid, params).0, state, "{uiid}");
        let four = json!({"switches": [{"switch": "on", "outlet": 0}, {"switch": "off", "outlet": 1}, {"switch": "on", "outlet": 2}, {"switch": "on", "outlet": 3}]});
        is(1, json!({"switch": "on", "startup": "off"}), json!({"on": true}));
        is(2, four.clone(), json!({"on": true, "on_2": false}));
        is(77, four.clone(), json!({"on": true}));
        is(34, four, json!({"light": true, "fan_mode": "off"}));
        is(
            5,
            json!({"switch": "on", "power": "12.50", "voltage": "229.10", "current": "0.05"}),
            json!({"on": true, "power": 12.5, "voltage": 229.1, "current": 0.05}),
        );
        let meter = json!({"switches": [{"switch": "on", "outlet": 0}], "current": 100, "voltage": 22000, "power": 22000, "totalKwh": 1_000_000, "totalReverseKwh": 5});
        let all = json!({"on": true, "current": 1.0, "voltage": 220.0, "power": 220.0, "energy": 10000.0});
        is(283, meter, all);
        is(
            1770,
            json!({"temperature": "2558", "humidity": "5211", "battery": 100}),
            json!({"temperature": 25.58, "humidity": 52.11, "battery": 100.0}),
        );
        is(3026, json!({"battery": 50, "lock": 1}), json!({"contact": true, "battery": 50.0}));
        is(
            15,
            json!({"switch": "off", "currentTemperature": "unavailable", "currentHumidity": "40"}),
            json!({"on": false, "temperature": null, "humidity": 40.0}),
        );
        // It goes on telling the colour it had.
        let white = json!({"switch": "on", "ltype": "white", "white": {"br": 50, "ct": 128}, "color": {"br": 9, "r": 255, "g": 0, "b": 0}});
        is(104, white, json!({"on": true, "brightness": 50.0, "color": null}));
        let scene = |of: Value| json!({"ltype": "nightLight", "nightLight": of, "color": {"br": 9, "r": 255, "g": 0, "b": 0}});
        is(104, scene(json!({"br": 5, "ct": 0})), json!({"brightness": 5.0, "color": null}));
        is(104, scene(json!({"br": 5, "r": 0, "g": 0, "b": 255})), json!({"brightness": 5.0, "color": "#0000ff"}));
        let white = |ct: Value| json!({"ltype": "nightLight", "nightLight": {"br": 60, "ct": ct}, "white": {"br": 90, "ct": 220}});
        let ct = |p: Value| shines(&p).find(|(k, _)| k == "ct").unwrap().1;
        assert_eq!((ct(white(json!(20))), ct(white(Value::Null))), (json!(20), json!(220)), "the white of the scene goes on");
        let news = heard(
            &HashMap::from([("k".into(), 104)]),
            &json!({"action": "update", "deviceid": "k", "params": {"ltype": "nightLight", "nightLight": {"br": 5, "ct": 0}}}),
        );
        assert!(matches!(news, Some(Change::Is(t)) if t.state["color"].is_null() && t.config["mode"] == "white"));
        is(52, json!({"state": "on", "channel0": "255", "channel1": "255"}), json!({"on": true, "brightness": 100.0, "color_temp": 2700.0}));
        is(7027, json!({"switch": "off", "battery": 88}), json!({"on": false, "battery": 88.0}));
        let tap = |name: &str| {
            thing(&json!({"itemType": 1, "itemData": {"name": name, "deviceid": "1", "extra": {"uiid": 7027}, "params": {"switch": "on"}}}))
                .unwrap()
                .kind
        };
        assert_eq!([tap("Main"), tap("Garden")], ["valve", "sprinkler"]);
        assert!(thing(&json!({"itemType": 3, "itemData": {"id": "g"}})).is_none() && thing(&json!({"itemType": 1, "itemData": 7})).is_none());

        let kinds = HashMap::from([("100000001".to_string(), 7)]);
        let update =
            json!({"action": "update", "deviceid": "100000001", "userAgent": "app", "params": {"switches": [{"switch": "off", "outlet": 1}]}});
        let Some(Change::Says { key, state }) = heard(&kinds, &update) else { panic!() };
        assert_eq!((key.as_str(), Value::Object(state)), ("100000001", json!({"on_2": false})));
        let fan = |outlet: u8, to: &str| {
            let update = json!({"action": "update", "deviceid": "fan", "params": {"switches": [{"switch": to, "outlet": outlet}]}});
            heard(&HashMap::from([("fan".to_string(), 34)]), &update)
        };
        assert!(matches!(fan(1, "off"), Some(Change::Says { state, .. }) if state["fan_mode"] == "off"));
        assert!(matches!(fan(2, "on"), Some(Change::Look)));
        assert!(matches!(fan(0, "on"), Some(Change::Says { state, .. }) if state["light"] == true));
        let both =
            json!({"action": "update", "deviceid": "fan", "params": {"switches": [{"switch": "on", "outlet": 0}, {"switch": "on", "outlet": 3}]}});
        assert!(matches!(heard(&HashMap::from([("fan".to_string(), 34)]), &both), Some(Change::Look)));
        let gone = json!({"action": "sysmsg", "deviceid": "100000001", "params": {"online": false}});
        assert!(matches!(heard(&kinds, &gone), Some(Change::Look)) && heard(&kinds, &json!({"error": 0})).is_none());
    }

    #[test]
    fn commands() {
        let is = |uiid: i64, params: Value, cap: &str, value: Value, sent: Value| {
            assert_eq!(request(&made(uiid, params).1, cap, &value).unwrap(), sent, "{uiid} {cap}");
        };
        let many = || json!({"switches": [{"switch": "on", "outlet": 0}]});
        is(1, json!({"switch": "on"}), "on", json!(false), json!({"switch": "off"}));
        is(4, many(), "on_3", json!(true), json!({"switches": [{"switch": "on", "outlet": 2}]}));
        let fast = json!([{"switch": "on", "outlet": 1}, {"switch": "off", "outlet": 2}, {"switch": "on", "outlet": 3}]);
        is(34, many(), "fan_mode", json!("high"), json!({"switches": fast}));
        let lamp = json!({"switch": "on", "ltype": "white", "white": {"br": 50, "ct": 10}});
        is(104, lamp.clone(), "brightness", json!(80), json!({"switch": "on", "ltype": "white", "white": {"br": 80, "ct": 10}}));
        is(104, lamp, "color", json!("#ff8000"), json!({"switch": "on", "ltype": "color", "color": {"br": 50, "r": 255, "g": 128, "b": 0}}));
        is(57, json!({"state": "on"}), "brightness", json!(1), json!({"channel0": "25"}));
        is(57, json!({"state": "on"}), "on", json!(true), json!({"state": "on"}));
        is(1258, json!({"switch": "on"}), "color_temp", json!(6500), json!({"switch": "on", "colorTemp": 100}));
    }
}
