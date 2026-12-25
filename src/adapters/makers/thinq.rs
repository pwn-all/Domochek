//! LG ThinQ Connect with the owner's personal token: https://github.com/thinq-connect/pythinqconnect (Apache-2.0).
//! Every appliance describes in a "profile" what it can tell and what it takes. The shapes of `temperatureInUnits` and the pairing
//! of fan and lamp come from that SDK and from LG's payloads in Home Assistant's tests.
//!
//! shortcut: asked about once a minute; LG also sends changes over MQTT, but wants a certificate for an RSA key, which nothing here can
//! make. Listen there once the hub has an RSA library.
use super::*;
use crate::adapters::mqtt::entities::num;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::Method;
use sha2::{Digest, Sha256};

/// The same for everybody; LG publishes it in its SDK.
const API_KEY: &str = "v6GFvkweNo7DK7yD3ylIZ9w52aKBU0eJ7wLXkSR3";
const OFFLINE: &str = "The appliance is not connected to the LG cloud.";
const NOT_NOW: &str = "The appliance does not allow this right now.";

pub struct ThinQ {
    /// `{region}` stands for one of LG's three.
    pub api: String,
}
impl Default for ThinQ {
    fn default() -> Self {
        Self { api: "https://api-{region}.lgthinq.com".into() }
    }
}

fn region(country: &str) -> Option<&'static str> {
    const ASIA: &str = "AU BD CN HK ID IN JP KH KR LA LK MM MY NP NZ PH SG TH TW VN";
    const AMERICA: &str = "AG AR AW BB BO BR BS BZ CA CL CO CR CU DM DO EC GD GT GY HN HT JM KN LC MX NI PA PE PR PY SR SV TT US UY VC VE";
    const EUROPE: &str = "AE AF AL AM AO AT AZ BA BE BF BG BH BJ BY CD CF CG CH CI CM CV CY CZ DE DJ DK DZ EE EG ES ET FI FR GA GB GE GH GM GN \
        GQ GR HR HU IE IL IQ IR IS IT JO KE KG KW KZ LB LR LT LU LV LY MA MD ME MK ML MR MT MU MW NE NG NL NO OM PK PL PS PT QA RO RS RU RW SA SD \
        SE SI SK SL SN SO ST SY TD TG TN TR TZ UA UG UZ XK YE ZA ZM";
    let within = |list: &str| list.split(' ').any(|c| c == country);
    [("kic", ASIA), ("aic", AMERICA), ("eic", EUROPE)].into_iter().find(|(_, list)| within(list)).map(|(region, _)| region)
}

fn trouble(code: &str) -> anyhow::Error {
    anyhow::anyhow!(match code {
        "1103" | "1218" | "1302" | "1303" => SIGN_IN,
        "1304" => "Open the LG ThinQ app and accept the new terms first.",
        "1305" | "1308" | "1309" => "The token does not allow this. Make a new one with all permissions.",
        "1222" => OFFLINE,
        "1306" => BUSY,
        "2301" => REMOTE,
        "1223" | "2205" | "2207" | "2208" | "2302" | "2303" | "2304" | "2305" => NOT_NOW,
        _ => return anyhow::anyhow!("The answer was an error: {code}"),
    })
}

fn kind(of: &str) -> &'static str {
    match of.trim_start_matches("DEVICE_") {
        "AIR_CONDITIONER" => "ac",
        // An air-to-water heat pump: https://www.lge.co.kr/kr/business/product/cooling/system-boiler
        "SYSTEM_BOILER" => "heat_pump",
        "WATER_HEATER" => "boiler",
        "AIR_PURIFIER" | "AIR_PURIFIER_FAN" | "HUMIDIFIER" | "CEILING_FAN" | "VENTILATOR" => "freshener",
        "DEHUMIDIFIER" => "dehumidifier",
        "DISH_WASHER" => "dishwasher",
        "WASHER" | "WASHTOWER_WASHER" | "WASHCOMBO_MAIN" | "WASHCOMBO_MINI" => "washer",
        "DRYER" | "WASHTOWER_DRYER" => "dryer",
        "OVEN" | "COOKTOP" => "stove",
        "MICROWAVE_OVEN" => "microwave",
        "ROBOT_CLEANER" | "STICK_CLEANER" => "vacuum",
        "PLANT_CULTIVATOR" => "planter",
        _ => "appliance",
    }
}

