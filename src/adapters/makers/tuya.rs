//! Tuya / Smart Life cloud OpenAPI: https://developer.tuya.com/en/docs/iot/api-request?id=Ka4a8uuo1j4t4
//! The free trial allows some 26,000 calls a month, so one call brings the states of everything in an account.
//! `/v1.0/devices/{id}` and the shape of a specification are from Tuya's API reference. That a curtain counts how far it
//! is closed, the `…_sensor_state` words and the codes of inverters are from Home Assistant's Tuya integration.
use super::*;
use crate::{
    adapters::mqtt::entities::{add, color, color_command, kind as guess, normalize, num, rgb, tap, wire},
    recorder::channel,
};
use How::*;
use futures_util::StreamExt;
use reqwest::Method;

const CENTRES: &[(&str, &str)] = &[
    ("central europe", "https://openapi.tuyaeu.com"),
    ("western europe", "https://openapi-weaz.tuyaeu.com"),
    ("western america", "https://openapi.tuyaus.com"),
    ("eastern america", "https://openapi-ueaz.tuyaus.com"),
    ("china", "https://openapi.tuyacn.com"),
    ("india", "https://openapi.tuyain.com"),
    ("singapore", "https://openapi-sg.iotbing.com"),
];

#[derive(Default)]
pub struct Tuya {
    /// Instead of the data centre's address, for the test.
    pub api: Option<String>,
    turns: Turns,
}

/// `who` is the client id, the access token (if there is one yet), the time and the nonce in a row; `rest` the headers
/// that are signed too, each on its line, an end of line and the address.
fn sign(secret: &str, who: &str, method: &str, body: &str, rest: &str) -> String {
    let hash = hex::encode(Sha256::digest(body));
    hex::encode_upper(hmac_sha256(secret.as_bytes(), format!("{who}{method}\n{hash}\n{rest}").as_bytes()))
}

const REFUSED: &str = "Tuya refused";

fn result(mut answer: Value) -> Result<Value> {
    if answer["success"] == true {
        return Ok(answer["result"].take());
    }
    match num(&answer["code"]).unwrap_or(0.) as i64 {
        1010..=1012 | 1400 => bail!(SIGN_IN),
        1001 | 1004 | 1005 => bail!("Check the Access ID, the Access Secret and the data centre."),
        1013 => bail!("The clock of the hub is wrong."),
        2007 => bail!("Choose the data centre in which the project was made."),
        1106 => bail!("Tuya does not allow this. Link the app account to the project and open “Authorize API Services”."),
        1110..=1113 | 1199 => bail!(BUSY),
        28841001..=28841003 => bail!("The Tuya cloud plan is missing or has expired. Extend the trial at platform.tuya.com."),
        28841004 | 28841104 => bail!("This month's requests to Tuya are used up. They start again next month."),
        28841101..=28841103 => bail!("Subscribe the project to “IoT Core” at platform.tuya.com."),
        _ => bail!("{REFUSED}: {}", answer["msg"].as_str().unwrap_or("no reason given").chars().take(200).collect::<String>()),
    }
}

impl Tuya {
    fn base(&self, link: &Link) -> Result<String> {
        let typed = link.get("region").to_lowercase();
        let known = CENTRES.iter().find(|(name, _)| typed.starts_with(name)).map(|(_, url)| url.to_string());
        self.api
            .clone()
            .or(known)
            .context("Enter one of these data centres: Central Europe, Western Europe, Western America, Eastern America, China, India, Singapore.")
    }
    async fn call(&self, http: &Client, link: &Link, method: Method, path: &str, body: String) -> Result<Value> {
        let (id, t) = (link.get("client"), now_ms().to_string());
        let token = if path.starts_with("/v1.0/token") { "" } else { link.get("access") };
        let sign = sign(link.get("secret"), &format!("{id}{token}{t}"), method.as_str(), &body, &format!("\n{path}"));
        let mut r = http.request(method, format!("{}{path}", self.base(link)?));
        r = r.header("client_id", id).header("sign", sign).header("sign_method", "HMAC-SHA256").header("t", t);
        if !token.is_empty() {
            r = r.header("access_token", token);
        }
        if !body.is_empty() {
            r = r.header("content-type", "application/json").body(body);
        }
        result(json(r).await?)
    }
    async fn get(&self, http: &Client, link: &Link, path: &str) -> Result<Value> {
        self.call(http, link, Method::GET, path, String::new()).await
    }
    /// Nothing where Tuya refuses this one thing only: an infrared remote and what it has learnt have no specification.
    async fn if_any(&self, http: &Client, link: &Link, path: &str) -> Result<Option<Value>> {
        match self.get(http, link, path).await {
            Err(e) if e.to_string().starts_with(REFUSED) => Ok(None),
            other => other.map(Some),
        }
    }
    async fn account(&self, http: &Client, link: &Link, uid: &str) -> Result<Vec<Value>> {
        ensure!(plain(uid), GONE);
        let mut all = self.get(http, link, &format!("/v1.0/users/{uid}/devices")).await?;
        Ok(all.as_array_mut().map(std::mem::take).unwrap_or_default())
    }
}

// ── What the codes mean ───────────────────────────────────────────────────────

enum How {
    /// A number in the unit named here, unless the specification names one.
    Number(&'static str),
    /// A number with a range of its own, shown as 1 to 100 %.
    Bright,
    Warmth,
    Colour,
    Position,
    Bool,
    /// True when it is one of these words.
    Is(&'static [&'static str]),
    Words,
    /// Two words for a bool: off and on.
    Swing,
    /// What a machine is doing, in the hub's words.
    Doing,
}

const LIGHTS: [&str; 4] = ["dj", "xdd", "dd", "tgkg"];

/// Standard instruction and status sets: https://developer.tuya.com/en/docs/iot/standarddescription?id=K9i5ql6waswzq
fn meaning(code: &str, category: &str, set: bool) -> Option<(&'static str, How, Option<&'static str>)> {
    let light = LIGHTS.contains(&category);
    let (id, how) = match channel(code).0 {
        "switch" | "switch_led" | "switch_spray" if category != "ckmkzq" => ("on", Bool),
        "power" if category == "sd" => ("on", Bool),
        usb if usb.starts_with("switch_usb") => ("on", Bool),
        "light" | "switch_night_light" => return Some(("light", Bool, Some("Light"))),
        "anion" => return Some(("ionizer", Bool, Some("Ionizer"))),
        "eco" | "mode_eco" => return Some(("eco", Bool, Some("Economy"))),
        "warm" => return Some(("keep_warm", Bool, Some("Keep warm"))),
        "temper_alarm" => return Some(("tamper", Bool, Some("Tampering"))),
        "child_lock" => ("child_lock", Bool),
        "lock" if set && category != "ms" => ("child_lock", Bool),
        "muffling" => ("mute", Bool),
        "bright_value" | "bright_value_v2" if set => ("brightness", Bright),
        "bright_value" => ("illuminance", Number("lx")),
        "temp_value" | "temp_value_v2" if light => ("color_temp", Warmth),
        "colour_data" | "colour_data_v2" if light => ("color", Colour),
        "work_mode" if light || category == "msp" => ("mode", Words),
        "mode" | "spray_mode" | "master_mode" => ("mode", Words),
        "program" => ("program", Words),
        "fan_speed_enum" | "windspeed" | "speed" | "suction" | "level" => ("fan_mode", Words),
        "fan_speed_percent" => ("speed", Number("%")),
        "switch_horizontal" | "shake" | "swing" => ("swing_mode", Swing),
        "switch_vertical" => return Some(("swing_mode", Swing, Some("Vertical swing"))),
        "percent_control" => ("position", Position),
        // What is set and what is reached; without the latter, the former says both.
        "percent_state" => return None,
        // Beside the power of each outlet it says what all of them draw.
        "total_power" | "power_total" => return Some(("power", Number("W"), Some("Total power"))),
        "cur_power" | "work_power" | "pv_power_total" => ("power", Number("W")),
        "cur_activepower_a" | "cur_activepower_b" | "cur_activepower_c" => ("power", Number("W")),
        "cur_voltage" | "cur_voltage_a" | "cur_voltage_b" | "cur_voltage_c" => ("voltage", Number("V")),
        "cur_current" | "cur_current_a" | "cur_current_b" | "cur_current_c" => ("current", Number("mA")),
        "total_ele" | "total_forward_energy" | "forward_energy_total" | "power_consumption" => ("energy", Number("kWh")),
        // `add_ele` of plugs is left out: some send a total, others what was added, and nothing says which. The hub counts the watts.
        "cumulative_energy_generated_pv" => ("energy", Number("kWh")),
        // What an inverter gives is its yield, what a meter counts backwards went into the grid.
        "reverse_energy_total" if category == "znnbq" => ("energy", Number("kWh")),
        "reverse_energy_total" => ("energy_export", Number("kWh")),
        "current_soc" => ("soc", Number("%")),
        "temp_effluent" => return Some(("supply_temperature", Number("°C"), Some("Flow temperature"))),
        "temp_around" => return Some(("outdoor_temperature", Number("°C"), Some("Outdoor temperature"))),
        "compressor_state" => return Some(("compressor", Bool, Some("Compressor"))),
        "defrost_state" => return Some(("defrost", Bool, Some("Defrosting"))),
        "temp_current" if matches!(category, "rs" | "bgl" | "bh" | "znrb") => ("water_temperature", Number("°C")),
        "temp_current" if matches!(category, "dcl" | "kqzg") => ("oven_temperature", Number("°C")),
        "temp" if set => ("target_temperature", Number("°C")),
        "temp_current" | "va_temperature" | "temp_indoor" | "temp" | "cool_temp_current" => ("temperature", Number("°C")),
        "dhw_temp_current" => ("water_temperature", Number("°C")),
        "temp_outdoor" => return Some(("temperature", Number("°C"), Some("Outdoors"))),
        "cold_temp_current" => return Some(("temperature", Number("°C"), Some("Freezer"))),
        "temp_set" | "cook_temperature" | "cool_temp_set" => ("target_temperature", Number("°C")),
        "dhw_temp_set" => return Some(("target_temperature", Number("°C"), Some("Hot water"))),
        "cold_temp_set" => return Some(("freezer_temperature", Number("°C"), Some("Freezer"))),
        "humidity" | "va_humidity" | "humidity_value" | "humidity_current" | "humidity_indoor" => ("humidity", Number("%")),
        "humidity_set" | "dehumidify_set_value" => ("target_humidity", Number("%")),
        "co2_value" | "eco2" => ("co2", Number("ppm")),
        "pm25" | "pm25_value" => ("pm25", Number("µg/m³")),
        "tvoc" | "voc_value" => ("voc", Number("")),
        "battery_percentage" | "residual_electricity" | "electricity_left" | "va_battery" => ("battery", Number("%")),
        "battery_state" => return Some(("battery_state", Words, Some("Battery"))),
        "doorcontact_state" if category != "ckmkzq" => ("contact", Is(&["open"])),
        "door_opened" | "closed_opened" | "window_state" => ("contact", Is(&["open", "opened"])),
        "pir" => ("motion", Is(&["pir"])),
        "presence_state" => ("occupancy", Is(&["presence", "peaceful", "small_move", "large_move"])),
        "watersensor_state" => ("leak", Is(&["alarm", "1"])),
        "smoke_sensor_status" | "smoke_sensor_state" => ("smoke", Is(&["alarm", "1"])),
        "gas_sensor_status" | "gas_sensor_state" => ("gas_leak", Is(&["alarm", "1"])),
        "co_state" | "co_status" => return Some(("gas_leak", Is(&["alarm", "1"]), Some("Carbon monoxide"))),
        "shock_state" => return Some(("vibration", Is(&["vibration", "drop", "tilt"]), Some("Vibration"))),
        "status" if matches!(category, "sd" | "dcl" | "kqzg" | "bh" | "msp") => ("status", Doing),
        "feed_state" => ("status", Doing),
        "work_state" if category == "xy" => ("status", Doing),
        "countdown_left" if matches!(category, "xy" | "bh" | "ggq") => ("remaining", Number("min")),
        "remain_time" => ("remaining", Number("min")),
        "cook_time" => ("duration", Number("min")),
        "clean_time" if category == "sd" => ("duration", Number("min")),
        "clean_area" => ("area", Number("m²")),
        "surplus_grain" => ("food", Number("%")),
        "excretion_times_day" => ("visits", Number("")),
        "water_total" => ("water", Number("L")),
        _ => return None,
    };
    Some((id, how, None))
}

