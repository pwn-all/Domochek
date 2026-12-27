//! Home Assistant WebSocket bridge. The registry links entity ids to physical devices.
use super::{Adapter, camera::sight::Sight, mqtt::entities::*, pins::believing};
use crate::{
    hub::Hub,
    model::{Candidate, Capability, Device},
    recorder::channel,
    settings,
};
use anyhow::{Context, Result, bail, ensure};
use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use reqwest::Url;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
    time::Duration,
};
use tokio::{
    net::TcpStream,
    sync::{
        RwLock,
        mpsc::{self, Sender},
        oneshot, watch,
    },
    time::{Instant, sleep, timeout},
};
use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream, connect_async_tls_with_config,
    tungstenite::{Message, protocol::WebSocketConfig},
};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;
const SETTINGS: &str = "Enter the Home Assistant address and token in settings.";
const OFFLINE: &str = "Check the Home Assistant address and token, then try again.";
const DEADLINE: Duration = Duration::from_secs(8);
/// What says how far something can be set, and to what.
const LIMITS: [&str; 19] = [
    "min_temp",
    "max_temp",
    "target_temp_step",
    "temp_step",
    "min",
    "max",
    "step",
    "min_humidity",
    "max_humidity",
    "options",
    "source_list",
    "hvac_modes",
    "fan_modes",
    "fan_speed_list",
    "swing_modes",
    "preset_modes",
    "available_modes",
    "operation_list",
    "supported_features",
];

fn endpoint(config: &settings::HomeAssistant, ws: bool) -> Result<Url> {
    let mut url = Url::parse(&config.url).ok().context(SETTINGS)?;
    ensure!(url.username().is_empty() && url.password().is_none() && !config.token.trim().is_empty() && config.token.len() <= 16384, "{SETTINGS}");
    let tls = match url.scheme() {
        "https" | "wss" => true,
        "http" | "ws" => false,
        _ => bail!(SETTINGS),
    };
    url.set_scheme(match (ws, tls) {
        (true, true) => "wss",
        (true, false) => "ws",
        (false, true) => "https",
        _ => "http",
    })
    .ok()
    .context(SETTINGS)?;
    url.set_query(None);
    url.set_fragment(None);
    url.path_segments_mut().ok().context(SETTINGS)?.pop_if_empty().push("api").push(if ws { "websocket" } else { "camera_proxy" });
    Ok(url)
}

fn reading(domain: &str, role: &str, state: &str, a: &Value, route: &Value) -> Option<Value> {
    let val = match (domain, role) {
        ("camera", _) => return None,
        // A sensor in a door counts the other way round than a lock: “on” is unlocked.
        ("binary_sensor", _) if route["lock"] == true => {
            return Some(["on", "off"].iter().position(|s| *s == state).map_or(Value::Null, |i| json!(i == 1)));
        }
        ("light" | "switch" | "binary_sensor" | "input_boolean" | "humidifier" | "fan", "on") | ("binary_sensor", _) => json!(match state {
            "on" => true,
            "off" => false,
            _ => return None,
        }),
        // Jammed, on its way or unknown: nobody may believe that the door is still locked.
        ("lock", _) => return Some(["unlocked", "locked"].iter().position(|s| *s == state).map_or(Value::Null, |i| json!(i == 1))),
        ("cover", "status") => json!(["open", "closed", "opening", "closing"].into_iter().find(|s| *s == state)?),
        ("cover", "action") => return None,
        ("cover", _) => json!(num(&a["current_position"]).or(match state {
            "open" => Some(100.),
            "closed" => Some(0.),
            _ => None,
        })?),
        ("valve", "on") => json!(match state {
            "open" | "opening" | "closing" => true,
            "closed" => false,
            _ => return None,
        }),
        ("valve", _) => json!(num(&a["current_position"]).or((state == "closed").then_some(0.))?),
        ("light", "brightness") => json!(dimmed(num(&a["brightness"])? * 100. / 255.).min(100.)),
        ("light", "color_temp") => json!(num(&a["color_temp_kelvin"]).or_else(|| Some((1e6 / num(&a["color_temp"])?).round()))?),
        ("light", "color") => return color("rgb", &a["rgb_color"]).or_else(|| color("hs", &a["hs_color"])).or_else(|| color("xy", &a["xy_color"])),
        ("climate", "temperature") => json!(normalize(route, num(&a["current_temperature"])?)),
        ("climate", "target_temperature") => json!(normalize(route, num(&a["temperature"])?)),
        ("water_heater", "water_temperature") => json!(normalize(route, num(&a["current_temperature"])?)),
        ("water_heater", "target_temperature") => json!(normalize(route, num(&a["temperature"])?)),
        ("climate" | "humidifier", "humidity") => json!(num(&a["current_humidity"])?),
        ("climate", role @ ("fan_mode" | "swing_mode")) => a[role].clone(),
        ("humidifier", "target_humidity") => json!(num(&a["humidity"])?),
        ("humidifier", "mode") => a["mode"].clone(),
        ("fan", "speed") => json!(num(&a["percentage"])?),
        ("fan", "mode") => a["preset_mode"].clone(),
        ("vacuum", "fan_mode") => a["fan_speed"].clone(),
        ("media_player", "on") => json!(!matches!(state, "off" | "standby")),
        ("media_player", "title") => a["media_title"].as_str().unwrap_or_default().into(),
        ("media_player", "source") => a["source"].clone(),
        ("media_player", "volume") => json!((num(&a["volume_level"])? * 100.).round()),
        ("media_player", "mute") => a["is_volume_muted"].clone(),
        // The state of a button is the time it was last pressed.
        ("button" | "input_button", _) => return None,
        ("number" | "sensor", _) if route["numeric"] == true => json!(normalize(route, num(&json!(state))?)),
        _ => json!(state),
    };
    (!val.is_null()).then_some(val)
}