/// Most appliances are one; a tower is two in one, and an oven or a washing machine may have several chambers.
/// Each part has a name (empty for the first or only one).
fn parts(all: &Value) -> Vec<(String, &Value)> {
    if let Some(list) = all.as_array() {
        let name = |i: usize, p: &Value| if i == 0 { String::new() } else { p["location"]["locationName"].as_str().unwrap_or_default().into() };
        return list
            .iter()
            .take(8)
            .enumerate()
            .map(|(i, p)| (i, name(i, p), p))
            .filter(|(i, n, _)| *i == 0 || !n.is_empty())
            .map(|(_, n, p)| (n, p))
            .collect();
    }
    let tower: Vec<_> = ["washer", "dryer"].into_iter().filter(|k| all[*k].is_object()).map(|k| (k.to_string(), &all[k])).collect();
    if tower.is_empty() { vec![(String::new(), all)] } else { tower }
}

/// Their word → ours.
fn word(raw: &str) -> String {
    match raw {
        "AIR_DRY" => "dry",
        "FAN" => "fan_only",
        "MID" => "medium",
        "ENERGY_SAVING" => "eco",
        "SILENT" => "quiet",
        _ => return raw.to_lowercase(),
    }
    .into()
}

fn status(kind: &str, raw: &str) -> Option<&'static str> {
    Some(match raw {
        "ERROR" | "POWER_FAIL" => "error",
        "PAUSE" | "PAUSED" | "FROZEN_PREVENT_PAUSE" => "paused",
        "CHARGING" => "charging",
        "HOMING" => "returning",
        "WORKING" | "MACROSECTOR" | "MONITORING_DETECTING" | "MONITORING_MOVING" | "MONITORING_POSITIONING" => "cleaning",
        "RESERVED" => "delayed",
        "END" | "DONE" | "CLEANING_IS_DONE" => "done",
        "POWER_OFF"
        | "INITIAL"
        | "SLEEP"
        | "FROZEN_PREVENT_INITIAL"
        | "FIRMWARE"
        | "PREFERENCE"
        | "CANCEL"
        | "STANDBY"
        | "INITIALIZING"
        | "DIAGNOSIS"
        | "RESERVATION"
        | "SETDATE" => "idle",
        "DETECTING"
        | "SOAKING"
        | "RUNNING"
        | "RINSING"
        | "SPINNING"
        | "DRYING"
        | "COOL_DOWN"
        | "COOLING"
        | "RINSE_HOLD"
        | "REFRESHING"
        | "STEAM_SOFTENING"
        | "SMART_GRID_RUN"
        | "ADD_DRAIN"
        | "DETERGENT_AMOUNT"
        | "PREWASH"
        | "SHOES_MODULE"
        | "PROOFING"
        | "DISPENSING"
        | "SOFTENING"
        | "CHECKING_TURBIDITY"
        | "CHANGE_CONDITION"
        | "DISPLAY_LOADSIZE"
        | "FROZEN_PREVENT_RUNNING"
        | "WRINKLE_CARE"
        | "NIGHT_DRY"
        | "COOKING_IN_PROGRESS"
        | "PREHEATING"
        | "PREHEATING_IS_DONE"
        | "CLEANING"
            if kind != "vacuum" =>
        {
            "running"
        }
        _ => return None,
    })
}

/// What a property may be set to: words, or a range.
fn takes(spec: &Value) -> Option<&Value> {
    spec["mode"].as_array().is_some_and(|m| m.iter().any(|m| m == "w")).then(|| &spec["value"]["w"])
}
fn words(list: &Value) -> Vec<&str> {
    list.as_array().into_iter().flatten().filter_map(Value::as_str).take(64).collect()
}

/// Of several entries the one in degrees Celsius; older profiles have only one.
fn metric(v: &Value) -> &Value {
    v.as_array().map_or(v, |list| list.iter().find(|t| t["unit"] == "C").or(list.first()).unwrap_or(&Value::Null))
}

/// Where a temperature is read and written: our name, their resource, and their property.
const DEGREES: [(&str, &str, &str); 10] = [
    ("temperature", "temperatureInUnits", "currentTemperature"),
    ("temperature", "temperature", "currentTemperature"),
    ("temperature", "roomTemperatureInUnits", "airCurrentTemperature"),
    ("temperature", "roomTemperatureInUnits", "currentTemperature"),
    ("supply_temperature", "roomTemperatureInUnits", "outWaterCurrentTemperature"),
    ("return_temperature", "roomTemperatureInUnits", "inWaterCurrentTemperature"),
    ("water_temperature", "hotWaterTemperatureInUnits", "currentTemperature"),
    ("target_temperature", "temperatureInUnits", "targetTemperature"),
    ("target_temperature", "temperature", "targetTemperature"),
    ("target_temperature", "hotWaterTemperatureInUnits", "targetTemperature"),
];

/// Compartments of a fridge: our name and what it is called.
const COLD: [(&str, &str, Option<&str>); 3] = [
    ("FRIDGE", "target_temperature", None),
    ("FREEZER", "freezer_temperature", Some("Freezer")),
    ("CONVERTIBLE", "convertible_temperature", Some("Convertible zone")),
];