fn kind(category: &str) -> Option<&'static str> {
    Some(match category {
        "dj" | "xdd" | "dd" | "tgkg" => "light",
        "cz" | "pc" => "plug",
        "ggq" => "sprinkler",
        "kg" | "dlq" => "switch",
        "cl" | "clkg" => "cover",
        "ckmkzq" => "gate",
        "wk" | "wkf" => "thermostat",
        "kt" => "ac",
        "bgl" | "rs" => "boiler",
        "znrb" => "heat_pump",
        "qn" | "dr" => "heater",
        "fs" | "xfj" | "kj" | "jsq" => "freshener",
        "cs" => "dehumidifier",
        "sd" => "vacuum",
        "xy" => "washer",
        "dcl" | "kqzg" => "stove",
        "bx" | "bh" | "cwysj" => "appliance",
        "cwwsq" => "feeder",
        "msp" => "litter_box",
        "ms" => "lock",
        "mcs" => "contact",
        "pir" | "hps" => "motion",
        "wsdcg" | "co2bj" | "pm25" | "hjjcy" | "ldcg" => "climate_sensor",
        "sj" => "leak",
        "ywbj" => "smoke",
        "rqbj" | "cobj" => "gas_leak",
        "zndb" => "meter",
        "xnyjcn" | "znnbq" => "solar",
        "zd" | "sos" | "mal" | "sgbj" => "other",
        _ => return None,
    })
}

/// Tuya's word and the hub's.
fn say(word: &str) -> &str {
    match word {
        "cold" => "cool",
        "hot" | "heating" => "heat",
        "wet" => "dry",
        "wind" => "fan_only",
        "mid" | "middle" => "medium",
        "comfortable" => "comfort",
        w => w,
    }
}

fn doing(category: &str, word: &str) -> &'static str {
    match word {
        "charging" => "charging",
        "charge_done" => "docked",
        "goto_charge" => "returning",
        "paused" => "paused",
        "standby" | "sleep" | "stop" | "off" | "appointment" | "done" | "complete" if category == "sd" => "idle",
        _ if category == "sd" => "cleaning",
        "appointment" => "delayed",
        "done" | "complete" => "done",
        "standby" | "sleep" | "stop" | "off" | "warm" | "waiting_cluster" => "idle",
        _ => "running",
    }
}

const ACTIONS: [&str; 9] = ["open", "start", "pause", "stop", "close", "dock", "locate", "feed", "clean"];

/// Which code does this, and with what value.
fn act(category: &str, word: &str, has: impl Fn(&str, &Value) -> bool) -> Option<(&'static str, Value)> {
    let set = |code: &'static str, v: Value| has(code, &v).then_some((code, v));
    match (category, word) {
        ("cl" | "clkg", "open" | "stop" | "close") => set("control", json!(word)),
        ("ckmkzq", "open" | "close") => set("switch_1", json!(word == "open")),
        ("sd", "start") => set("power_go", json!(true)),
        ("sd", "pause") => set("pause", json!(true)).or(set("power_go", json!(false))),
        ("sd", "stop") => set("power_go", json!(false)),
        ("sd", "dock") => set("switch_charge", json!(true)).or(set("mode", json!("chargego"))),
        ("sd", "locate") => set("seek", json!(true)),
        ("cwwsq", "feed") => set("manual_feed", json!(1)).or(set("quick_feed", json!(true))),
        ("msp", "clean") => set("manual_clean", json!(true)),
        ("xy" | "dcl" | "kqzg" | "bh" | "ggq", "start" | "stop") => set("start", json!(word == "start")),
        _ => None,
    }
}

/// It can be sent, and is one of the words that the device knows for it.
fn sends(codes: &Value, code: &str, v: &Value) -> bool {
    let c = codes.as_array().and_then(|all| all.iter().find(|c| c["code"] == code && c["set"] == true));
    c.is_some_and(|c| c["values"]["range"].as_array().is_none_or(|words| !v.is_string() || words.contains(v)))
}

/// Which of them belongs to the same lamp of the device, by the numbers the maker gave them.
fn beside(of: &Value, id: &str, what: &str) -> Option<String> {
    let lamp = |code: &Value| code.as_str().map(|c| channel(c).1.to_string());
    let mine = lamp(&of[id])?;
    of.as_object()?.iter().find(|(other, code)| channel(other).0 == what && lamp(code) == Some(mine.clone())).map(|(other, _)| other.clone())
}

/// The known codes out of a specification: `{code, set, values}`, where `set` says that it can be sent.
fn codes(spec: &Value, category: &str) -> Vec<Value> {
    let mut out: Vec<Value> = vec![];
    for (list, set) in [("functions", true), ("status", false)] {
        for f in spec[list].as_array().into_iter().flatten().take(300) {
            let Some(code) = f["code"].as_str().filter(|c| !out.iter().any(|o| o["code"] == **c)) else { continue };
            let reads = matches!(code, "percent_state" | "percent_state_2" | "control" | "control_back_mode" | "doorcontact_state");
            if reads || meaning(code, category, set).is_some() || ACTIONS.iter().any(|a| act(category, a, |c, _| c == code).is_some()) {
                let values: Value = f["values"].as_str().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
                out.push(json!({"code": code, "set": set, "values": values}));
            }
        }
    }
    // The whole of a meter comes before its phases, so that `power` is the sum, the room before the probe outdoors and the sockets before their USB ports. Then by the
    // number in the name: the second brightness is that of the second lamp.
    out.sort_by_key(|c| {
        let code = c["code"].as_str().unwrap_or_default();
        (
            is_phase(code) || code == "temp_outdoor" || code.starts_with("switch_usb"),
            code.rsplit_once('_').and_then(|(_, n)| n.parse::<u32>().ok()).unwrap_or(1),
        )
    });
    out
}

fn is_phase(code: &str) -> bool {
    ["_a", "_b", "_c"].iter().any(|phase| code.ends_with(phase))
}

