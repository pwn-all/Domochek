//! tado° up to V3+, in the maker's cloud. The sign-in is documented by tado:
//! https://support.tado.com/en/articles/8565472-how-do-i-authenticate-to-access-the-rest-api
//! REVERSE: tado does not support others using the rest. Paths and fields come from the community's
//! https://github.com/kritsel/tado-openapispec-v2, among them those of /me, /zones, /zoneStates and /capabilities.
//! tado X speaks another language that is closed to others; it joins over Matter.
//!
//! Without a subscription an account may ask 100 times a day: 72 questions are left to the clock, and each command takes
//! two more.
use super::*;
use reqwest::Method;

const CLIENT: (&str, &str) = ("client_id", "1bb50063-6b0c-4d11-bd99-387f4a91cc46");

pub struct Tado {
    login: String,
    api: String,
    sent: Sent,
    turns: Turns,
}
impl Default for Tado {
    fn default() -> Self {
        Self {
            login: "https://login.tado.com/oauth2".into(),
            api: "https://my.tado.com/api/v2".into(),
            sent: Sent::default(),
            turns: Turns::default(),
        }
    }
}

const MODES: [(&str, &str); 5] = [("AUTO", "auto"), ("COOL", "cool"), ("HEAT", "heat"), ("DRY", "dry"), ("FAN", "fan_only")];

/// `LEVEL3` → `3`, `MID_UP` → `mid_up`
fn word(theirs: &str) -> String {
    theirs.trim_start_matches("LEVEL").to_lowercase()
}
fn texts(v: &Value) -> Vec<&str> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

/// What an air conditioner can do besides the temperature: its list, the field of the setting, the reading. Older ones have other words.
const EXTRAS: [(&str, &str, &str); 6] = [
    ("fanLevel", "fanLevel", "fan_mode"),
    ("fanSpeeds", "fanSpeed", "fan_mode"),
    ("verticalSwing", "verticalSwing", "swing_mode"),
    ("swings", "swing", "swing_mode"),
    ("horizontalSwing", "horizontalSwing", ""),
    ("light", "light", ""),
];

/// `can` is what the zone allows. It costs a question of its own, so it is asked once and kept.
fn thing(home: u64, zone: u64, name: &str, z: &Value, can: &Value) -> Option<Thing> {
    let set = &z["setting"];
    let of = set["type"].as_str()?;
    let kind = match of {
        "AIR_CONDITIONING" => "ac",
        "HOT_WATER" => "boiler",
        _ => "thermostat",
    };
    let mut t = Thing::new(format!("{home}:{zone}"), name, kind);
    t.model = Some("tado°".into());
    t.online = z["link"]["state"] != "OFFLINE";
    let off = set["power"] == "OFF";
    let mut limits = &can["temperatures"]["celsius"];
    if kind == "ac" {
        let modes: Vec<&str> = std::iter::once("off").chain(MODES.iter().filter(|m| can[m.0].is_object()).map(|m| m.1)).collect();
        let now = MODES.iter().find(|m| set["mode"] == m.0).map(|m| m.1);
        t.says(Capability::list("mode", "enum", &modes).writable(), json!(if off { Some("off") } else { now }));
        let can = &can[set["mode"].as_str().unwrap_or_default()];
        limits = &can["temperatures"]["celsius"];
        for (all, field, id) in EXTRAS.into_iter().filter(|e| !e.2.is_empty()) {
            let list: Vec<String> = texts(&can[all]).into_iter().map(word).collect();
            if !list.is_empty() {
                let cap = Capability { options: list, ..Capability::list(id, "enum", &[]).writable() };
                t.says(cap, json!(set[field].as_str().map(word)));
            }
        }
    } else {
        // Without an overlay the zone follows its schedule.
        let now = if z["overlay"].is_null() {
            "auto"
        } else if off {
            "off"
        } else {
            "heat"
        };
        t.says(Capability::list("mode", "enum", &["off", "auto", "heat"]).writable(), now);
    }
    let (min, max) = (limits["min"].as_f64().unwrap_or(5.), limits["max"].as_f64().unwrap_or(25.));
    // An air conditioner and the hot water have a step of their own.
    let step = limits["step"].as_f64().filter(|s| *s > 0. && kind != "thermostat").or(Some(0.5));
    let target = Capability { step, ..Capability::number("target_temperature", "°C").writable().range(min, max) };
    if kind == "thermostat" {
        t.can(target.clone());
    }
    let warmth = &set["temperature"]["celsius"];
    t.says(target, warmth.clone());
    if kind == "ac" && !off && warmth.is_null() {
        // A fan must not go on showing the one for cooling.
        t.state.insert("target_temperature".into(), Value::Null);
    }
    let sensors = &z["sensorDataPoints"];
    t.says(Capability::number("temperature", "°C"), sensors["insideTemperature"]["celsius"].clone());
    t.says(Capability::number("humidity", "%"), sensors["humidity"]["percentage"].clone());
    let power = Capability { name: Some("Heating power".into()), ..Capability::number("heating_power", "%") };
    t.says(power, z["activityDataPoints"]["heatingPower"]["percentage"].clone());
    t.config.extend([("home", json!(home)), ("zone", json!(zone)), ("set", set.clone()), ("can", can.clone())].map(|(k, v)| (k.into(), v)));
    Some(t)
}