/// Whether what an entity does not tell any more has gone: what it measures, and what it has only in some of its modes. What
/// is off keeps its last settings.
fn withdrawn(domain: &str, role: &str, state: &str) -> bool {
    match role {
        "temperature" | "humidity" | "water_temperature" | "position" => true,
        "target_temperature" | "target_humidity" | "fan_mode" | "swing_mode" | "color" | "color_temp" | "source" | "speed" => state != "off",
        // The preset of a fan.
        "mode" => domain == "fan" && state != "off",
        _ => false,
    }
}

fn service(route: &Value, v: &Value) -> Result<Value> {
    let entity = text(route, "entity");
    let domain = entity.split_once('.').context(OFFLINE)?.0;
    let (action, data) = match (domain, text(route, "role")) {
        ("switch" | "light" | "input_boolean" | "humidifier" | "fan" | "media_player", "on") => {
            (if v == true { "turn_on" } else { "turn_off" }, json!({}))
        }
        ("light", "brightness") => ("turn_on", json!({"brightness_pct":num(v).context("Choose a brightness.")?.round() as u8})),
        ("light", "color_temp") => ("turn_on", json!({"color_temp_kelvin":num(v).context("Choose a color temperature.")?.round() as u32})),
        ("light", "color") => ("turn_on", json!({"rgb_color":rgb(v).context("Use a color such as #ff8000.")?})),
        ("cover", "action") => (
            match v.as_str() {
                Some("open") => "open_cover",
                Some("close") => "close_cover",
                _ => "stop_cover",
            },
            json!({}),
        ),
        ("cover", _) => ("set_cover_position", json!({"position":num(v).context("Choose a position.")?.round() as u8})),
        ("lock", _) => (if v == true { "lock" } else { "unlock" }, json!({})),
        ("valve", "on") => (if v == true { "open_valve" } else { "close_valve" }, json!({})),
        ("valve", _) => ("set_valve_position", json!({"position":num(v).context("Choose a position.")?.round() as u8})),
        ("climate", "mode") => ("set_hvac_mode", json!({"hvac_mode":v})),
        ("climate", "fan_mode") => ("set_fan_mode", json!({"fan_mode":v})),
        ("climate", "swing_mode") => ("set_swing_mode", json!({"swing_mode":v})),
        ("water_heater", "mode") => ("set_operation_mode", json!({"operation_mode":v})),
        ("humidifier", "target_humidity") => ("set_humidity", json!({"humidity":num(v).context("Choose a humidity.")?.round()})),
        ("humidifier", "mode") => ("set_mode", json!({"mode":v})),
        ("fan", "speed") => ("set_percentage", json!({"percentage":num(v).context("Choose a speed.")?.round()})),
        ("fan", "mode") => ("set_preset_mode", json!({"preset_mode":v})),
        ("vacuum", "fan_mode") => ("set_fan_speed", json!({"fan_speed":v})),
        ("lawn_mower", _) => (if v == "start" { "start_mowing" } else { v.as_str().context("Choose an action.")? }, json!({})),
        ("vacuum", _) if v == "dock" => ("return_to_base", json!({})),
        ("vacuum", _) => (v.as_str().context("Choose an action.")?, json!({})),
        ("media_player", "source") => ("select_source", json!({"source":v})),
        ("media_player", "volume") => ("volume_set", json!({"volume_level":num(v).context("Choose a volume.")? / 100.})),
        ("media_player", "mute") => ("volume_mute", json!({"is_volume_muted":v})),
        ("media_player", _) => (
            match v.as_str() {
                Some("play") => "media_play",
                Some("pause") => "media_pause",
                Some("next") => "media_next_track",
                _ => "media_previous_track",
            },
            json!({}),
        ),
        ("button" | "input_button", _) => ("press", json!({})),
        ("climate" | "water_heater", "target_temperature") => {
            ("set_temperature", json!({"temperature":wire(route,num(v).context("Choose a temperature.")?)}))
        }
        ("number", _) => ("set_value", json!({"value":wire(route,num(v).context("Enter a number.")?)})),
        ("select" | "input_select", _) => ("select_option", json!({"option":v})),
        _ => bail!("Choose a controllable Home Assistant entity."),
    };
    Ok(json!({"type":"call_service","domain":domain,"service":action,"target":{"entity_id":entity},"service_data":data}))
}

/// Nothing but its name could tell that it measures something.
fn unitless(a: &Value) -> bool {
    unit(a).is_empty() && a["state_class"].is_null() && matches!(text(a, "device_class"), "" | "enum")
}
fn is_word(s: &Value) -> bool {
    !matches!(text(s, "state"), "" | "unavailable" | "unknown") && num(&s["state"]).is_none()
}