struct Scale {
    unit: Value,
    ten: f64,
    min: Option<f64>,
    max: Option<f64>,
    step: Option<f64>,
}
impl Scale {
    fn new(values: &Value, usual: &str) -> Self {
        let unit = match values["unit"].as_str().unwrap_or_default() {
            "℉" | "°F" | "F" => "°F",
            u @ ("mA" | "A" | "W" | "kW" | "mW" | "V" | "mV" | "Wh" | "L" | "m³") => u,
            "m3" => "m³",
            "s" | "sec" if usual == "min" => "left s",
            "h" if usual == "min" => "left h",
            _ => usual,
        };
        let ten = 10f64.powi(num(&values["scale"]).unwrap_or(0.).clamp(0., 9.) as i32);
        let get = |k: &str| num(&values[k]);
        Self { unit: json!({"unit_of_measurement": unit}), ten, min: get("min"), max: get("max"), step: get("step").filter(|s| *s > 0.) }
    }
    fn read(&self, raw: f64) -> f64 {
        // 0.1 + 0.2 is not worth showing.
        (normalize(&self.unit, raw / self.ten) * 1e4).round() / 1e4
    }
    fn write(&self, v: f64) -> i64 {
        let (raw, min, step) = (wire(&self.unit, v) * self.ten, self.min.unwrap_or(0.), self.step.unwrap_or(1.));
        ((((raw - min) / step).round() * step + min).min(self.max.unwrap_or(f64::MAX))).round() as i64
    }
    /// Its place between the ends, 0 to 1, and back.
    fn part(&self, raw: f64) -> f64 {
        let (min, max) = self.ends();
        ((raw - min) / (max - min)).clamp(0., 1.)
    }
    fn at(&self, part: f64) -> i64 {
        let (min, max) = self.ends();
        let step = self.step.unwrap_or(1.);
        (min + (part * (max - min) / step).round() * step).min(max).round() as i64
    }
    fn ends(&self) -> (f64, f64) {
        (self.min.unwrap_or(0.), self.max.unwrap_or(1000.).max(self.min.unwrap_or(0.) + 1.))
    }
}

// shortcut: Tuya does not say what the ends of its colour temperature are in kelvins, ask the owner if a lamp is far off
const WARM: (f64, f64) = (2700., 6500.);

/// The highest saturation and value of a colour: 255 in the first version of the code, 1000 in the second.
fn top(code: &str, values: &Value) -> f64 {
    num(&values["s"]["max"]).filter(|m| *m > 0.).unwrap_or(if channel(code).0.ends_with("_v2") { 1000. } else { 255. })
}
fn hsv(v: &Value) -> Value {
    v.as_str().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_else(|| v.clone())
}

/// A curtain says how far it is closed, a tap how far it is open. A wall switch for curtains does the first unless its motor was turned round.
fn flipped(category: &str, back: Option<&Value>) -> bool {
    category != "sfkzq" && (category != "clkg" || back.is_none_or(|v| v != "back"))
}

/// One device with its states, and the codes its specification knows.
fn thing(d: &Value, codes: &[Value]) -> Option<Thing> {
    let id = d["id"].as_str().filter(|id| plain(id))?;
    // Cameras have a connector of their own.
    let category = d["category"].as_str().filter(|c| *c != "sp")?;
    let now = |code: &str| d["status"].as_array()?.iter().find(|s| s["code"] == code).map(|s| &s["value"]).filter(|v| !v.is_null());
    let mut t = Thing::new(id, d["name"].as_str().unwrap_or("Tuya"), "other");
    t.model = d["product_name"].as_str().map(String::from);
    t.online = d["online"] != false;
    let mut of = Map::new();
    let mut whole = false;
    let mut counted = false;
    for c in codes {
        let code = c["code"].as_str().unwrap_or_default();
        let id = meaning(code, category, c["set"] == true).map_or("", |m| m.0);
        whole |= id == "power" && !is_phase(code);
        counted |= id.starts_with("energy") && !is_phase(code);
    }
    // One counter for all outlets, each of which tells its power.
    let of_all =
        |what: &str| codes.iter().filter(|c| meaning(c["code"].as_str().unwrap_or_default(), category, false).is_some_and(|m| m.0 == what)).count();
    let together = of_all("power") > 1 && of_all("energy") == 1 && !codes.iter().any(|c| c["code"].as_str().is_some_and(is_phase));
    for c in codes {
        let (code, set, values) = (c["code"].as_str().unwrap_or_default(), c["set"] == true, &c["values"]);
        // Circuit breakers list their thermometer among the commands.
        let set = set && code != "temp_current";
        let Some((id, how, name)) = meaning(code, category, set) else { continue };
        let name = name.or((id == "energy" && together && !code.ends_with(|c: char| c.is_ascii_digit())).then_some("Total energy"));
        // Next to their sum, or to a counter for all of them, the phases have another name, or the hub would count all of it twice.
        let id = if id == "power" && is_phase(code) && (whole || counted) { "phase_power" } else { id };
        // A heat pump without this sensor sends the lowest number there is.
        let missing =
            !set && category == "znrb" && id.ends_with("temperature") && now(code).is_some_and(|v| v.is_number() && num(v) == num(&values["min"]));
        let raw = now(code).filter(|_| !missing);
        let number = |of: Option<&Value>| of.and_then(num);
        let (cap, v) = match how {
            Number(unit) => {
                let s = Scale::new(values, unit);
                let ours = match unit {
                    "mA" => "A",
                    "L" => "m³",
                    u => u,
                };
                let mut cap = Capability::number(id, ours);
                if set {
                    (cap.min, cap.max) = (s.min.map(|v| s.read(v)), s.max.map(|v| s.read(v)));
                    // Nobody sets a timer to the second.
                    let least = if unit == "min" { 1. } else { 0. };
                    cap.step = s.step.map(|v| if s.unit["unit_of_measurement"] == "°F" { v / s.ten * ONE_F } else { s.read(v).max(least) });
                }
                (cap, json!(number(raw).map(|v| s.read(v))))
            }
            Bright => {
                let v = number(raw).map(|v| (1. + Scale::new(values, "").part(v) * 99.).round());
                (Capability::number(id, "%").range(1., 100.), json!(v))
            }
            Warmth => {
                let v = number(raw).map(|v| (WARM.0 + Scale::new(values, "").part(v) * (WARM.1 - WARM.0)).round());
                (Capability::number(id, "K").range(WARM.0, WARM.1), json!(v))
            }
            Colour => {
                let v = raw.map(hsv).unwrap_or_default();
                let hs = json!([v["h"], num(&v["s"]).map(|s| s / top(code, values) * 100.)]);
                (Capability { kind: "text".into(), ..Capability::number(id, "") }, color("hs", &hs).unwrap_or_default())
            }
            Position => {
                let real = number(now(&code.replace("control", "state"))).or(number(raw)).map(|v| Scale::new(values, "%").part(v) * 100.);
                let v = real.map(|v| if flipped(category, now("control_back_mode")) { 100. - v } else { v }.round());
                (Capability::number(id, "%").range(0., 100.), json!(v))
            }
            Bool => (Capability::bool(id), json!(raw.and_then(Value::as_bool))),
            Is(words) => (Capability::bool(id), json!(raw.map(|v| v.as_bool().unwrap_or_else(|| words.contains(&v.as_str().unwrap_or_default()))))),
            Swing => (Capability::list(id, "enum", &["off", "on"]), json!(raw.and_then(Value::as_bool).map(|v| if v { "on" } else { "off" }))),
            Words => {
                let words: Vec<&str> = values["range"].as_array().into_iter().flatten().filter_map(Value::as_str).map(say).take(64).collect();
                if words.is_empty() {
                    continue;
                }
                (Capability::list(id, "enum", &words), json!(raw.and_then(Value::as_str).map(say)))
            }
            Doing => {
                let all: &[&str] = match category {
                    "sd" => &["docked", "cleaning", "paused", "returning", "charging", "idle"],
                    _ => &["idle", "delayed", "running", "done"],
                };
                (Capability::list(id, "enum", all), json!(raw.and_then(Value::as_str).map(|w| doing(category, w))))
            }
        };
        let cap = Capability { writable: set && !matches!(how, Doing), setting: id == "child_lock", ..cap };
        // Always the same order, so the second switch stays the second.
        let port = code.strip_prefix("switch_usb").map(|n| format!("USB {n}"));
        let id = add(&mut t.caps, cap, port.as_deref().or(name).unwrap_or_default());
        of.insert(id.clone(), json!(code));
        if missing {
            t.state.insert(id.clone(), Value::Null);
        }
        t.reads(&id, v);
    }
    if counted && !whole && of.contains_key("phase_power") {
        // The counter tells nothing about this moment, so their sum does.
        let phases = t.state.iter().filter(|(id, _)| id.starts_with("phase_power")).filter_map(|(_, v)| v.as_f64());
        let sum = phases.reduce(|a, b| a + b);
        t.can(Capability::number("power", "W"));
        t.says(Capability::number("power", "W"), json!(sum));
        of.insert("power".into(), of["phase_power"].clone());
    }
    // In white it goes on telling the colour it had, and in colour the white.
    let mode = t.state.get("mode").cloned();
    if mode.as_ref().and_then(Value::as_str).is_some_and(|m| ["colour", "scene", "music"].iter().any(|w| m.starts_with(w))) {
        t.state.iter_mut().filter(|(id, _)| channel(id).0 == "color_temp").for_each(|(_, v)| *v = Value::Null);
    }
    for (id, code) in of.iter().filter(|(id, _)| channel(id).0 == "color") {
        if mode.as_ref().is_some_and(|m| m != "colour") && t.state.contains_key(id) {
            t.state.insert(id.clone(), Value::Null);
        }
        // A lamp that shows a colour keeps its brightness with the colour.
        if let Some(code) = code.as_str()
            && mode.as_ref().is_some_and(|m| m == "colour")
            && let Some(v) = now(code).and_then(|v| num(&hsv(v)["v"]))
        {
            let values = codes.iter().find(|c| c["code"] == code).map(|c| &c["values"]);
            let part = (v / top(code, values.unwrap_or(&Value::Null)) * 100.).round().clamp(1., 100.);
            if let Some(id) = beside(&json!(of), id, "brightness") {
                t.state.insert(id, json!(part));
            }
        }
    }
    let all = json!(codes);
    let has = |code: &str, v: &Value| sends(&all, code, v);
    let actions: Vec<&str> = ACTIONS.into_iter().filter(|a| act(category, a, has).is_some()).collect();
    if matches!(category, "cl" | "clkg" | "ckmkzq") {
        let either = |closed: bool| Some(if closed { "closed" } else { "open" });
        let now = match (now("doorcontact_state").and_then(Value::as_bool), t.state.get("position").and_then(Value::as_f64), now("control")) {
            (Some(open), ..) => either(!open),
            (_, Some(v), _) => either(v == 0.),
            // The last order is all that is known.
            (.., word) => match word.and_then(Value::as_str) {
                Some("open") => either(false),
                Some("close") => either(true),
                Some("stop") => Some("stopped"),
                _ => None,
            },
        };
        t.can(Capability::list("status", "enum", &["open", "closed", "stopped"]));
        t.state.insert("status".into(), json!(now));
    }
    if !actions.is_empty() {
        t.can(Capability::list("action", "action", &actions).writable());
    }
    let name = format!("{} {}", t.name, d["product_name"]);
    t.kind = match kind(category) {
        Some(kind) => kind.into(),
        // The same category waters gardens and shuts off houses.
        None if category == "sfkzq" => tap(&name).into(),
        None => guess(&t.caps, &name, &["switch"]),
    };
    let keep = json!({"uid": d["uid"], "category": category, "codes": codes, "of": of, "flipped": flipped(category, now("control_back_mode"))});
    t.config = keep.as_object().cloned().unwrap_or_default();
    (!t.caps.is_empty()).then_some(t)
}

