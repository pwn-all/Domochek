use super::{
    Reading,
    entities::{self, *},
    template::Template,
};
use crate::{
    model::{Candidate, Capability},
    recorder::channel,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{sync::Once, time::Duration};

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Entity {
    pub source: String,
    pub domain: String,
    name: String,
    pub a: Value,
    pub fields: Vec<Field>,
    /// Under which key it was found in the messages of a sensor, if it has no description of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra: Option<String>,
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
    /// It is shown as text, also when that looks like a number, as the version “1.10” does.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    words: bool,
}

fn expand(v: &mut Value) {
    let Some(o) = v.as_object_mut() else { return };
    for (short, long) in [
        ("dev", "device"),
        ("ids", "identifiers"),
        ("mdl", "model"),
        ("cmps", "components"),
        ("o", "origin"),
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
        ("off_dly", "off_delay"),
        ("exp_aft", "expire_after"),
        ("ret", "retain"),
        ("clrm_stat_t", "color_mode_state_topic"),
        ("clrm_val_tpl", "color_mode_value_template"),
        ("stat_tpl", "state_template"),
        ("tit", "title"),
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
    !s.is_empty() && s.len() <= 512 && !s.contains(|c: char| ['#', '+'].contains(&c) || c.is_control())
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
    /// The value that "off" has here: a door that is locked.
    pub fn quiet(&self) -> bool {
        self.a["device_class"] == "lock"
    }
    /// How long what it has noticed lasts, if it never says that it is over.
    pub fn off_delay(&self) -> Option<Duration> {
        let seconds = num(&self.a["off_delay"]).filter(|_| self.domain == "binary_sensor")?;
        // Longer than a day is no moment, and without an end there is no time to count to.
        Duration::try_from_secs_f64(seconds).ok().filter(|d| *d <= Duration::from_secs(86_400))
    }
    /// How long a value counts, if the device says so: an inverter that sleeps does not go on making 380 W.
    pub fn expires(&self) -> Option<Duration> {
        let seconds = num(&self.a["expire_after"]).filter(|s| *s > 0. && ["sensor", "binary_sensor"].contains(&self.domain.as_str()))?;
        Duration::try_from_secs_f64(seconds).ok().filter(|d| *d <= Duration::from_secs(366 * 86_400))
    }
    pub fn attributes_topic(&self) -> &str {
        if self.domain == "sensor" { text(&self.a, "json_attributes_topic") } else { "" }
    }

    /// Whether a message on this topic may hold more than what was described.
    fn carries(&self, topic: &str) -> bool {
        self.domain == "sensor" && self.extra.is_none() && (self.attributes_topic() == topic || text(&self.a, "state_topic") == topic)
    }

    /// What takes the attributes out of a message on this topic.
    fn wrapping(&self, topic: &str) -> &str {
        if self.attributes_topic() == topic { text(&self.a, "json_attributes_template") } else { "" }
    }

    /// Whether `key` only says when it was: Z-Wave JS UI sends `{"time": …, "value": …}`.
    fn stamps(&self, topic: &str, key: &str) -> bool {
        key == "time" && self.extra.is_none() && self.tells(topic, "value")
    }

    /// Whether it reads what a message on this topic holds under `key`.
    pub fn tells(&self, topic: &str, key: &str) -> bool {
        // What was found by its key reads nothing else, whatever it is called here.
        if let Some(own) = &self.extra {
            return own == key && self.fields.iter().any(|f| f.state == topic);
        }
        self.fields.iter().any(|f| {
            f.state == topic
                && (Template::parse(&f.template).filter(|_| !f.template.is_empty()).map_or(f.role == key, |t| t.reads(key))
                    || (f.format == "json" && matches!(key, "state" | "color_mode")))
        })
    }

    /// The same for this very message: “Export energy” may stand there as “energy”.
    pub fn takes(&self, topic: &str, key: &str, said: &Value) -> bool {
        let sold = format!("{key}_export");
        let plainly = |f: &Field| f.state == topic && f.template.is_empty() && f.role == sold;
        self.tells(topic, key) || self.extra.is_none() && said.get(&sold).is_none() && self.fields.iter().any(plainly)
    }

    /// Where a lamp says whether it shines white or in a colour, if that is a topic of its own.
    pub fn mode_topic(&self) -> &str {
        if self.domain == "light" { text(&self.a, "color_mode_state_topic") } else { "" }
    }

    /// Whether `key` tells in which way this lamp shines.
    pub fn names_mode(&self, key: &str) -> bool {
        Template::parse(text(&self.a, "color_mode_value_template")).is_some_and(|t| t.reads(key))
    }

    /// The topics that only together tell how it is. What they say is kept under the first of them.
    pub fn parts(&self) -> impl Iterator<Item = &str> {
        self.a["parts"].as_array().into_iter().flatten().filter_map(Value::as_str)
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
            words: false,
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
                    words: false,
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
            words: c.kind == "text",
        }
    }

    /// What tells this entity from the others of its device, also when its settings change.
    pub(super) fn origin(&self) -> String {
        let own = self.a["unique_id"].as_str().unwrap_or(&self.name);
        // Two outlets may tell what they use under the same word, each on its own topic.
        let topic = if self.extra.is_some() { text(&self.a, "state_topic") } else { "" };
        format!("{} {own} {}{topic}", self.source, self.extra.as_deref().unwrap_or_default())
    }

    /// The field that reads what was found in the same message before the device has described it: together they would be counted
    /// twice. With it where it comes from, and whether it counts in the same measure.
    fn twin(&mut self, found: &Entity) -> Option<(String, bool, &mut Field)> {
        let was = found.fields.first().filter(|f| f.template.is_empty() && self.domain == found.domain)?;
        let measure = |a: &Value| conversion(text(a, "unit_of_measurement")).1;
        let (origin, same) = (self.origin(), measure(&self.a) == measure(&found.a));
        self.fields.iter_mut().filter(|f| f.state == was.state && channel(&f.id).0 == channel(&was.id).0).find_map(|f| {
            let (key, scaled) = if f.template.is_empty() { (f.role.as_str(), false) } else { Template::parse(&f.template)?.field()? };
            (found.extra.as_deref() == Some(key)).then(|| format!("{origin} {}", f.role)).map(|from| (from, same && !scaled, f))
        })
    }

    fn build(&mut self, caps: &mut Vec<Capability>, kept: &Kept) {
        self.fields.clear();
        let origin = self.origin();
        if self.domain == "sensor" && !supported(text(&self.a, "json_attributes_template")) {
            return;
        }
        let mut pending = vec![];
        for mut c in fields(&self.domain, &self.a, &self.name) {
            let route = self.route(&c);
            if route.state.is_empty() && (!c.writable || route.command.is_empty()) {
                continue;
            }
            let cmd = &route.command_template;
            if !supported(&route.template) || (wrapper(cmd).is_none() && !supported(cmd)) {
                return;
            }
            c.writable &= !route.command.is_empty();
            // “Restart” and “Identify” are diagnostic buttons, not what a device is for.
            c.setting = child_lock(&self.domain, &self.name, &self.a)
                || c.writable && (self.a["entity_category"] == "config" || self.domain == "button" && self.a["entity_category"] == "diagnostic");
            if c.id == "position" && self.domain == "cover" && self.a["set_position_topic"].is_null() {
                c.step = Some(100.)
            }
            pending.push((c, route))
        }
        let drive = entities::drive(&self.domain, &origin, caps, kept);
        for (mut c, mut route) in pending {
            c.id += &drive;
            entities::status_of_its_own(&self.domain, &self.a["entity_category"], &self.name, caps, &mut c);
            let from = entities::origin(&origin, &route.role, &self.domain, &self.a, kept);
            route.id = add_again(caps, c, &self.name, &from, kept);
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

/// The names of what a device can do right now.
pub(super) fn names(entities: &[Entity]) -> impl Iterator<Item = (String, String)> {
    entities.iter().flat_map(|e| e.fields.iter().map(|f| (format!("{} {}", e.origin(), f.role), f.id.clone())))
}

/// `kept` are the names from before; what is new is added to them.
pub(super) fn rebuild(c: &mut Candidate, entities: &mut Vec<Entity>, kept: &mut Kept) {
    c.capabilities.clear();
    entities.sort_by_key(|e| e.extra.is_some());
    let own = entities.partition_point(|e| e.extra.is_none());
    let (told, found) = entities.split_at_mut(own);
    for last in [false, true] {
        told.iter_mut().filter(|e| is_sensor(&e.domain) == last).for_each(|e| e.build(&mut c.capabilities, kept))
    }
    for e in found {
        // It is there for as long as the sensor whose message it came in, and goes when that is described in another way.
        let (topic, key) = (text(&e.a, "state_topic"), e.extra.as_deref().unwrap_or_default());
        let mut its = told.iter().filter(|t| t.source == e.source && !t.fields.is_empty());
        let sensor = its.clone().find(|t| t.carries(topic) && t.wrapping(topic) == text(&e.a, "value_template"));
        let (stays, described) = (sensor.is_some(), its.any(|t| t.tells(topic, key) || t.stamps(topic, key)));
        // Attributes on a topic of their own come when they like: only what the value itself came with ends with it.
        let ends = |s: &&Entity| s.fields.iter().any(|f| f.state == topic);
        let of = |k: &str| sensor.filter(|s| k != "expire_after" || ends(s)).map(|s| s.a[k].clone());
        for (k, v) in ["availability", "availability_mode", "expire_after"].map(|k| (k, of(k))) {
            let Some(a) = e.a.as_object_mut() else { continue };
            match v.filter(|v| !v.is_null()) {
                Some(v) => drop(a.insert(k.into(), v)),
                None => drop(a.remove(k)),
            }
        }
        let twin = told.iter_mut().find_map(|t| t.twin(e));
        let Some((from, same, field)) = twin else {
            if stays && !described {
                e.build(&mut c.capabilities, kept)
            } else {
                e.fields.clear()
            }
            continue;
        };
        // Its history goes on under its name, unless the other one has a name already or counts in another measure.
        let old = std::mem::take(&mut e.fields).remove(0).id;
        if same && !kept.contains_key(&from) && !c.capabilities.iter().any(|c| c.id == old) {
            c.capabilities.iter_mut().filter(|c| c.id == field.id).for_each(|c| c.id = old.clone());
            field.id = old;
        }
    }
    entities.retain(|e| !e.fields.is_empty());
    kept.extend(names(entities));
    // A publisher that calls its things anew every time must not fill the memory.
    if kept.len() > 1024 {
        kept.retain(|_, id| c.capabilities.iter().any(|c| c.id == *id));
    }
    let domains: Vec<_> = entities.iter().filter(|e| !child_lock(&e.domain, &e.name, &e.a)).map(|e| nature(&e.domain, &e.a)).collect();
    c.kind = kind(&c.capabilities, &format!("{} {}", c.name, c.model.as_deref().unwrap_or_default()), &domains);
    for e in entities.iter_mut() {
        let Some(unit) = e.a.get_mut("unit_of_measurement") else { continue };
        for cap in &mut c.capabilities {
            if !e.fields.iter().any(|f| f.id == cap.id) {
                continue;
            }
            if c.kind == "valve" {
                litres(cap, unit);
            }
            if channel(&cap.id).0 == "remaining" {
                minutes(cap, unit);
            }
        }
    }
    c.config = json!({"entities": entities, "names": kept});
}

// A shared sensor topic can carry readings that have no separate discovery message.
pub(super) fn extras(entities: &[Entity], topic: &str, raw: &str, parsed: &Value) -> Vec<Entity> {
    let Some(sensor) = entities.iter().find(|e| e.carries(topic)) else { return vec![] };
    let template = sensor.wrapping(topic);
    let extracted;
    let data = if !template.is_empty() {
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
        // It counts in another unit since. Up to 0.1.1 only the one it is read in was kept.
        let unit = value["unit"].as_str().filter(|s| s.len() <= 32);
        let was = |e: &Entity| ["said_unit", "unit_of_measurement"].iter().find_map(|k| e.a[*k].as_str()).map(String::from);
        let changed = |e: &Entity| e.extra.is_some() && unit.is_some_and(|now| was(e).as_deref() != Some(now));
        if entities.iter().any(|e| e.takes(topic, key, data) && !changed(e) || e.stamps(topic, key)) {
            continue;
        }
        let mut a = json!({"state_topic":topic});
        if let Some(from) = sensor.a["origin"]["name"].as_str() {
            a["origin"] = json!({"name":from})
        }
        let item = value.get("value").unwrap_or(value);
        // How far an update has come, or what a button has said, is nothing to read out.
        if item.is_object() || item.is_array() {
            continue;
        }
        if item.is_number() {
            a["state_class"] = json!("measurement")
        }
        if let Some(unit) = unit {
            // The first may be put in other words later.
            (a["unit_of_measurement"], a["said_unit"]) = (json!(unit), json!(unit))
        }
        if !template.is_empty() {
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
    if same(&s, &payload(av, "payload_available", "online")) {
        Some(true)
    } else if same(&s, &payload(av, "payload_not_available", "offline")) {
        Some(false)
    } else {
        None
    }
}

/// Home Assistant writes the `true` of a message as “True”.
fn same(s: &str, payload: &str) -> bool {
    s == payload || matches!(s, "true" | "false") && s.eq_ignore_ascii_case(payload)
}

fn boolean(a: &Value, domain: &str, s: &str) -> Option<bool> {
    let (on, off) = match domain {
        "lock" => (payload(a, "state_locked", "LOCKED"), payload(a, "state_unlocked", "UNLOCKED")),
        "cover" => (payload(a, "state_open", "open"), payload(a, "state_closed", "closed")),
        _ => (payload(a, "state_on", &payload(a, "payload_on", "ON")), payload(a, "state_off", &payload(a, "payload_off", "OFF"))),
    };
    if same(s, &on) {
        Some(true)
    } else if same(s, &off) {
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

/// What a message without a template says of this reading: “Export power” may stand there as “power”.
fn plain<'a>(role: &str, parsed: &'a Value) -> Option<&'a Value> {
    parsed.get(role).or_else(|| parsed.get(role.strip_suffix("_export")?))
}

/// What stands around the only gap of a template for commands.
fn wrapper(template: &str) -> Option<(&str, &str)> {
    let (before, rest) = template.split_once("{{")?;
    let (gap, after) = rest.split_once("}}")?;
    (["value", "position"].contains(&gap.trim()) && !after.contains("{{")).then_some((before, after))
}
/// A lamp shines in one of the two.
pub fn opposite(role: &str) -> Option<&'static str> {
    match role {
        "color" => Some("color_temp"),
        "color_temp" => Some("color"),
        _ => None,
    }
}
/// A lamp goes on telling the colour it had before it shone white, and the other way round.
fn outdated(role: &str, said: &Value) -> bool {
    let mode = &said["color_mode"];
    match role {
        // Without the mode the one that is told is the one that counts.
        "color" if mode.is_null() => said[role].is_null() && !said["color_temp"].is_null(),
        "color_temp" if mode.is_null() => said[role].is_null() && !said["color"].is_null(),
        "color" => ["color_temp", "white"].iter().any(|m| mode == m),
        "color_temp" => ["rgb", "rgbw", "rgbww", "hs", "xy"].iter().any(|m| mode == m),
        _ => false,
    }
}

impl Entity {
    /// The same for a lamp with a topic for each: what has spoken last counts, as in Home Assistant.
    pub fn outshone(&self, f: &Field, last: &std::collections::HashMap<String, Reading>) -> bool {
        if self.domain != "light" || f.format == "json" {
            return false;
        }
        if let Some(m) = last.get(self.mode_topic()) {
            let template = Some(text(&self.a, "color_mode_value_template")).filter(|t| !t.is_empty());
            let mode = template.map_or(Some(json!(m.raw)), |t| Template::parse(t)?.eval(&m.raw, &m.parsed)).unwrap_or_default();
            if mode.as_str().is_some_and(|m| !["", "None"].contains(&m)) {
                return outdated(&f.role, &json!({"color_mode": mode}));
            }
        }
        // What is never told, only ordered, is not out of date for its silence.
        let Some(other) = opposite(&f.role).filter(|_| !f.state.is_empty()) else { return false };
        // What it has not said since the hub is connected is older than anything it has.
        let newer = |m: &&Reading| last.get(&f.state).is_none_or(|own| m.at > own.at);
        let says = |o: &Field| last.get(&o.state).filter(newer).and_then(|m| self.read(o, &m.raw, &m.parsed)).is_some_and(|v| !v.is_null());
        self.fields.iter().any(|o| o.role == other && o.state != f.state && says(o))
    }

    pub fn read(&self, f: &Field, raw: &str, parsed: &Value) -> Option<Value> {
        let a = &self.a;
        let role = f.role.as_str();
        let v = if let Some(key) = &self.extra {
            let nested;
            let item = if f.template.is_empty() {
                parsed.get(key)?
            } else {
                nested = Template::parse(&f.template)?.eval(raw, parsed)?;
                nested.get(key)?
            };
            item.get("value").unwrap_or(item).clone()
        } else if self.domain == "vacuum" {
            parsed.get(if role == "status" { "state" } else { "fan_speed" })?.clone()
        } else if f.format == "json" && self.domain == "light" && outdated(role, parsed) {
            Value::Null
        } else if f.format == "json" {
            parsed.get(if role == "on" { "state" } else { role })?.clone()
        } else if let Some(said) = plain(role, parsed).filter(|_| self.domain == "sensor" && f.template.is_empty()) {
            said.get("value").unwrap_or(said).clone()
        } else if self.domain == "sensor" && f.template.is_empty() && parsed.is_object() {
            // A message about something else.
            return None;
        } else if f.template.is_empty() {
            json!(raw)
        } else {
            Template::parse(&f.template)?.eval(raw, parsed)?
        };
        // “None” or null is how a device takes back what it has said, as in Home Assistant. A text or a choice may be called so.
        if v.is_null() || (v == "None" || v == "null") && !f.words && self.domain != "select" {
            return Some(Value::Null);
        }
        let result = match (self.domain.as_str(), role) {
            // Jammed or on its way: nobody may believe that the door is still locked.
            ("lock", _) => return Some(boolean(a, "lock", &scalar(&v)).map_or(Value::Null, Value::from)),
            // A sensor in a door counts the other way round: “on” is unlocked.
            ("binary_sensor", _) if a["device_class"] == "lock" => return Some(boolean(a, "", &scalar(&v)).map_or(Value::Null, |open| json!(!open))),
            ("switch" | "binary_sensor", _) | ("light" | "fan" | "humidifier", "on") => json!(boolean(a, &self.domain, &scalar(&v))?),
            ("light", "brightness") => json!(dimmed(num(&v)? * 100. / brightness(a)).min(100.)),
            ("light", "color_temp") => {
                let n = num(&v)?;
                if n <= 0. {
                    return None;
                }
                json!(if a["color_temp_kelvin"] == true { n } else { (1e6 / n).round() })
            }
            ("light", "color") => {
                // The way that is named counts, if what it goes by is there.
                let named = parsed["color_mode"].as_str().filter(|m| f.format == "json" && ["rgb", "rgbw", "rgbww", "hs", "xy"].contains(m));
                let told = if v["x"].is_number() {
                    "xy"
                } else if v["h"].is_number() {
                    "hs"
                } else if f.format == "json" && v["w"].is_number() {
                    // It does not name its way, but tells of its white LEDs.
                    if v["c"].is_number() { "rgbww" } else { "rgbw" }
                } else {
                    &f.format
                };
                return named.and_then(|mode| color(mode, &v)).or_else(|| color(told, &v));
            }
            ("cover", "status") => {
                let s = scalar(&v);
                let named = ["opening", "closing", "stopped", "open", "closed"].into_iter().find(|k| s == payload(a, &format!("state_{k}"), k));
                let (closed, _) = position(a);
                json!(named.or_else(|| Some(if num(&v)? == closed { "closed" } else { "open" }))?)
            }
            ("cover", _) => {
                if a["position_topic"].is_null() {
                    let word = scalar(&v);
                    // On its way or stopped somewhere: it is not where it was any more.
                    if ["opening", "closing", "stopped"].into_iter().any(|k| word == payload(a, &format!("state_{k}"), k)) {
                        return Some(Value::Null);
                    }
                    json!(if boolean(a, "cover", &word)? { 100 } else { 0 })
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
                json!(dimmed(((num(&v)? - min + 1.) * 100. / steps).clamp(0., 100.)))
            }
            (_, "mode" | "fan_mode" | "swing_mode") | ("select" | "vacuum", _) => json!(scalar(&v)),
            // The unit of a thermostat is that of its temperatures.
            ("climate" | "humidifier", "humidity" | "target_humidity") if num(&v).is_some() => json!(num(&v)?),
            _ if v.is_object() || v.is_array() => json!(v.to_string()),
            _ if f.words => json!(scalar(&v)),
            _ if num(&v).is_some() => json!(normalize(a, num(&v)?)),
            // "nan", "unknown" or "unavailable": it does not measure now.
            ("sensor" | "number" | "climate" | "water_heater" | "humidifier", _) if v.as_str().is_some_and(|s| !s.trim().is_empty()) => {
                return Some(Value::Null);
            }
            _ => v,
        };
        (!result.is_null()).then_some(result)
    }

    /// Which field an order for `f` goes to, and what it is told.
    pub fn order<'a>(&'a self, f: &'a Field, value: &Value) -> (&'a Field, Value) {
        let role = |role: &str| self.fields.iter().find(|f| f.role == role);
        let other = match (self.domain.as_str(), f.role.as_str()) {
            // No speed and no light at all is “off”, as in Home Assistant: the slowest one may have any number.
            ("fan", "speed") | ("light", "brightness") if value.as_f64() == Some(0.) => {
                role("on").filter(|f| !f.command.is_empty()).map(|f| (f, json!(false)))
            }
            // A lamp that is switched on by its brightness has a topic and a template of its own for that.
            ("light", "on") if value == true && self.a["on_command_type"] == "brightness" => {
                role("brightness").filter(|f| !f.command.is_empty()).map(|f| (f, json!(100)))
            }
            _ => None,
        };
        other.unwrap_or_else(|| (f, value.clone()))
    }

    pub fn encode(&self, f: &Field, value: &Value) -> Option<String> {
        let a = &self.a;
        let yes = value.as_bool() == Some(true);
        let role = f.role.as_str();
        let mut v = match (self.domain.as_str(), role) {
            ("light", "on") if a["on_command_type"] == "brightness" && a["command_topic"].is_null() => {
                json!(if yes { brightness(a).round() as u32 } else { 0 })
            }
            ("switch", _) | ("light" | "fan" | "humidifier", "on") => {
                json!(if yes { payload(a, "payload_on", "ON") } else { payload(a, "payload_off", "OFF") })
            }
            ("lock", _) => json!(if yes { payload(a, "payload_lock", "LOCK") } else { payload(a, "payload_unlock", "UNLOCK") }),
            ("light", "brightness") => json!(dimmed(num(value)? * brightness(a) / 100.) as u32),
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
                let share = |step: f64| step * 100. / steps;
                let (percent, exact) = (num(value)?, num(value)? * steps / 100.);
                // What a step is shown as is that step again. What lies between two of them is the faster one, as in Home Assistant.
                let step = if share(exact.round()).round() == percent { exact.round() } else { exact.ceil() };
                json!(step + min - 1.)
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
            if let Some(t) = Template::parse(&f.command_template) {
                v = t.eval(&raw, &v)?;
                return Some(scalar(&v));
            }
            let (before, after) = wrapper(&f.command_template)?;
            // A word may fill a gap in a message in JSON, but not end it and go on with something else.
            if raw.contains(['"', '\\']) || raw.contains(char::is_control) {
                return None;
            }
            return Some(format!("{before}{raw}{after}"));
        }
        Some(raw)
    }
}