struct Group {
    candidate: Candidate,
    online: HashSet<String>,
    /// Entities that say nothing right now.
    silent: HashSet<String>,
    /// Those that Home Assistant itself has not heard of for long when it was asked.
    old: HashSet<String>,
    values: Map<String, Value>,
}
impl Group {
    /// The owner may choose another unit for a sensor at any time.
    fn remeasure(&mut self, domain: &str, entity: &str, a: &Value) {
        let c = &mut self.candidate;
        for cap in &mut c.capabilities {
            let route = &mut c.config[&cap.id];
            let was = text(route, "unit_of_measurement");
            let same = ["water ", "left "].iter().find_map(|p| was.strip_prefix(p)).unwrap_or(was) == unit(a);
            if route["entity"] != entity || route["numeric"] != true || same {
                continue;
            }
            route["unit_of_measurement"] = json!(unit(a));
            if let Some(new) = fields(domain, a, "").pop() {
                (cap.unit, cap.min, cap.max, cap.step) = (new.unit, new.min, new.max, new.step);
            }
            if c.kind == "valve" {
                litres(cap, &mut route["unit_of_measurement"]);
            }
            if channel(&cap.id).0 == "remaining" {
                minutes(cap, &mut route["unit_of_measurement"]);
            }
        }
    }

    fn update(&mut self, entity: &str, s: &Value) -> Map<String, Value> {
        self.old.remove(entity);
        let mut delta = Map::new();
        let state = text(s, "state");
        let domain = entity.split('.').next().unwrap_or_default();
        // One that has gone does not say any more what it was.
        let routes = self.candidate.config.as_object();
        let lock = domain == "lock" || routes.is_some_and(|all| all.values().any(|r| r["entity"] == entity && r["lock"] == true));
        if s.is_null() || matches!(state, "unavailable" | "unknown") {
            self.silent.insert(entity.into());
        } else {
            self.silent.remove(entity);
        }
        if s.is_null() || state == "unavailable" {
            self.online.remove(entity);
            // Its battery may still be there, and with it the device.
            if !lock {
                return delta;
            }
        } else {
            self.online.insert(entity.into());
        }
        if state == "unknown" && !lock || state.len() > 16384 {
            return delta;
        }
        if matches!(domain, "sensor" | "number") {
            self.remeasure(domain, entity, &s["attributes"]);
        }
        for cap in &self.candidate.capabilities {
            let route = &self.candidate.config[&cap.id];
            if route["entity"] != entity {
                continue;
            }
            let role = text(route, "role");
            let gone = || (withdrawn(domain, role, state) && self.values.get(&cap.id) != Some(&Value::Null)).then_some(Value::Null);
            if let Some(v) = reading(domain, role, state, &s["attributes"], route).or_else(gone) {
                delta.insert(cap.id.clone(), v);
            }
        }
        self.values.extend(delta.clone());
        delta
    }

    /// Readings of an entity that has gone silent while its device is still there: a plug would go on using what it used last, and a
    /// door would stay closed.
    /// Asked with some delay, because a whole device that leaves does so one entity after the other, and keeps its values.
    fn lost(&mut self) -> Map<String, Value> {
        let c = &self.candidate;
        let old = |id: &str| self.silent.contains(text(&c.config[id], "entity")) && self.values.get(id) != Some(&Value::Null);
        let lost = c.capabilities.iter().filter(|c| !self.online.is_empty() && old(&c.id));
        let lost: Map<_, _> = lost.map(|c| (c.id.clone(), Value::Null)).collect();
        self.values.extend(lost.clone());
        lost
    }

    fn attach(&self, hub: &Hub, d: &Device) {
        let mut c = self.candidate.clone();
        // What somebody else has noticed in the picture of a camera is no reading of Home Assistant, which knows nothing about it.
        let seen = |x: &&Capability| crate::footage::SEEN.contains(&x.id.as_str()) && d.config[&x.id].is_null() && c.config[&x.id].is_null();
        let seen: Vec<_> = d.capabilities.iter().filter(seen).cloned().collect();
        c.capabilities.extend(seen);
        if d.config != c.config || d.capabilities != c.capabilities {
            let _ = hub.describe(&d.id, &c);
        }
        self.tell(hub, &d.id, self.values.clone())
    }
    /// That nobody knows about a lock any more is no sign of life from it.
    fn tell(&self, hub: &Hub, id: &str, mut values: Map<String, Value>) {
        // Watts that Home Assistant only remembers are no news.
        let old = |k: &str| self.old.contains(text(&self.candidate.config[k], "entity"));
        values.retain(|k, v| !matches!(channel(k).0, "power" | "power_export") || v.as_f64() == Some(0.) || !old(k));
        if !values.is_empty() {
            hub.learn(id, values, !self.online.is_empty())
        }
        hub.set_online(id, !self.online.is_empty())
    }
}