/// The commands for one change: `[{code, value}]`.
fn request(d: &Device, cap: &str, value: &Value) -> Result<Value> {
    let c = &d.config;
    let category = c["category"].as_str().unwrap_or_default();
    let find = |code: &str| c["codes"].as_array()?.iter().find(|x| x["code"] == code && x["set"] == true);
    let word = value.as_str().unwrap_or_default();
    if cap == "action" {
        let (code, v) = act(category, word, |code, v| sends(&c["codes"], code, v)).context(GONE)?;
        return Ok(json!([{"code": code, "value": v}]));
    }
    // A lamp has to be told first which of its two lights is meant.
    let with = |mode: &str, code: &str, v: Value| match find("work_mode") {
        Some(m) if m["values"]["range"].as_array().is_some_and(|r| r.iter().any(|w| w == mode)) => {
            json!([{"code": "work_mode", "value": mode}, {"code": code, "value": v}])
        }
        _ => json!([{"code": code, "value": v}]),
    };
    // Two lamps in one device have a colour and a brightness each.
    let mine = |id: &str| if channel(cap).0 == id { cap.to_string() } else { beside(&c["of"], cap, id).unwrap_or_default() };
    let coloured = |shown: &Value, percent: f64| {
        let code = c["of"][mine("color")].as_str().context(GONE)?;
        let top = top(code, &find(code).context(GONE)?["values"]);
        let hs = color_command("hs", rgb(shown).context("Use a color such as #ff8000.")?);
        let part = |k: f64| (k / 100. * top).round() as i64;
        let v = json!({"h": hs["h"].as_f64().unwrap_or(0.).round() as i64, "s": part(hs["s"].as_f64().unwrap_or(0.)), "v": part(percent)});
        anyhow::Ok(with("colour", code, v))
    };
    let state = |k: &str| d.state.get(k).unwrap_or(&Value::Null);
    let code = c["of"][cap].as_str().context(GONE)?;
    let values = &find(code).context(GONE)?["values"];
    let (_, how, _) = meaning(code, category, true).context(GONE)?;
    let n = value.as_f64().unwrap_or(0.);
    let v = match how {
        // Only the other lamp may have been told a colour.
        Bright if !state("mode").is_null() && !state(&mine("color")).is_null() && colourful(&d.state, state("mode") == "colour") => {
            return coloured(state(&mine("color")), n);
        }
        Colour => return coloured(value, state(&mine("brightness")).as_f64().unwrap_or(100.)),
        Warmth => return Ok(with("white", code, json!(Scale::new(values, "").at((n - WARM.0) / (WARM.1 - WARM.0))))),
        Bright => json!(Scale::new(values, "").at((n - 1.) / 99.)),
        Position => json!(Scale::new(values, "%").at(if c["flipped"] == true { 100. - n } else { n } / 100.)),
        Number(unit) => json!(Scale::new(values, unit).write(n)),
        Swing => json!(word == "on"),
        Words => values["range"].as_array().into_iter().flatten().find(|w| w.as_str().map(say) == Some(word)).cloned().context(GONE)?,
        _ => value.clone(),
    };
    Ok(json!([{"code": code, "value": v}]))
}

#[async_trait]
impl Maker for Tuya {
    fn about(&self) -> About {
        let centre = Need { value: Some("Central Europe".into()), ..ask("region", "Data centre") };
        let needs = vec![centre, ask("client", "Access ID"), secret("secret", "Access Secret")];
        About { id: "tuya", name: "Tuya / Smart Life", cloud: true, kind: "other", needs, mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        self.renew(http, link).await.map(Step::Done)
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        let v = self.get(http, link, "/v1.0/token?grant_type=1").await?;
        tokens(&json!({"access_token": v["access_token"], "expires_in": v["expire_time"]}))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        // The project knows its devices but not their states, and an account can only be asked by its id.
        let (mut ids, mut last) = (vec![], String::new());
        for _ in 0..25 {
            let page = self.get(http, link, &format!("/v2.0/cloud/thing/device?{last}page_size=20")).await?;
            let page: Vec<String> = page.as_array().into_iter().flatten().filter_map(|d| d["id"].as_str()).map(String::from).collect();
            let more = page.len() == 20;
            ids.extend(page.into_iter().filter(|id| plain(id)));
            match ids.last() {
                Some(id) if more => last = format!("last_id={id}&"),
                _ => break,
            }
        }
        let mut all: Vec<Value> = vec![];
        // An account brings all of its devices, so this is asked about as often as there are accounts.
        let mut asked = 0;
        for id in ids {
            if asked < 20 && !all.iter().any(|d| d["id"] == *id) {
                asked += 1;
                let one = self.if_any(http, link, &format!("/v1.0/devices/{id}")).await?;
                if let Some(uid) = one.as_ref().and_then(|one| one["uid"].as_str()) {
                    all.extend(self.account(http, link, uid).await?);
                }
            }
        }
        // Devices of one product are alike.
        let products: HashMap<String, (String, String)> = all
            .iter()
            .filter_map(|d| Some((d["product_id"].as_str()?.into(), (d["id"].as_str()?.into(), d["category"].as_str()?.into()))))
            .filter(|(_, (id, _)): &(String, (String, String))| plain(id))
            .collect();
        let known = futures_util::stream::iter(products).map(|(product, (id, category))| async move {
            let spec = self.if_any(http, link, &format!("/v1.0/iot-03/devices/{id}/specification")).await?;
            anyhow::Ok(spec.map(|spec| (product, codes(&spec, &category))))
        });
        let known: Vec<_> = known.buffer_unordered(5).collect().await;
        let known = known.into_iter().filter_map(Result::transpose).collect::<Result<HashMap<_, _>>>()?;
        Ok(all.iter().filter_map(|d| thing(d, known.get(d["product_id"].as_str()?)?)).collect())
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let uid = |d: &Device| d.config["uid"].as_str().unwrap_or_default().to_string();
        let mut uids: Vec<String> = devices.iter().map(uid).collect();
        uids.sort();
        uids.dedup();
        let turn = self.turns.next(uids.iter().map(String::as_str)).context(GONE)?;
        let all = self.account(http, link, turn).await?;
        let seen = |d: &Device| {
            if uid(d) != turn {
                return Some(Thing::skipped(d));
            }
            let mut t = thing(all.iter().find(|x| x["id"] == *d.key)?, d.config["codes"].as_array()?)?;
            // What was called something else when it was added says nothing under that name any more.
            for id in d.config["of"].as_object().into_iter().flat_map(Map::keys).filter(|id| t.config["of"].get(*id).is_none()) {
                t.state.insert(id.clone(), Value::Null);
            }
            Some(t)
        };
        Ok(devices.iter().filter_map(seen).collect())
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let body = json!({"commands": request(d, cap, value)?}).to_string();
        let done = self.call(http, link, Method::POST, &format!("/v1.0/iot-03/devices/{}/commands", d.key), body).await?;
        ensure!(done != false, "The device did not accept this.");
        self.turns.hurry(d.config["uid"].as_str().unwrap_or_default());
        Ok(())
    }
    /// 18,000 of the 26,000 calls a month, whatever the number of devices; every command takes two more.
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(150)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, http::HeaderMap, http::Uri, routing::any};

