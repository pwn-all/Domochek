//! Yandex Smart Home, the owner's side: https://yandex.ru/dev/dialogs/smart-home/doc/en/concepts/platform-protocol
//! Brings along whatever is linked to Alice, whoever made it. One call answers for the whole home; nothing is pushed.
//! That `modes` is a list of `{"value": …}` is from https://github.com/AlexxIT/YandexStation: Yandex's own page about modes
//! could not be read.
use super::*;
use crate::adapters::mqtt::entities::{add, color, color_command, num, rgb, tap};

pub struct Yandex {
    pub api: String,
    pub oauth: String,
}
impl Default for Yandex {
    fn default() -> Self {
        Self { api: "https://api.iot.yandex.net/v1.0".into(), oauth: "https://oauth.yandex.com".into() }
    }
}

/// `devices.types.thermostat.ac` and the like, the longer names first.
const KINDS: &[(&str, &str)] = &[
    ("thermostat.ac", "ac"),
    ("thermostat", "thermostat"),
    ("light", "light"),
    ("socket", "plug"),
    ("switch", "switch"),
    ("openable.valve", "valve"),
    ("openable.curtain", "cover"),
    // Doors, gates and windows have no type of their own.
    ("openable", "gate"),
    ("ventilation", "freshener"),
    ("humidifier", "freshener"),
    ("purifier", "freshener"),
    ("vacuum_cleaner", "vacuum"),
    ("washing_machine", "washer"),
    ("dishwasher", "dishwasher"),
    ("cooking.coffee_maker", "coffee_machine"),
    ("cooking", "appliance"),
    ("iron", "appliance"),
    ("media_device.tv", "tv"),
    ("media_device", "media"),
    ("camera", "camera"),
    ("pet_feeder", "feeder"),
    ("pet_drinking_fountain", "appliance"),
    ("sensor.climate", "climate_sensor"),
    ("sensor.illumination", "climate_sensor"),
    ("sensor.gas", "gas_leak"),
    ("sensor.motion", "motion"),
    ("sensor.open", "contact"),
    ("sensor.smoke", "smoke"),
    ("sensor.water_leak", "leak"),
    ("smart_meter.electricity", "meter"),
    ("smart_meter.gas", "gas_meter"),
    ("smart_meter.cold_water", "water_meter"),
    ("smart_meter.hot_water", "water_meter"),
];
fn kind(of: &str) -> &'static str {
    let of = of.trim_start_matches("devices.types.");
    KINDS.iter().find(|(name, _)| of == *name || of.strip_prefix(name).is_some_and(|rest| rest.starts_with('.'))).map_or("other", |(_, kind)| kind)
}

/// Yandex's numbers in the hub's units.
fn metric(unit: &str, v: f64) -> f64 {
    let v = match unit {
        "unit.temperature.kelvin" => v - 273.15,
        "unit.pressure.atm" => v * 1013.25,
        "unit.pressure.pascal" => v / 100.,
        "unit.pressure.bar" => v * 1000.,
        "unit.pressure.mmhg" => v * 1.333_224,
        // As it is: a meter counts litres in thousandths.
        _ => return v,
    };
    (v * 100.).round() / 100.
}

/// A measured number: its id, its unit and, where the id says too little, its name.
fn measured(instance: &str) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match instance {
        "amperage" => ("current", "A", ""),
        "voltage" => ("voltage", "V", ""),
        "power" => ("power", "W", ""),
        "battery_level" => ("battery", "%", ""),
        "food_level" => ("food", "%", ""),
        "water_level" => ("water_level", "%", ""),
        "humidity" => ("humidity", "%", ""),
        "temperature" => ("temperature", "°C", ""),
        "pressure" => ("pressure", "hPa", ""),
        "co2_level" => ("co2", "ppm", ""),
        "illumination" => ("illuminance", "lx", ""),
        "pm1_density" => ("pm1", "µg/m³", "PM1"),
        "pm2.5_density" => ("pm25", "µg/m³", ""),
        "pm10_density" => ("pm10", "µg/m³", "PM10"),
        "tvoc" => ("voc", "µg/m³", ""),
        "electricity_meter" => ("energy", "kWh", ""),
        "gas_meter" => ("gas", "m³", ""),
        "water_meter" => ("water", "m³", ""),
        "heat_meter" => ("heat", "Gcal", "Heat"),
        _ => return None,
    })
}