struct Call {
    body: Value,
    reply: oneshot::Sender<bool>,
}
struct Bridge {
    groups: HashMap<String, Group>,
    keys: HashMap<String, String>,
    /// Whatever Home Assistant has named, also what is of no use here.
    named: HashSet<String>,
    calls: Sender<Call>,
    /// When Home Assistant was asked about all of this.
    since: Instant,
}
impl Bridge {
    /// `known`: how the devices that were added are described so far, by their keys.
    fn load(
        devices: &Value,
        entities: &Value,
        states: &Value,
        temperature: &str,
        known: &HashMap<String, Value>,
        calls: Sender<Call>,
    ) -> Result<Self> {
        let mut groups = HashMap::new();
        let mut natures: HashMap<String, Vec<String>> = HashMap::new();
        let list = entities.as_array().context(OFFLINE)?;
        // What an entity is called can be changed in Home Assistant, its number in the registry stays.
        let called: HashMap<_, _> = list.iter().map(|e| (text(e, "id"), text(e, "entity_id"))).filter(|(id, _)| !id.is_empty()).collect();
        let kept: HashMap<&str, Kept> = known
            .iter()
            .map(|(key, config)| {
                let routes = config.as_object().into_iter().flatten();
                let now = |r| called.get(text(r, "registry")).copied().unwrap_or(text(r, "entity"));
                (key.as_str(), routes.map(|(id, r)| (format!("{} {}", now(r), text(r, "role")), id.clone())).collect())
            })
            .collect();
        // What stands for itself was added under the name it had then.
        let alone = known.iter().filter(|(key, _)| key.contains('.'));
        let alone: HashMap<&str, &str> = alone
            .flat_map(|(key, config)| config.as_object().into_iter().flatten().map(|(_, r)| (text(r, "registry"), key.as_str())))
            .filter(|(id, _)| !id.is_empty())
            .collect();
        let none = Kept::new();
        let mut keys = HashMap::new();
        let devices: HashMap<_, _> = devices.as_array().context(OFFLINE)?.iter().map(|d| (text(d, "id"), d)).collect();
        let registry: HashMap<_, _> = list.iter().map(|e| (text(e, "entity_id"), e)).collect();
        let states: BTreeMap<_, _> = states.as_array().context(OFFLINE)?.iter().map(|s| (text(s, "entity_id"), s)).collect();
        let named = states.keys().map(|entity| entity.to_string()).collect();
        let (last, first): (Vec<_>, Vec<_>) = states.into_iter().partition(|(entity, _)| entity.split_once('.').is_some_and(|(d, _)| is_sensor(d)));
        for (entity, s) in first.into_iter().chain(last).take(16384) {
            let Some((domain, object)) = entity.split_once('.') else { continue };
            if entity.len() > 255 || !object.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                continue;
            }
            let id = registry.get(entity).map(|e| text(e, "device_id")).filter(|s| !s.is_empty() && s.len() <= 256).unwrap_or(entity);
            let d = devices.get(id).copied().unwrap_or(&Value::Null);
            let was = registry.get(entity).filter(|_| id == entity).and_then(|e| alone.get(text(e, "id")));
            let key = was.map_or_else(|| format!("homeassistant:{id}"), |key| key.to_string());
            let mut a = s["attributes"].clone();
            if !a.is_object() {
                a = json!({})
            }
            if matches!(domain, "climate" | "water_heater") && unit(&a).is_empty() {
                a["temperature_unit"] = json!(temperature)
            }
            let name = a["friendly_name"].as_str().unwrap_or(object).chars().take(160).collect::<String>();
            let caps = fields(domain, &a, &name);
            if caps.is_empty() {
                continue;
            }
            let group = groups.entry(key.clone()).or_insert_with(|| Group {
                candidate: Candidate {
                    key: key.clone(),
                    adapter: "homeassistant".into(),
                    name: d["name_by_user"].as_str().or_else(|| d["name"].as_str()).unwrap_or(&name).chars().take(160).collect(),
                    model: d["model"].as_str().map(|m| m.chars().take(160).collect()),
                    kind: String::new(),
                    detail: None,
                    capabilities: vec![],
                    needs: vec![],
                    device_id: None,
                    config: json!({}),
                },
                values: Map::new(),
                online: HashSet::new(),
                silent: HashSet::new(),
                old: HashSet::new(),
            });
            let child_lock = child_lock(domain, object, &a);
            natures.entry(key.clone()).or_default().extend((!child_lock).then(|| nature(domain, &a).into()));
            let c = &mut group.candidate;
            if c.capabilities.len() + caps.len() > 256 {
                continue;
            }
            let kept = kept.get(key.as_str()).unwrap_or(&none);
            let drive = drive(domain, entity, &c.capabilities, kept);
            for mut cap in caps {
                // Its name may be in any language, its id mostly is not. The smart meters of the Netherlands and Belgium call it “production”,
                // as solar inverters do with what they make.
                let what = registry.get(entity).filter(|e| e["platform"] == "dsmr").map(|e| text(e, "translation_key")).unwrap_or_default();
                let sold = is_sold(object) || ["delivery", "delivered", "exported", "negative"].iter().any(|w| what.contains(w));
                if ["energy", "power"].contains(&cap.id.as_str()) && sold {
                    cap.id += "_export"
                }
                if domain == "sensor" && cap.kind == "text" && a["device_class"] != "enum" && num(&s["state"]).is_some() {
                    cap.kind = "number".into()
                }
                // Called “Wind direction” one mostly tells degrees, but this one says “NW”.
                if domain == "sensor" && cap.kind == "number" && unitless(&a) && is_word(s) {
                    (cap.kind, cap.unit) = ("text".into(), None);
                    (cap.min, cap.max, cap.step) = Default::default();
                }
                // “Restart” and “Identify” are diagnostic buttons, not what a device is for.
                let set_up = |e: &&Value| e["entity_category"] == "config" || domain == "button" && e["entity_category"] == "diagnostic";
                cap.setting = child_lock || cap.writable && registry.get(entity).is_some_and(set_up);
                let role = cap.id.clone();
                let numeric = cap.kind == "number";
                let mut measure = json!(unit(&a));
                cap.id += &drive;
                let category = registry.get(entity).map_or(&Value::Null, |e| &e["entity_category"]);
                status_of_its_own(domain, category, &name, &c.capabilities, &mut cap);
                let k = add_again(&mut c.capabilities, cap, &name, &origin(entity, &role, domain, &a, kept), kept);
                if let Some(cap) = c.capabilities.last_mut().filter(|_| channel(&k).0 == "remaining") {
                    minutes(cap, &mut measure);
                }
                c.config[&k] = json!({"entity":entity,"role":role,"numeric":numeric,"unit_of_measurement":measure});
                if let Some(id) = registry.get(entity).and_then(|e| e["id"].as_str()).filter(|id| id.len() <= 64) {
                    c.config[&k]["registry"] = json!(id);
                }
                if domain == "binary_sensor" && a["device_class"] == "lock" {
                    c.config[&k]["lock"] = json!(true);
                }
            }
            group.update(entity, s);
            keys.insert(entity.to_owned(), key);
        }
        for (key, g) in &mut groups {
            let c = &mut g.candidate;
            // What has gone may come back, and automations still know it: until then nothing else may answer to its name.
            for (id, route) in known.get(key).and_then(Value::as_object).into_iter().flatten() {
                // Somebody who calls its things anew every time must not fill the memory.
                if c.config[id].is_null() && c.config.as_object().is_some_and(|all| all.len() < 1024) {
                    c.config[id] = route.clone();
                }
            }
            let domains: Vec<_> = natures[key].iter().map(String::as_str).collect();
            c.kind = kind(&c.capabilities, &format!("{} {}", c.name, c.model.as_deref().unwrap_or_default()), &domains);
            if c.kind == "valve" {
                for cap in &mut c.capabilities {
                    let route = &mut c.config[&cap.id];
                    if litres(cap, &mut route["unit_of_measurement"])
                        && let Some(v) = g.values.get_mut(&cap.id)
                    {
                        *v = json!(num(v).map(|v| normalize(route, v)));
                    }
                }
            }
        }
        Ok(Self { groups, keys, named, calls, since: Instant::now() })
    }
    fn silence(&mut self, hub: &Hub) {
        for (key, g) in &mut self.groups {
            let lost = g.lost();
            if let Some(d) = hub.device_by_key("homeassistant", key).filter(|_| !lost.is_empty()) {
                hub.report(&d.id, lost)
            }
        }
    }
    /// True when something was heard that this list does not know how to read: a sensor that was away when it was made says only
    /// now that it measures.
    fn event(&mut self, hub: &Hub, event: &Value) -> bool {
        if event["event_type"] != "state_changed" {
            return false;
        }
        let data = &event["data"];
        let entity = text(data, "entity_id");
        let Some(key) = self.keys.get(entity) else {
            // Home Assistant answers while it is still starting, and some things come only after that.
            return !data["new_state"].is_null() && self.named.len() < 65536 && self.named.insert(entity.to_owned());
        };
        let Some(g) = self.groups.get_mut(key) else { return false };
        let new = &data["new_state"];
        // Not of a reading that has got another name since: its old one is only kept.
        let routes = g.candidate.capabilities.iter().map(|c| &g.candidate.config[&c.id]);
        let text_only = routes.into_iter().any(|r| r["entity"] == entity && r["numeric"] == false);
        let news = text_only
            && entity.starts_with("sensor.")
            && num(&new["state"]).is_some()
            && fields("sensor", &new["attributes"], "").iter().all(|c| c.kind == "number");
        // Without a unit only its first word tells what it is, and it had none yet.
        let news = news
            || text_only
                && entity.starts_with("sensor.")
                && g.silent.contains(entity)
                && new["attributes"]["device_class"] != "enum"
                && num(&new["state"]).is_some();
        // And the other way round: “0” was no number, “Running” comes next.
        let news = news
            || is_word(new)
                && unitless(&new["attributes"])
                && entity.starts_with("sensor.")
                && g.candidate.capabilities.iter().any(|c| c.kind == "number" && g.candidate.config[&c.id]["entity"] == entity)
                && fields("sensor", &new["attributes"], "").iter().all(|c| c.kind == "text");
        // One that was away when the list was made has only now told all it can do.
        let known: Vec<_> = g.candidate.capabilities.iter().filter(|c| g.candidate.config[&c.id]["entity"] == entity).collect();
        let domain = entity.split('.').next().unwrap_or_default();
        let back = g.silent.contains(entity) && !matches!(text(new, "state"), "" | "unavailable" | "unknown");
        // Some know only later how humid it is, or how far they are open.
        let (old, attributes) = (&data["old_state"]["attributes"], &new["attributes"]);
        let late = ["current_humidity", "current_position"].iter().any(|k| old[*k].is_null() && attributes[*k].is_number());
        let told = if back || late { fields(domain, &new["attributes"], "") } else { vec![] };
        let news = news
            || told.len() > known.len()
            || told.len() == known.len()
                && told.iter().zip(&known).any(|(a, b)| {
                    // A blind of which only a word was known can be moved now.
                    if a.kind == b.kind {
                        a.writable && !b.writable || (a.min, a.max, a.step, &a.options) != (b.min, b.max, b.step, &b.options)
                    } else {
                        a.writable
                    }
                });
        // Limits and choices may belong to the mode it is in: nobody could set 10° for heating while those of cooling hold.
        let (was, is) = (&data["old_state"], &new["attributes"]);
        let there = [was, new].iter().all(|x| !matches!(text(x, "state"), "" | "unavailable" | "unknown"));
        let news = news || there && LIMITS.iter().any(|k| !is[*k].is_null() && is[*k] != was["attributes"][*k]);
        let delta = g.update(entity, &data["new_state"]);
        if let Some(d) = hub.device_by_key("homeassistant", key) {
            if d.config != g.candidate.config { g.attach(hub, &d) } else { g.tell(hub, &d.id, delta) }
        }
        news
    }
}