/// The overlay to put over the schedule, or `None` to take it away.
fn change(d: &Device, cap: &str, value: &Value) -> Result<Option<Value>> {
    let (set, word_now) = (&d.config["set"], value.as_str().unwrap_or_default());
    let kind = &set["type"];
    let overlay = |setting: Value| Ok(Some(json!({"setting": setting, "termination": {"typeSkillBasedApp": "MANUAL"}})));
    if cap == "mode" && word_now == "off" {
        return overlay(json!({"type": kind, "power": "OFF"}));
    }
    let wanted = if cap == "target_temperature" { value.as_f64() } else { None };
    let known = wanted.or(set["temperature"]["celsius"].as_f64()).or(d.state.get("target_temperature").and_then(Value::as_f64));
    if kind != "AIR_CONDITIONING" {
        if cap == "mode" && word_now == "auto" {
            return Ok(None);
        }
        let mut new = json!({"type": kind, "power": "ON"});
        // Hot water without a sensor is only on or off. With one it wants to hear how warm, also while its schedule has it off.
        let limits = &d.config["can"]["temperatures"]["celsius"];
        let usual = limits["min"].as_f64().zip(limits["max"].as_f64()).map(|(min, max)| 50f64.max(min).min(max));
        if let Some(v) = known.or((kind == "HEATING").then_some(20.)).or(usual) {
            new["temperature"] = json!({"celsius": v});
        }
        return overlay(new);
    }
    let mode = match cap {
        "mode" => MODES.iter().find(|m| m.1 == word_now).context(GONE)?.0,
        _ => set["mode"].as_str().context("Switch it on first.")?,
    };
    // An air conditioner wants to hear everything its mode knows, and nothing else.
    let can = &d.config["can"][mode];
    let mut new = json!({"type": kind, "power": "ON", "mode": mode});
    let limits = &can["temperatures"]["celsius"];
    match (limits["min"].as_f64(), limits["max"].as_f64()) {
        (Some(min), Some(max)) => {
            wanted.map_or(Ok(()), |v| within(cap, v, (min, max)))?;
            new["temperature"] = json!({"celsius": known.unwrap_or(22.).max(min).min(max)})
        }
        _ => ensure!(wanted.is_none(), NO_WARMTH),
    }
    let known = |v: &&str| word(v) == word_now;
    let has = EXTRAS.iter().any(|(all, _, id)| *id == cap && texts(&can[*all]).iter().any(known));
    ensure!(has || !EXTRAS.iter().any(|e| e.2 == cap), "{value} is not an option of “{cap}”");
    for (all, field, id) in EXTRAS {
        let list = texts(&can[all]);
        let asked = list.iter().find(|v| cap == id && known(v));
        let kept = list.iter().find(|v| set[field] == **v);
        if let Some(v) = asked.or(kept).or(list.first()) {
            new[field] = json!(v);
        }
    }
    overlay(new)
}

impl Tado {
    async fn get(&self, http: &Client, link: &Link, path: &str) -> Result<Value> {
        json(http.get(format!("{}/{path}", self.api)).bearer_auth(link.get("access"))).await
    }
}

