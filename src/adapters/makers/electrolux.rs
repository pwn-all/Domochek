//! Electrolux, AEG, Frigidaire: https://developer.electrolux.one/documentation/reference
//! `info` says which properties an appliance has, and they are named by a path such as `fridge/targetTemperatureC`.
//! An account has 5000 requests a day, 10 a second and one stream.
use super::*;

const API: &str = "https://api.developer.electrolux.one";

pub struct Electrolux {
    pub api: String,
}
impl Default for Electrolux {
    fn default() -> Self {
        Self { api: API.into() }
    }
}

/// The maker's properties and our names for them. The state comes last: it has the last word on the time left.
const PLACES: [(&str, &str); 32] = [
    ("executeCommand", "action"),
    ("program", "program"),
    ("userSelections/programUID", "program"),
    ("timeToEnd", "remaining"),
    ("cyclePhase", "phase"),
    ("doorState", "contact"),
    ("fridge/doorState", "contact"),
    ("freezer/doorState", "contact_2"),
    ("targetTemperatureC", "target_temperature"),
    ("fridge/targetTemperatureC", "target_temperature"),
    ("freezer/targetTemperatureC", "freezer_temperature"),
    ("displayTemperatureC", "oven_temperature"),
    ("ambientTemperatureC", "temperature"),
    ("sensorHumidity", "humidity"),
    ("mode", "mode"),
    ("fanSpeedSetting", "fan_mode"),
    ("hoodFanLevel", "fan_mode"),
    ("verticalSwing", "swing_mode"),
    ("lightIntensity", "brightness"),
    ("cavityLight", "light"),
    ("fridge/fastMode", "supercool"),
    ("freezer/fastMode", "superfrost"),
    ("uiLockMode", "child_lock"),
    ("userSelections/analogSpinSpeed", "spin"),
    ("hobZone1/heatingQualitativeLevel", "zone_1"),
    ("hobZone2/heatingQualitativeLevel", "zone_2"),
    ("hobZone3/heatingQualitativeLevel", "zone_3"),
    ("hobZone4/heatingQualitativeLevel", "zone_4"),
    ("hobZone5/heatingQualitativeLevel", "zone_5"),
    ("hobZone6/heatingQualitativeLevel", "zone_6"),
    ("applianceState", "on"),
    ("applianceState", "status"),
];

/// A double oven is two devices: everything it says and hears is below one of these.
const CAVITIES: [&str; 3] = ["", "upperOven/", "bottomOven/"];

fn kind(of: &str) -> &'static str {
    match of {
        "OV" | "SO" | "HB" => "stove",
        "DW" => "dishwasher",
        "WM" | "WD" => "washer",
        "TD" => "dryer",
        "AC" | "CA" | "Azul" | "Bogong" | "Panther" | "Telica" => "ac",
        "Fuji" | "Muju" | "PUREA9" | "Verbier" | "WELLA5" | "WELLA7" => "freshener",
        "DH" | "Husky" => "dehumidifier",
        "700series" | "PUREi9" | "Gordias" | "Cybele" => "vacuum",
        _ => "appliance",
    }
}

fn capability(id: &str) -> Capability {
    let (bool, n) = (Capability::bool, Capability::number);
    let named = |c: Capability, name: &str| Capability { name: Some(name.into()), ..c };
    match id {
        "status" => Capability::list(id, "enum", &["idle", "delayed", "running", "paused", "done", "error"]),
        "action" => Capability::list(id, "action", &[]),
        "program" | "mode" | "fan_mode" | "swing_mode" => Capability::list(id, "enum", &[]),
        "on" | "contact" | "contact_2" => bool(id),
        "child_lock" => Capability { setting: true, ..bool(id) },
        "light" => named(bool(id), "Light"),
        "supercool" => named(bool(id), "Fast cooling"),
        "superfrost" => named(bool(id), "Fast freezing"),
        "phase" => Capability { kind: "text".into(), ..n(id, "") },
        "remaining" => n(id, "min"),
        "spin" => n(id, "rpm"),
        "humidity" | "brightness" => n(id, "%"),
        "freezer_temperature" => named(n(id, "°C"), "Freezer"),
        _ if id.starts_with("zone_") => named(Capability { kind: "text".into(), ..n(id, "") }, &id.replace("zone_", "Zone ")),
        _ => n(id, "°C"),
    }
}