async fn send(ws: &mut Socket, v: Value) -> Result<()> {
    timeout(DEADLINE, ws.send(Message::Text(v.to_string().into()))).await??;
    Ok(())
}
async fn receive(ws: &mut Socket) -> Result<Value> {
    loop {
        match ws.next().await.context(OFFLINE)?? {
            Message::Text(s) => return Ok(serde_json::from_str(&s)?),
            Message::Close(_) => bail!(OFFLINE),
            _ => {}
        }
    }
}

/// Which sensors of watts it has not heard of itself for so many seconds. What `get_states` says about that is the time of the last change.
/// Before the spring of 2024 it did not know.
const OLD: &str = "{% for s in states.sensor if (s.attributes.get('unit_of_measurement')|string)[-1:] == 'W' and s.last_reported is defined \
    and (utcnow() - s.last_reported).total_seconds() > SECONDS %}{{ s.entity_id }} {% endfor %}";

async fn connect(cfg: &settings::HomeAssistant, known: &HashMap<String, Value>, calls: Sender<Call>) -> Result<(Socket, Bridge)> {
    let url = endpoint(cfg, true)?;
    let limit = Some(16 * 1024 * 1024);
    let options = WebSocketConfig::default().max_message_size(limit).max_frame_size(limit);
    let (mut ws, _) = connect_async_tls_with_config(url.as_str(), Some(options), false, Some(Connector::Rustls(Arc::new(believing()?)))).await?;
    ensure!(receive(&mut ws).await?["type"] == "auth_required", "{OFFLINE}");
    send(&mut ws, json!({"type":"auth","access_token":cfg.token})).await?;
    ensure!(receive(&mut ws).await?["type"] == "auth_ok", "{OFFLINE}");
    // Asked first, while no news come in between. Without an answer all of them count as heard.
    let template = OLD.replace("SECONDS", &(crate::hub::STALE_MS / 1000).to_string());
    send(&mut ws, json!({"id":1,"type":"render_template","template":template,"timeout":3,"report_errors":true})).await?;
    let answer = async {
        loop {
            let reply = receive(&mut ws).await?;
            if reply["type"] == "event" || reply["success"] == false {
                return anyhow::Ok(text(&reply["event"], "result").to_owned());
            }
        }
    };
    let old = timeout(DEADLINE / 2, answer).await.unwrap_or(Ok(String::new()))?;
    send(&mut ws, json!({"id":2,"type":"unsubscribe_events","subscription":1})).await?;
    let mut replies = HashMap::new();
    for (id, method) in [(3, "config/device_registry/list"), (4, "config/entity_registry/list"), (5, "subscribe_events"), (6, "get_states")] {
        let mut request = json!({"id":id,"type":method});
        if id == 5 {
            request["event_type"] = json!("state_changed")
        }
        send(&mut ws, request).await?;
        loop {
            let mut reply = receive(&mut ws).await?;
            // Changes before get_states completes are already in its snapshot.
            if reply["type"] != "result" || reply["id"] != id {
                continue;
            }
            ensure!(reply["success"] == true, "{OFFLINE}");
            replies.insert(id, reply["result"].take());
            break;
        }
    }
    let mut pending = vec![];
    let mut temperature = "°C".to_string();
    if replies[&6].as_array().is_some_and(|states| {
        states.iter().any(|s| ["climate.", "water_heater."].iter().any(|d| text(s, "entity_id").starts_with(d)) && unit(&s["attributes"]).is_empty())
    }) {
        send(&mut ws, json!({"type":"get_config","id":7})).await?;
        loop {
            let reply = receive(&mut ws).await?;
            if reply["type"] == "event" {
                ensure!(pending.len() < 128 && reply.to_string().len() < 65536, "{OFFLINE}");
                pending.push(reply);
                continue;
            }
            ensure!(reply["id"] == 7, "{OFFLINE}");
            if let Some(t) = reply["result"]["unit_system"]["temperature"].as_str().filter(|s| s.len() <= 8) {
                temperature = t.to_owned();
            }
            break;
        }
    }
    let mut bridge = Bridge::load(&replies[&3], &replies[&4], &replies[&6], &temperature, known, calls)?;
    // What has changed since the first question is not old any more.
    let changed = |s: &&Value| {
        let at = s["last_updated"].as_str().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
        at.is_some_and(|t| crate::hub::now_ms() - t.timestamp_millis() < crate::hub::STALE_MS)
    };
    let changed: HashSet<_> = replies[&6].as_array().into_iter().flatten().filter(changed).map(|s| text(s, "entity_id")).collect();
    for entity in old.split_whitespace().filter(|e| !changed.contains(e)) {
        if let Some(g) = bridge.keys.get(entity).and_then(|k| bridge.groups.get_mut(k)) {
            g.old.insert(entity.into());
        }
    }
    for event in pending {
        let data = &event["event"]["data"];
        let entity = text(data, "entity_id");
        if let Some(g) = bridge.keys.get(entity).and_then(|k| bridge.groups.get_mut(k)) {
            g.update(entity, &data["new_state"]);
        }
    }
    Ok((ws, bridge))
}

