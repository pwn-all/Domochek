use super::{entities::*, template::Template};
use crate::model::{Candidate, Capability};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Once;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Entity {
    pub source: String,
    pub domain: String,
    name: String,
    pub a: Value,
    pub fields: Vec<Field>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    extra: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Field {
    pub id: String,
    pub role: String,
    pub state: String,
    pub command: String,
    template: String,
    command_template: String,
    format: String,
}

fn expand(v: &mut Value) {
    let Some(o) = v.as_object_mut() else { return };
    for (short, long) in [
        ("dev", "device"),
        ("ids", "identifiers"),
        ("mdl", "model"),
        ("cmps", "components"),
        ("p", "platform"),
        ("uniq_id", "unique_id"),
        ("stat_t", "state_topic"),
        ("cmd_t", "command_topic"),
        ("cmd_tpl", "command_template"),
        ("stat_val_tpl", "state_value_template"),
        ("json_attr_t", "json_attributes_topic"),
        ("json_attr_tpl", "json_attributes_template"),
        ("on_cmd_type", "on_command_type"),
        ("val_tpl", "value_template"),
        ("dev_cla", "device_class"),
        ("unit_of_meas", "unit_of_measurement"),
        ("stat_cla", "state_class"),
        ("ent_cat", "entity_category"),
        ("avty", "availability"),
        ("avty_t", "availability_topic"),
        ("avty_tpl", "availability_template"),
        ("avty_mode", "availability_mode"),
        ("pl_avail", "payload_available"),
        ("pl_not_avail", "payload_not_available"),
        ("t", "topic"),
        ("opt", "optimistic"),
        ("ops", "options"),
        ("min_k", "min_kelvin"),
        ("max_k", "max_kelvin"),
        ("min_mirs", "min_mireds"),
        ("max_mirs", "max_mireds"),
        ("pl_on", "payload_on"),
        ("pl_off", "payload_off"),
        ("stat_on", "state_on"),
        ("stat_off", "state_off"),
        ("pl_lock", "payload_lock"),
        ("pl_unlk", "payload_unlock"),
        ("stat_locked", "state_locked"),
        ("stat_unlocked", "state_unlocked"),
        ("set_pos_t", "set_position_topic"),
        ("set_pos_tpl", "set_position_template"),
        ("pos_t", "position_topic"),
        ("pos_tpl", "position_template"),
        ("pos_open", "position_open"),
        ("pos_clsd", "position_closed"),
        ("pos", "reports_position"),
        ("pl_open", "payload_open"),
        ("pl_cls", "payload_close"),
        ("stat_open", "state_open"),
        ("stat_clsd", "state_closed"),
        ("stat_opening", "state_opening"),
        ("stat_closing", "state_closing"),
        ("stat_stopped", "state_stopped"),
        ("bri_scl", "brightness_scale"),
        ("sup_clrm", "supported_color_modes"),
        ("clr_temp_k", "color_temp_kelvin"),
        ("curr_temp_t", "current_temperature_topic"),
        ("curr_temp_tpl", "current_temperature_template"),
        ("temp_unit", "temperature_unit"),
        ("temp_stat_t", "temperature_state_topic"),
        ("temp_stat_tpl", "temperature_state_template"),
        ("temp_cmd_t", "temperature_command_topic"),
        ("temp_cmd_tpl", "temperature_command_template"),
        ("mode_stat_t", "mode_state_topic"),
        ("mode_stat_tpl", "mode_state_template"),
        ("mode_cmd_t", "mode_command_topic"),
        ("mode_cmd_tpl", "mode_command_template"),
        ("fan_mode_stat_t", "fan_mode_state_topic"),
        ("fan_mode_stat_tpl", "fan_mode_state_template"),
        ("fan_mode_cmd_t", "fan_mode_command_topic"),
        ("fan_mode_cmd_tpl", "fan_mode_command_template"),
        ("swing_mode_stat_t", "swing_mode_state_topic"),
        ("swing_mode_stat_tpl", "swing_mode_state_template"),
        ("swing_mode_cmd_t", "swing_mode_command_topic"),
        ("swing_mode_cmd_tpl", "swing_mode_command_template"),
        ("curr_hum_t", "current_humidity_topic"),
        ("curr_hum_tpl", "current_humidity_template"),
        ("hum_stat_t", "target_humidity_state_topic"),
        ("hum_state_tpl", "target_humidity_state_template"),
        ("hum_cmd_t", "target_humidity_command_topic"),
        ("hum_cmd_tpl", "target_humidity_command_template"),
        ("min_hum", "min_humidity"),
        ("max_hum", "max_humidity"),
        ("pct_stat_t", "percentage_state_topic"),
        ("pct_val_tpl", "percentage_value_template"),
        ("pct_cmd_t", "percentage_command_topic"),
        ("pct_cmd_tpl", "percentage_command_template"),
        ("spd_rng_min", "speed_range_min"),
        ("spd_rng_max", "speed_range_max"),
        ("pr_mode_stat_t", "preset_mode_state_topic"),
        ("pr_mode_val_tpl", "preset_mode_value_template"),
        ("pr_mode_cmd_t", "preset_mode_command_topic"),
        ("pr_mode_cmd_tpl", "preset_mode_command_template"),
        ("pr_modes", "preset_modes"),
        ("set_fan_spd_t", "set_fan_speed_topic"),
        ("fanspd_lst", "fan_speed_list"),
        ("sup_feat", "supported_features"),
        ("pl_prs", "payload_press"),
        ("pl_strt", "payload_start"),
        ("pl_paus", "payload_pause"),
        ("pl_stop", "payload_stop"),
        ("pl_ret", "payload_return_to_base"),
        ("pl_loc", "payload_locate"),
    ] {
        if let Some(value) = o.remove(short) {
            o.entry(long).or_insert(value);
        }
    }
    for (short, long) in [("bri", "brightness"), ("clr_temp", "color_temp"), ("rgb", "rgb"), ("xy", "xy"), ("hs", "hs")] {
        for (s, l) in [("stat_t", "state_topic"), ("cmd_t", "command_topic"), ("val_tpl", "value_template"), ("cmd_tpl", "command_template")] {
            if let Some(value) = o.remove(&format!("{short}_{s}")) {
                o.entry(format!("{long}_{l}")).or_insert(value);
            }
        }
    }
}

pub(super) fn valid_topic(s: &str) -> bool {
    !s.is_empty() && s.len() <= 512 && !s.contains(['#', '+', '\0'])
}

fn topics(a: &mut Value, base: &str) -> Option<()> {
    for (key, v) in a.as_object_mut()? {
        if !(key.ends_with("_topic") || key == "topic") {
            continue;
        }
        let topic = v.as_str()?;
        let topic = if let Some(rest) = topic.strip_prefix('~') {
            format!("{base}{rest}")
        } else if let Some(rest) = topic.strip_suffix('~') {
            format!("{rest}{base}")
        } else {
            topic.to_string()
        };
        if !valid_topic(&topic) {
            return None;
        }
        *v = json!(topic)
    }
    Some(())
}

fn supported(t: &str) -> bool {
    static WARN: Once = Once::new();
    if t.is_empty() || Template::parse(t).is_some() {
        true
    } else {
        WARN.call_once(|| tracing::warn!("Skipping MQTT entities with unsupported templates."));
        false
    }
}

impl Entity {
    pub fn attributes_topic(&self) -> &str {
        if self.domain == "sensor" { text(&self.a, "json_attributes_topic") } else { "" }
    }

    pub fn availability(&self) -> impl Iterator<Item = &Value> {
        self.a["availability"].as_array().into_iter().flatten()
    }

    /// Where a setting with the prefix `key` is read and written.
    fn own(&self, role: &str, key: &str, template: &str) -> Field {
        let of = |suffix: &str| text(&self.a, &format!("{key}_{suffix}")).to_string();
        let shared = || text(&self.a, "value_template").to_string();
        Field {
            id: String::new(),
            role: role.into(),
            state: of("state_topic"),
            command: of("command_topic"),
            template: Some(of(template)).filter(|t| !t.is_empty()).unwrap_or_else(shared),
            command_template: of("command_template"),
            format: String::new(),
        }
    }

    fn route(&self, c: &Capability) -> Field {
        let a = &self.a;
        let mut format = "";
        let (state, command, template, cmd_tpl) = match (self.domain.as_str(), c.id.as_str()) {
            ("climate", "temperature") => ("current_temperature_topic", "", "current_temperature_template", ""),
            ("climate", "target_temperature") => {
                ("temperature_state_topic", "temperature_command_topic", "temperature_state_template", "temperature_command_template")
            }
            ("climate", "mode") => ("mode_state_topic", "mode_command_topic", "mode_state_template", "mode_command_template"),
            // Every setting of these has topics and templates of its own.
            ("climate", id @ ("fan_mode" | "swing_mode")) | ("water_heater" | "humidifier", id @ "mode") => {
                return self.own(id, id, "state_template");
            }
            ("climate" | "humidifier", "humidity") => ("current_humidity_topic", "", "current_humidity_template", ""),
            ("humidifier", id @ "target_humidity") => return self.own(id, id, "state_template"),
            ("water_heater", "water_temperature") => ("current_temperature_topic", "", "current_temperature_template", ""),
            ("water_heater", id) => return self.own(id, "temperature", "state_template"),
            ("fan", id @ "speed") => return self.own(id, "percentage", "value_template"),
            ("fan", id @ "mode") => return self.own(id, "preset_mode", "value_template"),
            ("fan" | "humidifier", _) => ("state_topic", "command_topic", "state_value_template", "command_template"),
            ("vacuum", "status") => ("state_topic", "", "", ""),
            ("vacuum", "fan_mode") => ("state_topic", "set_fan_speed_topic", "", ""),
            ("vacuum", _) => ("", "command_topic", "", ""),
            ("cover", "status") if a["state_topic"].is_null() => ("position_topic", "", "position_template", ""),
            ("cover", "status") => ("state_topic", "", "value_template", ""),
            ("cover", "action") => ("", "command_topic", "", ""),
            ("cover", _) if a["position_topic"].is_string() || a["set_position_topic"].is_string() => (
                if a["position_topic"].is_string() { "position_topic" } else { "state_topic" },
                if a["set_position_topic"].is_string() { "set_position_topic" } else { "command_topic" },
                if a["position_topic"].is_string() { "position_template" } else { "value_template" },
                "set_position_template",
            ),
            ("light", _) if a["schema"] == "json" => {
                format = "json";
                ("state_topic", "command_topic", "", "")
            }
            ("light", "on") if a["on_command_type"] == "brightness" && a["command_topic"].is_null() => {
                ("state_topic", "brightness_command_topic", "state_value_template", "brightness_command_template")
            }
            ("light", "on") => ("state_topic", "command_topic", "state_value_template", "command_template"),
            ("light", role) => {
                format = if role == "color" {
                    ["rgb", "hs", "xy"]
                        .into_iter()
                        .find(|m| a[format!("{m}_command_topic")].is_string())
                        .or_else(|| ["rgb", "hs", "xy"].into_iter().find(|m| a[format!("{m}_state_topic")].is_string()))
                        .unwrap_or("rgb")
                } else {
                    role
                };
                return Field {
                    id: String::new(),
                    role: role.into(),
                    format: format.into(),
                    state: text(a, &format!("{format}_state_topic")).into(),
                    command: text(a, &format!("{format}_command_topic")).into(),
                    template: text(a, &format!("{format}_value_template")).into(),
                    command_template: text(a, &format!("{format}_command_template")).into(),
                };
            }
            _ => ("state_topic", "command_topic", "value_template", "command_template"),
        };
        let mut tpl = text(a, template);
        if tpl.is_empty() && format != "json" {
            tpl = text(a, "value_template")
        }
        Field {
            id: String::new(),
            role: c.id.clone(),
            state: text(a, state).into(),
            command: text(a, command).into(),
            template: tpl.into(),
            command_template: text(a, cmd_tpl).into(),
            format: format.into(),
        }
    }

    fn build(&mut self, caps: &mut Vec<Capability>) {
        self.fields.clear();
        if self.domain == "sensor" && !supported(text(&self.a, "json_attributes_template")) {
            return;
        }
        let mut pending = vec![];
        for mut c in fields(&self.domain, &self.a, &self.name) {
            let route = self.route(&c);
            if route.state.is_empty() && (!c.writable || route.command.is_empty()) {
                continue;
            }
            let cmd = route.command_template.replace("{{ position }}", "{{ value }}");
            let wrapper = cmd.split_once("{{ value }}").is_some_and(|(a, b)| !a.contains("{{") && !b.contains("{{"));
            if !supported(&route.template) || (!wrapper && !supported(&cmd)) {
                return;
            }
            c.writable &= !route.command.is_empty();
            // “Restart” and “Identify” are diagnostic buttons, not what a device is for.
            c.setting = c.writable && (self.a["entity_category"] == "config" || self.domain == "button" && self.a["entity_category"] == "diagnostic");
            if c.id == "position" && self.domain == "cover" && self.a["set_position_topic"].is_null() {
                c.step = Some(100.)
            }
            pending.push((c, route))
        }
        for (c, mut route) in pending {
            route.id = add(caps, c, &self.name);
            self.fields.push(route)
        }
    }
}

// The persisted topic map wraps these values in several more JSON levels.
fn bounded(value: &Value, depth: usize) -> bool {
    if depth == 0 {
        return false;
    }
    match value {
        Value::Array(items) => items.iter().all(|v| bounded(v, depth - 1)),
        Value::Object(map) => map.values().all(|v| bounded(v, depth - 1)),
        _ => true,
    }
}

pub(super) fn parse(prefix: &str, topic: &str, payload: &[u8]) -> Option<(Candidate, Vec<Entity>)> {
    if payload.len() > 65536 || !valid_topic(topic) {
        return None;
    }
    let path = topic.strip_prefix(prefix)?.strip_prefix('/')?.strip_suffix("/config")?;
    let (domain, object) = path.split_once('/')?;
    if object.matches('/').count() > 1 {
        return None;
    }
    let mut root: Value = serde_json::from_slice(payload).ok()?;
    if !bounded(&root, 24) {
        return None;
    }
    expand(&mut root);
    let mut dev = root.as_object_mut()?.remove("device").unwrap_or_default();
    expand(&mut dev);
    let ids = &dev["identifiers"];
    let key = ids.as_str().or_else(|| ids[0].as_str()).or_else(|| root["unique_id"].as_str()).unwrap_or(path);
    if key.is_empty() || key.len() > 512 {
        return None;
    }
    let name = dev["name"].as_str().or_else(|| root["name"].as_str()).unwrap_or(object);
    let c = Candidate {
        key: format!("mqtt:{key}"),
        adapter: "mqtt".into(),
        name: name.chars().take(160).collect(),
        model: dev["model"].as_str().map(|s| s.chars().take(160).collect()),
        kind: String::new(),
        detail: None,
        capabilities: vec![],
        needs: vec![],
        device_id: None,
        config: Value::Null,
    };
    let components = if domain == "device" {
        root.as_object_mut()?.remove("components")?.as_object()?.clone()
    } else {
        let mut map = serde_json::Map::new();
        map.insert(object.rsplit('/').next()?.into(), root.take());
        map
    };
    if components.len() > 128 {
        return None;
    }
    let mut entities = vec![];
    let mut bytes = 0;
    for (id, mut a) in components {
        if !a.is_object() {
            continue;
        }
        expand(&mut a);
        if let Some(shared) = root.as_object() {
            for (k, v) in shared {
                a.as_object_mut()?.entry(k).or_insert_with(|| v.clone());
            }
        }
        let platform = if domain == "device" { text(&a, "platform") } else { domain }.to_owned();
        if platform == "vacuum" {
            if a["supported_features"].is_null() {
                a["supported_features"] = json!(["start", "stop", "return_home"]);
            }
            if a["fan_speed_list"].is_string() {
                a["fan_speed_list"] = json!([a["fan_speed_list"]]);
            }
        }
        if platform == "light" && !matches!(text(&a, "schema"), "" | "default" | "json") {
            continue;
        }
        let base = text(&a, "~").to_string();
        if base.len() > 512 || topics(&mut a, &base).is_none() {
            continue;
        }
        if a["availability_topic"].is_string() {
            a["availability"] = json!([{"topic":a["availability_topic"],"payload_available":a["payload_available"],"payload_not_available":a["payload_not_available"],"value_template":a["availability_template"]}]);
        }
        if let Some(list) = a["availability"].as_array_mut() {
            if list.len() > 16 {
                continue;
            }
            for av in list.iter_mut() {
                expand(av);
                topics(av, &base)?;
            }
            if list.iter().any(|av| !supported(text(av, "value_template"))) {
                continue;
            }
        }
        let name = a["name"].as_str().unwrap_or(&id).chars().take(160).collect();
        bytes += a.to_string().len();
        if bytes > 256 * 1024 {
            return None;
        }
        entities.push(Entity { source: topic.into(), domain: platform, name, a, fields: vec![], extra: None });
    }
    Some((c, entities))
}

pub(super) fn rebuild(c: &mut Candidate, entities: &mut Vec<Entity>) {
    c.capabilities.clear();
    entities.sort_by_key(|e| e.extra.is_some());
    for e in entities.iter_mut() {
        e.build(&mut c.capabilities)
    }
    entities.retain(|e| !e.fields.is_empty());
    let domains: Vec<_> = entities.iter().map(|e| nature(&e.domain, &e.a)).collect();
    c.kind = kind(&c.capabilities, &format!("{} {}", c.name, c.model.as_deref().unwrap_or_default()), &domains);
    if c.kind == "valve" {
        for e in entities.iter_mut() {
            let Some(unit) = e.a.get_mut("unit_of_measurement") else { continue };
            for cap in c.capabilities.iter_mut().filter(|c| e.fields.iter().any(|f| f.id == c.id)) {
                litres(cap, unit);
            }
        }
    }
    c.config = serde_json::to_value(entities).unwrap_or_default();
}

// A shared sensor topic can carry readings that have no separate discovery message.
pub(super) fn extras(entities: &[Entity], topic: &str, raw: &str, parsed: &Value) -> Vec<Entity> {
    let Some(sensor) =
        entities.iter().find(|e| e.domain == "sensor" && e.extra.is_none() && (e.attributes_topic() == topic || text(&e.a, "state_topic") == topic))
    else {
        return vec![];
    };
    let template = text(&sensor.a, "json_attributes_template");
    let extracted;
    let data = if sensor.attributes_topic() == topic && !template.is_empty() {
        extracted = Template::parse(template).and_then(|t| t.eval(raw, parsed)).unwrap_or_default();
        &extracted
    } else {
        parsed
    };
    let Some(values) = data.as_object() else { return vec![] };
    let mut out = vec![];
    for (key, value) in values.iter().take(64) {
        if key.is_empty() || key.len() > 96 || value.is_null() || entities.len() + out.len() >= 256 {
            continue;
        }
        if entities.iter().any(|e| {
            e.fields.iter().any(|f| {
                f.state == topic
                    && (e.extra.as_ref() == Some(key)
                        || f.role == *key
                        || f.template.contains(&format!(".{key}"))
                        || f.template.contains(&format!("['{key}']"))
                        || f.template.contains(&format!("[\"{key}\"]"))
                        || (f.format == "json" && matches!(key.as_str(), "state" | "color_mode")))
            })
        }) {
            continue;
        }
        let mut a = json!({"state_topic":topic});
        let item = value.get("value").unwrap_or(value);
        if item.is_number() {
            a["state_class"] = json!("measurement")
        }
        if let Some(unit) = value["unit"].as_str().filter(|s| s.len() <= 32) {
            a["unit_of_measurement"] = json!(unit)
        }
        if sensor.attributes_topic() == topic && !template.is_empty() {
            a["value_template"] = json!(template)
        }
        let domain = if item.is_boolean() { "binary_sensor" } else { "sensor" };
        out.push(Entity { source: sensor.source.clone(), domain: domain.into(), name: key.clone(), a, fields: vec![], extra: Some(key.clone()) });
    }
    out
}

pub(super) fn scalar(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}
fn payload(a: &Value, k: &str, default: &str) -> String {
    if a[k].is_null() { default.into() } else { scalar(&a[k]) }
}
pub(super) fn available(av: &Value, raw: &str, parsed: &Value) -> Option<bool> {
    let s = if let Some(t) = av["value_template"].as_str() { scalar(&Template::parse(t)?.eval(raw, parsed)?) } else { raw.to_string() };
    if s == payload(av, "payload_available", "online") {
        Some(true)
    } else if s == payload(av, "payload_not_available", "offline") {
        Some(false)
    } else {
        None
    }
}

fn boolean(a: &Value, domain: &str, s: &str) -> Option<bool> {
    let (on, off) = match domain {
        "lock" => (payload(a, "state_locked", "LOCKED"), payload(a, "state_unlocked", "UNLOCKED")),
        "cover" => (payload(a, "state_open", "open"), payload(a, "state_closed", "closed")),
        _ => (payload(a, "state_on", &payload(a, "payload_on", "ON")), payload(a, "state_off", &payload(a, "payload_off", "OFF"))),
    };
    if s == on {
        Some(true)
    } else if s == off {
        Some(false)
    } else if on == "ON" && off == "OFF" {
        match s.to_ascii_lowercase().as_str() {
            "true" | "on" | "1" => Some(true),
            "false" | "off" | "0" => Some(false),
            _ => None,
        }
    } else {
        None
    }
}

/// The lowest speed a fan accepts and how many steps it has.
fn speeds(a: &Value) -> (f64, f64) {
    let min = num(&a["speed_range_min"]).unwrap_or(1.);
    (min, (num(&a["speed_range_max"]).unwrap_or(100.) - min + 1.).max(1.))
}
fn brightness(a: &Value) -> f64 {
    num(&a["brightness_scale"]).filter(|n| *n > 0.).unwrap_or(255.)
}
fn position(a: &Value) -> (f64, f64) {
    let closed = num(&a["position_closed"]).unwrap_or(0.);
    (closed, num(&a["position_open"]).unwrap_or(100.) - closed)
}

impl Entity {
    pub fn read(&self, f: &Field, raw: &str, parsed: &Value) -> Option<Value> {
        let a = &self.a;
        let role = f.role.as_str();
        let v = if let Some(key) = &self.extra {
            let nested;
            let item = if f.template.is_empty() {
                &parsed[key]
            } else {
                nested = Template::parse(&f.template)?.eval(raw, parsed)?;
                &nested[key]
            };
            if item.is_object() && item.get("value").is_some() { item["value"].clone() } else { item.clone() }
        } else if self.domain == "vacuum" {
            parsed[if role == "status" { "state" } else { "fan_speed" }].clone()
        } else if f.format == "json" {
            parsed[if role == "on" { "state" } else { role }].clone()
        } else if self.domain == "sensor" && f.template.is_empty() && parsed.get(role).is_some() {
            parsed[role].clone()
        } else if f.template.is_empty() {
            json!(raw)
        } else {
            Template::parse(&f.template)?.eval(raw, parsed)?
        };
        if v.is_null() {
            return None;
        }
        let result = match (self.domain.as_str(), role) {
            ("switch" | "binary_sensor" | "lock", _) | ("light" | "fan" | "humidifier", "on") => json!(boolean(a, &self.domain, &scalar(&v))?),
            ("light", "brightness") => json!((num(&v)? * 100. / brightness(a)).round().clamp(0., 100.)),
            ("light", "color_temp") => {
                let n = num(&v)?;
                if n <= 0. {
                    return None;
                }
                json!(if a["color_temp_kelvin"] == true { n } else { (1e6 / n).round() })
            }
            ("light", "color") => {
                return color(
                    if v["x"].is_number() {
                        "xy"
                    } else if v["h"].is_number() {
                        "hs"
                    } else {
                        &f.format
                    },
                    &v,
                );
            }
            ("cover", "status") => {
                let s = scalar(&v);
                let named = ["opening", "closing", "stopped", "open", "closed"].into_iter().find(|k| s == payload(a, &format!("state_{k}"), k));
                let (closed, _) = position(a);
                json!(named.or_else(|| Some(if num(&v)? == closed { "closed" } else { "open" }))?)
            }
            ("cover", _) => {
                if a["position_topic"].is_null() {
                    json!(if boolean(a, "cover", &scalar(&v))? { 100 } else { 0 })
                } else {
                    let (closed, range) = position(a);
                    if range == 0. {
                        return None;
                    }
                    json!(((num(&v)? - closed) * 100. / range).clamp(0., 100.))
                }
            }
            ("valve", _) => {
                // Either a word or a number, or both of them in one message.
                let both = if f.template.is_empty() && parsed.is_object() { parsed } else { &v };
                let one = |k: &str| if both.is_object() { &both[k] } else { &v };
                let open = if a["reports_position"] == true {
                    let (closed, range) = position(a);
                    Some((num(one("position"))? - closed) * 100. / range).filter(|v| v.is_finite())?.clamp(0., 100.)
                } else {
                    let word = scalar(one("state"));
                    let at = ["closed", "open", "opening", "closing"].into_iter().position(|k| word == payload(a, &format!("state_{k}"), k))?;
                    if at > 0 { 100. } else { 0. }
                };
                if role == "on" { json!(open > 0.) } else { json!(open) }
            }
            ("fan", "speed") => {
                let (min, steps) = speeds(a);
                json!(((num(&v)? - min + 1.) * 100. / steps).round().clamp(0., 100.))
            }
            // “None” is how a device takes a mode back.
            ("fan" | "humidifier", "mode") if v == "None" => return None,
            (_, "mode" | "fan_mode" | "swing_mode") | ("select" | "vacuum", _) => json!(scalar(&v)),
            _ if num(&v).is_some() => json!(normalize(a, num(&v)?)),
            _ if v.is_object() || v.is_array() => json!(v.to_string()),
            _ => v,
        };
        (!result.is_null()).then_some(result)
    }

    pub fn encode(&self, f: &Field, value: &Value) -> Option<String> {
        let a = &self.a;
        let yes = value.as_bool() == Some(true);
        let role = f.role.as_str();
        let mut v = match (self.domain.as_str(), role) {
            ("light", "on") if a["on_command_type"] == "brightness" && (yes || a["command_topic"].is_null()) => {
                json!(if yes { brightness(a).round() as u32 } else { 0 })
            }
            ("switch", _) | ("light" | "fan" | "humidifier", "on") => {
                json!(if yes { payload(a, "payload_on", "ON") } else { payload(a, "payload_off", "OFF") })
            }
            ("lock", _) => json!(if yes { payload(a, "payload_lock", "LOCK") } else { payload(a, "payload_unlock", "UNLOCK") }),
            ("light", "brightness") => json!((num(value)? * brightness(a) / 100.).round() as u32),
            ("light", "color_temp") => {
                let n = num(value)?;
                if n <= 0. {
                    return None;
                }
                json!(if a["color_temp_kelvin"] == true { n } else { 1e6 / n }.round() as u32)
            }
            ("light", "color") => {
                let mode = if f.format == "json" {
                    ["rgb", "xy", "hs"]
                        .into_iter()
                        .find(|m| a[*m] == true || a["supported_color_modes"].as_array().is_some_and(|v| v.iter().any(|x| x == *m)))
                        .unwrap_or("rgb")
                } else {
                    &f.format
                };
                let c = color_command(mode, rgb(value)?);
                if f.format == "json" {
                    c
                } else {
                    let keys: &[&str] = match mode {
                        "hs" => &["h", "s"],
                        "xy" => &["x", "y"],
                        _ => &["r", "g", "b"],
                    };
                    json!(keys.iter().map(|k| scalar(&c[*k])).collect::<Vec<_>>().join(","))
                }
            }
            ("cover", "action") => json!(match value.as_str()? {
                "open" => payload(a, "payload_open", "OPEN"),
                "close" => payload(a, "payload_close", "CLOSE"),
                _ => payload(a, "payload_stop", "STOP"),
            }),
            ("cover", _) => {
                let n = num(value)?;
                if a["set_position_topic"].is_null() {
                    json!(if n == 0. {
                        payload(a, "payload_close", "CLOSE")
                    } else if n == 100. {
                        payload(a, "payload_open", "OPEN")
                    } else {
                        return None;
                    })
                } else {
                    let (closed, range) = position(a);
                    json!((closed + n * range / 100.).round() as i64)
                }
            }
            ("valve", _) if a["reports_position"] == true => {
                let (closed, range) = position(a);
                let share = if role == "on" { yes as u8 as f64 } else { num(value)? / 100. };
                json!((closed + share * range).round() as i64)
            }
            ("valve", _) => json!(if yes { payload(a, "payload_open", "OPEN") } else { payload(a, "payload_close", "CLOSE") }),
            ("fan", "speed") => {
                let (min, steps) = speeds(a);
                json!((num(value)? * steps / 100. + min - 1.).ceil())
            }
            ("button", _) => json!(payload(a, "payload_press", "PRESS")),
            ("vacuum", "action") => {
                let (key, usual) = match value.as_str()? {
                    "dock" => ("payload_return_to_base", "return_to_base"),
                    "locate" => ("payload_locate", "locate"),
                    "pause" => ("payload_pause", "pause"),
                    "stop" => ("payload_stop", "stop"),
                    _ => ("payload_start", "start"),
                };
                json!(payload(a, key, usual))
            }
            (_, "mode" | "fan_mode" | "swing_mode") | ("select", _) => value.clone(),
            _ => json!(wire(a, num(value)?)),
        };
        if v.is_null() {
            return None;
        }
        if f.format == "json" {
            if role == "on" {
                return Some(json!({"state":v}).to_string());
            }
            return Some(json!({"state":payload(a,"payload_on","ON"),(role):v}).to_string());
        }
        let raw = v.as_f64().filter(|_| v.is_number()).map(|n| n.to_string()).unwrap_or_else(|| scalar(&v));
        if !f.command_template.is_empty() {
            let t = f.command_template.replace("{{ position }}", "{{ value }}");
            if let Some(t) = Template::parse(&t) {
                v = t.eval(&raw, &v)?;
                return Some(scalar(&v));
            }
            let (before, after) = t.split_once("{{ value }}")?;
            if !v.is_number() || before.contains("{{") || after.contains("{{") {
                return None;
            }
            return Some(format!("{before}{raw}{after}"));
        }
        Some(raw)
    }
}