/// One part of an appliance out of its profile and its state. `config.how` keeps the resource and property behind everything that can be set.
fn thing(item: &Value, part: &str, profile: &Value, state: &Value) -> Thing {
    let (id, info) = (item["deviceId"].as_str().unwrap_or_default(), &item["deviceInfo"]);
    let of = info["deviceType"].as_str().unwrap_or_default();
    let name = info["alias"].as_str().unwrap_or("LG");
    let (key, name) =
        if part.is_empty() { (id.into(), name.into()) } else { (format!("{id}:{part}"), format!("{name} ({})", word(part).replace('_', " "))) };
    let kind = if matches!(part, "washer" | "dryer") { part } else { kind(of) };
    let mut t = Thing::new(key, name, kind);
    t.model = info["modelName"].as_str().map(String::from);
    let mut how = Map::new();
    let n = Capability::number;
    let text = |r: &str, p: &str| state[r][p].as_str().unwrap_or_default();

    for (p, spec) in profile["operation"].as_object().into_iter().flatten() {
        let list = takes(spec).map(words).unwrap_or_default();
        if list.contains(&"POWER_ON") && list.contains(&"POWER_OFF") && !list.contains(&"START") {
            let on = state["operation"][p].as_str().map(|s| s == "POWER_ON");
            t.can(Capability::bool("on").writable());
            t.says(Capability::bool("on").writable(), json!(on));
            how.entry("on").or_insert(json!(["operation", p]));
        } else if p != "airCleanOperationMode" && (list.contains(&"START") || list.contains(&"STOP")) {
            // An oven is not lit from afar, and it would want a mode and a temperature with it.
            let can = [("start", "START"), ("pause", "PAUSE"), ("stop", "STOP"), ("dock", "HOMING")];
            let can: Vec<&str> = can.into_iter().filter(|(a, w)| list.contains(w) && (kind != "stove" || *a == "stop")).map(|(a, _)| a).collect();
            if !can.is_empty() {
                t.can(Capability::list("action", "action", &can).writable());
                how.entry("action").or_insert(json!(["operation", p]));
            }
        }
    }

    if profile["runState"]["currentState"].is_object() {
        const VACUUM: &[&str] = &["idle", "cleaning", "paused", "returning", "charging", "error"];
        const MACHINE: &[&str] = &["idle", "delayed", "running", "paused", "done", "error"];
        let cap = Capability::list("status", "enum", if kind == "vacuum" { VACUUM } else { MACHINE });
        t.can(cap.clone());
        let word = status(kind, text("runState", "currentState"));
        t.says(cap, json!(word));
        if profile["timer"]["remainMinute"].is_object() {
            // What is left of a machine that stands still is the length of its programme.
            let left = |p: &str| num(&state["timer"][p]).unwrap_or_default();
            let left = if matches!(word, Some("running" | "paused")) { left("remainHour") * 60. + left("remainMinute") } else { 0. };
            t.says(n("remaining", "min"), left);
        }
    }

    // Resources whose name depends on the appliance: airConJobMode, humidifierJobMode …
    for (r, spec) in profile.as_object().into_iter().flatten().filter(|(r, _)| r.ends_with("JobMode") && *r != "robotCleanerJobMode") {
        choose(&mut t, &mut how, "mode", r, "currentJobMode", &spec["currentJobMode"], state);
    }
    for p in ["windStrength", "windStrengthLevel"] {
        choose(&mut t, &mut how, "fan_mode", "airFlow", p, &profile["airFlow"][p], state);
    }
    let swings = |p: &str| takes(&profile["windDirection"][p]).is_some();
    if let Some(list) = match (swings("rotateUpDown"), swings("rotateLeftRight")) {
        (true, true) => Some(&["off", "vertical", "horizontal", "both"][..]),
        (true, false) => Some(&["off", "vertical"][..]),
        (false, true) => Some(&["off", "horizontal"][..]),
        _ => None,
    } {
        let on = |p: &str| state["windDirection"][p] == true;
        let now = match (on("rotateUpDown"), on("rotateLeftRight")) {
            (true, true) => "both",
            (true, false) => "vertical",
            (false, true) => "horizontal",
            _ => "off",
        };
        t.says(Capability::list("swing_mode", "enum", list).writable(), now);
        how.insert("swing_mode".into(), json!(list));
    }

    for (id, u, r, p) in [
        ("humidity", "%", "humidity", "currentHumidity"),
        ("humidity", "%", "airQualitySensor", "humidity"),
        ("pm25", "µg/m³", "airQualitySensor", "PM2"),
        ("co2", "ppm", "airQualitySensor", "CO2"),
        ("battery", "%", "battery", "percent"),
    ] {
        t.says(n(id, u), json!(num(&state[r][p])));
    }
    range(
        &mut t,
        &mut how,
        n("target_humidity", "%"),
        "",
        ["humidity", "targetHumidity"],
        &profile["humidity"]["targetHumidity"],
        state["humidity"]["targetHumidity"].clone(),
    );

    // A step of the maker's fan or lamp, as a part of the highest one.
    for (id, r, p) in [("speed", "ventilation", "fanSpeed"), ("brightness", "lamp", "lampBrightness")] {
        if let Some(max) = takes(&profile[r][p]).and_then(|w| num(&w["max"])).filter(|m| *m > 0.) {
            let cap = Capability { step: Some((100. / max).round()), ..n(id, "%").range(0., 100.).writable() };
            t.says(cap, json!(num(&state[r][p]).map(|v| (v / max * 100.).round())));
            how.insert(id.into(), json!([r, p, max]));
        }
    }
    for (id, name, p) in [
        ("superfrost", "Fast freezing", "expressMode"),
        ("superfrost", "Fast freezing", "rapidFreeze"),
        ("supercool", "Fast cooling", "expressFridge"),
    ] {
        if takes(&profile["refrigeration"][p]).is_some() && state["refrigeration"][p].is_boolean() && !how.contains_key(id) {
            t.says(Capability { name: Some(name.into()), ..Capability::bool(id).writable() }, state["refrigeration"][p].clone());
            how.insert(id.into(), json!(["refrigeration", p]));
        }
    }
    if let Some(doors) = state["doorStatus"].as_array() {
        t.says(Capability::bool("contact"), doors.iter().any(|d| d["doorState"] == "OPEN"));
    } else if let Some(door) = state["doorStatus"]["doorState"].as_str() {
        t.says(Capability::bool("contact"), door == "OPEN");
    }

    for (id, r, p) in DEGREES {
        let (spec, now) = (metric(&profile[r]), metric(&state[r]));
        if spec["locationName"].is_string() || spec[p].is_null() {
            continue;
        }
        // The older resource names both units; the limits seen there were in the first.
        let u = spec["unit"].as_str().or(spec["unit"]["value"]["r"][0].as_str()).unwrap_or("C");
        let id = if id == "temperature" && kind == "stove" {
            "oven_temperature"
        } else if id == "temperature" && kind == "boiler" && r == "temperatureInUnits" {
            "water_temperature"
        } else {
            id
        };
        // Told in both units, the first one is exact.
        let value = t.state.get(id).cloned().unwrap_or_else(|| json!(celsius(&now[p], now["unit"].as_str().unwrap_or(u))));
        let name = [("supply_temperature", "Flow temperature"), ("return_temperature", "Return temperature")].into_iter().find(|(of, _)| *of == id);
        let cap = Capability { name: name.map(|(_, name)| name.into()), ..n(id, "°C") };
        // The newer resource sometimes only tells what the older one takes.
        if takes(&spec[p]).is_some() && kind != "stove" && !how.contains_key(id) {
            range(&mut t, &mut how, cap, u, [r, p], &spec[p], value);
        } else {
            t.says(cap, value);
        }
    }
    for r in ["temperatureInUnits", "temperature"] {
        for spec in profile[r].as_array().into_iter().flatten().take(16) {
            let Some((place, id, name)) = COLD.into_iter().find(|(place, ..)| spec["locationName"] == *place) else { continue };
            let now = state[r].as_array().into_iter().flatten().find(|s| s["locationName"] == place).unwrap_or(&Value::Null);
            let p = if spec["targetTemperatureC"].is_object() { "targetTemperatureC" } else { "targetTemperature" };
            // A drawer for kimchi says a word instead of a number.
            if !now[p].is_number() || (p == "targetTemperature" && now["unit"] == "F") {
                continue;
            }
            let cap = Capability { name: name.map(String::from), ..n(id, "°C") };
            range(&mut t, &mut how, cap, "C", [r, p], &spec[p], now[p].clone());
            if let Some(h) = how.get_mut(id).and_then(Value::as_array_mut) {
                h.push(json!(place));
            }
        }
    }
    t.config = Map::from_iter([
        ("device".into(), item.clone()),
        ("part".into(), json!(part)),
        ("profile".into(), profile.clone()),
        ("how".into(), Value::Object(how)),
    ]);
    t
}