/// Between two questions about everything it has.
const OFTEN: Duration = Duration::from_secs(5);
/// It sends only what changes. What draws the same watts for hours is asked about before the hub takes them for old ones.
const SELDOM: Duration = Duration::from_secs(1800);

#[derive(Default)]
pub struct HomeAssistant {
    live: RwLock<Option<Bridge>>,
    ready: watch::Sender<bool>,
}

/// How the devices that were added are described so far, by their keys.
fn known(hub: &Hub) -> HashMap<String, Value> {
    hub.devices().into_iter().filter(|d| d.adapter == "homeassistant").map(|d| (d.key, d.config)).collect()
}

impl HomeAssistant {
    /// Asks once more what there is: Home Assistant does not tell that something was added.
    async fn refresh(&self, hub: &Hub) -> Result<()> {
        let cfg = hub.settings().homeassistant.clone().context(SETTINGS)?;
        // Held to the end, so that whatever changes meanwhile is heard after the answer and not lost with the old list.
        let mut live = self.live.write().await;
        let bridge = live.as_mut().context(OFFLINE)?;
        if bridge.since.elapsed() < OFTEN {
            return Ok(());
        }
        let (_, new) = timeout(DEADLINE, connect(&cfg, &known(hub), bridge.calls.clone())).await??;
        for d in hub.devices().iter().filter(|d| d.adapter == "homeassistant") {
            match new.groups.get(&d.key) {
                Some(g) => g.attach(hub, d),
                None => hub.set_online(&d.id, false),
            }
        }
        *bridge = new;
        Ok(())
    }
    async fn session(&self, hub: &Hub, cfg: &settings::HomeAssistant, backoff: &mut u64) -> Result<()> {
        let (tx, mut calls) = mpsc::channel(32);
        let (mut ws, bridge) = timeout(DEADLINE, connect(cfg, &known(hub), tx)).await??;
        for d in hub.devices().iter().filter(|d| d.adapter == "homeassistant") {
            if let Some(g) = bridge.groups.get(&d.key) {
                g.attach(hub, d)
            }
        }
        *self.live.write().await = Some(bridge);
        self.ready.send_replace(true);
        *backoff = 1;
        let mut id = 7u64;
        let mut tick = tokio::time::interval_at(Instant::now() + Duration::from_secs(30), Duration::from_secs(30));
        let mut ping = None;
        let mut pending = HashMap::new();
        let (mut news, mut again) = (false, Instant::now());
        loop {
            // One answer after another would be too much. What comes in between is not forgotten, but asked about a little later.
            if news && Instant::now() >= again && self.live.read().await.as_ref().is_some_and(|b| b.since.elapsed() >= OFTEN) {
                news = false;
                if let Err(e) = self.refresh(hub).await {
                    // It is told as news only once, so it is asked about until there is an answer.
                    (news, again) = (true, Instant::now() + Duration::from_secs(30));
                    tracing::debug!("what Home Assistant has was not asked again: {e:#}");
                }
            }
            tokio::select! {
                _ = tick.tick() => {
                    ensure!(ping.is_none(), "{OFFLINE}");
                    id += 1;
                    ping = Some(id);
                    send(&mut ws, json!({"type":"ping","id":id})).await?;
                    if let Some(b) = self.live.write().await.as_mut() {
                        b.silence(hub);
                        news |= b.since.elapsed() >= SELDOM;
                    }
                }
                Some(mut call) = calls.recv() => {
                    if call.reply.is_closed() { continue }
                    ensure!(pending.len() < 64, "{OFFLINE}");
                    id += 1;
                    call.body["id"] = json!(id);
                    send(&mut ws,call.body).await?;
                    pending.insert(id,call.reply);
                }
                msg = receive(&mut ws) => {
                    let msg = msg?;
                    match text(&msg,"type") {
                        "event" => {
                            news |= self.live.write().await.as_mut().is_some_and(|b| b.event(hub, &msg["event"]));
                        }
                        "pong" if ping == msg["id"].as_u64() => ping = None,
                        "result" => if let Some(reply) = msg["id"].as_u64().and_then(|i|pending.remove(&i)) {
                            let _ = reply.send(msg["success"] == true);
                        },
                        _ => {}
                    }
                }
            }
        }
    }
    async fn clear(&self, hub: &Hub) {
        *self.live.write().await = None;
        self.ready.send_replace(false);
        for d in hub.devices().iter().filter(|d| d.adapter == "homeassistant") {
            hub.set_online(&d.id, false)
        }
    }
}