const FAN: [&str; 11] = ["off", "auto", "breeze", "low", "medium", "high", "step_1", "step_2", "step_3", "boost", "boost_2"];

/// `COTTON_PR_ECO40-60` → `eco40-60`
fn word(v: &str) -> String {
    match v {
        "MIDDLE" => "medium".into(),
        "FANONLY" => "fan_only".into(),
        _ => v.rsplit("_PR_").next().unwrap_or(v).to_lowercase(),
    }
}

/// `Null` if it says nothing.
fn reading(id: &str, v: &Value) -> Value {
    let (text, number) = (v.as_str().unwrap_or_default(), v.as_f64());
    match id {
        "remaining" => json!(number.map(|s| (s.max(0.) / 60.).ceil())),
        "spin" => json!(text.strip_suffix("_RPM").and_then(|n| n.parse::<f64>().ok())),
        "light" | "child_lock" => json!(v.as_bool().or((!text.is_empty()).then_some(text == "ON"))),
        _ if id.starts_with("zone_") && number.is_some() => number.map_or(Value::Null, |n| json!(if n == 0. { "off".into() } else { n.to_string() })),
        _ if capability(id).kind == "number" => json!(number),
        _ if text.is_empty() => Value::Null,
        "status" => json!(match text {
            "RUNNING" => "running",
            "PAUSED" => "paused",
            "DELAYED_START" => "delayed",
            "END_OF_CYCLE" => "done",
            "ALARM" => "error",
            _ => "idle",
        }),
        "on" => json!(text != "OFF"),
        "contact" | "contact_2" => json!(text == "OPEN"),
        "supercool" | "superfrost" => json!(text == "ON"),
        "phase" => json!(if text == "UNAVAILABLE" { String::new() } else { word(text) }),
        _ => json!(word(text)),
    }
}

/// One property, whether it was asked for or came by itself.
fn read(state: &mut Map<String, Value>, path: &str, v: &Value) {
    for (_, id) in PLACES.iter().filter(|(p, _)| *p == path) {
        let says = reading(id, v);
        if *id == "status" && (says == "idle" || says == "done") {
            state.insert("remaining".into(), json!(0));
        }
        if !says.is_null() {
            state.insert(id.to_string(), says);
        }
    }
}

/// `fridge/doorState` is one key in some answers and an object in an object in others.
fn at<'a>(v: &'a Value, path: &str) -> &'a Value {
    if v[path].is_null() { path.split('/').fold(v, |v, key| &v[key]) } else { &v[path] }
}

fn state(cavity: &str, answer: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    for (path, _) in PLACES {
        read(&mut out, path, at(&answer["properties"]["reported"], &format!("{cavity}{path}")));
    }
    out
}

/// What it can do, and in its configuration how to say so.
fn abilities(t: &mut Thing, cavity: &str, caps: &Value) {
    let find = |path: &str| at(caps, &format!("{cavity}{path}"));
    let choices = |c: &Value| -> Vec<String> {
        c["values"].as_object().into_iter().flatten().filter(|(_, v)| v["disabled"] != true).map(|(k, _)| k.clone()).take(300).collect()
    };
    let orders = choices(find("executeCommand"));
    let (mut paths, mut words) = (Map::new(), Map::new());
    for (path, id) in PLACES {
        let (c, mut path) = (find(path), path);
        if !c.is_object() || c["disabled"] == true {
            continue;
        }
        let mut cap = capability(id);
        cap.writable = c["access"] == "readwrite";
        match id {
            // An air conditioner is only on or off.
            "status" if !choices(c).iter().any(|v| v == "IDLE") => continue,
            "on" if !choices(c).iter().any(|v| v == "OFF") => continue,
            "on" => (path, cap.writable) = ("executeCommand", orders.iter().any(|o| o == "ON") && orders.iter().any(|o| o == "OFF")),
            "action" => {
                let verbs = [("START", "start"), ("PAUSE", "pause"), ("STOPRESET", "stop")];
                cap.options = verbs.iter().filter(|(theirs, _)| orders.iter().any(|o| o == theirs)).map(|(_, ours)| ours.to_string()).collect();
                cap.writable = true;
                t.config.insert("resumes".into(), json!(orders.iter().any(|o| o == "RESUME")));
            }
            "program" | "mode" | "fan_mode" | "swing_mode" => {
                let all = Map::from_iter(choices(c).into_iter().rev().map(|raw| (word(&raw), json!(raw))));
                cap.options = all.keys().cloned().collect();
                if id == "fan_mode" {
                    cap.options.sort_by_key(|o| FAN.iter().position(|f| f == o));
                }
                words.insert(id.into(), Value::Object(all));
            }
            "light" | "child_lock" if choices(c).iter().any(|v| v == "ON") => {
                words.insert(id.into(), json!({"true": "ON", "false": "OFF"}));
            }
            // The maker's own library never sets the heat of a hob, and a spin speed only together with a programme.
            "spin" => cap.writable = false,
            _ if id.starts_with("zone_") => cap.writable = false,
            _ if cap.kind == "number" && cap.writable => match limits(c, find("program")) {
                Some((min, max)) => cap = Capability { step: c["step"].as_f64().or(Some(1.)), ..cap.range(min.ceil(), max.floor()) },
                None => cap.writable = false,
            },
            _ => {}
        }
        if matches!(cap.kind.as_str(), "enum" | "action") && cap.options.is_empty() {
            continue;
        }
        if cap.writable {
            paths.insert(id.into(), json!(format!("{cavity}{path}")));
        }
        t.can(cap);
    }
    t.config.extend([("paths".to_string(), Value::Object(paths)), ("words".to_string(), Value::Object(words))]);
}

