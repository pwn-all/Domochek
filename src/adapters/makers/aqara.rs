//! Aqara devices through the maker's cloud, Open API v3: https://opendoc.aqara.cn/en/docs/developmanual (API Usage Guide,
//! Sign Generation Rules, Aqara Account Authorization, Device Management, Device Resource Management (Trait), Supported
//! Traits). A device describes its own traits with units and words, so everything here goes by those. That error 106 may
//! mean a project without approval, and the limits (100,000 requests a month, 300 in 5 minutes), are from Aqara's forum.
//! Aqara writes nowhere which end of a curtain is 100 %, and has no trait to turn a lock: neither is claimed here.
use super::*;
use crate::adapters::mqtt::entities::{add, color, color_command, conversion, normalize, num, rgb, tap, wire};
use md5::Md5;

const REGIONS: [(&str, &str); 6] = [("europe", "ger"), ("usa", "usa"), ("russia", "ru"), ("south korea", "kr"), ("singapore", "sg"), ("china", "cn")];

#[derive(Default)]
pub struct Aqara {
    /// Instead of the region's address, for the test.
    pub api: Option<String>,
}

/// `head` are the headers that are signed, in the order of the alphabet.
fn sign(head: &[(&str, &str)], key: &str) -> String {
    let line = head.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
    hex::encode(Md5::digest(format!("{line}{key}").to_lowercase()))
}

fn result(mut answer: Value) -> Result<Value> {
    match answer["code"].as_i64().unwrap_or(-1) {
        0 => Ok(answer["result"].take()),
        105 => bail!("The clock of the hub is wrong."),
        106 | 107 | 2002 | 2022 => bail!("Check the App ID, the Key ID and the App Key, and whether Aqara has approved the project."),
        108 | 109 | 804 | 2004..=2007 => bail!(SIGN_IN),
        811 | 816 | 820 | 2003 => bail!("The code is wrong or too old. Connect again."),
        801 | 807 => bail!("Check the phone number or the e-mail, and the region of the account."),
        104 | 429 | 817 => bail!(BUSY),
        _ => bail!("Aqara refused: {}", answer["message"].as_str().unwrap_or("no reason given").chars().take(200).collect::<String>()),
    }
}

impl Aqara {
    async fn ask(&self, http: &Client, link: &Link, intent: &str, data: Value) -> Result<Value> {
        let typed = link.get("region").to_lowercase();
        let region = REGIONS
            .iter()
            .find(|r| typed.starts_with(r.0))
            .context("Enter one of these regions: Europe, USA, Russia, South Korea, Singapore, China.")?;
        let api = self.api.clone().unwrap_or_else(|| format!("https://open-{}.aqara.com", region.1));
        let (nonce, time) = (new_id(), now_ms().to_string());
        let mut head = vec![("Appid", link.get("app")), ("Keyid", link.get("key")), ("Nonce", nonce.as_str()), ("Time", time.as_str())];
        if !intent.starts_with("config.auth.") {
            head.insert(0, ("Accesstoken", link.get("access")));
        }
        let mut request = http.post(format!("{api}/v3.0/open/api")).header("Sign", sign(&head, link.get("secret"))).header("Lang", "en");
        for (k, v) in head {
            request = request.header(k, v);
        }
        result(json(request.json(&json!({"intent": intent, "data": data}))).await?)
    }
    async fn sign_in(&self, http: &Client, link: &Link, intent: &str, data: Value) -> Result<Map<String, Value>> {
        let r = self.ask(http, link, intent, data).await?;
        tokens(&json!({"access_token": r["accessToken"], "refresh_token": r["refreshToken"], "expires_in": r["expiresIn"]}))
    }
    /// The values of traits, 50 at a time.
    async fn values(&self, http: &Client, link: &Link, traits: &[Value]) -> Result<Vec<Value>> {
        let mut out = vec![];
        for some in traits.chunks(50) {
            let said = self.ask(http, link, "spec.query.trait", json!({"traits": some})).await?;
            out.extend(said["data"].as_array().cloned().unwrap_or_default());
        }
        Ok(out)
    }
}

// ── What the traits mean ──────────────────────────────────────────────────────

#[derive(Clone, Copy)]
enum How {
    /// A number in this unit, unless the device names another.
    Number(&'static str),
    Bool,
    /// A bool or a word for it; true if the device calls the value by one of these, or if it names no words.
    Is(&'static [&'static str]),
    /// The same, but without words nobody can tell which side is meant.
    Told(&'static [&'static str]),
    Words,
    /// A share of the colour, as its hue or its saturation.
    Colour,
}
use How::*;

fn meaning(code: &str, of: &str, unit: &str, set: bool) -> Option<(&'static str, How, Option<&'static str>)> {
    Some(match code {
        "OnOff" => ("on", Bool, None),
        "CurrentValveState" => ("on", Told(&["open"]), None),
        "CurrentFlow" => ("flow", Number("m³/h"), None),
        "CurrentLevel" if of == "Light" => ("brightness", Number("%"), None),
        "ColorTemperature" => ("color_temp", Number("K"), None),
        "Hue" | "Saturation" => ("color", Colour, None),
        "CurrentPositionPercentage" | "TargetPositionPercentage" => ("aqara_position", Number("%"), Some("Position, as in the Aqara app")),
        "MotorOperationStatus" | "CurrentGarageDoorState" | "VacuumOperationalState" => ("status", Words, None),
        "TargetGarageDoorState" => ("action", Words, None),
        "HeaterCoolerMode" => ("mode", Words, None),
        "FanMode" => ("fan_mode", Words, None),
        "FanSpeed" => ("speed", Number("%"), None),
        "HeatingTemperature" => ("target_temperature", Number("°C"), None),
        "CoolingTemperature" => ("target_cool", Number("°C"), Some("Cool down to")),
        "Volume" => ("volume", Number("%"), None),
        "Mute" => ("mute", Bool, None),
        "CurrentHumidity" => ("humidity", Number("%"), None),
        "CurrentIlluminance" => ("illuminance", Number("lx"), None),
        "CurrentPressure" => ("pressure", Number("kPa"), None),
        "CO2Density" => ("co2", Number("ppm"), None),
        "PM2.5Density" => ("pm25", Number("µg/m³"), None),
        "VOCDensity" => ("voc", Number("ppb"), None),
        "CurrentPower" => ("power", Number("W"), None),
        "CumulativeEnergyConsumption" => ("energy", Number("Wh"), None),
        "CurrentVoltage" => ("voltage", Number("V"), None),
        "CircuitCurrent" => ("current", Number("A"), None),
        "BatPercentRemaining" => ("battery", Number("%"), None),
        "BatReplacementNeeded" => ("battery_low", Bool, Some("Battery is low")),
        "Occupancy" => ("occupancy", Is(&["occupied", "true"]), None),
        "LeakState" => ("leak", Is(&["leak", "true", "alarm"]), None),
        "SmokeDetected" => ("smoke", Is(&["smoke", "true", "alarm"]), None),
        "GasDetected" => ("gas_leak", Is(&["gas", "true", "alarm"]), None),
        "CODetected" => ("gas_leak", Is(&["carbon", "true", "alarm"]), Some("Carbon monoxide")),
        "ContactSensorState" | "DoorState" => ("contact", Told(&["open", "ajar"]), None),
        "LockState" => ("lock", Told(&["locked"]), None),
        // The published list lacks the thermometer; its unit gives it away.
        _ if !set && matches!(unit, "°C" | "℃") && of != "Root" => ("temperature", Number("°C"), None),
        _ => return None,
    })
}