/// One of several words.
fn choose(t: &mut Thing, how: &mut Map<String, Value>, id: &str, r: &str, p: &str, spec: &Value, state: &Value) {
    let list = takes(spec).map(words).unwrap_or_default();
    if list.is_empty() || how.contains_key(id) {
        return;
    }
    let ours: Vec<String> = list.iter().map(|w| word(w)).collect();
    let cap = Capability::list(id, "enum", &ours.iter().map(String::as_str).collect::<Vec<_>>()).writable();
    t.can(cap.clone());
    t.says(cap, json!(state[r][p].as_str().map(word)));
    how.insert(id.into(), json!([r, p]));
}

/// A number within limits, which are in the unit `u`.
fn range(t: &mut Thing, how: &mut Map<String, Value>, mut cap: Capability, u: &str, [r, p]: [&str; 2], spec: &Value, now: Value) {
    if let Some(w) = takes(spec) {
        (cap.min, cap.max, cap.writable) = (celsius(&w["min"], u), celsius(&w["max"], u), true);
        cap.step = num(&w["step"]).filter(|_| u != "F");
        how.insert(cap.id.clone(), json!([r, p, u]));
        t.caps.retain(|c| c.id != cap.id);
        t.can(cap.clone());
    }
    t.says(cap, now);
}