    /// The example of https://developer.tuya.com/en/docs/iot/new-singnature
    #[test]
    fn requests_are_signed_as_published() {
        let (id, t, nonce) = ("1KAD46OrT9HafiKdsXeg", "1588925778000", "5138cc3a9033d69856923fd07b491173");
        let headers = "area_id:29a33e8796834b1efa6\ncall_id:8afdb70ab2ed11eb85290242ac130003\n";
        let make = |token: &str, url: &str| {
            sign("4OHBOnWOqaEC1mWXOpVL3yV50s0qGSRC", &format!("{id}{token}{t}{nonce}"), "GET", "", &format!("{headers}\n{url}"))
        };
        assert_eq!(make("", "/v1.0/token?grant_type=1"), "9E48A3E93B302EEECC803C7241985D0A34EB944F40FB573C7B5C2A82158AF13E");
        assert_eq!(
            make("3f4eda2bdec17232f67c0b188af3eec1", "/v2.0/apps/schema/users?page_no=1&page_size=50"),
            "AE4481C692AA80B25F3A7E12C3A5FD9BBF6251539DD78E565A1A72A508A88784"
        );
    }

    fn made(category: &str, functions: Value, status: Value, now: Value) -> (Thing, Device) {
        let list = |v: &Value| -> Value {
            v.as_object().unwrap().iter().map(|(code, values)| json!({"code": code, "values": values.to_string()})).collect()
        };
        let codes = codes(&json!({"functions": list(&functions), "status": list(&status)}), category);
        let now: Value = now.as_object().unwrap().iter().map(|(code, value)| json!({"code": code, "value": value})).collect();
        let t = thing(&json!({"id": "bf1", "uid": "eu1", "category": category, "online": true, "status": now}), &codes).unwrap();
        let d = json!({"id": "d", "name": "", "kind": t.kind, "adapter": "tuya", "key": t.key, "config": t.config, "capabilities": t.caps, "state": t.state});
        (t, serde_json::from_value(d).unwrap())
    }
    fn state(t: &Thing) -> Value {
        Value::Object(t.state.clone())
    }

    #[test]
    fn times_in_the_unit_that_is_named() {
        let left = |unit: &str, v: i64| {
            state(&made("ggq", json!({}), json!({"countdown_left": {"unit": unit, "scale": 0}}), json!({"countdown_left": v})).0)
        };
        assert_eq!([left("s", 600), left("min", 7), left("h", 2)], [10.0, 7.0, 120.0].map(|min| json!({"remaining": min})));
        let (t, d) =
            made("dcl", json!({"cook_time": {"unit": "s", "min": 60, "max": 10800, "scale": 0, "step": 60}}), json!({}), json!({"cook_time": 1200}));
        let cap = &t.caps[0];
        assert_eq!((state(&t), cap.min, cap.max, cap.step), (json!({"duration": 20.0}), Some(1.), Some(180.), Some(1.)));
        assert_eq!(request(&d, "duration", &json!(25)).unwrap(), json!([{"code": "cook_time", "value": 1500}]));
    }

    #[test]
    fn the_total_of_a_strip_has_its_outlets_in_it() {
        let w = json!({"unit": "W", "scale": 0});
        let of = |c: &str| (c.to_string(), w.clone());
        let codes = Value::Object(["cur_power_1", "cur_power_2", "total_power"].map(of).into_iter().collect());
        let (t, _) = made("pc", json!({}), codes, json!({"cur_power_1": 100, "cur_power_2": 200, "total_power": 300}));
        assert_eq!(crate::recorder::watts(&crate::adapters::makers::tests::added(&t)), Some(300.));
        // One counter without a number counts all of them.
        let codes = Value::Object(["cur_power_1", "cur_power_2", "total_ele"].map(of).into_iter().collect());
        let (t, _) = made("pc", json!({}), codes, json!({"cur_power_1": 100, "cur_power_2": 200, "total_ele": 3}));
        assert_eq!(t.caps.iter().find(|c| c.id == "energy").unwrap().name.as_deref(), Some("Total energy"));
    }

    #[test]
    fn a_lamp_in_colour_and_in_white() {
        let all = json!({
            "switch_led": {}, "work_mode": {"range": ["white", "colour", "scene"]}, "bright_value_v2": {"min": 10, "scale": 0, "max": 1000, "step": 1},
            "temp_value_v2": {"min": 0, "scale": 0, "max": 1000, "step": 1}, "colour_data_v2": {}, "countdown_1": {"min": 0, "max": 86400}
        });
        let now = json!({"switch_led": true, "work_mode": "colour", "bright_value_v2": 10, "temp_value_v2": 500, "colour_data_v2": "{\"h\":240,\"s\":1000,\"v\":500}"});
        let (t, d) = made("dj", all.clone(), all.clone(), now);
        assert_eq!((t.kind.as_str(), t.caps.len()), ("light", 5));
        assert_eq!(state(&t), json!({"on": true, "mode": "colour", "brightness": 50.0, "color_temp": null, "color": "#0000ff"}));
        assert_eq!(
            request(&d, "color", &json!("#ff0000")).unwrap(),
            json!([{"code": "work_mode", "value": "colour"}, {"code": "colour_data_v2", "value": {"h": 0, "s": 1000, "v": 500}}])
        );
        assert_eq!(request(&d, "brightness", &json!(80)).unwrap()[1]["value"], json!({"h": 240, "s": 1000, "v": 800}));
        assert_eq!(request(&d, "color_temp", &json!(6500)).unwrap()[1], json!({"code": "temp_value_v2", "value": 1000}));
        let (t, mut white) = made("dj", all.clone(), all.clone(), json!({"work_mode": "white", "bright_value_v2": 1000}));
        assert_eq!(state(&t), json!({"mode": "white", "brightness": 100.0}));
        let (t, _) = made("dj", all.clone(), all.clone(), json!({"work_mode": "scene", "temp_value_v2": 500}));
        assert_eq!(state(&t)["color_temp"], Value::Null, "a scene has colours of its own");
        assert_eq!(request(&white, "brightness", &json!(1)).unwrap(), json!([{"code": "bright_value_v2", "value": 10}]));
        let (t, _) = made(
            "dj",
            json!({"work_mode": {"range": ["white", "colour"]}, "colour_data_v2": {}}),
            json!({}),
            json!({"work_mode": "white", "colour_data_v2": "{\"h\":0,\"s\":1000,\"v\":500}"}),
        );
        assert_eq!(state(&t), json!({"mode": "white", "color": null}), "that is the colour it had");

        // It was told the other light a moment ago and has not said so yet.
        let mut warm = d;
        warm.state.extend([("color_temp".into(), json!(3000)), ("color".into(), Value::Null)]);
        assert_eq!(request(&warm, "brightness", &json!(1)).unwrap(), json!([{"code": "bright_value_v2", "value": 10}]));
        white.state.extend([("color".into(), json!("#ff0000")), ("color_temp".into(), Value::Null)]);
        assert_eq!(request(&white, "brightness", &json!(30)).unwrap()[1]["value"], json!({"h": 0, "s": 1000, "v": 300}));
    }

    #[test]
    fn a_second_lamp_counts_like_the_first() {
        assert_eq!(["colour_data", "colour_data_v2", "colour_data_v2_2"].map(|code| top(code, &json!({}))), [255., 1000., 1000.]);
    }