/// An oven may name them for every programme instead.
fn limits(c: &Value, program: &Value) -> Option<(f64, f64)> {
    let of = |v: &Value| v["min"].as_f64().zip(v["max"].as_f64());
    let each = || program["values"].as_object()?.values().filter_map(|p| of(&p["targetTemperatureC"])).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
    of(c).or_else(each)
}

fn key(id: &str, cavity: &str) -> String {
    format!("{id}/{cavity}").trim_end_matches('/').into()
}

fn things(a: &Value, info: &Value, answer: &Value) -> Vec<Thing> {
    let (id, about) = (a["applianceId"].as_str().unwrap_or_default(), &info["applianceInfo"]);
    let mut out = vec![];
    for cavity in CAVITIES {
        let mut t =
            Thing::new(key(id, cavity), a["applianceName"].as_str().unwrap_or("Electrolux"), kind(a["applianceType"].as_str().unwrap_or_default()));
        t.model = Some(format!("{} {}", about["brand"].as_str().unwrap_or_default(), about["model"].as_str().unwrap_or_default()).trim().into());
        t.online = answer["connectionState"] == "connected";
        t.state = state(cavity, answer);
        abilities(&mut t, cavity, &info["capabilities"]);
        if !t.caps.is_empty() {
            out.push(t);
        }
    }
    if out.len() > 1 {
        out.iter_mut().enumerate().for_each(|(i, t)| t.name += &format!(" {}", i + 1));
    }
    out
}

fn body(d: &Device, cap: &str, value: &Value) -> Result<Value> {
    let path = d.config["paths"][cap].as_str().context(GONE)?;
    let theirs = match (cap, value.as_str().unwrap_or_default()) {
        ("on" | "supercool" | "superfrost", _) => json!(if value == true { "ON" } else { "OFF" }),
        ("action", "start") if d.state.get("status").is_some_and(|s| s == "paused") && d.config["resumes"] != false => json!("RESUME"),
        ("action", "start") => json!("START"),
        ("action", "pause") => json!("PAUSE"),
        ("action", _) => json!("STOPRESET"),
        ("program" | "mode" | "fan_mode" | "swing_mode", word) => d.config["words"][cap].get(word).cloned().context(GONE)?,
        // Some want a word for these and some a yes or no.
        ("light" | "child_lock", _) => d.config["words"][cap].get(value.to_string()).unwrap_or(value).clone(),
        _ => value.clone(),
    };
    Ok(path.rsplit('/').fold(theirs, |v, key| json!({key: v})))
}

impl Electrolux {
    fn signed(&self, request: RequestBuilder, link: &Link) -> RequestBuilder {
        request.header("x-api-key", link.get("key")).bearer_auth(link.get("access"))
    }
    async fn ask(&self, http: &Client, link: &Link, path: &str) -> Result<Value> {
        json(self.signed(http.get(format!("{}/api/v1/{path}", self.api)), link)).await
    }
}

