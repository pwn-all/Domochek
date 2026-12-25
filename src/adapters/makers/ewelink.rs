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
        77 | 78 | 107 | 112 | 283 | 294 | 1256 | 7004 => 1,
        2 | 7 | 29 | 82 | 113 | 126 | 139 | 161 | 165 | 289 | 2256 => 2,
        3 | 8 | 83 | 114 | 140 | 162 | 3256 => 3,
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
            if let (Some(run), Some(mid), Some(high)) = (outlet(1), outlet(2), outlet(3)) {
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
        let shown = p["ltype"].as_str().unwrap_or("white");
        let (brightness, tint) = match uiid {
            22 if num(&p["zyx_mode"]) == Some(1.) => (Value::Null, json!("#ffffff")),
            22 => (Value::Null, hex(&p["channel2"], &p["channel3"], &p["channel4"])),
            33 | 59 => (json!(num(&p["bright"])), hex(&p["colorR"], &p["colorG"], &p["colorB"])),
            36 => (json!(num(&p["bright"])), Value::Null),
            52 => (percent(&p["channel0"], 10.), Value::Null),
            57 => (percent(&p["channel0"], 25.), Value::Null),
            103 | 104 | 135 | 136 => (json!(num(&p[shown]["br"])), hex(&p["color"]["r"], &p["color"]["g"], &p["color"]["b"])),
            3258 => {
                let key = if p["colorMode"] == "rgb" { "rgbBrightness" } else { "cctBrightness" };
                (json!(num(&p[key])), color("hs", &json!([p["hue"], p["saturation"]])).unwrap_or_default())
            }
            _ => (json!(num(&p["brightness"])), Value::Null),
        };
        put(n("brightness", "%").writable().range(1., 100.), brightness);
        put(Capability { kind: "text".into(), ..n("color", "").writable() }, tint);
        // One counts how warm it is, the others how cold.
        let cold = match uiid {
            52 => num(&p["channel1"]).map(|v| 1. - v / 255.),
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
    let colored = c["mode"] == "color" || c["mode"] == "rgb";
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
        t.says(cap, value);
    }
    let mode = if p["ltype"].is_string() { &p["ltype"] } else { &p["colorMode"] };
    let keep = json!({"uiid": uiid, "many": p["switches"].is_array(), "mode": mode, "ct": p["white"]["ct"]});
    t.config = keep.as_object().cloned().unwrap_or_default();
    (!t.caps.is_empty()).then_some(t)
}

/// A message of the WebSocket.
fn heard(kinds: &HashMap<String, i64>, message: &Value) -> Option<Change> {
    let key = message["deviceid"].as_str()?;
    match message["action"].as_str()? {
        "update" => {
            let state: Map<_, _> =
                says(*kinds.get(key)?, &message["params"]).into_iter().filter(|(_, v)| !v.is_null()).map(|(c, v)| (c.id, v)).collect();
            (!state.is_empty()).then(|| Change::Says { key: key.into(), state })
        }
        "sysmsg" => (message["params"]["online"] == false).then_some(Change::Look),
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
        for page in 0..20 {
            let r = http.get(format!("{url}/v2/device/thing?num=30&beginIndex={}", page * 30)).bearer_auth(link.get("access"));
            let mut answer = data(json(r.header("x-ck-appid", link.get("client"))).await?)?;
            let some = answer["thingList"].as_array_mut().map(std::mem::take).unwrap_or_default();
            let more = some.len() == 30;
            all.extend(some);
            if !more {
                break;
            }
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
        let until = v["atExpiredTime"].as_i64().unwrap_or(now_ms() + 30 * 86_400_000) - 86_400_000;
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
        let server = json(http.get(format!("{}/dispatch/app", self.at(link, "dispa")?)).bearer_auth(link.get("access"))).await?;
        let (domain, port) = (server["domain"].as_str().unwrap_or_default(), server["port"].as_u64().unwrap_or(443));
        // It is about to get the token.
        ensure!(domain.ends_with(".coolkit.cc") || domain.ends_with(".coolkit.cn"), SILENT);
        ensure!(domain.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.'), SILENT);
        let mut ws = cloud_socket(format!("wss://{domain}:{port}/api/ws")).await?;
        let now = now_ms();
        let nonce: String = new_id().chars().filter(char::is_ascii_alphanumeric).take(8).collect();
        let hello = json!({
            "action": "userOnline", "version": 8, "ts": now / 1000, "at": link.get("access"), "userAgent": "app",
            "apikey": me, "appid": link.get("client"), "nonce": nonce, "sequence": now.to_string()
        });
        ws.send(Message::text(hello.to_string())).await?;
        let mut pause = 90;
        loop {
            let message = match timeout(Duration::from_secs(pause), ws.next()).await {
                Err(_) => {
                    ws.send(Message::text("ping")).await?;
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
    use super::*;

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
        is(15, json!({"switch": "off", "currentTemperature": "unavailable", "currentHumidity": "40"}), json!({"on": false, "humidity": 40.0}));
        is(104, json!({"switch": "on", "ltype": "white", "white": {"br": 50, "ct": 128}}), json!({"on": true, "brightness": 50.0}));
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