/// The body of a command.
fn order(d: &Device, cap: &str, value: &Value) -> Result<Value> {
    let (how, profile) = (&d.config["how"][cap], &d.config["profile"]);
    let (r, p) = (how[0].as_str().context(GONE)?, how[1].as_str().unwrap_or_default());
    let list = || words(takes(&profile[r][p]).unwrap_or(&Value::Null));
    let set = |v: Value| json!({r: {p: v}});
    let mut body = match cap {
        "on" => set(json!(if value == true { "POWER_ON" } else { "POWER_OFF" })),
        "mode" | "fan_mode" => set(json!(list().into_iter().find(|w| *value == word(w).as_str()).context(GONE)?)),
        "swing_mode" => {
            let is = |a: &str| value == a || value == "both";
            let has = |w: &str| how.as_array().is_some_and(|l| l.iter().any(|x| x == w));
            let both = [("vertical", "rotateUpDown", is("vertical")), ("horizontal", "rotateLeftRight", is("horizontal"))];
            json!({"windDirection": both.into_iter().filter(|(w, ..)| has(w)).map(|(_, p, on)| (p.to_string(), json!(on))).collect::<Map<_, _>>()})
        }
        "action" => set(json!(match value.as_str().unwrap_or_default() {
            "start" if d.state.get("status").is_some_and(|s| s == "paused") && list().contains(&"RESUME") => "RESUME",
            "start" => "START",
            "pause" => "PAUSE",
            "stop" => "STOP",
            "dock" => "HOMING",
            _ => bail!(GONE),
        })),
        "speed" | "brightness" => {
            // LG takes the two only together.
            let mut both = Map::new();
            for id in ["speed", "brightness"] {
                let how = &d.config["how"][id];
                if let (Some(r), Some(p), Some(max)) = (how[0].as_str(), how[1].as_str(), how[2].as_f64()) {
                    let percent = if id == cap { value.as_f64() } else { d.state.get(id).and_then(Value::as_f64) }.unwrap_or_default();
                    both.insert(r.into(), json!({p: (percent / 100. * max).round() as i64}));
                }
            }
            Value::Object(both)
        }
        "superfrost" | "supercool" => set(value.clone()),
        _ => {
            let u = how[2].as_str().unwrap_or_default();
            let mut inner = Map::from_iter([(p.to_string(), if u == "F" { json!(fahrenheit(value)) } else { value.clone() })]);
            if let Some(place) = how[3].as_str() {
                inner.insert("locationName".into(), json!(place));
            }
            if !u.is_empty() && !p.ends_with('C') {
                inner.insert("unit".into(), json!(u));
            }
            json!({r: inner})
        }
    };
    let part = d.config["part"].as_str().unwrap_or_default();
    if let Some(place) = profile["location"]["locationName"].as_str() {
        body["location"] = json!({"locationName": place});
    }
    if matches!(part, "washer" | "dryer") {
        body = json!({part: body});
    }
    Ok(body)
}

impl ThinQ {
    async fn ask(&self, http: &Client, link: &Link, method: Method, path: &str, body: Option<Value>) -> Result<Value> {
        let country = link.get("country").to_uppercase();
        let region = region(&country).context("LG has no such country. Enter two letters, such as DE or US.")?;
        let mut r = http
            .request(method, format!("{}/{path}", self.api.replace("{region}", region)))
            .bearer_auth(link.get("token"))
            .header("x-country", country)
            .header("x-message-id", URL_SAFE_NO_PAD.encode(rand::random::<[u8; 16]>()))
            .header("x-client-id", link.get("client"))
            .header("x-api-key", API_KEY)
            .header("x-service-phase", "OP");
        if let Some(b) = body {
            r = r.header("x-conditional-control", "true").json(&b);
        }
        let (status, body) = answer(r).await?;
        let mut v: Value = serde_json::from_slice(&body).unwrap_or_default();
        match v["error"]["code"].as_str() {
            Some(code) => Err(trouble(code)),
            None => good(status, body).map(|_| v["response"].take()),
        }
    }