#[async_trait]
impl Maker for Electrolux {
    fn about(&self) -> About {
        let needs = vec![secret("key", "API key"), secret("access", "Access token"), secret("refresh", "Refresh token")];
        About { id: "electrolux", name: "Electrolux, AEG, Frigidaire", cloud: true, kind: "appliance", needs, mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        // The refresh token works once: it is not spent while the service is out of reach. An old access token does not matter.
        if let Err(e) = self.ask(http, link, "appliances").await
            && e.to_string() != SIGN_IN
        {
            return Err(e);
        }
        // Nobody knows how old the pasted access token is.
        Ok(Step::Done(self.renew(http, link).await?))
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        let request = http.post(format!("{}/api/v1/token/refresh", self.api)).json(&json!({"refreshToken": link.get("refresh")}));
        let v = json(self.signed(request, link)).await?;
        tokens(&json!({"access_token": v["accessToken"], "refresh_token": v["refreshToken"], "expires_in": v["expiresIn"]}))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = self.ask(http, link, "appliances").await?;
        let mut out = vec![];
        for a in all.as_array().into_iter().flatten().filter(|a| a["applianceId"].as_str().is_some_and(plain)).take(50) {
            let path = format!("appliances/{}", a["applianceId"].as_str().unwrap_or_default());
            // One that fails must not hide the others.
            let Ok(info) = self.ask(http, link, &format!("{path}/info")).await else { continue };
            let state = self.ask(http, link, &format!("{path}/state")).await.unwrap_or_default();
            out.extend(things(a, &info, &state));
        }
        Ok(out)
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let (mut out, mut trouble) = (vec![], None);
        for d in devices {
            let (id, cavity) = d.key.split_once('/').unwrap_or((&d.key, ""));
            match self.ask(http, link, &format!("appliances/{id}/state")).await {
                Ok(answer) => {
                    let mut t = Thing::new(&d.key, "", &d.kind);
                    t.online = answer["connectionState"] == "connected";
                    t.state = state(&if cavity.is_empty() { String::new() } else { format!("{cavity}/") }, &answer);
                    out.push(t);
                }
                Err(e) if e.to_string() == SIGN_IN => return Err(e),
                // Perhaps only this one was taken out of the account.
                Err(e) => trouble = Some(e),
            }
        }
        trouble.filter(|_| out.is_empty()).map_or(Ok(out), Err)
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let id = d.key.split('/').next().unwrap_or_default();
        let request = http.put(format!("{}/api/v1/appliances/{id}/command", self.api)).json(&body(d, cap, value)?);
        match bytes(self.signed(request, link)).await {
            Err(e) if e.to_string().ends_with(": 406") => bail!("The appliance refused. Check that it is online and allow remote control on it."),
            r => r.map(drop),
        }
    }
    fn every(&self, devices: usize) -> Duration {
        // The stream sends only some of the properties. At most 4320 questions a day.
        Duration::from_secs(300.max(20 * devices as u64))
    }
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let v = self.ask(http, link, "configurations/livestream").await?;
        let request = self.signed(http.get(theirs(v["url"].as_str().context(SILENT)?, &self.api, &["electrolux.one", "electrolux.com"])?), link);
        stream(request, Duration::from_secs(120), &tx, heard).await
    }
}