/// Aqara's word for a state in the hub's words.
fn say(id: &str, word: &str) -> String {
    let w = word.to_lowercase();
    let first = |all: &[(&str, &'static str)]| all.iter().find(|(part, _)| w.contains(part)).map(|(_, ours)| ours.to_string());
    let ours = match id {
        "status" => first(&[
            ("opening", "opening"),
            ("closing", "closing"),
            ("open", "open"),
            ("clos", "closed"),
            ("return", "returning"),
            ("seek", "returning"),
            ("charging", "charging"),
            ("dock", "docked"),
            ("clean", "cleaning"),
            ("running", "cleaning"),
            ("paus", "paused"),
            ("stop", "stopped"),
            ("error", "error"),
            ("idle", "idle"),
        ]),
        "action" => first(&[("open", "open"), ("clos", "close")]),
        "mode" => first(&[("fan", "fan_only"), ("dry", "dry"), ("auto", "auto"), ("cool", "cool"), ("heat", "heat"), ("off", "off")]),
        _ => None,
    };
    ours.unwrap_or_else(|| w.split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("_"))
}

fn kind(of: &str) -> Option<&'static str> {
    Some(match of {
        "Light" => "light",
        "Outlet" => "plug",
        "Switch" => "switch",
        "AirConditioner" | "AirConditionerController" => "ac",
        "Thermostat" | "ThermostatController" | "FloorHeating" => "thermostat",
        "AirPurifier" | "Fan" | "Ventilation" => "freshener",
        "DoorLock" => "lock",
        "GarageDoor" => "gate",
        "ContactSensor" => "contact",
        "MotionSensor" | "OccupancySensor" => "motion",
        "WaterLeakSensor" => "leak",
        "SmokeAlarm" => "smoke",
        "NaturalGasAlarm" | "LPGAlarm" | "COAlarm" => "gas_leak",
        "ElectricalSensor" => "meter",
        "RoboticVacuumCleaner" | "SweepingRobot" => "vacuum",
        "WaterHeater" => "boiler",
        "HeatPump" => "heat_pump",
        "Valve" | "GeneralValve" => "valve",
        "TV" => "tv",
        "Speaker" => "media",
        "TemperatureSensor"
        | "HumiditySensor"
        | "AirQualitySensor"
        | "CO2Sensor"
        | "TVOCSensor"
        | "IlluminanceSensor"
        | "AtmosphericPressureSensor"
        | "ParticulateMatterSensor" => "climate_sensor",
        _ => return None,
    })
}

fn yes(v: &Value) -> Option<bool> {
    v.as_bool().or(match text(v)?.as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    })
}
fn text(v: &Value) -> Option<String> {
    v.as_str().map(String::from).or_else(|| (v.is_number() || v.is_boolean()).then(|| v.to_string()))
}

