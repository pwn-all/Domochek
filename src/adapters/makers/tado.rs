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
use std::collections::hash_map::Entry;

const CLIENT: (&str, &str) = ("client_id", "1bb50063-6b0c-4d11-bd99-387f4a91cc46");

pub struct Tado {
    login: String,
    api: String,
}
impl Default for Tado {
    fn default() -> Self {
        Self { login: "https://login.tado.com/oauth2".into(), api: "https://my.tado.com/api/v2".into() }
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
        for (id, field) in [("fan_mode", "fanLevel"), ("swing_mode", "verticalSwing")] {
            let list: Vec<String> = texts(&can[field]).into_iter().map(word).collect();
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
    let target = Capability { step: Some(0.5), ..Capability::number("target_temperature", "°C").writable().range(min, max) };
    if kind == "thermostat" {
        t.can(target.clone());
    }
    t.says(target, set["temperature"]["celsius"].clone());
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
    if kind != "AIR_CONDITIONING" {
        if cap == "mode" && word_now == "auto" {
            return Ok(None);
        }
        let mut new = json!({"type": kind, "power": "ON"});
        // Hot water without a sensor is only on or off.
        let known = wanted.or(d.state.get("target_temperature").and_then(Value::as_f64));
        if let Some(v) = known.or((kind == "HEATING").then_some(20.)) {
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
    if let (Some(min), Some(max)) = (limits["min"].as_f64(), limits["max"].as_f64()) {
        let v = wanted.or(set["temperature"]["celsius"].as_f64()).unwrap_or(22.);
        new["temperature"] = json!({"celsius": v.max(min).min(max)});
    }
    for (field, id) in [("fanLevel", "fan_mode"), ("verticalSwing", "swing_mode"), ("horizontalSwing", ""), ("light", "")] {
        let list = texts(&can[field]);
        let asked = list.iter().find(|v| cap == id && word(v) == word_now);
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
    /// One question brings all rooms of a home.
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let mut homes: HashMap<u64, Value> = HashMap::new();
        let mut out = vec![];
        for d in devices {
            let (Some(home), Some(zone)) = (d.config["home"].as_u64(), d.config["zone"].as_u64()) else { continue };
            if let Entry::Vacant(new) = homes.entry(home) {
                new.insert(self.get(http, link, &format!("homes/{home}/zoneStates")).await?);
            }
            out.extend(thing(home, zone, "", &homes[&home]["zoneStates"][zone.to_string()], &d.config["can"]));
        }
        Ok(out)
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let id = |k: &str| d.config[k].as_u64().context(GONE);
        let new = change(d, cap, value)?;
        let method = if new.is_some() { Method::PUT } else { Method::DELETE };
        let mut request = http.request(method, format!("{}/homes/{}/zones/{}/overlay", self.api, id("home")?, id("zone")?));
        if let Some(new) = new {
            request = request.json(&new);
        }
        bytes(request.bearer_auth(link.get("access"))).await.map(drop)
    }
    // shortcut: this is for one home; an account with devices in two asks 144 times a day, ask less often if anybody has that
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
        let off = device(thing(1, 3, "", &json!({"setting": {"type": "AIR_CONDITIONING", "power": "OFF"}}), &can).unwrap());
        assert_eq!(
            (off.state["mode"].as_str(), change(&off, "fan_mode", &json!("1")).unwrap_err().to_string()),
            (Some("off"), "Switch it on first.".into())
        );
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
        let (tado, http, mut link) = (Tado { login: at.clone(), api: at }, Client::new(), Link::default());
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
}