    #[test]
    fn each_of_two_lamps_gets_its_own_colour() {
        let all = json!({"colour_data_1": {}, "colour_data_2": {}, "bright_value_1": {"min": 10, "scale": 0, "max": 1000, "step": 1}, "bright_value_2": {"min": 10, "scale": 0, "max": 1000, "step": 1}});
        let now = json!({"colour_data_1": "{\"h\":0,\"s\":1000,\"v\":500}", "colour_data_2": "{\"h\":120,\"s\":1000,\"v\":500}", "bright_value_1": 1000, "bright_value_2": 505});
        let (t, d) = made("dj", all.clone(), all, now);
        assert_eq!((&t.state["color"], &t.state["color_2"]), (&json!("#ff0000"), &json!("#00ff00")));
        let blue = |v: u32| json!({"h": 240, "s": 255, "v": v});
        for (cap, code, v) in [("color", "colour_data_1", 255), ("color_2", "colour_data_2", 130)] {
            assert_eq!(request(&d, cap, &json!("#0000ff")).unwrap(), json!([{"code": code, "value": blue(v)}]), "{cap}");
        }
        // What the second one says of its white is not how bright its colour is, and the other way round.
        let all = json!({"work_mode": {"range": ["white", "colour"]}, "colour_data_1": {}, "colour_data_2": {}, "bright_value_1": {"min": 10, "scale": 0, "max": 1000, "step": 1}, "bright_value_2": {"min": 10, "scale": 0, "max": 1000, "step": 1}});
        let now = |mode: &str| json!({"work_mode": mode, "colour_data_1": "{\"h\":0,\"s\":255,\"v\":255}", "colour_data_2": "{\"h\":120,\"s\":255,\"v\":51}", "bright_value_1": 1000, "bright_value_2": 802});
        let (colour, white) = (made("dj", all.clone(), all.clone(), now("colour")).0, made("dj", all.clone(), all, now("white")).0);
        assert_eq!((&colour.state["brightness_2"], &colour.state["color_2"]), (&json!(20.0), &json!("#00ff00")));
        assert_eq!((&white.state["brightness_2"], &white.state["color_2"]), (&json!(80.0), &Value::Null));
        let mixed: Vec<Value> = ["switch_led_1", "switch_led_2", "bright_value_2", "bright_value_1"].iter().map(|c| json!({"code": c})).collect();
        let sorted: Vec<Value> = codes(&json!({"functions": mixed}), "tgkg").iter().map(|c| c["code"].clone()).collect();
        assert_eq!(sorted, ["switch_led_1", "bright_value_1", "switch_led_2", "bright_value_2"]);
        let strip: Vec<Value> = ["switch_1", "switch_usb1", "switch_3", "switch_2"].iter().map(|c| json!({"code": c})).collect();
        let sorted: Vec<Value> = codes(&json!({"functions": strip}), "pc").iter().map(|c| c["code"].clone()).collect();
        assert_eq!(sorted, ["switch_1", "switch_2", "switch_3", "switch_usb1"]);
        // Their codes may come in any order.
        let list = |codes: &[&str]| -> Value {
            codes
                .iter()
                .map(|c| json!({"code": c, "values": if c.starts_with('b') { json!({"min": 10, "max": 1000}).to_string() } else { "{}".into() }}))
                .collect()
        };
        let codes = codes(&json!({"functions": list(&["bright_value_1", "bright_value_2", "colour_data_2", "colour_data_1", "work_mode"])}), "dj");
        let codes: Vec<Value> = codes
            .into_iter()
            .map(|c| if c["code"] == "work_mode" { json!({"code": "work_mode", "set": true, "values": {"range": ["white", "colour"]}}) } else { c })
            .collect();
        let now = json!([{"code": "work_mode", "value": "colour"}, {"code": "colour_data_1", "value": "{\"h\":0,\"s\":255,\"v\":255}"}, {"code": "colour_data_2", "value": "{\"h\":120,\"s\":255,\"v\":51}"}]);
        let t = thing(&json!({"id": "bf1", "category": "dj", "online": true, "status": now}), &codes).unwrap();
        assert_eq!((&t.state["brightness"], &t.state["brightness_2"]), (&json!(100.0), &json!(20.0)));
        let d = json!({"id": "d", "name": "", "kind": "light", "adapter": "tuya", "key": "k", "config": t.config, "capabilities": t.caps, "state": t.state});
        let sent = request(&serde_json::from_value(d).unwrap(), "brightness", &json!(50)).unwrap();
        assert_eq!((&sent[1]["code"], &sent[1]["value"]["h"]), (&json!("colour_data_1"), &json!(0)));
        // Only in the steps that the device knows.
        let s = Scale::new(&json!({"min": 0, "max": 1000, "step": 10}), "");
        assert_eq!([0.495, 0.5, 1., 0.].map(|part| s.at(part)), [500, 500, 1000, 0]);
    }

    #[test]
    fn a_power_strip_a_curtain_an_air_conditioner_and_a_robot() {
        let (t, d) = made(
            "pc",
            json!({"switch_1": {}, "switch_2": {}, "child_lock": {}}),
            json!({"switch_1": {}, "cur_power": {"unit": "W", "scale": 1}, "cur_current": {"unit": "mA", "scale": 0}, "cur_voltage": {"unit": "V", "scale": 1}, "add_ele": {"unit": "kwh", "scale": 3}}),
            json!({"switch_1": true, "switch_2": false, "cur_power": 755, "cur_current": 330, "cur_voltage": 2296, "add_ele": 1234}),
        );
        assert_eq!(state(&t), json!({"on": true, "on_2": false, "power": 75.5, "current": 0.33, "voltage": 229.6}));
        assert_eq!(request(&d, "on_2", &json!(true)).unwrap(), json!([{"code": "switch_2", "value": true}]));
        assert!(t.caps.iter().any(|c| c.id == "child_lock" && c.setting && c.writable) && t.kind == "plug");

        // A meter counts both directions, an inverter's yield is not given back.
        let count = json!({"unit": "kW·h", "scale": 2});
        let meter = json!({"cur_activepower_a": {"scale": 1}, "total_power": {"unit": "kW", "scale": 3}, "forward_energy_total": count, "reverse_energy_total": count});
        let now = json!({"cur_activepower_a": 4000, "total_power": 1500, "forward_energy_total": 120, "reverse_energy_total": 50});
        let (t, _) = made("zndb", json!({}), meter, now);
        assert_eq!(state(&t), json!({"power": 1500.0, "phase_power": 400.0, "energy": 1.2, "energy_export": 0.5}));
        let phases = json!({"cur_activepower_a": {}, "cur_activepower_b": {}});
        let (t, _) = made("zndb", json!({}), phases, json!({"cur_activepower_a": 100, "cur_activepower_b": 200}));
        assert_eq!(state(&t), json!({"power": 100.0, "power_2": 200.0}), "without a sum they are all there is");
        let phases = json!({"cur_activepower_a": {}, "cur_activepower_b": {}, "forward_energy_total": count});
        let now = json!({"cur_activepower_a": 100, "cur_activepower_b": 200, "forward_energy_total": 120});
        let (t, _) = made("zndb", json!({}), phases, now);
        assert_eq!(state(&t), json!({"phase_power": 100.0, "phase_power_2": 200.0, "energy": 1.2, "power": 300.0}));
        assert!(t.config["of"].get("power").is_some(), "what has another name now is no longer read");
        let (t, _) = made(
            "znnbq",
            json!({}),
            json!({"reverse_energy_total": count, "power_total": {}}),
            json!({"reverse_energy_total": 50, "power_total": 300}),
        );
        assert_eq!((t.kind.as_str(), state(&t)), ("solar", json!({"energy": 0.5, "power": 300.0})));

        let (t, d) = made(
            "cl",
            json!({"control": {"range": ["open", "stop", "close"]}, "percent_control": {"unit": "%", "min": 0, "max": 100, "scale": 0, "step": 1}}),
            json!({"percent_state": {"min": 0, "max": 100}}),
            json!({"control": "close", "percent_control": 100, "percent_state": 70}),
        );
        assert_eq!(state(&t), json!({"position": 30.0, "status": "open"}));
        assert_eq!(request(&d, "position", &json!(100)).unwrap(), json!([{"code": "percent_control", "value": 0}]));
        assert_eq!(request(&d, "action", &json!("stop")).unwrap(), json!([{"code": "control", "value": "stop"}]));
        // Without a position only the last order tells something.
        for (word, status) in [("open", json!("open")), ("close", json!("closed")), ("stop", json!("stopped")), ("continue", Value::Null)] {
            let (t, _) = made("cl", json!({"control": {"range": ["open", "stop", "close", "continue"]}}), json!({}), json!({"control": word}));
            assert_eq!(state(&t), json!({"status": status}), "{word}");
        }

        let (t, d) = made(
            "kt",
            json!({"switch": {}, "temp_set": {"unit": "℃", "min": 160, "max": 300, "scale": 1, "step": 5}, "mode": {"range": ["auto", "cold", "wet"]}, "switch_vertical": {}}),
            json!({"temp_current": {"unit": "℃", "scale": 0}}),
            json!({"switch": false, "temp_set": 225, "mode": "cold", "temp_current": 27, "switch_vertical": true}),
        );
        assert_eq!(state(&t), json!({"on": false, "target_temperature": 22.5, "mode": "cool", "temperature": 27.0, "swing_mode": "on"}));
        assert_eq!(t.caps.iter().find(|c| c.id == "target_temperature").map(|c| (c.min, c.max, c.step)), Some((Some(16.), Some(30.), Some(0.5))));
        assert_eq!(request(&d, "target_temperature", &json!(23.6)).unwrap(), json!([{"code": "temp_set", "value": 235}]));
        assert_eq!(request(&d, "mode", &json!("dry")).unwrap(), json!([{"code": "mode", "value": "wet"}]));

        let (t, d) = made(
            "sd",
            json!({"power_go": {}, "switch_charge": {}, "seek": {}, "suction": {"range": ["strong", "normal"]}}),
            json!({"status": {"range": []}, "electricity_left": {}}),
            json!({"status": "goto_charge", "electricity_left": 40, "suction": "normal"}),
        );
        assert_eq!(state(&t), json!({"status": "returning", "battery": 40.0, "fan_mode": "normal"}));
        assert_eq!(t.caps.iter().find(|c| c.id == "action").unwrap().options, ["start", "pause", "stop", "dock", "locate"]);
        assert_eq!(request(&d, "action", &json!("dock")).unwrap(), json!([{"code": "switch_charge", "value": true}]));
        // Another one is sent home by its mode, if that has a word for it.
        for (range, docks) in [(json!(["auto", "spot"]), false), (json!(["auto", "chargego"]), true)] {
            let (t, d) = made("sd", json!({"power_go": {}, "mode": {"range": range}}), json!({}), json!({}));
            assert_eq!(t.caps.iter().find(|c| c.id == "action").unwrap().options.iter().any(|o| o == "dock"), docks);
            assert_eq!(request(&d, "action", &json!("dock")).is_ok(), docks);
        }
    }

