//! Hubitat Elevation, Maker API: https://docs2.hubitat.com/en/apps/maker-api
//! What attributes and commands mean: https://docs2.hubitat.com/en/developer/driver/capability-list
use super::*;
use crate::adapters::{
    driven,
    mqtt::entities::{color, num, rgb, tap},
};

pub struct Hubitat;

fn url(link: &Link, path: &[&str]) -> Result<reqwest::Url> {
    ensure!(plain(link.get("app")), "Enter the number after /apps/api/ in the address that Maker API shows.");
    let mut url = reqwest::Url::parse(&link.url("http", &format!("/apps/api/{}", link.get("app")))?)?;
    url.path_segments_mut().ok().context(ADDRESS)?.extend(path);
    url.query_pairs_mut().append_pair("access_token", link.get("token"));
    Ok(url)
}

fn thing(link: &str, unit: &str, v: &Value) -> Option<Thing> {
    let id = v["id"].as_str().filter(|id| plain(id))?;
    let (is, has) = (&v["attributes"], |name: &str| v["capabilities"].as_array().is_some_and(|l| l.iter().any(|c| c == name)));
    let takes = |name: &str| v["commands"].as_array().is_some_and(|l| l.iter().any(|c| c["command"] == name));
    let word = |name: &str| is[name].as_str();
    let number = |name: &str| num(&is[name]);
    let either = |name: &str, yes: &str, no: &str| word(name).filter(|w| *w == yes || *w == no).map(|w| w == yes);
    let degrees = |name: &str| number(name).and_then(|n| celsius(&json!(n), unit));

    let name = [&v["label"], &v["name"]].into_iter().filter_map(Value::as_str).find(|n| !n.is_empty()).unwrap_or("Hubitat");
    let mut t = Thing::new(format!("{link}:{id}"), name, "other");
    t.model = v["type"].as_str().map(String::from);
    t.config.insert("id".into(), json!(id));
    let on = Capability::bool("on").writable();
    let percent = |id: &str| Capability::number(id, "%").writable().range(0., 100.);

    let shade = ["windowShade", "windowBlind", "door"].into_iter().find(|a| word(a).is_some());
    if takes("setThermostatMode") {
        t.kind = "thermostat".into();
        // Text with a list in it, or the list.
        let listed = is["supportedThermostatModes"].as_str().and_then(|s| serde_json::from_str(s).ok());
        let modes = listed.as_ref().unwrap_or(&is["supportedThermostatModes"]).as_array();
        let modes: Vec<&str> = modes.into_iter().flatten().filter_map(Value::as_str).filter(|m| *m != "emergency heat").take(12).collect();
        let modes = if modes.is_empty() { vec!["off", "heat", "cool", "auto"] } else { modes };
        let mode = word("thermostatMode").map(|m| if m == "emergency heat" { "heat" } else { m });
        t.says(Capability::list("mode", "enum", &modes).writable(), json!(mode));
        t.says(
            Capability::number("target_temperature", "°C").writable().range(5., 35.),
            json!(degrees(if mode == Some("cool") { "coolingSetpoint" } else { "heatingSetpoint" })),
        );
        t.says(Capability::list("fan_mode", "enum", &["auto", "circulate", "on"]).writable(), json!(word("thermostatFanMode")));
    } else if word("lock").is_some() {
        t.kind = "lock".into();
        t.can(Capability::bool("lock").writable());
        t.says(Capability::bool("lock").writable(), json!(word("lock").filter(|w| *w != "unknown").map(|w| w == "locked")));
    } else if let Some(shade) = shade {
        t.kind = if shade == "door" { "gate" } else { "cover" }.into();
        let [status, action] = driven(takes("stopPositionChange"));
        let word = word(shade).map(|w| if w == "partially open" { "open" } else { w });
        t.can(action);
        t.says(status.clone(), json!(word.filter(|w| status.options.iter().any(|o| o == w))));
        if takes("setPosition") {
            t.says(percent("position"), json!(number("position")));
        }
    } else if word("valve").is_some() {
        t.kind = tap(&t.name).into();
        t.config.insert("valve".into(), json!(true));
        t.says(on, json!(either("valve", "open", "closed")));
    } else if takes("setSpeed") {
        t.kind = "freshener".into();
        t.says(on, json!(either("switch", "on", "off")));
        let speeds = ["low", "medium-low", "medium", "medium-high", "high", "auto"];
        t.says(Capability::list("fan_mode", "enum", &speeds).writable(), json!(word("speed").filter(|s| speeds.contains(s))));
    } else if word("switch").is_some() && takes("on") {
        let lights = takes("setLevel") || has("Light") || has("Bulb");
        t.kind = if lights {
            "light"
        } else if has("Outlet") || has("PowerMeter") {
            "plug"
        } else {
            "switch"
        }
        .into();
        t.says(on, json!(either("switch", "on", "off")));
        if takes("setLevel") {
            t.says(percent("brightness"), json!(number("level")));
        }
        if takes("setColorTemperature") {
            t.says(Capability::number("color_temp", "K").writable().range(2000., 6500.), json!(number("colorTemperature")));
        }
        if takes("setColor") {
            let cap = Capability { kind: "text".into(), ..Capability::number("color", "").writable() };
            t.can(cap.clone());
            let hs = number("hue").zip(number("saturation")).filter(|_| word("colorMode") != Some("CT"));
            t.says(cap, json!(hs.and_then(|(h, s)| color("hs", &json!({"h": h * 3.6, "s": s})))));
        }
    } else if takes("setVolume") {
        t.kind = "media".into();
        t.says(percent("volume"), json!(number("volume")));
        t.says(Capability::bool("mute").writable(), json!(either("mute", "muted", "unmuted")));
    }

    let (gas, monoxide) = (either("naturalGas", "detected", "clear"), either("carbonMonoxide", "detected", "clear"));
    for (cap, value) in [
        ("contact", either("contact", "open", "closed")),
        ("motion", either("motion", "active", "inactive")),
        ("leak", either("water", "wet", "dry")),
        ("smoke", either("smoke", "detected", "clear")),
        ("gas_leak", gas.or(monoxide)),
        ("occupancy", either("presence", "present", "not present")),
    ] {
        if value.is_some() && t.kind == "other" {
            t.kind = if cap == "occupancy" { "motion" } else { cap }.into();
        }
        let name = (cap == "gas_leak" && gas.is_none()).then(|| "Carbon monoxide".into());
        t.says(Capability { name, ..Capability::bool(cap) }, json!(value));
    }
    t.says(Capability::number("temperature", "°C"), json!(degrees("temperature")));
    for (cap, unit, attribute) in [
        ("humidity", "%", "humidity"),
        ("illuminance", "lx", "illuminance"),
        ("co2", "ppm", "carbonDioxide"),
        ("noise", "dB", "soundPressureLevel"),
        ("power", "W", "power"),
        ("energy", "kWh", "energy"),
        ("voltage", "V", "voltage"),
        ("current", "A", "amperage"),
        ("battery", "%", "battery"),
    ] {
        t.says(Capability::number(cap, unit), json!(number(attribute)));
    }
    if t.kind == "other" {
        let kind = |ids: &[&str]| ids.iter().any(|i| t.state.contains_key(*i));
        t.kind = if kind(&["temperature", "humidity", "co2", "illuminance"]) {
            "climate_sensor"
        } else if kind(&["power", "energy"]) {
            "meter"
        } else {
            "other"
        }
        .into();
    }
    (!t.state.is_empty()).then_some(t)
}