/// A device and the description of its traits; `alive` are the endpoints it has right now, if it can tell.
fn thing(d: &Value, spec: &Value, alive: Option<&[i64]>) -> Option<Thing> {
    let id = d["did"].as_str().or(d["deviceId"].as_str()).filter(|id| id.len() <= 200)?;
    let mut t = Thing::new(id, d["deviceName"].as_str().filter(|n| !n.is_empty()).unwrap_or("Aqara"), "other");
    t.model = d["model"].as_str().map(String::from);
    t.online = d["state"] != 0;
    let mut of: Vec<Value> = vec![];
    for e in spec["endpoints"].as_array().into_iter().flatten().take(200) {
        let Some(at) = e["endpointId"].as_i64().filter(|n| *n == 0 || alive.is_none_or(|a| a.contains(n))) else { continue };
        // Two pages of the same document name these fields differently.
        let what = e["deviceType"].as_str().or(e["endpointTypes"][0].as_str()).unwrap_or_default();
        for f in e["functions"].as_array().into_iter().flatten().take(100) {
            for one in f["traits"].as_array().into_iter().flatten().take(200) {
                let p = one.get("parameter").or(one.get("attribute")).unwrap_or(&Value::Null);
                let (Some(code), Some(function)) = (one["traitCode"].as_str(), f["functionCode"].as_str()) else { continue };
                let (get, set) = (p["readable"] == true, p["writable"] == true);
                let ask = json!({"deviceId": id, "endpointId": at, "functionCode": function, "traitCode": code});
                if code == "Reachable" && at == 0 {
                    of.push(json!({"ask": ask, "get": true}));
                    continue;
                }
                let unit = p["unit"].as_str().unwrap_or_default();
                let Some((base, how, name)) = meaning(code, what, unit, set).filter(|_| get || set && code.starts_with("Target")) else { continue };
                let named = p.get("supportedValues").or(p.get("enums")).and_then(Value::as_array);
                let words: Vec<(&str, &Value)> =
                    named.into_iter().flatten().take(64).filter_map(|w| Some((w["key"].as_str()?, &w["value"]))).collect();
                let mut keep = json!({"ask": ask, "get": get, "set": set, "at": at, "base": base});
                let number = |unit: &str| {
                    let (ours, scale, _) = conversion(unit);
                    let ends = |k: &str| num(&p[k]).map(|v| normalize(&json!({"unit_of_measurement": unit}), v));
                    Capability {
                        min: ends("min"),
                        max: ends("max"),
                        step: num(&p["step"]).filter(|s| *s > 0.).map(|s| s * scale),
                        ..Capability::number(base, ours)
                    }
                };
                let cap = match how {
                    Number("K") => {
                        // In kelvins or in mireds: nothing but the range tells.
                        let (Some(min), Some(max)) = (num(&p["min"]).filter(|v| *v > 0.), num(&p["max"])) else { continue };
                        if max < min {
                            continue;
                        }
                        let mired = max < 1000.;
                        keep["mired"] = json!(mired);
                        let (min, max) = if mired { ((1e6 / max).round(), (1e6 / min).round()) } else { (min, max) };
                        Capability::number(base, "K").range(min, max)
                    }
                    Number(usual) => {
                        let unit = match unit {
                            "" => usual,
                            "W·h" => "Wh",
                            "℃" => "°C",
                            "lux" => "lx",
                            "ug/m³" => "µg/m³",
                            "m³/h" if base == "flow" => "water m³/h",
                            u => u,
                        };
                        keep["unit"] = json!(unit);
                        let cap = number(unit);
                        if base.starts_with("target_") {
                            keep["ends"] = json!([cap.min, cap.max, cap.step]);
                        }
                        cap
                    }
                    Bool => Capability::bool(base),
                    Is(yes) | Told(yes) => {
                        // “Unlocked” and “not fully locked” are not “locked”, and “no leak” is dry.
                        let right = |w: &str| yes.iter().any(|y| w.contains(y)) && !["un", "no", "in", "false"].iter().any(|n| w.starts_with(n));
                        let on: Vec<&Value> = words.iter().filter(|(w, _)| right(&w.to_lowercase())).map(|(_, v)| *v).collect();
                        if matches!(how, Told(_)) && (on.is_empty() || on.len() == words.len()) {
                            continue;
                        }
                        if !on.is_empty() {
                            keep["on"] = json!(on);
                        }
                        let off: Vec<&Value> = words.iter().filter(|(w, _)| w.to_lowercase().contains("clos")).map(|(_, v)| *v).collect();
                        if base == "contact" && !off.is_empty() {
                            keep["off"] = json!(off);
                        }
                        Capability::bool(base)
                    }
                    Words => {
                        let all: Vec<(String, &Value)> = words.iter().map(|(w, v)| (say(base, w), *v)).collect();
                        let mut names: Vec<&str> = vec![];
                        all.iter().for_each(|(w, _)| {
                            if !names.contains(&w.as_str()) && (base != "action" || matches!(w.as_str(), "open" | "close")) {
                                names.push(w)
                            }
                        });
                        if names.is_empty() {
                            continue;
                        }
                        keep["words"] = json!(all);
                        Capability::list(base, if base == "action" { "action" } else { "enum" }, &names)
                    }
                    Colour => Capability { kind: "text".into(), ..Capability::number(base, "") },
                };
                let cap = Capability { writable: set && !matches!(how, Is(_) | Told(_)), ..cap };
                // What is and what should be, or hue and saturation, are one thing.
                let same = of
                    .iter()
                    .find(|o| o["at"] == at && o["base"] == base && code != "CODetected" && o["ask"]["traitCode"] != "CODetected")
                    .and_then(|o| o["id"].as_str())
                    .map(String::from);
                let id = same.unwrap_or_else(|| add(&mut t.caps, cap.clone(), name.unwrap_or_default()));
                if let Some(c) = t.caps.iter_mut().find(|c| c.id == id) {
                    c.writable |= cap.writable;
                }
                keep["id"] = json!(id);
                of.push(keep);
            }
        }
    }
    let types = spec.get("deviceTypesList").or(spec.get("types")).and_then(Value::as_array);
    let has = |id: &str| t.caps.iter().any(|c| c.id == id);
    let named = types.into_iter().flatten().filter_map(Value::as_str).find_map(kind);
    t.kind = match named {
        _ if has("aqara_position") => "cover",
        Some("valve") => tap(&t.name),
        named => named.unwrap_or("other"),
    }
    .into();
    t.config.insert("traits".into(), json!(of));
    (!t.caps.is_empty()).then_some(t)
}

/// While it only cools, the temperature to reach is the one to cool down to: the traits of both, by the name the hub has for the first.
fn cooled<'a>(d: &'a Device, mode: impl Fn(&str) -> Option<&'a Value>, cap: &str) -> Option<&'a Value> {
    let all = || d.config["traits"].as_array().into_iter().flatten();
    let heat = all().find(|o| o["id"] == cap && o["base"] == "target_temperature")?;
    let beside = |base: &str| all().find(|o| o["at"] == heat["at"] && o["base"] == base);
    (mode(beside("mode")?["id"].as_str()?)? == "cool").then(|| beside("target_cool").filter(|o| o["set"] == true))?
}