    /// Everything one appliance consists of. `profile` is what each part said it can do.
    async fn state(&self, http: &Client, link: &Link, item: &Value, profiles: &[(String, Value)]) -> Result<Vec<Thing>> {
        let id = item["deviceId"].as_str().filter(|id| plain(id)).context(GONE)?;
        let state = match self.ask(http, link, Method::GET, &format!("devices/{id}/state"), None).await {
            Ok(v) => Some(v),
            // Those concern the whole account, everything else only this appliance.
            Err(e) if [SIGN_IN, BUSY, SILENT].contains(&e.to_string().as_str()) => return Err(e),
            Err(_) => None,
        };
        let of = |part: &str, profile: &Value| -> &Value {
            let all = parts(state.as_ref().unwrap_or(&Value::Null));
            let place = &profile["location"]["locationName"];
            let mine = all.iter().find(|(name, s)| if place.is_string() { s["location"]["locationName"] == *place } else { name == part });
            mine.or(all.first().filter(|_| part.is_empty())).map_or(&Value::Null, |(_, s)| *s)
        };
        let made = profiles.iter().map(|(part, profile)| Thing { online: state.is_some(), ..thing(item, part, profile, of(part, profile)) });
        Ok(made.filter(|t| !t.caps.is_empty()).collect())
    }
}