/// The command and what goes with it.
fn order(d: &Device, unit: &str, cap: &str, value: &Value) -> Result<Vec<String>> {
    let (yes, word) = (value == true, value.as_str().unwrap_or_default());
    let number = value.as_f64().unwrap_or_default();
    let with = |command: &str, value: String| vec![command.to_string(), value];
    Ok(match cap {
        "on" if d.config["valve"] == true => vec![if yes { "open" } else { "close" }.into()],
        "on" => vec![if yes { "on" } else { "off" }.into()],
        "lock" => vec![if yes { "lock" } else { "unlock" }.into()],
        "mute" => vec![if yes { "mute" } else { "unmute" }.into()],
        "action" if word == "stop" => vec!["stopPositionChange".into()],
        "action" => vec![word.into()],
        "position" => with("setPosition", number.round().to_string()),
        "brightness" => with("setLevel", number.round().to_string()),
        "volume" => with("setVolume", number.round().to_string()),
        "color_temp" => with("setColorTemperature", number.round().to_string()),
        "color" => with("setColor", json!({"hex": hex::encode_upper(rgb(value).context(GONE)?)}).to_string()),
        "mode" => with("setThermostatMode", word.into()),
        "fan_mode" if d.kind == "thermostat" => with("setThermostatFanMode", word.into()),
        "fan_mode" => with("setSpeed", word.into()),
        "target_temperature" => {
            let command = if d.state.get("mode").is_some_and(|m| m == "cool") { "setCoolingSetpoint" } else { "setHeatingSetpoint" };
            with(command, if unit == "F" { fahrenheit(value).to_string() } else { number.to_string() })
        }
        _ => bail!(GONE),
    })
}

fn unit(link: &Link) -> &'static str {
    if link.get("unit").trim_start_matches('°').eq_ignore_ascii_case("c") { "C" } else { "F" }
}