/// Something that happened: its id, the words that mean yes, and its name.
fn happened(instance: &str) -> Option<(&'static str, &'static [&'static str], &'static str)> {
    Some(match instance {
        "open" => ("contact", &["opened"], ""),
        "motion" => ("motion", &["detected"], ""),
        "smoke" => ("smoke", &["detected", "high"], ""),
        "gas" => ("gas_leak", &["detected", "high"], ""),
        "water_leak" => ("leak", &["leak"], ""),
        "battery_level" => ("battery_low", &["low"], "Battery is low"),
        "water_level" => ("water_empty", &["empty"], "Water tank is empty"),
        "food_level" => ("food_empty", &["empty"], "Food has run out"),
        _ => return None,
    })
}

fn thing(d: &Value) -> Option<Thing> {
    let of = d["type"].as_str().unwrap_or_default();
    let mut t = Thing::new(d["id"].as_str()?, d["name"].as_str().unwrap_or("Yandex"), kind(of));
    if t.kind == "valve" {
        t.kind = tap(&t.name).into()
    }
    // shortcut: this answer does not say what is offline, one request for each device would
    let mut does = Map::new();
    let mut put = |t: &mut Thing, cap: Capability, name: &str, how: Option<[&str; 3]>, value: Value| {
        let id = add(&mut t.caps, Capability { writable: how.is_some(), ..cap }, name);
        does.extend(how.map(|how| (id.clone(), json!(how))));
        t.reads(&id, value);
    };
    let (vacuum, cover) = (t.kind == "vacuum", ["cover", "gate"].contains(&t.kind.as_str()));
    let (mut on, mut paused) = (None, None);
    for c in d["capabilities"].as_array().into_iter().flatten().take(100) {
        let (p, state) = (&c["parameters"], &c["state"]);
        let of = c["type"].as_str().unwrap_or_default().trim_start_matches("devices.capabilities.");
        let instance = p["instance"].as_str().or(state["instance"].as_str()).unwrap_or_default();
        let now = |instance: &str| if state["instance"] == instance { state["value"].clone() } else { Value::Null };
        let unit = p["unit"].as_str().unwrap_or_default();
        match (of, instance) {
            ("on_off", _) if vacuum || cover => on = Some(now("on").as_bool()),
            ("on_off", _) => put(&mut t, Capability::bool("on"), "", Some([of, "on", ""]), json!(now("on").as_bool())),
            ("toggle", "pause") if vacuum => paused = Some(now("pause") == true),
            ("toggle", "oscillation") => {
                let word = now(instance).as_bool().map(|v| if v { "on" } else { "off" });
                put(&mut t, Capability::list("swing_mode", "enum", &["off", "on"]), "", Some([of, instance, ""]), json!(word));
            }
            ("toggle", _) => {
                let (id, name) = match instance {
                    "controls_locked" => ("child_lock", ""),
                    "mute" => ("mute", ""),
                    "ionization" => ("ionizer", "Ionizer"),
                    "keep_warm" => ("keep_warm", "Keep warm"),
                    "backlight" => ("light", "Light"),
                    "pause" => ("paused", "Paused"),
                    _ => continue,
                };
                let cap = Capability { setting: id == "child_lock", ..Capability::bool(id) };
                put(&mut t, cap, name, Some([of, instance, ""]), json!(now(instance).as_bool()));
            }
            // Without this, it only takes "a little more" and "a little less".
            ("range", _) if p["random_access"] != false => {
                let (id, of_ours) = match instance {
                    "brightness" => ("brightness", "%"),
                    "humidity" => ("target_humidity", "%"),
                    "open" => ("position", "%"),
                    "temperature" if t.kind == "appliance" => ("water_temperature", "°C"),
                    "temperature" => ("target_temperature", "°C"),
                    "volume" => ("volume", "%"),
                    _ => continue,
                };
                let end = |k: &str| num(&p["range"][k]).map(|v| metric(unit, v));
                let cap = Capability { min: end("min"), max: end("max"), step: num(&p["range"]["precision"]), ..Capability::number(id, of_ours) };
                put(&mut t, cap, "", Some([of, instance, unit]), json!(num(&now(instance)).map(|v| metric(unit, v))));
            }
            ("mode", _) => {
                let id = match instance {
                    "thermostat" | "heat" | "cleanup_mode" | "ventilation_mode" => "mode",
                    "fan_speed" | "work_speed" => "fan_mode",
                    "swing" => "swing_mode",
                    "program" | "dishwashing" | "coffee_mode" | "tea_mode" => "program",
                    "input_source" => "source",
                    _ => continue,
                };
                let mut words: Vec<&str> = p["modes"].as_array().into_iter().flatten().filter_map(|m| m["value"].as_str()).take(64).collect();
                let word = now(instance);
                let known = !words.is_empty();
                words.extend(word.as_str().filter(|_| !known));
                if !words.is_empty() {
                    put(&mut t, Capability::list(id, "enum", &words), "", known.then_some([of, instance, ""]), word.clone());
                }
            }
            ("color_setting", _) => {
                let shown = match state["instance"].as_str() {
                    Some("rgb") => state["value"].as_u64().filter(|v| *v <= 0xff_ffff).map(|v| format!("#{v:06x}")),
                    Some("hsv") => color("hs", &json!([state["value"]["h"], state["value"]["s"]])).and_then(|v| v.as_str().map(String::from)),
                    _ => None,
                };
                if let Some(model) = p["color_model"].as_str().filter(|m| matches!(*m, "rgb" | "hsv")) {
                    let cap = Capability { kind: "text".into(), ..Capability::number("color", "") };
                    put(&mut t, cap, "", Some([of, model, ""]), json!(shown));
                }
                if p["temperature_k"].is_object() {
                    let end = |k: &str, usual| num(&p["temperature_k"][k]).unwrap_or(usual);
                    let cap = Capability::number("color_temp", "K").range(end("min", 2000.), end("max", 9000.));
                    put(&mut t, cap, "", Some([of, "temperature_k", ""]), json!(num(&now("temperature_k"))));
                }
            }
            _ => {}
        }
    }
    for p in d["properties"].as_array().into_iter().flatten().take(100) {
        let (instance, value) = (p["parameters"]["instance"].as_str().unwrap_or_default(), &p["state"]["value"]);
        if p["type"] == "devices.properties.float" {
            let Some((id, unit, name)) = measured(instance) else { continue };
            let v = num(value).map(|v| metric(p["parameters"]["unit"].as_str().unwrap_or_default(), v));
            put(&mut t, Capability::number(id, unit), name, None, json!(v));
        } else if let Some((id, yes, name)) = happened(instance) {
            put(&mut t, Capability::bool(id), name, None, json!(value.as_str().map(|v| yes.contains(&v))));
        }
    }
    if let Some(on) = on {
        let (all, actions): (&[&str], &[&str]) = match (cover, paused) {
            (true, _) => (&["open", "closed"], &["open", "close"]),
            (_, Some(_)) => (&["idle", "cleaning", "paused"], &["start", "pause", "stop"]),
            _ => (&["idle", "cleaning"], &["start", "stop"]),
        };
        let word = on.map(|on| match (cover, on) {
            (true, _) => all[usize::from(!on)],
            _ if paused == Some(true) => "paused",
            _ => all[usize::from(on)],
        });
        t.can(Capability::list("status", "enum", all));
        t.reads("status", json!(word));
        t.can(Capability::list("action", "action", actions).writable());
        does.insert("action".into(), json!(true));
    }
    t.config.insert("does".into(), Value::Object(does));
    (!t.caps.is_empty()).then_some(t)
}

/// The `{type, state}` that makes a change.
fn request(d: &Device, cap: &str, value: &Value) -> Result<Value> {
    let done = |of: &str, instance: &str, value: Value| {
        Ok(json!({"type": format!("devices.capabilities.{of}"), "state": {"instance": instance, "value": value}}))
    };
    let how = &d.config["does"][cap];
    if cap == "action" {
        return match value.as_str() {
            Some("pause") => done("toggle", "pause", json!(true)),
            // Going on after a pause is not starting again.
            Some("start") if d.state.get("status").is_some_and(|s| s == "paused") => done("toggle", "pause", json!(false)),
            Some(word) => done("on_off", "on", json!(matches!(word, "open" | "start"))),
            None => bail!(GONE),
        };
    }
    let (of, instance) = (how[0].as_str().context(GONE)?, how[1].as_str().context(GONE)?);
    let number = value.as_f64();
    let v = match (of, instance) {
        ("range", _) if how[2] == "unit.temperature.kelvin" => json!(number.map(|v| v + 273.15)),
        ("toggle", "oscillation") => json!(value == "on"),
        ("color_setting", "temperature_k") => json!(number.map(|v| v.round() as i64)),
        ("color_setting", model) => {
            let [r, g, b] = rgb(value).context("Use a color such as #ff8000.")?;
            match model {
                "rgb" => json!(u32::from_be_bytes([0, r, g, b])),
                _ => {
                    let hs = color_command("hs", [r, g, b]);
                    let part = |k: &str| hs[k].as_f64().unwrap_or(0.).round() as i64;
                    // The third of them is the brightness, and that one stays.
                    let v = d.state.get("brightness").and_then(num).filter(|b| *b > 0.).map_or(100, |b| b.round().max(1.) as i64);
                    json!({"h": part("h"), "s": part("s"), "v": v})
                }
            }
        }
        _ => value.clone(),
    };
    done(of, instance, v)
}

/// A refusal of one device arrives inside of an answer that says "ok".
fn check(answer: &Value) -> Result<()> {
    let result = &answer["devices"][0]["capabilities"][0]["state"]["action_result"];
    if result["status"] == "ERROR" {
        let why = ["error_message", "error_code"].iter().find_map(|k| result[k].as_str().filter(|w| !w.is_empty())).unwrap_or("no reason given");
        bail!("The device refused ({}).", why.chars().take(200).collect::<String>());
    }
    Ok(())
}

#[async_trait]
impl Maker for Yandex {
    fn about(&self) -> About {
        let needs = vec![ask("client", "Client ID"), secret("secret", "Client Secret")];
        About { id: "yandex", name: "Yandex Smart Home", cloud: true, kind: "other", needs, mdns: None }
    }
    async fn connect(&self, _: &Client, link: &Link) -> Result<Step> {
        let query = [("response_type", "code"), ("client_id", link.get("client")), ("state", &link.id)];
        let url = reqwest::Url::parse_with_params(&format!("{}/authorize", self.oauth), query)?.to_string();
        Ok(Step::Agree { url, code: None, keys: Map::new() })
    }
    async fn finish(&self, http: &Client, link: &Link, code: &str) -> Result<Option<Map<String, Value>>> {
        if code.is_empty() {
            return Ok(None);
        }
        let form = [("grant_type", "authorization_code"), ("code", code), ("client_id", link.get("client")), ("client_secret", link.get("secret"))];
        granted(http.post(format!("{}/token", self.oauth)).form(&form)).await
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        let form = [
            ("grant_type", "refresh_token"),
            ("refresh_token", link.get("refresh")),
            ("client_id", link.get("client")),
            ("client_secret", link.get("secret")),
        ];
        renewed(http.post(format!("{}/token", self.oauth)).form(&form)).await
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = json(http.get(format!("{}/user/info", self.api)).bearer_auth(link.get("access"))).await?;
        Ok(all["devices"].as_array().into_iter().flatten().take(1000).filter_map(thing).collect())
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let body = json!({"devices": [{"id": d.key, "actions": [request(d, cap, value)?]}]});
        check(&json(http.post(format!("{}/devices/actions", self.api)).bearer_auth(link.get("access")).json(&body)).await?)
    }
    /// No limit is published.
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(30)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(t: &Thing) -> Value {
        Value::Object(t.state.clone())
    }
    fn device(t: &Thing) -> Device {
        let d = json!({"id": "d", "name": "", "kind": t.kind, "adapter": "yandex", "key": t.key, "config": t.config, "capabilities": t.caps, "state": t.state});
        serde_json::from_value(d).unwrap()
    }
    fn cap(of: &str, parameters: Value, instance: &str, value: Value) -> Value {
        json!({"type": format!("devices.capabilities.{of}"), "retrievable": true, "parameters": parameters, "state": {"instance": instance, "value": value}})
    }

    #[test]
    fn readings() {
        // The lamp of the documentation.
        let t = thing(&json!({
            "id": "lamp-id-1", "name": "Лампочка 1", "type": "devices.types.light", "capabilities": [
                cap("on_off", json!({"split": false}), "on", json!(false)),
                cap("range", json!({"instance": "brightness", "unit": "unit.percent", "random_access": true, "range": {"min": 1, "max": 100, "precision": 1}}), "brightness", json!(100)),
                cap("color_setting", json!({"color_model": "rgb", "temperature_k": {"min": 1700, "max": 6500}}), "temperature_k", json!(3400))
            ], "properties": []
        }));
        let t = t.unwrap();
        assert_eq!((t.kind.as_str(), state(&t)), ("light", json!({"on": false, "brightness": 100.0, "color_temp": 3400.0})));
        assert!(t.caps.iter().any(|c| c.id == "color" && c.writable));

        let float = |instance: &str, unit: &str, v: f64| json!({"type": "devices.properties.float", "parameters": {"instance": instance, "unit": unit}, "state": {"instance": instance, "value": v}});
        let event = |instance: &str, v: &str| json!({"type": "devices.properties.event", "parameters": {"instance": instance}, "state": {"instance": instance, "value": v}});
        let t = thing(&json!({"id": "s", "name": "Кухня", "type": "devices.types.sensor.climate", "properties": [
            float("temperature", "unit.temperature.kelvin", 295.15), float("pressure", "unit.pressure.mmhg", 750.0), float("humidity", "unit.percent", 41.0),
            event("open", "opened"), event("water_leak", "dry"), event("battery_level", "low"), event("button", "click"), json!({"type": 5})
        ]}));
        let all = json!({"temperature": 22.0, "pressure": 999.92, "humidity": 41.0, "contact": true, "leak": false, "battery_low": true});
        assert_eq!(state(&t.unwrap()), all);
        // Nobody knows any more whether they are closed.
        let gate = thing(&json!({"id": "g", "name": "Ворота", "type": "devices.types.openable", "capabilities": [
            cap("on_off", json!({"split": false}), "on", Value::Null),
            cap("range", json!({"instance": "open", "unit": "unit.percent", "random_access": true}), "open", Value::Null)
        ], "properties": [{"type": "devices.properties.event", "parameters": {"instance": "open"}, "state": null}]}));
        let gate = gate.unwrap();
        assert_eq!((state(&gate), gate.lacks), (json!({"status": null, "position": null}), vec!["contact".to_string()]));
        for (name, kind) in [("Кран", "valve"), ("Полив", "sprinkler"), ("Кран газа", "switch")] {
            let tap = json!({"id": "v", "name": name, "type": "devices.types.openable.valve", "capabilities": [cap("on_off", json!({"split": false}), "on", json!(true))]});
            let t = thing(&tap).unwrap();
            assert_eq!((t.kind.as_str(), state(&t)), (kind, json!({"on": true})));
        }
        assert!(thing(&json!({"id": "x", "type": "devices.types.sensor.button", "properties": [event("button", "click")]})).is_none());
        assert_eq!(
            (kind("devices.types.thermostat.ac"), kind("devices.types.light.strip"), kind("devices.types.lightning")),
            ("ac", "light", "other")
        );
    }

    #[test]
    fn commands() {
        let modes = json!({"instance": "thermostat", "modes": [{"value": "auto"}, {"value": "cool"}]});
        let kelvin = json!({"instance": "temperature", "unit": "unit.temperature.kelvin", "range": {"min": 289.15, "max": 303.15, "precision": 1}});
        let t = thing(&json!({"id": "ac", "name": "", "type": "devices.types.thermostat.ac", "capabilities": [
            cap("mode", modes, "thermostat", json!("cool")), cap("range", kelvin, "temperature", json!(295.15)),
            cap("toggle", json!({"instance": "controls_locked"}), "controls_locked", json!(false)),
            cap("color_setting", json!({"color_model": "hsv"}), "hsv", json!({"h": 0, "s": 100, "v": 50}))
        ]}));
        let t = t.unwrap();
        assert_eq!(state(&t), json!({"mode": "cool", "target_temperature": 22.0, "child_lock": false, "color": "#ff0000"}));
        let d = device(&t);
        let is = |cap: &str, value: Value, of: &str, instance: &str, sent: Value| {
            let all = json!({"type": format!("devices.capabilities.{of}"), "state": {"instance": instance, "value": sent}});
            assert_eq!(request(&d, cap, &value).unwrap(), all);
        };
        is("mode", json!("auto"), "mode", "thermostat", json!("auto"));
        is("target_temperature", json!(20), "range", "temperature", json!(293.15));
        is("child_lock", json!(true), "toggle", "controls_locked", json!(true));
        is("color", json!("#0000ff"), "color_setting", "hsv", json!({"h": 240, "s": 100, "v": 100}));
        let mut dim = d.clone();
        dim.state.insert("brightness".into(), json!(20.0));
        assert_eq!(request(&dim, "color", &json!("#0000ff")).unwrap()["state"]["value"], json!({"h": 240, "s": 100, "v": 20}));
        assert!(request(&d, "volume", &json!(1)).is_err());

        let robot = |paused: bool| {
            let pause = cap("toggle", json!({"instance": "pause"}), "pause", json!(paused));
            let d = json!({"id": "r", "type": "devices.types.vacuum_cleaner", "capabilities": [cap("on_off", json!({}), "on", json!(true)), pause]});
            device(&thing(&d).unwrap())
        };
        assert_eq!((&robot(true).state["status"], &robot(false).state["status"]), (&json!("paused"), &json!("cleaning")));
        assert_eq!(request(&robot(true), "action", &json!("start")).unwrap()["state"], json!({"instance": "pause", "value": false}));
        assert_eq!(request(&robot(false), "action", &json!("stop")).unwrap()["state"], json!({"instance": "on", "value": false}));

        let answer = |result: Value| json!({"status": "ok", "devices": [{"id": "x", "capabilities": [{"state": {"instance": "on", "action_result": result}}]}]});
        assert!(check(&answer(json!({"status": "DONE"}))).is_ok());
        let refused = check(&answer(json!({"status": "ERROR", "error_code": "SOME_CODE", "error_message": "Лампа занята"})));
        assert_eq!(refused.unwrap_err().to_string(), "The device refused (Лампа занята).");
    }

    /// `{instance, unit, value, id, value here}`
    #[test]
    fn every_property_in_the_hubs_units() {
        let one = |of: &str, instance: &str, unit: &str, v: Value| {
            let p = json!({"type": format!("devices.properties.{of}"), "parameters": {"instance": instance, "unit": unit}, "state": {"instance": instance, "value": v}});
            thing(&json!({"id": "s", "type": "devices.types.sensor", "properties": [p]})).map(|t| state(&t))
        };
        for (instance, unit, v, id, ours) in [
            ("amperage", "unit.ampere", 0.5, "current", 0.5),
            ("voltage", "unit.volt", 230., "voltage", 230.),
            ("power", "unit.watt", 60., "power", 60.),
            ("battery_level", "unit.percent", 50., "battery", 50.),
            ("food_level", "unit.percent", 40., "food", 40.),
            ("water_level", "unit.percent", 30., "water_level", 30.),
            ("pressure", "unit.pressure.atm", 1., "pressure", 1013.25),
            ("pressure", "unit.pressure.pascal", 100_000., "pressure", 1000.),
            ("pressure", "unit.pressure.bar", 1.01, "pressure", 1010.),
            ("temperature", "unit.temperature.celsius", 21.5, "temperature", 21.5),
            ("co2_level", "unit.ppm", 700., "co2", 700.),
            ("illumination", "unit.illumination.lux", 300., "illuminance", 300.),
            ("pm1_density", "unit.density.mcg_m3", 3., "pm1", 3.),
            ("pm2.5_density", "unit.density.mcg_m3", 5., "pm25", 5.),
            ("pm10_density", "unit.density.mcg_m3", 9., "pm10", 9.),
            ("tvoc", "unit.density.mcg_m3", 90., "voc", 90.),
            ("electricity_meter", "unit.kilowatt_hour", 1200.5, "energy", 1200.5),
            ("gas_meter", "unit.cubic_meter", 7., "gas", 7.),
            ("water_meter", "unit.cubic_meter", 8.254, "water", 8.254),
            ("heat_meter", "unit.gigacalorie", 2.5, "heat", 2.5),
        ] {
            assert_eq!(one("float", instance, unit, json!(v)), Some(json!({id: ours})), "{instance} {unit}");
        }
        for (instance, v, id, ours) in [
            ("motion", "detected", "motion", true),
            ("motion", "not_detected", "motion", false),
            ("smoke", "high", "smoke", true),
            ("gas", "detected", "gas_leak", true),
            ("water_level", "empty", "water_empty", true),
            ("food_level", "normal", "food_empty", false),
        ] {
            assert_eq!(one("event", instance, "", json!(v)), Some(json!({id: ours})), "{instance} {v}");
        }
        assert_eq!((one("float", "magic", "", json!(1)), one("float", "power", "", Value::Null)), (None, Some(json!({}))));
    }

    #[test]
    fn every_capability_and_its_order() {
        let range = |instance: &str| json!({"instance": instance, "unit": "unit.percent", "range": {"min": 0, "max": 100, "precision": 1}});
        let modes = |instance: &str| json!({"instance": instance, "modes": [{"value": "low"}, {"value": "high"}]});
        let named = |instance: &str| json!({"instance": instance});
        for (of, p, instance, v, id, ours, to, sent) in [
            ("toggle", named("oscillation"), "oscillation", json!(true), "swing_mode", json!("on"), json!("off"), json!(false)),
            ("toggle", named("mute"), "mute", json!(false), "mute", json!(false), json!(true), json!(true)),
            ("toggle", named("ionization"), "ionization", json!(true), "ionizer", json!(true), json!(false), json!(false)),
            ("toggle", named("keep_warm"), "keep_warm", json!(true), "keep_warm", json!(true), json!(false), json!(false)),
            ("toggle", named("backlight"), "backlight", json!(true), "light", json!(true), json!(false), json!(false)),
            ("toggle", named("pause"), "pause", json!(true), "paused", json!(true), json!(false), json!(false)),
            ("range", range("humidity"), "humidity", json!(45), "target_humidity", json!(45.0), json!(50), json!(50)),
            ("range", range("open"), "open", json!(30), "position", json!(30.0), json!(70), json!(70)),
            ("range", range("volume"), "volume", json!(9), "volume", json!(9.0), json!(12), json!(12)),
            ("mode", modes("fan_speed"), "fan_speed", json!("low"), "fan_mode", json!("low"), json!("high"), json!("high")),
            ("mode", modes("swing"), "swing", json!("low"), "swing_mode", json!("low"), json!("high"), json!("high")),
            ("mode", modes("coffee_mode"), "coffee_mode", json!("low"), "program", json!("low"), json!("high"), json!("high")),
            ("mode", modes("input_source"), "input_source", json!("low"), "source", json!("low"), json!("high"), json!("high")),
            ("color_setting", json!({"color_model": "rgb"}), "rgb", json!(0xff8000), "color", json!("#ff8000"), json!("#0000ff"), json!(255)),
            (
                "color_setting",
                json!({"temperature_k": {"min": 2700, "max": 6500}}),
                "temperature_k",
                json!(3000),
                "color_temp",
                json!(3000.0),
                json!(4000.4),
                json!(4000),
            ),
        ] {
            let t = thing(&json!({"id": "x", "type": "devices.types.other", "capabilities": [cap(of, p, instance, v)]})).unwrap();
            assert_eq!(state(&t), json!({id: ours}), "{instance}");
            let sent = json!({"type": format!("devices.capabilities.{of}"), "state": {"instance": instance, "value": sent}});
            assert_eq!(request(&device(&t), id, &to).unwrap(), sent);
        }
        // What nobody here knows, what only takes "a little more", and a mode without words of its own.
        let odd = [
            cap("toggle", named("self_destruct"), "self_destruct", json!(true)),
            cap("range", named("channel"), "channel", json!(7)),
            cap("mode", named("dance"), "dance", json!("a")),
            cap("range", json!({"instance": "volume", "random_access": false}), "volume", json!(1)),
            cap("quasar", json!({}), "tts", json!(1)),
            cap("mode", named("program"), "", Value::Null),
        ];
        assert!(thing(&json!({"id": "x", "capabilities": odd})).is_none());

        let gate = |on: bool| {
            device(
                &thing(&json!({"id": "g", "type": "devices.types.openable", "capabilities": [cap("on_off", json!({}), "on", json!(on))]})).unwrap(),
            )
        };
        assert_eq!((gate(true).kind.as_str(), &gate(true).state["status"], &gate(false).state["status"]), ("gate", &json!("open"), &json!("closed")));
        assert_eq!(request(&gate(false), "action", &json!("open")).unwrap()["state"], json!({"instance": "on", "value": true}));
        let robot = device(
            &thing(&json!({"id": "r", "type": "devices.types.vacuum_cleaner", "capabilities": [cap("on_off", json!({}), "on", json!(false))]}))
                .unwrap(),
        );
        assert_eq!(
            (&robot.state["status"], request(&robot, "action", &json!("pause")).unwrap()["state"].clone()),
            (&json!("idle"), json!({"instance": "pause", "value": true}))
        );
        assert!(request(&robot, "action", &json!(1)).is_err());
    }

    #[tokio::test]
    async fn from_the_return_address_to_a_command() {
        use crate::adapters::makers::{
            lifx::tests::link,
            tests::{maker, since},
        };
        let (at, asked) = maker(|h, q| match q {
            q if q.starts_with("POST /token") => json!({"access_token": "a", "refresh_token": "r", "expires_in": 3600}),
            _ if h["authorization"] != "Bearer a" => json!(401),
            "GET /user/info" => json!({"status": "ok", "devices": [{"id": "l1", "name": "Lamp", "type": "devices.types.light", "capabilities": [cap("on_off", json!({}), "on", json!(true))]}, {}]}),
            q if q.contains("true") => json!({"devices": [{"capabilities": [{"state": {"action_result": {"status": "ERROR", "error_code": "DEVICE_UNREACHABLE"}}}]}]}),
            _ => json!({"status": "ok"}),
        })
        .await;
        let (alice, http) = (Yandex { api: at.clone(), oauth: at.clone() }, Client::new());
        let mut link = link("", &[("client", "me"), ("secret", "s")]);
        link.id = "l1".into();
        let Step::Agree { url, code: None, .. } = alice.connect(&http, &link).await.unwrap() else { panic!() };
        assert_eq!(url, format!("{at}/authorize?response_type=code&client_id=me&state=l1"));
        assert!(alice.finish(&http, &link, "").await.unwrap().is_none(), "the owner has not agreed yet");
        link.keys.extend(alice.finish(&http, &link, "c0de").await.unwrap().unwrap());
        alice.renew(&http, &link).await.unwrap();
        let lamp = device(&alice.list(&http, &link).await.unwrap().remove(0));
        alice.command(&http, &link, &lamp, "on", &json!(false)).await.unwrap();
        let on = alice.command(&http, &link, &lamp, "on", &json!(true)).await.unwrap_err();
        assert_eq!(on.to_string(), "The device refused (DEVICE_UNREACHABLE).");
        assert_eq!(since(&asked)[..4], [
            "POST /token grant_type=authorization_code&code=c0de&client_id=me&client_secret=s".to_string(),
            "POST /token grant_type=refresh_token&refresh_token=r&client_id=me&client_secret=s".into(),
            "GET /user/info".into(),
            r#"POST /devices/actions {"devices":[{"actions":[{"state":{"instance":"on","value":false},"type":"devices.capabilities.on_off"}],"id":"l1"}]}"#.into(),
        ]);
        link.keys.insert("access".into(), json!("old"));
        assert_eq!(alice.list(&http, &link).await.unwrap_err().to_string(), SIGN_IN);
    }
}