#[async_trait]
impl Maker for ThinQ {
    fn about(&self) -> About {
        let needs = vec![secret("token", "Personal access token"), ask("country", "Country of the LG account, two letters (DE, US, KR)")];
        About { id: "thinq", name: "LG ThinQ", cloud: true, kind: "appliance", needs, mdns: None }
    }
    async fn connect(&self, _: &Client, link: &Link) -> Result<Step> {
        // LG blocks those who come with a new id every time, so it hangs on the connection: a UUID of version 4 in form.
        let mut b = Sha256::digest(&link.id)[..16].to_vec();
        (b[6], b[8]) = (b[6] & 0x0f | 0x40, b[8] & 0x3f | 0x80);
        let h = hex::encode(b);
        let client = [&h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]].join("-");
        Ok(Step::Done(Map::from_iter([("client".into(), json!(client))])))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = self.ask(http, link, Method::GET, "devices", None).await?;
        let mut out = vec![];
        for item in all.as_array().into_iter().flatten().take(100) {
            let Some(id) = item["deviceId"].as_str().filter(|id| plain(id)) else { continue };
            match self.ask(http, link, Method::GET, &format!("devices/{id}/profile"), None).await {
                Ok(p) => {
                    let profiles: Vec<_> = parts(&p["property"]).into_iter().map(|(name, p)| (name, p.clone())).collect();
                    out.extend(self.state(http, link, item, &profiles).await?);
                }
                Err(e) if [SIGN_IN, BUSY, SILENT].contains(&e.to_string().as_str()) => return Err(e),
                // Some models have no profile at all.
                Err(_) => {}
            }
        }
        Ok(out)
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let mut by_id: std::collections::BTreeMap<&str, Vec<&Device>> = Default::default();
        for d in devices {
            by_id.entry(d.config["device"]["deviceId"].as_str().unwrap_or_default()).or_default().push(d);
        }
        let mut out = vec![];
        for list in by_id.values() {
            let part = |d: &&Device| (d.config["part"].as_str().unwrap_or_default().to_string(), d.config["profile"].clone());
            out.extend(self.state(http, link, &list[0].config["device"], &list.iter().map(part).collect::<Vec<_>>()).await?);
        }
        Ok(out)
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let id = d.config["device"]["deviceId"].as_str().filter(|id| plain(id)).context(GONE)?;
        self.ask(http, link, Method::POST, &format!("devices/{id}/control"), Some(order(d, cap, value)?)).await.map(drop)
    }
    fn every(&self, devices: usize) -> Duration {
        // LG names no limit, only the error for too many questions: at most three a minute.
        Duration::from_secs((20 * devices as u64).max(60))
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::added, *};

    fn one(item: Value, profile: &Value, state: &Value) -> (Device, Value) {
        let t = thing(&item, "", profile, state);
        (added(&t), Value::Object(t.state))
    }
    fn enums(list: &[&str]) -> Value {
        json!({"mode": ["r", "w"], "type": "enum", "value": {"r": list, "w": list}})
    }

    #[test]
    fn an_air_conditioner() {
        let limits = json!({"max": 30, "min": 18, "step": 1});
        let profile = json!({
            "airConJobMode": {"currentJobMode": enums(&["AIR_CLEAN", "COOL", "AIR_DRY"])}, "airFlow": {"windStrength": enums(&["LOW", "MID", "HIGH", "AUTO"])},
            "airQualitySensor": {"PM2": {"mode": ["r"], "type": "number"}},
            "operation": {"airCleanOperationMode": {"mode": ["w"], "type": "enum", "value": {"w": ["START", "STOP"]}}, "airConOperationMode": enums(&["POWER_ON", "POWER_OFF"])},
            "temperature": {"currentTemperature": {"mode": ["r"], "type": "number"}, "targetTemperature": {"mode": ["r", "w"], "type": "range", "value": {"r": limits, "w": limits}},
                "unit": {"mode": ["r"], "type": "enum", "value": {"r": ["C", "F"]}}},
            "temperatureInUnits": [{"currentTemperature": {"type": "number", "mode": ["r"]}, "targetTemperature": {"type": "number", "mode": ["r"]}, "unit": "C"},
                {"currentTemperature": {"type": "number", "mode": ["r"]}, "targetTemperature": {"type": "number", "mode": ["r"]}, "unit": "F"}],
            "windDirection": {"rotateUpDown": {"type": "boolean", "mode": ["r", "w"], "value": {"r": [true, false], "w": [true, false]}},
                "rotateLeftRight": {"type": "boolean", "mode": ["r", "w"], "value": {"r": [true, false], "w": [true, false]}}}});
        let state = json!({"airConJobMode": {"currentJobMode": "COOL"}, "airFlow": {"windStrength": "MID"}, "airQualitySensor": {"PM2": 24, "humidity": 40},
            "operation": {"airConOperationMode": "POWER_ON"}, "temperature": {"currentTemperature": 77, "targetTemperature": 66, "unit": "F"},
            "temperatureInUnits": [{"currentTemperature": 25, "targetTemperature": 19, "unit": "C"}, {"currentTemperature": 77, "targetTemperature": 66, "unit": "F"}],
            "windDirection": {"rotateUpDown": true, "rotateLeftRight": false}});
        let item = json!({"deviceId": "MW2-2E247F93", "deviceInfo": {"deviceType": "DEVICE_AIR_CONDITIONER", "modelName": "PAC_910604_WW", "alias": "Bedroom"}});
        let (d, state) = one(item, &profile, &state);
        assert_eq!(
            state,
            json!({"on": true, "mode": "cool", "fan_mode": "medium", "swing_mode": "vertical", "temperature": 25.0, "target_temperature": 19.0, "pm25": 24.0, "humidity": 40.0})
        );
        assert_eq!(d.kind, "ac");
        let target = d.capabilities.iter().find(|c| c.id == "target_temperature").unwrap();
        assert!(target.writable && target.min == Some(18.) && target.max == Some(30.));
        let to = |cap: &str, v: Value| order(&d, cap, &v).unwrap();
        assert_eq!(to("on", json!(false)), json!({"operation": {"airConOperationMode": "POWER_OFF"}}));
        assert_eq!(to("mode", json!("dry")), json!({"airConJobMode": {"currentJobMode": "AIR_DRY"}}));
        assert_eq!(to("fan_mode", json!("medium")), json!({"airFlow": {"windStrength": "MID"}}));
        assert_eq!(to("target_temperature", json!(21)), json!({"temperature": {"targetTemperature": 21, "unit": "C"}}));
        assert_eq!(to("swing_mode", json!("both")), json!({"windDirection": {"rotateUpDown": true, "rotateLeftRight": true}}));
    }

    #[test]
    fn a_heat_pump() {
        let read = json!({"type": "number", "mode": ["r"]});
        let limits = json!({"max": 65, "min": 40, "step": 1});
        let profile = json!({"boilerJobMode": {"currentJobMode": enums(&["COOL", "HEAT", "AUTO"])}, "operation": {"boilerOperationMode": enums(&["POWER_ON", "POWER_OFF"])},
            "roomTemperatureInUnits": [{"airCurrentTemperature": read, "outWaterCurrentTemperature": read, "inWaterCurrentTemperature": read, "unit": "C"}],
            "hotWaterTemperatureInUnits": [{"currentTemperature": read, "targetTemperature": {"type": "range", "mode": ["r", "w"], "value": {"r": limits, "w": limits}}, "unit": "C"}]});
        let state = json!({"boilerJobMode": {"currentJobMode": "HEAT"}, "operation": {"boilerOperationMode": "POWER_ON"},
            "roomTemperatureInUnits": [{"airCurrentTemperature": 21, "outWaterCurrentTemperature": 35, "inWaterCurrentTemperature": 30, "unit": "C"}],
            "hotWaterTemperatureInUnits": [{"currentTemperature": 48, "targetTemperature": 50, "unit": "C"}]});
        let item = |of: &str| json!({"deviceId": "MW2-1", "deviceInfo": {"deviceType": of, "alias": "Test"}});
        let (d, state) = one(item("DEVICE_SYSTEM_BOILER"), &profile, &state);
        let all = json!({"on": true, "mode": "heat", "temperature": 21.0, "supply_temperature": 35.0, "return_temperature": 30.0, "water_temperature": 48.0,
            "target_temperature": 50.0});
        assert_eq!((d.kind.as_str(), state), ("heat_pump", all));
        assert_eq!(one(item("DEVICE_WATER_HEATER"), &json!({}), &json!({})).0.kind, "boiler");
    }

    #[test]
    fn a_washing_machine_and_a_fridge() {
        let read = json!({"mode": ["r"], "type": "enum"});
        let profile = json!([{"location": {"locationName": "MAIN"}, "operation": {"washerOperationMode": {"mode": ["w"], "type": "enum", "value": {"w": ["START", "STOP", "POWER_OFF", "POWER_ON"]}}},
            "runState": {"currentState": read}, "timer": {"remainHour": read, "remainMinute": read}}]);
        let mut state = json!({"location": {"locationName": "MAIN"}, "remoteControlEnable": {"remoteControlEnabled": false}, "runState": {"currentState": "POWER_OFF"},
            "timer": {"remainHour": 1, "remainMinute": 45}});
        let item = |of: &str| json!({"deviceId": "MW2-0B530EFD", "deviceInfo": {"deviceType": of, "alias": "Test"}});
        let part = &parts(&profile)[0];
        assert_eq!(part.0, "");
        let (d, idle) = one(item("DEVICE_WASHER"), part.1, &state);
        assert_eq!(idle, json!({"status": "idle", "remaining": 0.0}));
        state["runState"]["currentState"] = json!("RINSING");
        assert_eq!(one(item("DEVICE_WASHER"), part.1, &state).1, json!({"status": "running", "remaining": 105.0}));
        assert_eq!(
            order(&d, "action", &json!("start")).unwrap(),
            json!({"operation": {"washerOperationMode": "START"}, "location": {"locationName": "MAIN"}})
        );
        assert_eq!(trouble("2301").to_string(), REMOTE);

        let cold = |place: &str, min: i32, max: i32| json!({"locationName": place, "targetTemperatureC": {"mode": ["r", "w"], "type": "range", "value": {"w": {"min": min, "max": max, "step": 1}}}});
        let profile = json!({"temperatureInUnits": [cold("FRIDGE", 1, 7), cold("FREEZER", -23, -15)], "refrigeration": {"expressMode": {"mode": ["r", "w"], "type": "boolean", "value": {"w": [true, false]}}}});
        let state = json!({"temperatureInUnits": [{"locationName": "FRIDGE", "targetTemperatureC": 4, "unit": "C"}, {"locationName": "FREEZER", "targetTemperatureC": -18, "unit": "C"}],
            "refrigeration": {"expressMode": false}, "doorStatus": [{"doorState": "CLOSE", "locationName": "MAIN"}]});
        let (d, state) = one(item("DEVICE_REFRIGERATOR"), &profile, &state);
        assert_eq!(state, json!({"target_temperature": 4, "freezer_temperature": -18, "superfrost": false, "contact": false}));
        assert_eq!(
            order(&d, "freezer_temperature", &json!(-20)).unwrap(),
            json!({"temperatureInUnits": {"locationName": "FREEZER", "targetTemperatureC": -20}})
        );
        assert_eq!(order(&d, "superfrost", &json!(true)).unwrap(), json!({"refrigeration": {"expressMode": true}}));
    }

    #[test]
    fn a_hood_a_tower_and_the_regions() {
        let range = |max: i32| json!({"mode": ["r", "w"], "type": "range", "value": {"w": {"max": max, "min": 0, "step": 1}}});
        let profile = json!({"ventilation": {"fanSpeed": range(5)}, "lamp": {"lampBrightness": range(2)}});
        let item = json!({"deviceId": "MW2-1", "deviceInfo": {"deviceType": "DEVICE_HOOD", "alias": "Hood"}});
        let (d, state) = one(item.clone(), &profile, &json!({"ventilation": {"fanSpeed": 1}, "lamp": {"lampBrightness": 2}}));
        assert_eq!(state, json!({"speed": 20.0, "brightness": 100.0}));
        assert_eq!(order(&d, "speed", &json!(60)).unwrap(), json!({"ventilation": {"fanSpeed": 3}, "lamp": {"lampBrightness": 2}}));

        let both = json!({"washer": {"operation": {"washerOperationMode": {"mode": ["w"], "value": {"w": ["START"]}}}}, "dryer": {}});
        let names: Vec<String> = parts(&both).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["washer", "dryer"]);
        let t = thing(&item, "washer", &both["washer"], &Value::Null);
        assert_eq!((t.key.as_str(), t.kind.as_str()), ("MW2-1:washer", "washer"));
        assert_eq!(order(&added(&t), "action", &json!("start")).unwrap(), json!({"washer": {"operation": {"washerOperationMode": "START"}}}));
        assert_eq!((region("DE"), region("US"), region("KR"), region("XX")), (Some("eic"), Some("aic"), Some("kic"), None));
    }
}