/// What the values say, for a device as it was added.
fn state(d: &Device, values: &[Value]) -> Thing {
    let mut t = Thing::new(&d.key, &d.name, &d.kind);
    let all = || d.config["traits"].as_array().into_iter().flatten().filter(|o| o["get"] == true);
    // Where it should go says where it is only if nothing else does.
    let is = |o: &Value, code: &str| o["ask"]["traitCode"] == code;
    let wish = |o: &Value| is(o, "TargetPositionPercentage") && all().any(|x| x["id"] == o["id"] && is(x, "CurrentPositionPercentage"));
    for o in all().filter(|o| !wish(o)) {
        let same = |v: &&Value| ["deviceId", "endpointId", "traitCode"].iter().all(|k| v[*k] == o["ask"][*k]);
        let Some(raw) = values.iter().find(same).map(|v| &v["value"]).filter(|v| !v.is_null()) else {
            if let Some(id) = o["id"].as_str() {
                t.reads(id, Value::Null);
                // Where a blind stands is not known any more either, whatever it is called here, nor that there is no fire.
                if id.starts_with("aqara_position") || matches!(channel(id).0, "smoke" | "leak" | "gas_leak") {
                    t.state.insert(id.into(), Value::Null);
                }
            }
            continue;
        };
        let code = o["ask"]["traitCode"].as_str().unwrap_or_default();
        let Some(id) = o["id"].as_str() else {
            t.online = yes(raw) != Some(false);
            continue;
        };
        let is = |v: &Value| text(v) == text(raw) || yes(v).is_some() && yes(v) == yes(raw);
        let v = if matches!(code, "Hue" | "Saturation") {
            let mut hs = t.state.remove(id).filter(Value::is_array).unwrap_or(json!([null, null]));
            hs[(code == "Saturation") as usize] = json!(num(raw));
            color("hs", &hs).unwrap_or(hs)
        } else if let Some(on) = o["on"].as_array() {
            // A jammed door is neither open nor closed.
            let known = o["off"].as_array().is_none_or(|off| off.iter().chain(on).any(is));
            json!(known.then(|| on.iter().any(is)))
        } else if let Some(words) = o["words"].as_array() {
            words.iter().find(|w| is(&w[1])).map(|w| w[0].clone()).unwrap_or_default()
        } else if let Some(mired) = o["mired"].as_bool() {
            json!(num(raw).filter(|v| *v > 0.).map(|v| if mired { (1e6 / v).round() } else { v }))
        } else if o["unit"].is_string() {
            json!(num(raw).map(|v| (normalize(&json!({"unit_of_measurement": o["unit"]}), v) * 1e4).round() / 1e4))
        } else {
            json!(yes(raw))
        };
        t.reads(id, v);
    }
    // Half a colour is none.
    t.state.retain(|_, v| !v.is_array());
    // An answer without the mode is about the one it had: another one that was just ordered has not been taken yet.
    for (at, id) in all().filter(|o| o["base"] == "mode").filter_map(|o| Some((&o["at"], o["id"].as_str()?))) {
        if let Some(had) = d.state.get(id).filter(|_| !t.state.contains_key(id)) {
            t.state.insert(id.into(), had.clone());
            // What belongs to that mode is still there as well, but nothing of another zone.
            let its = |k: &str| {
                (k.starts_with("target") || ["fan_mode", "swing_mode"].contains(&channel(k).0)) && all().any(|o| o["id"] == k && o["at"] == *at)
            };
            for (k, v) in d.state.iter().filter(|(k, _)| its(k)) {
                t.state.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
    }
    for o in all().filter(|o| o["base"] == "target_temperature") {
        let Some(id) = o["id"].as_str() else { continue };
        let modes = t.state.clone();
        let cool = cooled(d, |mode| modes.get(mode).filter(|m| !m.is_null()).or_else(|| d.state.get(mode)), id);
        if let Some(cool) = cool.and_then(|c| c["id"].as_str()) {
            let v = t.state.get(cool).or_else(|| d.state.get(cool)).cloned();
            t.state.insert(id.into(), v.unwrap_or_default());
        }
        let ends = &cool.unwrap_or(o)["ends"];
        if let Some(cap) = d.capabilities.iter().find(|c| c.id == id).filter(|_| ends.is_array()) {
            t.caps.push(Capability { min: ends[0].as_f64(), max: ends[1].as_f64(), step: ends[2].as_f64(), ..cap.clone() });
        }
    }
    t
}

/// The traits to write for one change.
fn writes(d: &Device, cap: &str, value: &Value) -> Result<Vec<Value>> {
    let hs = rgb(value).map(|c| color_command("hs", c));
    let cap = cooled(d, |mode| d.state.get(mode), cap).and_then(|o| o["id"].as_str()).unwrap_or(cap);
    let all = d.config["traits"].as_array().into_iter().flatten().filter(|o| o["id"] == cap && o["set"] == true);
    let out = all.map(|o| {
        let v = if o["base"] == "color" {
            let hs = hs.as_ref().context(GONE)?;
            json!(num(if o["ask"]["traitCode"] == "Hue" { &hs["h"] } else { &hs["s"] }).context(GONE)?.round() as i64)
        } else if let Some(words) = o["words"].as_array() {
            words.iter().find(|w| w[0] == *value).map(|w| w[1].clone()).context(GONE)?
        } else if o["mired"] == true {
            json!((1e6 / value.as_f64().filter(|v| *v > 0.).context(GONE)?).round() as i64)
        } else if o["unit"].is_string() {
            let v = (wire(&json!({"unit_of_measurement": o["unit"]}), value.as_f64().context(GONE)?) * 1e4).round() / 1e4;
            if v.fract() == 0. { json!(v as i64) } else { json!(v) }
        } else {
            value.clone()
        };
        let mut one = o["ask"].clone();
        one["value"] = v;
        Ok(one)
    });
    let out: Vec<Value> = out.collect::<Result<_>>()?;
    ensure!(!out.is_empty(), GONE);
    Ok(out)
}

#[async_trait]
impl Maker for Aqara {
    fn about(&self) -> About {
        let needs = vec![
            ask("region", "Region of the account"),
            ask("app", "App ID"),
            ask("key", "Key ID"),
            secret("secret", "App Key"),
            ask("account", "Phone number or e-mail in the Aqara app"),
        ];
        About { id: "aqara", name: "Aqara", cloud: true, kind: "other", needs, mdns: None }
    }
    /// Aqara sends a code by SMS or e-mail, which the owner enters where others paste an address.
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        let data = json!({"account": link.get("account"), "accountType": 0, "accessTokenValidity": "30d"});
        self.ask(http, link, "config.auth.getAuthCode", data).await?;
        Ok(Step::Agree { url: "https://developer.aqara.com/".into(), code: None, keys: Map::new() })
    }
    async fn finish(&self, http: &Client, link: &Link, code: &str) -> Result<Option<Map<String, Value>>> {
        let data = json!({"authCode": code, "account": link.get("account"), "accountType": 0});
        self.sign_in(http, link, "config.auth.getToken", data).await.map(Some)
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        self.sign_in(http, link, "config.auth.refreshToken", json!({"refreshToken": link.get("refresh")})).await
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let mut all = vec![];
        for page in 1..=6 {
            let said = self.ask(http, link, "query.device.info", json!({"pageNum": page, "pageSize": 50})).await?;
            let some = said["data"].as_array().cloned().unwrap_or_default();
            let last = some.len() < 50;
            all.extend(some);
            if last {
                break;
            }
        }
        // Devices that came over Matter are described one by one, all others by their model.
        let matter = |d: &Value| d["model"].as_str().is_some_and(|m| m.starts_with("aqara.matter"));
        let mut models: Vec<&Value> = all.iter().filter(|d| !matter(d)).map(|d| &d["model"]).filter(|m| m.is_string()).collect();
        models.sort_by_key(|m| m.as_str());
        models.dedup();
        let mut specs: HashMap<String, Value> = HashMap::new();
        for some in models.chunks(5) {
            let said = self.ask(http, link, "spec.query.qlinkmodel.config", json!({"models": some})).await?;
            specs.extend(said["data"].as_object().cloned().unwrap_or_default());
        }
        let ids: Vec<&Value> = all.iter().filter(|d| matter(d)).map(|d| &d["did"]).collect();
        for some in ids.chunks(10) {
            let said = self.ask(http, link, "spec.query.specdevice.config", json!({"dids": some})).await?;
            let some = said["data"].as_array().cloned().unwrap_or_default();
            specs.extend(some.into_iter().filter_map(|s| Some((s["deviceId"].as_str()?.to_string(), s))));
        }
        let spec = |d: &Value| ["did", "model"].iter().find_map(|k| specs.get(d[*k].as_str()?)).unwrap_or(&Value::Null);
        // A presence sensor has room for thirty zones and says which of them exist.
        let zones: Vec<Value> = all
            .iter()
            .filter(|d| spec(d)["endpoints"].to_string().contains("\"EndpointArrayDynamic\""))
            .map(|d| json!({"deviceId": d["did"], "endpointId": 0, "functionCode": "Descriptor", "traitCode": "EndpointArrayDynamic"}))
            .collect();
        let zones = lacking(self.values(http, link, &zones).await)?;
        let alive =
            |d: &Value| -> Option<Vec<i64>> { serde_json::from_str(zones.iter().find(|z| z["deviceId"] == d["did"])?["value"].as_str()?).ok() };
        Ok(all.iter().filter_map(|d| thing(d, spec(d), alive(d).as_deref())).collect())
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let traits = devices.iter().filter_map(|d| d.config["traits"].as_array()).flatten().filter(|o| o["get"] == true);
        let traits: Vec<Value> = traits.map(|o| o["ask"].clone()).collect();
        let values = self.values(http, link, &traits).await?;
        Ok(devices.iter().map(|d| state(d, &values)).collect())
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let said = self.ask(http, link, "spec.write.trait", json!({"traits": writes(d, cap, value)?})).await?;
        let done = said["data"].as_array().into_iter().flatten().all(|one| one["code"].as_i64().unwrap_or(0) == 0);
        ensure!(done, "Aqara could not reach the device. Check its hub and its battery.");
        Ok(())
    }
    /// 50 traits, which is what some 12 devices have, go into one request.
    fn every(&self, devices: usize) -> Duration {
        Duration::from_secs(60) * (1 + devices as u32 / 12)
    }
}

#[cfg(test)]
mod tests {
    use super::{super::lifx::tests::added, *};
    use axum::{Json, Router, http::HeaderMap, routing::post};

    fn one(code: &str, how: &str, more: Value) -> Value {
        let mut p = json!({"readable": how.contains('r'), "writable": how.contains('w')});
        p.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap());
        json!({"traitCode": code, "parameter": p})
    }
    fn part(at: u8, of: &str, traits: Value) -> Value {
        json!({"endpointId": at, "deviceType": of, "functions": [{"functionCode": "F", "traits": traits}]})
    }
    fn values(d: &Device, all: Value) -> Value {
        let list: Vec<Value> =
            all.as_array().unwrap().iter().map(|v| json!({"deviceId": "d1", "endpointId": v[0], "traitCode": v[1], "value": v[2]})).collect();
        let t = state(d, &list);
        json!([t.online, t.state])
    }

    #[test]
    fn the_signature_is_as_aqara_computes_it() {
        // The example of the maker's document, which holds only without the “k.” that its text puts before the Keyid.
        let head = [
            ("Accesstoken", "532cad73c5493193d63d367016b98b27"),
            ("Appid", "4e693d54d75db580a56d1263"),
            ("Keyid", "78784564654feda454557"),
            ("Nonce", "C6wuzd0Qguxzelhb"),
            ("Time", "1618914078668"),
        ];
        assert_eq!(sign(&head, "gU7Qtxi4dWnYAdmudyxni52bWZ58b8uN"), "bfd8dd0e7c108353e6740d81e05982d8");
    }

    #[test]
    fn a_wall_switch_and_a_lamp() {
        let spec = json!({"deviceTypesList": ["Switch", "Light"], "endpoints": [
            part(0, "Root", json!([one("Reachable", "r", json!({}))])),
            part(1, "Public", json!([one("CurrentPower", "r", json!({"unit": "W"})), one("CumulativeEnergyConsumption", "r", json!({"unit": "W·h"}))])),
            part(2, "Switch", json!([one("OnOff", "rw", json!({}))])), part(3, "Switch", json!([one("OnOff", "rw", json!({}))])),
            part(4, "Light", json!([one("CurrentLevel", "rw", json!({"min": 1, "max": 100})), one("Hue", "rw", json!({})), one("Saturation", "rw", json!({})),
                one("ColorTemperature", "rw", json!({"min": 153, "max": 370}))])),
            part(9, "Switch", json!([one("OnOff", "rw", json!({}))]))]});
        let t = thing(&json!({"did": "d1", "deviceName": "Hall", "model": "lumi.x", "state": 1}), &spec, Some(&[0, 1, 2, 3, 4])).unwrap();
        let d = added(&t);
        assert_eq!(
            d.capabilities.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["power", "energy", "on", "on_2", "brightness", "color", "color_temp"]
        );
        let said = values(
            &d,
            json!([
                [0, "Reachable", true],
                [1, "CumulativeEnergyConsumption", 1500],
                [2, "OnOff", "1"],
                [3, "OnOff", false],
                [4, "Hue", 120],
                [4, "Saturation", 100],
                [4, "ColorTemperature", 200]
            ]),
        );
        assert_eq!(said, json!([true, {"energy": 1.5, "on": true, "on_2": false, "color": "#00ff00", "color_temp": 5000.0}]));
        assert_eq!(
            writes(&d, "on_2", &json!(true)).unwrap(),
            [json!({"deviceId": "d1", "endpointId": 3, "functionCode": "F", "traitCode": "OnOff", "value": true})]
        );
        let sent: Vec<Value> = writes(&d, "color", &json!("#0000ff")).unwrap().into_iter().map(|w| w["value"].clone()).collect();
        assert_eq!(sent, [240, 100]);
        assert!(writes(&d, "power", &json!(1)).is_err());
    }

    #[test]
    fn a_door_is_open_only_if_the_device_says_what_open_means() {
        let words = |list: Value| json!({"supportedValues": list});
        let lock = words(json!([{"key": "NotFullyLocked", "value": "0"}, {"key": "Locked", "value": "1"}, {"key": "Unlocked", "value": "2"}]));
        let garage = words(json!([{"key": "Open", "value": "0"}, {"key": "Closed", "value": "1"}, {"key": "Closing", "value": "3"}]));
        let mut endpoints = json!([part(1, "ContactSensor", json!([one("ContactSensorState", "r", json!({"type": "Bool"}))]))]);
        let dumb = json!({"deviceTypesList": ["ContactSensor"], "endpoints": endpoints});
        assert!(thing(&json!({"did": "d1"}), &dumb, None).is_none());
        endpoints[0]["functions"][0]["traits"][0]["parameter"]["enums"] = json!([{"key": "Open", "value": "1"}, {"key": "Closed", "value": "0"}]);
        let list = endpoints.as_array_mut().unwrap();
        list.push(part(2, "DoorLock", json!([one("LockState", "r", lock)])));
        list.push(part(3, "GarageDoor", json!([one("CurrentGarageDoorState", "r", garage.clone()), one("TargetGarageDoorState", "rw", garage)])));
        list.push(part(4, "TemperatureSensor", json!([one("SomethingNew", "r", json!({"unit": "℃"}))])));
        let d = added(&thing(&json!({"did": "d1"}), &json!({"deviceTypesList": ["GarageDoor"], "endpoints": endpoints}), None).unwrap());
        let said = values(
            &d,
            json!([[1, "ContactSensorState", true], [2, "LockState", 2], [3, "CurrentGarageDoorState", "3"], [4, "SomethingNew", "21.5"]]),
        );
        assert_eq!(said, json!([true, {"contact": true, "lock": false, "status": "closing", "temperature": 21.5}]));
        assert_eq!(values(&d, json!([[2, "LockState", 0]]))[1]["lock"], false);
        // Whoever does not say, or says something unheard of, is no longer known to be closed.
        for odd in [json!([]), json!([[1, "ContactSensorState", "7"], [2, "LockState", null], [3, "CurrentGarageDoorState", "9"]])] {
            let all: Vec<Value> =
                odd.as_array().unwrap().iter().map(|v| json!({"deviceId": "d1", "endpointId": v[0], "traitCode": v[1], "value": v[2]})).collect();
            let t = state(&d, &all);
            assert_eq!((Value::Object(t.state), t.lacks), (json!({"lock": null, "status": null}), vec!["contact".to_string()]));
        }
        assert_eq!(writes(&d, "action", &json!("close")).unwrap()[0]["value"], "1");
        assert!(d.capabilities.iter().find(|c| c.id == "lock").is_some_and(|c| !c.writable));
    }

    #[test]
    fn a_tap_by_what_it_shuts_off() {
        let open = json!({"enums": [{"key": "Closed", "value": "0"}, {"key": "Open", "value": "1"}, {"key": "Transitioning", "value": "2"}]});
        let traits = json!([one("OnOff", "rw", json!({})), one("CurrentValveState", "r", open), one("CurrentFlow", "r", json!({"unit": "m³/h"}))]);
        let spec = json!({"deviceTypesList": ["Valve"], "endpoints": [part(1, "Valve", traits)]});
        let of = |name: &str| added(&thing(&json!({"did": "d1", "deviceName": name}), &spec, None).unwrap());
        assert_eq!(["Bathroom", "Gas", "Garden"].map(|name| of(name).kind), ["valve", "switch", "sprinkler"]);
        let d = of("Bathroom");
        assert_eq!(values(&d, json!([[1, "CurrentValveState", 1], [1, "CurrentFlow", 0.6]])), json!([true, {"on": true, "flow": 10.0}]));
        assert_eq!(writes(&d, "on", &json!(false)).unwrap()[0]["traitCode"], "OnOff");
    }

    #[tokio::test]
    async fn an_account_by_its_code() {
        let app = Router::new().route(
            "/v3.0/open/api",
            post(|h: HeaderMap, Json(v): Json<Value>| async move {
                let of = |k: &str| h.get(k).map(|v| v.to_str().unwrap()).unwrap_or_default();
                let mut head = vec![("Appid", of("Appid")), ("Keyid", of("Keyid")), ("Nonce", of("Nonce")), ("Time", of("Time"))];
                if h.contains_key("Accesstoken") {
                    head.insert(0, ("Accesstoken", of("Accesstoken")));
                }
                if of("Sign") != sign(&head, "K") {
                    return Json(json!({"code": 106, "message": "Invalid sign"}));
                }
                let traits = json!([part(1, "Outlet", json!([one("OnOff", "rw", json!({}))]))]);
                Json(json!({"code": 0, "result": match (v["intent"].as_str().unwrap(), of("Accesstoken")) {
                    ("config.auth.getAuthCode", "") => json!({}),
                    ("config.auth.getToken", "") if v["data"]["authCode"] == "123456" => json!({"expiresIn": "86400", "accessToken": "a", "refreshToken": "r"}),
                    ("query.device.info", "a") => json!({"data": [{"did": "d1", "deviceName": "Plug", "model": "lumi.plug", "state": 1}, {"did": "d2", "model": "aqara.matter.1"}]}),
                    ("spec.query.qlinkmodel.config", "a") => json!({"data": {"lumi.plug": {"deviceTypesList": ["Outlet"], "endpoints": traits}}}),
                    ("spec.query.specdevice.config", "a") => json!({"data": [{"deviceId": "d2", "endpoints": traits}]}),
                    ("spec.query.trait", "a") => json!({"data": [{"deviceId": "d1", "endpointId": 1, "traitCode": "OnOff", "value": true}]}),
                    ("spec.write.trait", "a") => json!({"data": [{"code": 602}]}),
                    _ => return Json(json!({"code": 811})),
                }}))
            }),
        );
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let maker = Aqara { api: Some(format!("http://{}", server.local_addr().unwrap())) };
        tokio::spawn(async move { axum::serve(server, app).await });
        let mut link =
            super::super::lifx::tests::link("", &[("region", "Europe"), ("app", "A"), ("key", "I"), ("secret", "K"), ("account", "me@example.com")]);
        let http = Client::new();
        assert!(matches!(maker.connect(&http, &link).await.unwrap(), Step::Agree { code: None, .. }));
        assert!(maker.finish(&http, &link, "000000").await.unwrap_err().to_string().starts_with("The code is wrong"));
        link.keys.extend(maker.finish(&http, &link, "123456").await.unwrap().unwrap());
        let found = maker.list(&http, &link).await.unwrap();
        assert_eq!(found.iter().map(|t| (t.name.as_str(), t.kind.as_str())).collect::<Vec<_>>(), [("Plug", "plug"), ("Aqara", "other")]);
        let d = added(&found[0]);
        assert_eq!(maker.read(&http, &link, std::slice::from_ref(&d)).await.unwrap()[0].state["on"], true);
        assert!(maker.command(&http, &link, &d, "on", &json!(false)).await.unwrap_err().to_string().contains("could not reach"));
        link.keys.insert("secret".into(), json!("wrong"));
        assert!(maker.connect(&http, &link).await.err().unwrap().to_string().contains("approved"));
    }

    #[test]
    fn where_a_blind_should_go_is_not_where_it_is() {
        let limits = json!({"min": 0, "max": 100});
        let traits = json!([one("CurrentPositionPercentage", "r", limits.clone()), one("TargetPositionPercentage", "rw", limits)]);
        let d = added(&thing(&json!({"did": "d1"}), &json!({"endpoints": [part(1, "X", traits)]}), None).unwrap());
        let says = |code: &str, v: i64| json!({"deviceId": "d1", "endpointId": 1, "traitCode": code, "value": v});
        let now = state(&d, &[says("CurrentPositionPercentage", 30), says("TargetPositionPercentage", 90)]);
        assert_eq!(now.state["aqara_position"], 30.0);
        assert_eq!(writes(&d, "aqara_position", &json!(50)).unwrap()[0]["traitCode"], "TargetPositionPercentage");
        assert_eq!(state(&d, &[says("TargetPositionPercentage", 90)]).state["aqara_position"], Value::Null, "nobody knows where it is");
        let fire = json!([one("SmokeDetected", "r", json!({}))]);
        let d = added(&thing(&json!({"did": "d1"}), &json!({"endpoints": [part(1, "X", fire)]}), None).unwrap());
        assert_eq!(state(&d, &[]).state["smoke"], Value::Null, "nor whether something burns");
        // One detector for two gases, in whatever order.
        for pair in [["CODetected", "GasDetected"], ["GasDetected", "CODetected"]] {
            let traits = json!(pair.map(|code| one(code, "r", json!({}))));
            let d = added(&thing(&json!({"did": "d1"}), &json!({"endpoints": [part(1, "X", traits)]}), None).unwrap());
            let now = values(&d, json!([[1, "CODetected", true], [1, "GasDetected", false]]));
            assert!(now[1].as_object().unwrap().values().any(|v| v == true) && now[1].as_object().unwrap().len() == 2, "{now}");
        }
    }

    /// `{trait, what it says about itself, a value, id, value here}`
    #[test]
    fn every_trait_in_the_hubs_units() {
        let limits = json!({"min": 0, "max": 100});
        let words = |all: &[(&str, &str)]| json!({"enums": all.iter().map(|(k, v)| json!({"key": k, "value": v})).collect::<Vec<_>>()});
        for (code, more, raw, id, ours) in [
            ("TargetPositionPercentage", limits.clone(), json!(30), "aqara_position", json!(30.0)),
            ("HeaterCoolerMode", words(&[("Auto", "0"), ("Heat", "1"), ("Fan Only", "2")]), json!("2"), "mode", json!("fan_only")),
            ("FanMode", words(&[("Very High", "0"), ("Low", "1")]), json!(0), "fan_mode", json!("very_high")),
            ("FanSpeed", limits, json!(40), "speed", json!(40.0)),
            ("HeatingTemperature", json!({"unit": "℃"}), json!(21.5), "target_temperature", json!(21.5)),
            ("CoolingTemperature", json!({}), json!(26), "target_cool", json!(26.0)),
            ("Volume", json!({}), json!("12"), "volume", json!(12.0)),
            ("Mute", json!({}), json!("true"), "mute", json!(true)),
            ("CurrentHumidity", json!({"unit": "%"}), json!(45), "humidity", json!(45.0)),
            ("CurrentIlluminance", json!({"unit": "lux"}), json!(300), "illuminance", json!(300.0)),
            ("CurrentPressure", json!({}), json!(100.5), "pressure", json!(1005.0)),
            ("CO2Density", json!({}), json!(700), "co2", json!(700.0)),
            ("PM2.5Density", json!({"unit": "ug/m³"}), json!(8), "pm25", json!(8.0)),
            ("CurrentVoltage", json!({"unit": "mV"}), json!(3000), "voltage", json!(3.0)),
            ("CircuitCurrent", json!({"unit": "mA"}), json!(250), "current", json!(0.25)),
            ("BatPercentRemaining", json!({}), json!(80), "battery", json!(80.0)),
            ("BatReplacementNeeded", json!({}), json!(1), "battery_low", json!(true)),
            ("Occupancy", words(&[("Unoccupied", "0"), ("Occupied", "1")]), json!(1), "occupancy", json!(true)),
            ("LeakState", words(&[("No leak", "0"), ("Leak", "1")]), json!("0"), "leak", json!(false)),
            ("SmokeDetected", json!({}), json!(true), "smoke", json!(true)),
            ("GasDetected", json!({}), json!(false), "gas_leak", json!(false)),
            ("CODetected", json!({}), json!("odd"), "gas_leak", Value::Null),
            ("VOCDensity", json!({}), json!(120), "voc", json!(120.0)),
        ] {
            let spec = json!({"endpoints": [part(1, "X", json!([one(code, "rw", more), one("Unheard", "r", json!({}))]))]});
            let d = added(&thing(&json!({"did": "d1"}), &spec, None).unwrap_or_else(|| panic!("{code}")));
            assert_eq!(d.capabilities.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), [id], "{code}");
            let want = if ours.is_null() { json!([true, {}]) } else { json!([true, {id: ours}]) };
            assert_eq!(values(&d, json!([[1, code, raw]])), want, "{code}");
        }
        let of = |kinds: &str| {
            let spec = json!({"deviceTypesList": [kinds], "endpoints": [part(1, "X", json!([one("OnOff", "rw", json!({}))]))]});
            thing(&json!({"did": "d1"}), &spec, None).unwrap().kind
        };
        for (theirs, ours) in [
            ("Light", "light"),
            ("AirConditionerController", "ac"),
            ("FloorHeating", "thermostat"),
            ("Fan", "freshener"),
            ("DoorLock", "lock"),
            ("OccupancySensor", "motion"),
            ("WaterLeakSensor", "leak"),
            ("SmokeAlarm", "smoke"),
            ("COAlarm", "gas_leak"),
            ("ElectricalSensor", "meter"),
            ("SweepingRobot", "vacuum"),
            ("WaterHeater", "boiler"),
            ("HeatPump", "heat_pump"),
            ("TV", "tv"),
            ("Speaker", "media"),
            ("TVOCSensor", "climate_sensor"),
            ("Teleporter", "other"),
        ] {
            assert_eq!(of(theirs), ours);
        }
    }

    #[test]
    fn writes_in_the_units_of_the_device() {
        let spec = json!({"endpoints": [part(1, "Light", json!([one("CurrentLevel", "rw", json!({"min": 1, "max": 100})), one("ColorTemperature", "rw", json!({"min": 153, "max": 370}))])),
            part(2, "Thermostat", json!([one("HeatingTemperature", "rw", json!({"unit": "°F"})), one("ColorTemperature", "rw", json!({"min": 300, "max": 100})), one("FanMode", "rw", json!({}))]))]});
        let d = added(&thing(&json!({"did": "d1"}), &spec, None).unwrap());
        assert_eq!(
            d.capabilities.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["brightness", "color_temp", "target_temperature"],
            "no range and no words, no dial"
        );
        let sent = |cap: &str, v: Value| writes(&d, cap, &v).unwrap()[0]["value"].take();
        assert_eq!(
            [sent("brightness", json!(40)), sent("color_temp", json!(4000)), sent("target_temperature", json!(20.5))],
            [json!(40), json!(250), json!(68.9)]
        );
    }

    #[test]
    fn while_it_cools_the_temperature_to_reach_is_that_of_the_cooling() {
        let modes = json!({"supportedValues": [{"key": "Cool", "value": 3}, {"key": "Heat", "value": 4}, {"key": "Auto", "value": 1}]});
        let range = |min: u8, max: u8| json!({"unit": "℃", "min": min, "max": max, "step": 0.5});
        let traits = json!([
            one("HeaterCoolerMode", "rw", modes),
            one("HeatingTemperature", "rw", range(8, 25)),
            one("CoolingTemperature", "rw", range(18, 32))
        ]);
        let mut d = added(&thing(&json!({"did": "d1"}), &json!({"endpoints": [part(1, "Thermostat", traits)]}), None).unwrap());
        for (mode, shown, trait_, most) in
            [(3, 27., "CoolingTemperature", 32.), (4, 19., "HeatingTemperature", 25.), (1, 19., "HeatingTemperature", 25.)]
        {
            let all = [("HeaterCoolerMode", mode), ("HeatingTemperature", 19), ("CoolingTemperature", 27)];
            let list = all.map(|(code, v)| json!({"deviceId": "d1", "endpointId": 1, "traitCode": code, "value": v}));
            let now = state(&d, &list);
            assert_eq!((&now.state["target_temperature"], &now.state["target_cool"], now.caps[0].max), (&json!(shown), &json!(27.), Some(most)));
            (d.state, d.capabilities[1]) = (now.state.clone(), now.caps[0].clone());
            assert_eq!(writes(&d, "target_temperature", &json!(22)).unwrap()[0]["traitCode"], trait_);
            assert_eq!(writes(&d, "target_cool", &json!(24)).unwrap()[0]["traitCode"], "CoolingTemperature");
            let still = state(&d, &list[1..]).state;
            assert_eq!((&still["target_temperature"], &still["mode"]), (&json!(shown), &d.state["mode"]), "it is still in the mode it had");
            assert_eq!(state(&d, &[]).state, d.state, "an empty answer takes nothing away");
        }
    }

    #[test]
    fn a_zone_without_a_mode_keeps_nothing_of_the_other() {
        let modes = json!({"supportedValues": [{"key": "Heat", "value": 4}, {"key": "Fan Only", "value": 5}]});
        let range = json!({"unit": "℃", "min": 8, "max": 25, "step": 0.5});
        let traits = json!([one("HeaterCoolerMode", "rw", modes), one("HeatingTemperature", "rw", range)]);
        let zones = [part(1, "Thermostat", traits.clone()), part(2, "Thermostat", traits)];
        let mut d = added(&thing(&json!({"did": "d1"}), &json!({"endpoints": zones}), None).unwrap());
        let says = |at: u8, code: &str, v: i64| json!({"deviceId": "d1", "endpointId": at, "traitCode": code, "value": v});
        let warm = |at: u8, v: i64| [says(at, "HeaterCoolerMode", 4), says(at, "HeatingTemperature", v)];
        d.state = state(&d, &[warm(1, 21), warm(2, 24)].concat()).state;
        assert_eq!((&d.state["target_temperature"], &d.state["target_temperature_2"]), (&json!(21.), &json!(24.)));
        let now = state(&d, &[says(2, "HeaterCoolerMode", 5)]).state;
        assert_eq!((&now["mode"], &now["target_temperature"], &now["mode_2"]), (&json!("heat"), &json!(21.), &json!("fan_only")));
        assert!(now.get("target_temperature_2").is_none_or(Value::is_null), "{now:?}");
    }

    #[tokio::test]
    async fn refusals_a_new_token_and_a_sensor_with_zones() {
        use crate::adapters::makers::tests::maker;
        let link = |key: &str| super::super::lifx::tests::link("", &[("region", "USA"), ("refresh", key)]);
        let http = Client::new();
        for (code, says) in [
            (105, "The clock of the hub is wrong."),
            (108, SIGN_IN),
            (2005, SIGN_IN),
            (801, "Check the phone number or the e-mail, and the region of the account."),
            (429, BUSY),
            (999, "Aqara refused: odd"),
        ] {
            let (at, _) = maker(move |_, _| json!({"code": code, "message": "odd"})).await;
            assert_eq!(Aqara { api: Some(at) }.renew(&http, &link("r")).await.unwrap_err().to_string(), says);
        }
        let zone = |at: u8| part(at, "OccupancySensor", json!([one("Occupancy", "r", json!({}))]));
        let spec = json!({"endpoints": [part(0, "Root", json!([one("EndpointArrayDynamic", "r", json!({}))])), zone(1), zone(2), zone(3)]});
        let (at, _) = maker(move |_, q| {
            let result = match q {
                q if q.contains("refreshToken") => json!({"accessToken": "b", "refreshToken": "r2", "expiresIn": 60}),
                q if q.contains("query.device.info") && q.contains("\"pageNum\":1,") => {
                    json!({"data": vec![json!({"did": "d1", "model": "lumi.fp2"}); 50]})
                }
                q if q.contains("qlinkmodel") => json!({"data": {"lumi.fp2": spec}}),
                q if q.contains("EndpointArrayDynamic") => json!({"data": [{"deviceId": "d1", "value": "[1,3]"}]}),
                _ => json!("odd"),
            };
            json!({"code": 0, "result": result})
        })
        .await;
        let aqara = Aqara { api: Some(at) };
        assert_eq!(aqara.renew(&http, &link("r")).await.unwrap()["refresh"], "r2");
        let all = aqara.list(&http, &link("r")).await.unwrap();
        assert_eq!(
            (all.len(), all[0].caps.iter().map(|c| c.id.as_str()).collect::<Vec<_>>()),
            (50, vec!["occupancy", "occupancy_2"]),
            "only the zones that exist"
        );
        assert!(aqara.read(&http, &link("r"), &[added(&all[0])]).await.unwrap()[0].state.is_empty(), "an answer that makes no sense says nothing");
    }
}