#[async_trait]
impl Adapter for HomeAssistant {
    fn id(&self) -> &str {
        "homeassistant"
    }
    fn transport(&self) -> &str {
        "homeassistant"
    }
    async fn run(self: Arc<Self>, hub: Arc<Hub>) {
        // Frigate also tells about cameras from here, and what it saw before a restart has to fade. What has an entity is told anew.
        let mut cameras: Vec<_> = hub.devices().into_iter().filter(|d| d.adapter == self.id()).collect();
        cameras.iter_mut().for_each(|Device { state, config, .. }| state.retain(|k, _| config[k].is_null()));
        let sight = Sight::new(&hub, &cameras);
        tokio::spawn(async move { timeout(Duration::from_secs(15), sight.fade()).await });
        let mut settings = hub.settings_changed();
        loop {
            let config = settings.borrow_and_update().homeassistant.clone();
            let work = async {
                if let Some(cfg) = &config
                    && endpoint(cfg, true).is_ok()
                {
                    let mut backoff = 1;
                    loop {
                        let _ = self.session(&hub, cfg, &mut backoff).await;
                        self.clear(&hub).await;
                        sleep(Duration::from_secs(backoff)).await;
                        backoff = (backoff * 2).min(60);
                    }
                }
                std::future::pending::<()>().await
            };
            tokio::select! {_=settings.wait_for(|s|s.homeassistant!=config)=>{},_=work=>{}}
            self.clear(&hub).await
        }
    }
    async fn discover(&self, hub: &Arc<Hub>, kind: Option<&str>, found: Sender<Candidate>) -> Result<()> {
        endpoint(hub.settings().homeassistant.as_ref().context(SETTINGS)?, true)?;
        let mut ready = self.ready.subscribe();
        timeout(DEADLINE, ready.wait_for(|up| *up)).await.ok().and_then(Result::ok).context(OFFLINE)?;
        if let Err(e) = self.refresh(hub).await {
            tracing::debug!("what Home Assistant has was not asked again: {e:#}");
        }
        let list = self
            .live
            .read()
            .await
            .as_ref()
            .context(OFFLINE)?
            .groups
            .values()
            .filter(|g| kind.is_none_or(|k| g.candidate.kind == k))
            .map(|g| g.candidate.clone())
            .collect::<Vec<_>>();
        for c in list {
            found.send(c).await?
        }
        Ok(())
    }
    async fn pair(&self, _: &Arc<Hub>, c: Candidate, _: Map<String, Value>) -> Result<Candidate> {
        Ok(self
            .live
            .read()
            .await
            .as_ref()
            .context(OFFLINE)?
            .groups
            .get(&c.key)
            .context("Search for the Home Assistant device again.")?
            .candidate
            .clone())
    }
    async fn attach(&self, hub: &Arc<Hub>, d: &Device) -> Result<()> {
        if let Some(g) = self.live.read().await.as_ref().and_then(|b| b.groups.get(&d.key)) {
            g.attach(hub, d)
        }
        Ok(())
    }
    async fn command(&self, _: &Arc<Hub>, d: &Device, cap: &str, v: &Value) -> Result<()> {
        let (reply, rx) = oneshot::channel();
        {
            let live = self.live.read().await;
            let bridge = live.as_ref().context(OFFLINE)?;
            let group = bridge.groups.get(&d.key).context("Search for the Home Assistant device again.")?;
            ensure!(group.candidate.config[cap] == d.config[cap], "Refresh the device and try again.");
            bridge.calls.try_send(Call { body: service(&d.config[cap], v)?, reply }).ok().context(OFFLINE)?;
        }
        ensure!(
            timeout(DEADLINE, rx).await.ok().and_then(Result::ok).context(OFFLINE)?,
            "Check the device and service permissions in Home Assistant."
        );
        Ok(())
    }
    async fn snapshot(&self, hub: &Arc<Hub>, d: &Device) -> Result<Vec<u8>> {
        let settings = hub.settings();
        let cfg = settings.homeassistant.as_ref().context(SETTINGS)?;
        let mut url = endpoint(cfg, false)?;
        let entity = text(&d.config["stream"], "entity");
        ensure!(entity.starts_with("camera."), "Choose a Home Assistant camera.");
        url.path_segments_mut().ok().context(SETTINGS)?.push(entity);
        let error = "Check the camera and token in Home Assistant.";
        let http = reqwest::Client::builder().timeout(DEADLINE).redirect(reqwest::redirect::Policy::none());
        let http = http.tls_backend_preconfigured(believing()?).build().ok().context(error)?;
        let mut response = http.get(url).bearer_auth(&cfg.token).send().await.ok().context(error)?;
        ensure!(response.status().is_success(), "{error}");
        let mut bytes = vec![];
        while let Some(chunk) = response.chunk().await.ok().context(error)? {
            ensure!(bytes.len() + chunk.len() <= 8 * 1024 * 1024, "Reduce the camera resolution.");
            bytes.extend_from_slice(&chunk)
        }
        ensure!(bytes.starts_with(&[0xff, 0xd8]), "Choose a camera with JPEG snapshots.");
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests;