    /// What these devices say is from the test data of Home Assistant.
    #[test]
    fn taps_and_heat_pumps() {
        let percent = json!({"unit": "%", "min": 0, "max": 100, "scale": 0, "step": 10});
        let (_, d) = made(
            "sfkzq",
            json!({"switch": {}, "percent_control": percent, "countdown": {"unit": "s", "min": 0, "max": 86400}}),
            json!({"percent_state": percent, "water_total": {"unit": "L", "min": 0, "max": 999999999, "scale": 0}}),
            json!({"switch": true, "percent_control": 20, "percent_state": 20, "water_total": 78841, "countdown": 0}),
        );
        assert_eq!((d.kind.as_str(), json!(d.state)), ("valve", json!({"on": true, "position": 20.0, "water": 78.841})));
        assert_eq!(request(&d, "position", &json!(70)).unwrap(), json!([{"code": "percent_control", "value": 70}]));
        let codes = codes(&json!({"functions": [{"code": "switch", "values": "{}"}]}), "sfkzq");
        for (name, product, kind) in [
            ("Main", "Valve Controller", "valve"),
            ("Garden Valve Yard", "Valve Controller", "sprinkler"),
            ("balkonbewässerung", "Smart Water Timer", "sprinkler"),
            ("Gas pipe", "Valve Controller", "switch"),
        ] {
            let d = json!({"id": "bf1", "name": name, "product_name": product, "category": "sfkzq", "status": []});
            assert_eq!(thing(&d, &codes).unwrap().kind, kind, "{name}");
        }

        let degrees = json!({"unit": "", "min": -22, "max": 104, "scale": 0, "step": 1});
        let (_, d) = made(
            "znrb",
            json!({"switch": {}, "mode": {"range": ["auto", "heating", "cold"]}, "temp_set": degrees}),
            json!({"temp_current": degrees, "temp_effluent": degrees, "temp_around": degrees, "compressor_state": {}, "defrost_state": {}, "work_power": {"unit": "W", "min": 0, "max": 9999}}),
            json!({"switch": true, "mode": "heating", "temp_set": 28, "temp_current": -22, "temp_effluent": 27, "temp_around": 14, "compressor_state": true, "defrost_state": false, "work_power": 0}),
        );
        let state = json!({"power": 0.0, "on": true, "mode": "heat", "target_temperature": 28.0, "supply_temperature": 27.0, "outdoor_temperature": 14.0, "water_temperature": null, "compressor": true, "defrost": false});
        assert_eq!((d.kind.as_str(), json!(d.state)), ("heat_pump", state));
        assert_eq!(request(&d, "mode", &json!("heat")).unwrap(), json!([{"code": "mode", "value": "heating"}]));
    }