#[async_trait]
impl Maker for Tado {
    fn about(&self) -> About {
        About { id: "tado", name: "tado°", cloud: true, kind: "thermostat", needs: vec![], mdns: None }
    }
    async fn connect(&self, http: &Client, _: &Link) -> Result<Step> {
        let v = json(http.post(format!("{}/device_authorize", self.login)).form(&[CLIENT, ("scope", "offline_access")])).await?;
        let text = |k: &str| v[k].as_str().map(String::from);
        let url = text("verification_uri_complete").or(text("verification_uri")).context(SILENT)?;
        Ok(Step::Agree { url, code: text("user_code"), keys: Map::from_iter([("device".into(), v["device_code"].clone())]) })
    }
    async fn finish(&self, http: &Client, link: &Link, _: &str) -> Result<Option<Map<String, Value>>> {
        let form = [CLIENT, ("device_code", link.get("device")), ("grant_type", "urn:ietf:params:oauth:grant-type:device_code")];
        granted(http.post(format!("{}/token", self.login)).form(&form)).await
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        let form = [CLIENT, ("grant_type", "refresh_token"), ("refresh_token", link.get("refresh"))];
        renewed(http.post(format!("{}/token", self.login)).form(&form)).await
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let me = self.get(http, link, "me").await?;
        let mut out = vec![];
        for home in me["homes"].as_array().into_iter().flatten().filter_map(|h| h["id"].as_u64()).take(5) {
            let zones = self.get(http, link, &format!("homes/{home}/zones")).await?;
            let states = self.get(http, link, &format!("homes/{home}/zoneStates")).await?;
            for z in zones.as_array().into_iter().flatten().take(50) {
                let Some(id) = z["id"].as_u64() else { continue };
                // The limits of a radiator are the same everywhere, only the others are worth a question.
                let can = match z["type"].as_str() {
                    Some("AIR_CONDITIONING" | "HOT_WATER") => self.get(http, link, &format!("homes/{home}/zones/{id}/capabilities")).await?,
                    _ => Value::Null,
                };
                out.extend(thing(home, id, z["name"].as_str().unwrap_or("tado°"), &states["zoneStates"][id.to_string()], &can));
            }
        }
        Ok(out)
    }
    /// One question brings all rooms of a home. Without a subscription there are 100 a day, however many homes there are.
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let home = |d: &Device| d.config["home"].as_u64().map(|h| h.to_string());
        let homes: HashSet<String> = devices.iter().filter_map(home).collect();
        // Once each after a start, or the second home would seem to be away until its turn.
        let mut turn: Vec<&str> = homes.iter().map(String::as_str).filter(|h| self.turns.first(h)).collect();
        if turn.is_empty() {
            turn.push(self.turns.next(homes.iter().map(String::as_str)).context(GONE)?);
        }
        let mut said = HashMap::new();
        for home in turn {
            said.insert(home, self.get(http, link, &format!("homes/{home}/zoneStates")).await?);
        }
        let of = |d: &Device| {
            let (home, zone) = (d.config["home"].as_u64()?, d.config["zone"].as_u64()?);
            match said.get(home.to_string().as_str()) {
                Some(now) => thing(home, zone, "", &now["zoneStates"][zone.to_string()], &d.config["can"]),
                // Whose turn it is not stays as it was.
                None => Some(Thing::skipped(d)),
            }
        };
        Ok(devices.iter().filter_map(of).collect())
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let id = |k: &str| d.config[k].as_u64().context(GONE);
        let at = format!("{}/homes/{}/zones/{}/overlay", self.api, id("home")?, id("zone")?);
        self.turns.hurry(&id("home")?.to_string());
        self.sent
            .after(d, "set", async |d| {
                let new = change(&d, cap, value)?;
                let mut request = http.request(if new.is_some() { Method::PUT } else { Method::DELETE }, at);
                if let Some(new) = &new {
                    request = request.json(new);
                }
                bytes(request.bearer_auth(link.get("access"))).await?;
                // Without an overlay the schedule counts, and what that says is still to be read.
                Ok(new.map_or(Value::Null, |mut new| new["setting"].take()))
            })
            .await
    }
    fn remembers(&self) -> bool {
        true
    }
    fn becomes(&self, d: &Device, mode: &Value) -> Option<Thing> {
        thing(d.config["home"].as_u64()?, d.config["zone"].as_u64()?, "", &change(d, "mode", mode).ok()??, &d.config["can"])
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(1200)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Json, Router,
        extract::Path,
        http::StatusCode,
        routing::{get, post, put},
    };

    fn device(t: Thing) -> Device {
        let of = json!({"id": "d", "name": "", "kind": t.kind, "adapter": "tado", "config": t.config, "state": t.state, "capabilities": t.caps});
        serde_json::from_value(of).unwrap()
    }
    fn radiator(overlay: Value) -> Value {
        json!({"setting": {"type": "HEATING", "power": "ON", "temperature": {"celsius": 19.5, "fahrenheit": 67.1}}, "overlay": overlay, "link": {"state": "ONLINE"},
            "sensorDataPoints": {"insideTemperature": {"celsius": 20.6}, "humidity": {"percentage": 48.2}}, "activityDataPoints": {"heatingPower": {"percentage": 12.0}}})
    }

    #[test]
    fn a_radiator_follows_its_schedule_until_told() {
        let t = thing(1, 2, "Bath", &radiator(Value::Null), &Value::Null).unwrap();
        let all = json!({"mode": "auto", "target_temperature": 19.5, "temperature": 20.6, "humidity": 48.2, "heating_power": 12.0});
        assert_eq!((t.key.as_str(), Value::Object(t.state.clone())), ("1:2", all));
        let d = device(t);
        let manual = json!({"typeSkillBasedApp": "MANUAL"});
        let warm = json!({"setting": {"type": "HEATING", "power": "ON", "temperature": {"celsius": 21.0}}, "termination": manual});
        assert_eq!(change(&d, "target_temperature", &json!(21.0)).unwrap(), Some(warm));
        assert_eq!(change(&d, "mode", &json!("off")).unwrap(), Some(json!({"setting": {"type": "HEATING", "power": "OFF"}, "termination": manual})));
        assert_eq!(change(&d, "mode", &json!("auto")).unwrap(), None);
    }

    #[test]
    fn an_air_conditioner_hears_all_its_mode_knows() {
        let can = json!({"type": "AIR_CONDITIONING", "FAN": {"fanLevel": ["LEVEL1", "LEVEL2"]},
            "COOL": {"temperatures": {"celsius": {"min": 18, "max": 30}}, "fanLevel": ["AUTO", "LEVEL1"], "verticalSwing": ["OFF", "ON"], "light": ["ON", "OFF"]}});
        let set = json!({"type": "AIR_CONDITIONING", "power": "ON", "mode": "COOL", "temperature": {"celsius": 24}, "fanLevel": "LEVEL1", "verticalSwing": "OFF", "light": "OFF"});
        let t = thing(1, 3, "Office", &json!({"setting": set}), &can).unwrap();
        assert_eq!(Value::Object(t.state.clone()), json!({"mode": "cool", "fan_mode": "1", "swing_mode": "off", "target_temperature": 24}));
        let d = device(t);
        let of = |cap: &str, v: Value| change(&d, cap, &v).unwrap().unwrap()["setting"].take();
        let swinging = json!({"type": "AIR_CONDITIONING", "power": "ON", "mode": "COOL", "temperature": {"celsius": 24.0}, "fanLevel": "LEVEL1", "verticalSwing": "ON", "light": "OFF"});
        assert_eq!(of("swing_mode", json!("on")), swinging);
        assert_eq!(of("mode", json!("fan_only")), json!({"type": "AIR_CONDITIONING", "power": "ON", "mode": "FAN", "fanLevel": "LEVEL1"}));
        // What somebody asks for is taken or refused, and not bent.
        for (cap, v) in [("target_temperature", json!(31)), ("fan_mode", json!("2")), ("swing_mode", json!("up"))] {
            assert!(change(&d, cap, &v).is_err(), "{cap}");
        }
        let blows = Tado::default().becomes(&d, &json!("fan_only")).unwrap();
        assert_eq!(blows.caps.iter().find(|c| c.id == "fan_mode").unwrap().options, ["1", "2"]);
        let off = device(thing(1, 3, "", &json!({"setting": {"type": "AIR_CONDITIONING", "power": "OFF"}}), &can).unwrap());
        assert_eq!(
            (off.state["mode"].as_str(), change(&off, "fan_mode", &json!("1")).unwrap_err().to_string()),
            (Some("off"), "Switch it on first.".into())
        );
        let fan = device(thing(1, 3, "", &json!({"setting": {"type": "AIR_CONDITIONING", "power": "ON", "mode": "FAN"}}), &can).unwrap());
        assert!(fan.state["target_temperature"].is_null(), "it does not show the one for cooling");
        assert_eq!(change(&fan, "target_temperature", &json!(23)).unwrap_err().to_string(), NO_WARMTH);
    }

    #[tokio::test]
    async fn a_change_keeps_the_one_before_it_though_nobody_has_read_that_yet() {
        use super::super::tests::{maker, since};
        let (at, asked) = maker(|_, _| json!({})).await;
        let (tado, http) = (Tado { login: at.clone(), api: at, ..Default::default() }, Client::new());
        let can = json!({"COOL": {"temperatures": {"celsius": {"min": 18, "max": 30}}, "fanLevel": ["LEVEL1", "LEVEL2"]}});
        let set = json!({"type": "AIR_CONDITIONING", "power": "ON", "mode": "COOL", "temperature": {"celsius": 20}, "fanLevel": "LEVEL1"});
        let d = device(thing(1, 3, "Office", &json!({"setting": set, "overlay": {}}), &can).unwrap());
        let (link, warmer, faster) = (Link::default(), json!(23), json!("2"));
        let both = tokio::join!(tado.command(&http, &link, &d, "target_temperature", &warmer), tado.command(&http, &link, &d, "fan_mode", &faster));
        assert!(both.0.is_ok() && both.1.is_ok());
        let said = since(&asked);
        assert!(said[0].contains(r#""celsius":23.0"#) && said[0].contains("LEVEL1"), "{said:?}");
        assert!(said[1].contains(r#""celsius":23.0"#) && said[1].contains("LEVEL2"), "{said:?}");
        // What is read much later counts again.
        let last = tado.sent.0.lock().unwrap()[&d.key].clone();
        last.lock().await.as_mut().unwrap().0 -= LAG;
        tado.command(&http, &link, &d, "fan_mode", &faster).await.unwrap();
        assert!(since(&asked)[0].contains(r#""celsius":20.0"#));
    }

    #[tokio::test]
    async fn from_the_code_to_a_warmer_room() {
        let asked = Arc::new(Mutex::new(Vec::<String>::new()));
        let (tokens, puts, states) = (asked.clone(), asked.clone(), asked.clone());
        let app = Router::new()
            .route("/device_authorize", post(|| async {
                Json(json!({"device_code": "XXX_code_XXX", "expires_in": 300, "interval": 5, "user_code": "7BQ5ZQ", "verification_uri": "https://login.tado.com/oauth2/device",
                    "verification_uri_complete": "https://login.tado.com/oauth2/device?user_code=7BQ5ZQ"}))
            }))
            .route("/token", post(move |body: String| async move {
                let wait = tokens.lock().unwrap().is_empty();
                tokens.lock().unwrap().push(body);
                match wait {
                    true => (StatusCode::BAD_REQUEST, Json(json!({"error": "authorization_pending"}))),
                    false => (StatusCode::OK, Json(json!({"access_token": "a", "refresh_token": "r", "expires_in": 599}))),
                }
            }))
            .route("/me", get(|| async { Json(json!({"homes": [{"id": 7, "name": "my home"}]})) }))
            .route("/homes/7/zones", get(|| async { Json(json!([{"id": 1, "name": "Living room", "type": "HEATING"}])) }))
            .route("/homes/7/zoneStates", get(move || async move {
                states.lock().unwrap().push("states".into());
                Json(json!({"zoneStates": {"1": radiator(Value::Null)}}))
            }))
            .route("/homes/7/zones/{zone}/overlay", put(move |Path(zone): Path<u64>, body: String| async move {
                puts.lock().unwrap().push(format!("{zone} {body}"));
                "{}"
            }));
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}", server.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(server, app).await });
        let (tado, http, mut link) = (Tado { login: at.clone(), api: at, ..Default::default() }, Client::new(), Link::default());
        let Step::Agree { code, keys, .. } = tado.connect(&http, &link).await.unwrap() else { panic!() };
        assert_eq!(code.as_deref(), Some("7BQ5ZQ"));
        link.keys = keys;
        assert!(tado.finish(&http, &link, "").await.unwrap().is_none());
        link.keys = tado.finish(&http, &link, "").await.unwrap().unwrap();
        let mut list = tado.list(&http, &link).await.unwrap();
        assert_eq!(list[0].name, "Living room");
        let d = device(list.remove(0));
        asked.lock().unwrap().clear();
        let two = [d.clone(), d.clone()];
        assert_eq!(tado.read(&http, &link, &two).await.unwrap().len(), 2);
        tado.command(&http, &link, &d, "target_temperature", &json!(21.5)).await.unwrap();
        let expected = r#"1 {"setting":{"power":"ON","temperature":{"celsius":21.5},"type":"HEATING"},"termination":{"typeSkillBasedApp":"MANUAL"}}"#;
        assert_eq!(*asked.lock().unwrap(), ["states", expected], "one question for all rooms");
    }

    #[tokio::test]
    async fn two_homes_take_turns() {
        use super::super::tests::{maker, since};
        let (at, asked) = maker(|_, _| json!({"zoneStates": {"2": radiator(Value::Null)}})).await;
        let (tado, http) = (Tado { login: at.clone(), api: at, ..Default::default() }, Client::new());
        let both = [1, 2].map(|home| Device { online: true, ..device(thing(home, 2, "", &radiator(Value::Null), &Value::Null).unwrap()) });
        assert_eq!(tado.read(&http, &Link::default(), &both).await.unwrap().iter().filter(|t| !t.state.is_empty()).count(), 2);
        assert_eq!(since(&asked).len(), 2, "both at the start");
        let mut homes = HashSet::new();
        for _ in 0..2 {
            sleep(Duration::from_millis(2)).await;
            let said = tado.read(&http, &Link::default(), &both).await.unwrap();
            assert!(said.iter().all(|t| t.online) && said.iter().filter(|t| t.state.is_empty()).count() == 1);
            homes.extend(since(&asked));
        }
        assert_eq!(homes.len(), 2, "{homes:?}");
        tado.command(&http, &Link::default(), &both[0], "target_temperature", &json!(20)).await.unwrap();
        tado.read(&http, &Link::default(), &both).await.unwrap();
        assert!(since(&asked)[1].contains("homes/1/"), "the one that was told something comes first");
    }

    #[tokio::test]
    async fn hot_water_a_manual_radiator_and_new_keys() {
        use super::super::tests::{maker, since};
        let water = |power: &str| thing(1, 0, "Water", &json!({"setting": {"type": "HOT_WATER", "power": power}}), &json!({})).unwrap();
        assert_eq!(
            (water("ON").kind.as_str(), change(&device(water("ON")), "mode", &json!("heat")).unwrap()),
            ("boiler", Some(json!({"setting": {"type": "HOT_WATER", "power": "ON"}, "termination": {"typeSkillBasedApp": "MANUAL"}})))
        );
        let can = json!({"temperatures": {"celsius": {"min": 30, "max": 65, "step": 1.0}}});
        let tank = thing(1, 0, "Water", &json!({"setting": {"type": "HOT_WATER", "power": "OFF", "temperature": null}}), &can).unwrap();
        let warm = json!({"setting": {"type": "HOT_WATER", "power": "ON", "temperature": {"celsius": 50}}});
        let warm = thing(1, 0, "Water", &warm, &can).unwrap();
        assert_eq!(warm.caps.iter().find(|c| c.id == "target_temperature").unwrap().step, Some(1.));
        assert_eq!(change(&device(tank), "mode", &json!("heat")).unwrap().unwrap()["setting"]["temperature"]["celsius"], 50.0);
        assert_eq!(thing(1, 2, "", &radiator(json!({"type": "MANUAL"})), &Value::Null).unwrap().state["mode"], "heat");
        let mut off = radiator(json!({"type": "MANUAL"}));
        off["setting"] = json!({"type": "HEATING", "power": "OFF"});
        let off = device(thing(1, 2, "", &off, &Value::Null).unwrap());
        assert_eq!(off.state["mode"], "off");
        assert_eq!(change(&off, "mode", &json!("heat")).unwrap().unwrap()["setting"]["temperature"]["celsius"], 20.0, "a warmth to start with");
        let (at, asked) =
            maker(
                |_, q| {
                    if q.contains("refresh_token=r") { json!({"access_token": "new", "refresh_token": "r2", "expires_in": 599}) } else { json!(400) }
                },
            )
            .await;
        let tado = Tado { login: at.clone(), api: at, ..Default::default() };
        let link = |refresh: &str| super::super::lifx::tests::link("", &[("refresh", refresh)]);
        let keys = tado.renew(&Client::new(), &link("r")).await.unwrap();
        assert_eq!((&keys["access"], &keys["refresh"]), (&json!("new"), &json!("r2")));
        assert!(since(&asked)[0].ends_with("grant_type=refresh_token&refresh_token=r"));
        assert!(tado.renew(&Client::new(), &link("old")).await.is_err());
    }
}