#[async_trait]
impl Maker for Hubitat {
    fn about(&self) -> About {
        // Maker API sends temperatures without their unit.
        let unit = Need { value: Some("F".into()), ..ask("unit", "Temperature unit of the hub, C or F") };
        let needs = vec![host(), ask("app", "App number"), secret("token", "Access token"), unit];
        About { id: "hubitat", name: "Hubitat", cloud: false, kind: "other", needs, mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = json(http.get(url(link, &["devices", "all"])?)).await?;
        let all = all.as_array().context("The answer makes no sense. Is this the right address?")?;
        Ok(all.iter().take(500).filter_map(|v| thing(&link.id, unit(link), v)).collect())
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let order = order(d, unit(link), cap, value)?;
        let path: Vec<&str> = ["devices", d.config["id"].as_str().context(GONE)?].into_iter().chain(order.iter().map(String::as_str)).collect();
        bytes(http.get(url(link, &path)?)).await.map(drop)
    }
    /// shortcut: a change made elsewhere shows after ten seconds at most, take the hub's POST URL once the hub has a plain HTTP door for makers
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(10)
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::added, *};

    fn device(capabilities: &[&str], commands: &[&str], attributes: Value) -> Thing {
        let commands: Vec<Value> = commands.iter().map(|c| json!({"command": c})).collect();
        let v = json!({"id": "7", "name": "Generic", "label": "Hall", "type": "Generic Zigbee", "capabilities": capabilities, "commands": commands, "attributes": attributes});
        thing("home", "F", &v).unwrap()
    }
    fn says(t: &Thing) -> (&str, Value) {
        (&t.kind, Value::Object(t.state.clone()))
    }

    #[test]
    fn attributes_become_readings() {
        let lamp = device(
            &["Bulb"],
            &["on", "off", "setLevel", "setColor", "setColorTemperature"],
            json!({"switch": "on", "level": "40", "hue": 50, "saturation": 100, "colorMode": "RGB", "colorTemperature": 2700}),
        );
        assert_eq!(says(&lamp), ("light", json!({"on": true, "brightness": 40.0, "color": "#00ffff", "color_temp": 2700.0})));
        assert_eq!((lamp.key.as_str(), lamp.name.as_str()), ("home:7", "Hall"));
        let shade =
            device(&["WindowShade"], &["open", "close", "setPosition"], json!({"windowShade": "partially open", "position": 35, "battery": 90}));
        assert_eq!(says(&shade), ("cover", json!({"status": "open", "position": 35.0, "battery": 90.0})));
        let sensor = device(&["ContactSensor"], &[], json!({"contact": "open", "temperature": 68, "humidity": null, "smoke": "odd"}));
        assert_eq!(says(&sensor), ("contact", json!({"contact": true, "temperature": 20.0})));
        assert_eq!(says(&device(&[], &["lock"], json!({"lock": "unlocked with timeout"}))), ("lock", json!({"lock": false})));
        assert_eq!(says(&device(&["Valve"], &["open", "close"], json!({"valve": "open"}))), ("valve", json!({"on": true})));
        for (name, kind) in [("Garden", "sprinkler"), ("Gas shutoff", "switch"), ("Water main", "valve")] {
            assert_eq!(thing("home", "F", &json!({"id": "7", "label": name, "attributes": {"valve": "closed"}})).unwrap().kind, kind);
        }
        assert!(thing("home", "F", &json!({"id": "../x", "attributes": {"switch": "on"}})).is_none());
        assert!(thing("home", "F", &json!({"id": "8"})).is_none());
    }

    #[test]
    fn a_thermostat_is_told_in_its_own_degrees() {
        let modes = r#"["off","heat","cool","emergency heat"]"#;
        let now = json!({"thermostatMode": "cool", "heatingSetpoint": 68, "coolingSetpoint": 77, "supportedThermostatModes": modes});
        let t = device(&["Thermostat"], &["setThermostatMode"], now);
        assert_eq!(says(&t), ("thermostat", json!({"mode": "cool", "target_temperature": 25.0})));
        assert_eq!(t.caps[0].options, ["off", "heat", "cool"]);
        assert_eq!(order(&added(&t), "F", "target_temperature", &json!(24)).unwrap(), ["setCoolingSetpoint", "75"]);
        assert_eq!(order(&added(&t), "C", "target_temperature", &json!(24.5)).unwrap(), ["setCoolingSetpoint", "24.5"]);
    }

    #[test]
    fn commands_go_into_the_path() {
        let answers = json!({"host": "192.168.1.9", "app": "38", "token": "a&b"});
        let link = Link { answers: answers.as_object().unwrap().clone(), ..Default::default() };
        let lamp = added(&device(&["Bulb"], &["on", "setColor"], json!({"switch": "on"})));
        let order = order(&lamp, "F", "color", &json!("#ff0400")).unwrap();
        let sent = url(&link, &["devices", "7", &order[0], &order[1]]).unwrap();
        assert_eq!(sent.as_str(), "http://192.168.1.9/apps/api/38/devices/7/setColor/%7B%22hex%22:%22FF0400%22%7D?access_token=a%26b");
    }
}