    /// A project with one account and one socket behind a server that checks every signature.
    #[tokio::test]
    async fn a_token_signs_what_follows() {
        let sent = Arc::new(Mutex::new(vec![]));
        let seen = sent.clone();
        let app = Router::new().fallback(any(move |uri: Uri, headers: HeaderMap, method: Method, body: String| async move {
            let (get, path) = (|k: &str| headers.get(k).map(|v| v.to_str().unwrap()).unwrap_or_default(), uri.to_string());
            let who = format!("me{}{}", get("access_token"), get("t"));
            if get("sign") != sign("hush", &who, method.as_str(), &body, &format!("\n{path}")) {
                return axum::Json(json!({"success": false, "code": 1004, "msg": "sign invalid"}));
            }
            if !path.starts_with("/v1.0/token") && get("access_token") != "T1" {
                return axum::Json(json!({"success": false, "code": 1010, "msg": "token is expired"}));
            }
            let socket = json!({"id": "bf1", "uid": "eu1", "name": "Lamp plug", "category": "cz", "product_id": "p", "online": true, "status": [{"code": "switch_1", "value": true}]});
            if path.contains("/remote") {
                return axum::Json(json!({"success": false, "code": 2009, "msg": "not support this device"}));
            }
            let remote = json!({"id": "remote", "uid": "eu1", "name": "Remote", "category": "wnykq", "product_id": "r", "online": true, "status": []});
            axum::Json(json!({"success": true, "result": match path.as_str() {
                "/v1.0/token?grant_type=1" => json!({"expire_time": 7200, "access_token": "T1", "uid": "dev", "refresh_token": "R"}),
                "/v2.0/cloud/thing/device?page_size=20" => json!([{"id": "remote"}, {"id": "bf1"}]),
                "/v1.0/devices/bf1" => socket,
                "/v1.0/users/eu1/devices" => json!([remote, socket]),
                "/v1.0/iot-03/devices/bf1/specification" => json!({"category": "cz", "functions": [{"code": "switch_1", "type": "Boolean", "values": "{}"}], "status": []}),
                _ => {
                    seen.lock().unwrap().push(format!("{path} {body}"));
                    json!(true)
                }
            }}))
        }));
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tuya = Tuya { api: Some(format!("http://{}", server.local_addr().unwrap())), ..Default::default() };
        tokio::spawn(async move { axum::serve(server, app).await });
        let http = Client::new();
        let answers = |secret: &str| Map::from_iter([("client".into(), json!("me")), ("secret".into(), json!(secret))]);
        let mut link = Link { answers: answers("wrong"), ..Default::default() };
        assert!(tuya.connect(&http, &link).await.err().unwrap().to_string().starts_with("Check the Access ID"));
        link.answers = answers("hush");
        assert_eq!(tuya.list(&http, &link).await.err().unwrap().to_string(), SIGN_IN);
        let Step::Done(keys) = tuya.connect(&http, &link).await.unwrap() else { panic!() };
        assert!(keys["until"].as_i64().unwrap() > now_ms() + 7_000_000);
        link.keys = keys;
        let t = tuya.list(&http, &link).await.unwrap().remove(0);
        assert_eq!((t.key.as_str(), t.kind.as_str(), state(&t)), ("bf1", "plug", json!({"on": true})));
        let d = json!({"id": "d", "name": "", "kind": "plug", "adapter": "tuya", "key": "bf1", "config": t.config, "capabilities": t.caps});
        let d: Device = serde_json::from_value(d).unwrap();
        assert_eq!(state(&tuya.read(&http, &link, std::slice::from_ref(&d)).await.unwrap()[0]), json!({"on": true}));
        tuya.command(&http, &link, &d, "on", &json!(false)).await.unwrap();
        assert_eq!(sent.lock().unwrap()[..], [r#"/v1.0/iot-03/devices/bf1/commands {"commands":[{"code":"switch_1","value":false}]}"#]);
    }

    /// `{category, code, what the specification says, the value, id, value here}`
    #[test]
    fn every_code_in_the_hubs_words() {
        let none = || json!({});
        let ten = || json!({"scale": 1, "min": 50, "max": 350, "step": 5});
        for (category, code, values, raw, id, ours) in [
            ("sd", "power", none(), json!(true), "on", json!(true)),
            ("pc", "switch_usb1", none(), json!(false), "on", json!(false)),
            ("fs", "light", none(), json!(true), "light", json!(true)),
            ("kj", "anion", none(), json!(true), "ionizer", json!(true)),
            ("wk", "eco", none(), json!(false), "eco", json!(false)),
            ("bh", "warm", none(), json!(true), "keep_warm", json!(true)),
            ("mcs", "temper_alarm", none(), json!(true), "tamper", json!(true)),
            ("kj", "lock", none(), json!(true), "child_lock", json!(true)),
            ("rqbj", "muffling", none(), json!(true), "mute", json!(true)),
            ("xy", "program", json!({"range": ["cotton", "middle"]}), json!("middle"), "program", json!("medium")),
            ("fs", "fan_speed_percent", none(), json!(40), "speed", json!(40.0)),
            ("kt", "mode", json!({"range": ["wind", "comfortable"]}), json!("wind"), "mode", json!("fan_only")),
            ("fs", "shake", none(), json!(false), "swing_mode", json!("off")),
            ("wk", "temp", ten(), json!(215), "target_temperature", json!(21.5)),
            ("wk", "temp_set", json!({"unit": "℉", "min": 41, "max": 95}), json!(68), "target_temperature", json!(20.0)),
            ("rs", "dhw_temp_set", ten(), json!(350), "target_temperature", json!(35.0)),
            ("bx", "cold_temp_set", ten(), json!(-180), "freezer_temperature", json!(-18.0)),
            ("cs", "humidity_set", none(), json!(55), "target_humidity", json!(55.0)),
        ] {
            let (t, d) = made(category, json!({code: values}), none(), json!({code: raw}));
            assert_eq!(state(&t), json!({id: ours}), "{category} {code}");
            if id != "freezer_temperature" {
                assert_eq!(request(&d, id, &ours).unwrap(), json!([{"code": code, "value": raw}]), "{category} {code}");
            }
        }
        for (category, code, values, raw, id, ours) in [
            ("ldcg", "bright_value", none(), json!(300), "illuminance", json!(300.0)),
            ("znnbq", "cumulative_energy_generated_pv", json!({"scale": 2}), json!(150), "energy", json!(1.5)),
            ("xnyjcn", "current_soc", none(), json!(80), "soc", json!(80.0)),
            ("rs", "dhw_temp_current", ten(), json!(480), "water_temperature", json!(48.0)),
            ("wsdcg", "temp_outdoor", ten(), json!(-32), "temperature", json!(-3.2)),
            ("bx", "cold_temp_current", ten(), json!(-179), "temperature", json!(-17.9)),
            ("wsdcg", "va_humidity", json!({"scale": 1}), json!(455), "humidity", json!(45.5)),
            ("co2bj", "co2_value", none(), json!(700), "co2", json!(700.0)),
            ("pm25", "pm25_value", none(), json!(8), "pm25", json!(8.0)),
            ("hjjcy", "voc_value", none(), json!(120), "voc", json!(120.0)),
            ("mcs", "battery_state", json!({"range": ["low", "high"]}), json!("low"), "battery_state", json!("low")),
            ("mcs", "doorcontact_state", none(), json!(true), "contact", json!(true)),
            ("wkf", "window_state", none(), json!("opened"), "contact", json!(true)),
            ("ms", "closed_opened", none(), json!("closed"), "contact", json!(false)),
            ("pir", "pir", none(), json!("pir"), "motion", json!(true)),
            ("hps", "presence_state", none(), json!("none"), "occupancy", json!(false)),
            ("sj", "watersensor_state", none(), json!("alarm"), "leak", json!(true)),
            ("ywbj", "smoke_sensor_status", none(), json!("normal"), "smoke", json!(false)),
            ("rqbj", "gas_sensor_state", none(), json!("1"), "gas_leak", json!(true)),
            ("cobj", "co_state", none(), json!("alarm"), "gas_leak", json!(true)),
            ("zd", "shock_state", none(), json!("tilt"), "vibration", json!(true)),
            ("cwwsq", "feed_state", none(), json!("standby"), "status", json!("idle")),
            ("cwwsq", "surplus_grain", none(), json!(60), "food", json!(60.0)),
            ("xy", "remain_time", none(), json!(42), "remaining", json!(42.0)),
            ("ggq", "countdown_left", none(), json!(7), "remaining", json!(7.0)),
            ("dcl", "cook_time", none(), json!(20), "duration", json!(20.0)),
            ("sd", "clean_time", none(), json!(31), "duration", json!(31.0)),
            ("sd", "clean_area", none(), json!(24), "area", json!(24.0)),
            ("msp", "excretion_times_day", none(), json!(3), "visits", json!(3.0)),
            ("cz", "cur_current", json!({"unit": "A", "scale": 2}), json!(33), "current", json!(0.33)),
        ] {
            assert_eq!(state(&made(category, none(), json!({code: values}), json!({code: raw})).0), json!({id: ours}), "{category} {code}");
        }
        for (category, word, ours) in [
            ("sd", "charging", "charging"),
            ("sd", "charge_done", "docked"),
            ("sd", "paused", "paused"),
            ("sd", "sleep", "idle"),
            ("sd", "zone_clean", "cleaning"),
            ("bh", "appointment", "delayed"),
            ("bh", "done", "done"),
            ("bh", "warm", "idle"),
            ("bh", "boiling_temp", "running"),
        ] {
            assert_eq!(
                state(&made(category, none(), json!({"status": {}}), json!({"status": word})).0),
                json!({"status": ours}),
                "{category} {word}"
            );
        }
    }

    #[test]
    fn every_category_with_its_buttons() {
        for (theirs, ours) in [
            ("ggq", "sprinkler"),
            ("kg", "switch"),
            ("wk", "thermostat"),
            ("bgl", "boiler"),
            ("qn", "heater"),
            ("kj", "freshener"),
            ("cs", "dehumidifier"),
            ("xy", "washer"),
            ("dcl", "stove"),
            ("bh", "appliance"),
            ("cwwsq", "feeder"),
            ("msp", "litter_box"),
            ("ms", "lock"),
            ("mcs", "contact"),
            ("hps", "motion"),
            ("wsdcg", "climate_sensor"),
            ("sj", "leak"),
            ("ywbj", "smoke"),
            ("cobj", "gas_leak"),
            ("zd", "other"),
            ("new", "switch"),
        ] {
            assert_eq!(made(theirs, json!({"switch": {}}), json!({}), json!({"switch": true})).0.kind, ours, "{theirs}");
        }
        assert!(
            thing(&json!({"id": "bf1", "category": "sp"}), &codes(&json!({"functions": [{"code": "switch"}]}), "sp")).is_none(),
            "cameras have a connector of their own"
        );
        for (category, code, word, sent) in [
            ("cwwsq", "manual_feed", "feed", json!(1)),
            ("cwwsq", "quick_feed", "feed", json!(true)),
            ("msp", "manual_clean", "clean", json!(true)),
            ("xy", "start", "start", json!(true)),
            ("dcl", "start", "stop", json!(false)),
            ("sd", "mode", "dock", json!("chargego")),
            ("sd", "power_go", "pause", json!(false)),
            ("sd", "seek", "locate", json!(true)),
            ("ckmkzq", "switch_1", "close", json!(false)),
        ] {
            let (_, d) = made(category, json!({code: {"range": ["chargego"]}}), json!({}), json!({}));
            assert_eq!(request(&d, "action", &json!(word)).unwrap(), json!([{"code": code, "value": sent}]), "{category} {word}");
            assert!(request(&d, "action", &json!("dance")).is_err());
        }
        // A garage door knows by its contact whether it is open, a curtain without a position by its last command.
        let door = |open: bool| {
            made("ckmkzq", json!({"switch_1": {}}), json!({"doorcontact_state": {}}), json!({"switch_1": true, "doorcontact_state": open})).0
        };
        assert_eq!(
            (door(true).kind.as_str(), state(&door(true)), state(&door(false))),
            ("gate", json!({"status": "open"}), json!({"status": "closed"}))
        );
        assert_eq!(state(&made("cl", json!({"control": {}}), json!({}), json!({"control": "close"})).0), json!({"status": "closed"}));
        // The room comes first, whatever the maker's list begins with.
        let (t, _) = made(
            "wsdcg",
            json!({}),
            json!({"temp_outdoor": {"scale": 1}, "temp_indoor": {"scale": 1}}),
            json!({"temp_outdoor": -30, "temp_indoor": 210}),
        );
        assert_eq!(state(&t), json!({"temperature": 21.0, "temperature_2": -3.0}));
        // A lamp with one light only needs no word about which is meant.
        let (_, d) = made("dj", json!({"temp_value": {"min": 0, "max": 255}}), json!({}), json!({}));
        assert_eq!(request(&d, "color_temp", &json!(2700)).unwrap(), json!([{"code": "temp_value", "value": 0}]));
        assert!(request(&d, "color", &json!("#ff0000")).is_err());
    }

    #[tokio::test]
    async fn every_refusal_and_two_accounts() {
        for (code, says) in [
            (json!(1013), "The clock of the hub is wrong."),
            (json!("2007"), "Choose the data centre"),
            (json!(1106), "Tuya does not allow this."),
            (json!(1110), BUSY),
            (json!(28841002), "The Tuya cloud plan is missing"),
            (json!(28841004), "This month's requests to Tuya are used up."),
            (json!(28841101), "Subscribe the project"),
            (json!(501), "Tuya refused: odd"),
        ] {
            assert!(result(json!({"success": false, "code": code, "msg": "odd"})).unwrap_err().to_string().starts_with(says), "{code}");
        }
        assert_eq!(result(json!(["?"])).unwrap_err().to_string(), "Tuya refused: no reason given");
        assert!(Tuya::default().base(&Link::default()).unwrap_err().to_string().starts_with("Enter one of these data centres"));
        let (at, asked) = super::super::tests::maker(|_, q| match q {
            "GET /v1.0/users/u1/devices" => {
                json!({"success": true, "result": [{"id": "a", "category": "cz", "status": [{"code": "switch", "value": true}]}]})
            }
            q if q.contains("commands") => json!({"success": true, "result": false}),
            _ => json!({"success": true, "result": []}),
        })
        .await;
        let (tuya, http, link) = (Tuya { api: Some(at), ..Default::default() }, Client::new(), Link::default());
        let of = |key: &str, uid: &str| {
            let (_, mut d) = made("cz", json!({"switch": {}}), json!({}), json!({}));
            d.key = key.into();
            d.config["uid"] = json!(uid);
            d
        };
        let mut both = [of("a", "u1"), of("b", "u2")];
        // The hub of 0.1.0 counted a phase next to the sum of all.
        both[0].config["of"]["power_2"] = json!("cur_activepower_a");
        let mut seen = vec![];
        for _ in 0..2 {
            seen.extend(tuya.read(&http, &link, &both).await.unwrap().iter().map(|t| (t.key.clone(), state(t))));
        }
        assert!(
            seen.contains(&("a".into(), json!({"on": true, "power_2": null}))) && seen.contains(&("b".into(), json!({}))),
            "one account at a time, and nobody forgets the other: {seen:?}"
        );
        assert_eq!(super::super::tests::since(&asked).len(), 2);
        assert_eq!(tuya.command(&http, &link, &both[0], "on", &json!(false)).await.unwrap_err().to_string(), "The device did not accept this.");
    }
}