fn heard(said: Said) -> Vec<Change> {
    let v: Value = serde_json::from_str(&said.data).unwrap_or_default();
    let (Some(id), Some(path)) = (v["applianceId"].as_str(), v["property"].as_str()) else { return vec![] };
    if path == "connectivityState" {
        return vec![Change::Look];
    }
    let (cavity, path) = CAVITIES[1..].iter().find_map(|c| Some((*c, path.strip_prefix(c)?))).unwrap_or(("", path));
    let mut state = Map::new();
    read(&mut state, path, &v["value"]);
    if state.is_empty() { vec![] } else { vec![Change::Says { key: key(id, cavity), state }] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use axum::{
        Json, Router,
        extract::Path,
        http::{HeaderMap, StatusCode},
        routing::{get, post, put},
    };

    fn values(list: &[&str]) -> Value {
        list.iter().map(|v| (v.to_string(), json!({}))).collect()
    }
    fn one(kind: &str, info: Value, reported: Value) -> Vec<Thing> {
        let a = json!({"applianceId": "999011524_00:94700001-443E070ABC12", "applianceName": "Mine", "applianceType": kind});
        things(&a, &info, &json!({"properties": {"reported": reported}, "connectionState": "connected"}))
    }
    fn device(t: &Thing) -> Device {
        let d =
            json!({"id": "d", "name": t.name, "kind": t.kind, "adapter": "electrolux", "config": t.config, "capabilities": t.caps, "state": t.state});
        serde_json::from_value(d).unwrap()
    }
    fn dishwasher() -> (Value, Value) {
        let info = json!({"applianceInfo": {"brand": "AEG", "model": "SprayZone"}, "capabilities": {
            "applianceState": {"access": "read", "type": "string", "values": values(&["ALARM", "DELAYED_START", "END_OF_CYCLE", "IDLE", "OFF", "PAUSED", "READY_TO_START", "RUNNING"])},
            "executeCommand": {"access": "write", "type": "string", "values": values(&["PAUSE", "RESUME", "START", "STOPRESET"])},
            "cyclePhase": {"access": "read", "type": "string"}, "doorState": {"access": "read", "type": "string"}, "timeToEnd": {"access": "read", "type": "number"},
            "userSelections/programUID": {"access": "readwrite", "type": "string", "values": {"ECO": {}, "MACHINE_SETTINGS_HIDDEN_TEST": {"disabled": true}, "NORMAL90": {}}}}});
        let state = json!({"doorState": "OPEN", "applianceState": "OFF", "cyclePhase": "UNAVAILABLE", "userSelections": {"programUID": "NORMAL90"}, "timeToEnd": 8340});
        (info, state)
    }

    #[test]
    fn an_air_conditioner_a_machine_and_a_fridge() {
        let info = json!({"applianceInfo": {"brand": "FRIGIDAIRE", "model": "GHPC132AB1"}, "capabilities": {
            "ambientTemperatureC": {"access": "read", "type": "temperature"}, "applianceState": {"access": "read", "type": "string", "values": values(&["OFF", "RUNNING"])},
            "executeCommand": {"access": "write", "type": "string", "values": values(&["OFF", "ON"])},
            "fanSpeedSetting": {"access": "readwrite", "type": "string", "values": values(&["AUTO", "HIGH", "LOW", "MIDDLE"])},
            "mode": {"access": "readwrite", "type": "string", "values": {"AUTO": {}, "COOL": {}, "DRY": {}, "FANONLY": {}, "OFF": {"disabled": true}}},
            "targetTemperatureC": {"access": "readwrite", "max": 32.22, "min": 15.56, "step": 1, "type": "temperature"}, "uiLockMode": {"access": "readwrite", "type": "boolean"}}});
        let list = one(
            "AC",
            info,
            json!({"applianceState": "RUNNING", "mode": "FANONLY", "fanSpeedSetting": "MIDDLE", "targetTemperatureC": 21, "uiLockMode": false}),
        );
        let ac = &list[0];
        assert_eq!((list.len(), ac.kind.as_str(), ac.model.as_deref()), (1, "ac", Some("FRIGIDAIRE GHPC132AB1")));
        let cap = |id: &str| ac.caps.iter().find(|c| c.id == id).cloned();
        assert_eq!(
            (cap("mode").unwrap().options, cap("fan_mode").unwrap().options),
            (["auto", "cool", "dry", "fan_only"].map(String::from).to_vec(), ["auto", "low", "medium", "high"].map(String::from).to_vec())
        );
        assert_eq!((cap("target_temperature").unwrap().min, cap("target_temperature").unwrap().max), (Some(16.), Some(32.)));
        assert!(cap("status").is_none() && cap("action").is_none() && cap("on").unwrap().writable && cap("temperature").is_some());
        assert_eq!(
            (&ac.state["mode"], &ac.state["fan_mode"], &ac.state["on"], &ac.state["child_lock"]),
            (&json!("fan_only"), &json!("medium"), &json!(true), &json!(false))
        );
        let ask = |cap: &str, v: Value| body(&device(ac), cap, &v).unwrap();
        assert_eq!(ask("on", json!(false)), json!({"executeCommand": "OFF"}));
        assert_eq!(ask("mode", json!("fan_only")), json!({"mode": "FANONLY"}));

        let (info, state) = dishwasher();
        let mut machine = one("DW", info, state).remove(0);
        let want = json!({"contact": true, "on": false, "status": "idle", "phase": "", "program": "normal90", "remaining": 0});
        assert_eq!(Value::Object(machine.state.clone()), want);
        assert_eq!(body(&device(&machine), "program", &json!("eco")).unwrap(), json!({"userSelections": {"programUID": "ECO"}}));
        assert_eq!(body(&device(&machine), "action", &json!("start")).unwrap(), json!({"executeCommand": "START"}));
        machine.state.insert("status".into(), json!("paused"));
        assert_eq!(body(&device(&machine), "action", &json!("start")).unwrap(), json!({"executeCommand": "RESUME"}));
        machine.config.insert("resumes".into(), json!(false));
        assert_eq!(body(&device(&machine), "action", &json!("start")).unwrap(), json!({"executeCommand": "START"}));

        let info = json!({"capabilities": {"fridge": {"fastMode": {"access": "readwrite"}, "doorState": {"access": "read"}}, "freezer": {"targetTemperatureC": {"access": "readwrite", "min": -23.0, "max": -13.0, "step": 1.0}}}});
        let fridge =
            one("CR", info, json!({"fridge": {"doorState": "CLOSED", "fastMode": "ON"}, "freezer": {"targetTemperatureC": -18.0}})).remove(0);
        assert_eq!(
            (&fridge.state["contact"], &fridge.state["supercool"], &fridge.state["freezer_temperature"]),
            (&json!(false), &json!(true), &json!(-18.0))
        );
        assert_eq!(body(&device(&fridge), "freezer_temperature", &json!(-20)).unwrap(), json!({"freezer": {"targetTemperatureC": -20}}));
    }

    #[test]
    fn ovens_with_limits_by_programme_and_with_two_cavities() {
        let info = json!({"capabilities": {"targetTemperatureC": {"access": "readwrite"}, "program": {"access": "readwrite", "values": {
            "AUGRATIN": {"targetTemperatureC": {"min": 80, "max": 230, "step": 5}}, "TRUE_FAN": {"targetTemperatureC": {"min": 30, "max": 250}}, "DRYING": {}}}}});
        let oven = one("OV", info, json!({"program": "TRUE_FAN"})).remove(0);
        let target = oven.caps.iter().find(|c| c.id == "target_temperature").unwrap();
        assert_eq!((target.writable, target.min, target.max), (true, Some(30.), Some(250.)));

        let cavity = json!({"applianceState": {"access": "read", "values": values(&["IDLE", "RUNNING"])}, "executeCommand": {"access": "write", "values": values(&["START", "STOPRESET"])}});
        let list = one(
            "SO",
            json!({"capabilities": {"upperOven": cavity, "bottomOven": cavity}}),
            json!({"upperOven": {"applianceState": "IDLE"}, "bottomOven": {"applianceState": "RUNNING"}}),
        );
        assert_eq!(
            (list.len(), list[1].name.as_str(), list[1].key.as_str(), &list[1].state["status"]),
            (2, "Mine 2", "999011524_00:94700001-443E070ABC12/bottomOven", &json!("running"))
        );
        assert_eq!(body(&device(&list[1]), "action", &json!("stop")).unwrap(), json!({"bottomOven": {"executeCommand": "STOPRESET"}}));
    }

    #[test]
    fn the_stream_names_one_property() {
        let of = |property: &str, value: Value| {
            let data = json!({"userId": "db353fbbb09c46109e98fa2271564123", "applianceId": "944035182_00:50300009-443E073D514A", "property": property, "value": value});
            heard(Said { data: data.to_string(), ..Default::default() })
        };
        let says = |list: Vec<Change>| match &list[..] {
            [Change::Says { key, state }] => (key.clone(), Value::Object(state.clone())),
            _ => Default::default(),
        };
        assert_eq!(says(of("targetTemperatureC", json!(150.0))), ("944035182_00:50300009-443E073D514A".into(), json!({"target_temperature": 150.0})));
        assert_eq!(says(of("userSelections/analogSpinSpeed", json!("1200_RPM"))).1, json!({"spin": 1200.0}));
        assert_eq!(says(of("bottomOven/timeToEnd", json!(61))), ("944035182_00:50300009-443E073D514A/bottomOven".into(), json!({"remaining": 2.0})));
        assert!(matches!(of("connectivityState", json!("disconnected"))[..], [Change::Look]));
        assert!(of("networkInterface", json!({})).is_empty() && heard(Said { event: "ping".into(), ..Default::default() }).is_empty());
    }

    /// Every refresh token works once, and none is spent while the service is down.
    #[tokio::test]
    async fn from_the_pasted_tokens_to_a_start() {
        let asked = Arc::new(Mutex::new(Vec::<String>::new()));
        let (refreshes, puts, down) = (asked.clone(), asked.clone(), Arc::new(Mutex::new(true)));
        let out = down.clone();
        let app = Router::new()
            .route("/api/v1/token/refresh", post(move |headers: HeaderMap, Json(b): Json<Value>| async move {
                let mut asked = refreshes.lock().unwrap();
                let n = asked.len() + 1;
                asked.push(format!("{} {}", headers["x-api-key"].to_str().unwrap(), b["refreshToken"].as_str().unwrap()));
                // The first one runs out at once.
                Json(json!({"accessToken": format!("a{n}"), "expiresIn": if n == 1 { 0 } else { 43200 }, "tokenType": "Bearer", "refreshToken": format!("r{n}"), "scope": "email offline_access"}))
            }))
            .route("/api/v1/appliances", get(move |headers: HeaderMap| async move {
                match (*out.lock().unwrap(), headers["authorization"] == "Bearer old") {
                    (true, _) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": "developers_0005"}))),
                    (_, true) => (StatusCode::UNAUTHORIZED, Json(json!({"error": "cas_3400", "message": "Unauthorized"}))),
                    _ => (StatusCode::OK, Json(json!([{"applianceId": "911438421_03:33109002-443E07338CF5", "applianceName": "Dishwasher", "applianceType": "DW"}]))),
                }
            }))
            .route("/api/v1/appliances/{id}/info", get(|| async { Json(dishwasher().0) }))
            .route("/api/v1/appliances/{id}/state", get(|| async { Json(json!({"properties": {"reported": dishwasher().1}, "connectionState": "connected"})) }))
            .route("/api/v1/appliances/{id}/command", put(move |headers: HeaderMap, Path(id): Path<String>, body: String| async move {
                puts.lock().unwrap().push(format!("{id} {} {body}", headers["authorization"].to_str().unwrap()));
                if body.contains("START") { StatusCode::OK } else { StatusCode::NOT_ACCEPTABLE }
            }));
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api = format!("http://{}", server.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(server, app).await });

        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let made = Made::new(&hub, Box::new(Electrolux { api })).unwrap();
        hub.add_adapter(made.clone());
        let answers = Map::from_iter([("key".into(), json!("k")), ("access".into(), json!("old")), ("refresh".into(), json!("r0"))]);
        assert!(made.connect(&hub, None, answers.clone()).await.is_err() && asked.lock().unwrap().is_empty());
        *down.lock().unwrap() = false;
        assert_eq!(made.connect(&hub, None, answers).await.unwrap()["found"], 1);

        let mut events = hub.events.subscribe();
        hub.discover("session-1".into(), "electrolux", None).unwrap();
        while !matches!(events.recv().await.unwrap(), crate::hub::Event::DiscoveryDone { .. }) {}
        let d = hub.add_device("session-1", "911438421_03:33109002-443E07338CF5", None, None, Map::new()).await.unwrap();
        hub.command(&d.id, "action", json!("start")).await.unwrap();
        let refused = hub.command(&d.id, "action", json!("pause")).await.unwrap_err();
        assert_eq!(refused.to_string(), "The appliance refused. Check that it is online and allow remote control on it.");
        let asked = asked.lock().unwrap();
        assert_eq!(asked[..2], ["k r0", "k r1"], "the new token replaces the one that was spent");
        assert_eq!(asked[2], r#"911438421_03:33109002-443E07338CF5 Bearer a2 {"executeCommand":"START"}"#);
    }

    #[test]
    fn every_kind_and_what_a_hob_and_a_washer_say() {
        for (theirs, ours) in
            [("WM", "washer"), ("TD", "dryer"), ("PUREA9", "freshener"), ("Husky", "dehumidifier"), ("PUREi9", "vacuum"), ("CR", "appliance")]
        {
            assert_eq!(kind(theirs), ours);
        }
        let states = ["RUNNING", "PAUSED", "DELAYED_START", "END_OF_CYCLE", "ALARM", "IDLE"];
        let info = json!({"capabilities": {"applianceState": {"access": "read", "values": values(&states)}, "userSelections/analogSpinSpeed": {"access": "readwrite", "values": values(&["1200_RPM"])},
            "cavityLight": {"access": "readwrite"}, "targetTemperatureC": {"access": "readwrite"}, "hobZone1/heatingQualitativeLevel": {"access": "readwrite"}}});
        for (theirs, ours) in states.iter().zip(["running", "paused", "delayed", "done", "error", "idle"]) {
            let t = one("WM", info.clone(), json!({"applianceState": theirs, "userSelections": {"analogSpinSpeed": "1200_RPM"}, "cavityLight": "ON", "hobZone1": {"heatingQualitativeLevel": 0}})).remove(0);
            assert_eq!(
                (&t.state["status"], &t.state["spin"], &t.state["light"], &t.state["zone_1"]),
                (&json!(ours), &json!(1200.0), &json!(true), &json!("off"))
            );
            let writable: Vec<_> = t.caps.iter().filter(|c| c.writable).map(|c| c.id.as_str()).collect();
            assert_eq!(writable, ["light"], "no spin alone, no heat of a hob, no temperature without its limits");
        }
        // One oven wants a word for its light, another one a yes or no.
        for (says, on) in
            [(json!({"access": "readwrite", "values": values(&["ON", "OFF"])}), json!("ON")), (json!({"access": "readwrite"}), json!(true))]
        {
            let oven = one("OV", json!({"capabilities": {"cavityLight": says}}), json!({"cavityLight": "OFF"})).remove(0);
            assert_eq!(body(&device(&oven), "light", &json!(true)).unwrap(), json!({"cavityLight": on}));
        }
    }

    #[tokio::test]
    async fn an_oven_that_left_the_account_and_the_stream() {
        use super::super::tests::{maker, since, state};
        let there = Arc::new(Mutex::new(String::new()));
        let stream = there.clone();
        let (at, asked) = maker(move |h, q| match q {
            _ if h["x-api-key"] != "k" => json!(401),
            "GET /api/v1/appliances/o1/state" => {
                json!({"connectionState": "disconnected", "properties": {"reported": {"bottomOven": {"applianceState": "RUNNING"}}}})
            }
            "GET /api/v1/configurations/livestream" => json!({"url": stream.lock().unwrap().clone()}),
            "GET /live" => json!("data: {\"applianceId\":\"o1\",\"property\":\"mode\",\"value\":\"COOL\"}\n\n"),
            _ => json!(404),
        })
        .await;
        *there.lock().unwrap() = format!("{at}/live");
        let (electrolux, http) = (Electrolux { api: at }, Client::new());
        let link = |key: &str| super::super::lifx::tests::link("", &[("key", key)]);
        let d = |key: &str| super::super::tests::added(&Thing::new(key, "", "stove"));
        let read = electrolux.read(&http, &link("k"), &[d("gone"), d("o1/bottomOven")]).await.unwrap();
        assert_eq!(
            (read.len(), read[0].key.as_str(), read[0].online, state(&read[0])),
            (1, "o1/bottomOven", false, json!({"on": true, "status": "running"}))
        );
        assert!(electrolux.read(&http, &link("k"), &[d("gone")]).await.is_err(), "nobody answers at all");
        assert_eq!(electrolux.read(&http, &link("old"), &[d("gone"), d("o1")]).await.unwrap_err().to_string(), SIGN_IN);
        since(&asked);
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        electrolux.listen(&http, &link("k"), tx).await.unwrap();
        assert!(matches!(rx.recv().await, Some(Change::Says { key, state }) if key == "o1" && state["mode"] == "cool"));
        *there.lock().unwrap() = "http://192.168.1.1/live".into();
        assert!(electrolux.listen(&http, &link("k"), tokio::sync::mpsc::channel(1).0).await.is_err(), "the key goes to nobody else");
    }
}
