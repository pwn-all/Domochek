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
        let listed = |name: &str| -> Vec<String> {
            let list = is[name].as_str().map_or_else(|| is[name].clone(), |s| serde_json::from_str(s).unwrap_or_default());
            list.as_array().into_iter().flatten().filter_map(Value::as_str).take(12).map(String::from).collect()
        };
        let modes = listed("supportedThermostatModes");
        let modes: Vec<&str> = modes.iter().map(String::as_str).filter(|m| *m != "emergency heat").collect();
        let modes = if modes.is_empty() { vec!["off", "heat", "cool", "auto"] } else { modes };
        let mode = word("thermostatMode").map(|m| if m == "emergency heat" { "heat" } else { m });
        t.says(Capability::list("mode", "enum", &modes).writable(), json!(mode));
        t.says(
            Capability { step: (unit == "F").then_some(ONE_F), ..Capability::number("target_temperature", "°C").writable().range(5., 35.) },
            json!(degrees(if mode == Some("cool") { "coolingSetpoint" } else { "heatingSetpoint" })),
        );
        let fans = listed("supportedThermostatFanModes");
        let fans = if fans.is_empty() { vec!["auto", "circulate", "on"] } else { fans.iter().map(String::as_str).collect() };
        let fan = Capability::list("fan_mode", "enum", &fans);
        t.says(if takes("setThermostatFanMode") { fan.writable() } else { fan }, json!(word("thermostatFanMode")));
        // The owner may have added it as an air conditioner.
        t.config.insert("fan".into(), json!("setThermostatFanMode"));
    } else if word("lock").is_some() {
        t.kind = "lock".into();
        t.can(Capability::bool("lock").writable());
        t.says(Capability::bool("lock").writable(), json!(word("lock").filter(|w| *w != "unknown").map(|w| w == "locked")));
    } else if let Some(shade) = shade {
        t.kind = if shade == "door" { "gate" } else { "cover" }.into();
        let [status, action] = driven(takes("stopPositionChange"));
        // Without a position, “open” would mean all the way.
        let part = if takes("setPosition") && number("position").is_some() { "open" } else { "stopped" };
        let word = word(shade).map(|w| if w == "partially open" { part } else { w });
        t.can(action);
        t.knows(status.clone(), json!(word.filter(|w| status.options.iter().any(|o| o == w))));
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
            let cap = Capability::number("color_temp", "K").writable().range(2000., 6500.);
            t.can(cap.clone());
            // In colour it goes on telling the white it had.
            t.says(cap, json!(number("colorTemperature").filter(|_| word("colorMode") != Some("RGB"))));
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
    // One of the two may be clear while the other is not, or does not know.
    let unsure = ["naturalGas", "carbonMonoxide"].into_iter().find(|a| word(a) == Some("unknown"));
    let gases = gas.into_iter().chain(monoxide).reduce(|a, b| a || b).filter(|found| *found || unsure.is_none());
    for (cap, attribute, value) in [
        ("contact", "contact", either("contact", "open", "closed")),
        ("motion", "motion", either("motion", "active", "inactive")),
        ("leak", "water", either("water", "wet", "dry")),
        ("smoke", "smoke", either("smoke", "detected", "clear")),
        ("gas_leak", unsure.unwrap_or("naturalGas"), gases),
        ("occupancy", "presence", either("presence", "present", "not present")),
    ] {
        let unknown = value.is_none() && word(attribute) == Some("unknown");
        if (unknown || value.is_some()) && t.kind == "other" {
            t.kind = if cap == "occupancy" { "motion" } else { cap }.into();
        }
        let name = (cap == "gas_leak" && word("naturalGas").is_none()).then(|| "Carbon monoxide".into());
        let cap = Capability { name, ..Capability::bool(cap) };
        if unknown {
            t.can(cap.clone());
            t.knows(cap, Value::Null);
        } else {
            t.says(cap, json!(value));
        }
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
        "fan_mode" => with(d.config["fan"].as_str().unwrap_or("setSpeed"), word.into()),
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
    use super::{
        super::{
            link_tests::{add, until},
            tests::{added, served},
        },
        *,
    };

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
        assert_eq!(says(&lamp), ("light", json!({"on": true, "brightness": 40.0, "color": "#00ffff"})));
        assert_eq!((lamp.key.as_str(), lamp.name.as_str()), ("home:7", "Hall"));
        let shade =
            device(&["WindowShade"], &["open", "close", "setPosition"], json!({"windowShade": "partially open", "position": 35, "battery": 90}));
        assert_eq!(says(&shade), ("cover", json!({"status": "open", "position": 35.0, "battery": 90.0})));
        let sensor = device(&["ContactSensor"], &[], json!({"contact": "open", "temperature": 68, "humidity": null, "smoke": "odd"}));
        assert_eq!(says(&sensor), ("contact", json!({"contact": true, "temperature": 20.0})));
        let alarm = device(&["GasDetector"], &[], json!({"naturalGas": "clear", "carbonMonoxide": "detected"}));
        assert_eq!(says(&alarm), ("gas_leak", json!({"gas_leak": true})));
        assert_eq!(says(&device(&[], &["lock"], json!({"lock": "unlocked with timeout"}))), ("lock", json!({"lock": false})));
        assert_eq!(says(&device(&["Valve"], &["open", "close"], json!({"valve": "open"}))), ("valve", json!({"on": true})));
        for (name, kind) in [("Garden", "sprinkler"), ("Gas shutoff", "switch"), ("Water main", "valve")] {
            assert_eq!(thing("home", "F", &json!({"id": "7", "label": name, "attributes": {"valve": "closed"}})).unwrap().kind, kind);
        }
        assert!(thing("home", "F", &json!({"id": "../x", "attributes": {"switch": "on"}})).is_none());
        assert!(thing("home", "F", &json!({"id": "8"})).is_none());
    }

    #[tokio::test]
    async fn a_lock_that_does_not_know_is_not_shown_as_locked() {
        let (says, asked) = (Arc::new(Mutex::new("locked")), Arc::new(Mutex::new(vec![])));
        let (now, seen) = (says.clone(), asked.clone());
        let app = axum::Router::new().fallback(move |uri: axum::http::Uri| async move {
            let what = uri.path().trim_start_matches("/apps/api/38/devices/").to_string();
            assert_eq!(uri.query(), Some("access_token=secret"));
            if what != "all" {
                seen.lock().unwrap().push(what);
            }
            let lock =
                json!({"id": "5", "label": "Door", "commands": [{"command": "lock"}], "attributes": {"lock": *now.lock().unwrap(), "battery": 80}});
            axum::Json(json!([lock]))
        });
        let host = served(app).await;
        let hub = Hub::new(crate::db::Db::memory(), std::env::temp_dir()).unwrap();
        let made = Made::new(&hub, Box::new(Hubitat)).unwrap();
        hub.add_adapter(made.clone());
        let answers = json!({"host": host.trim_start_matches("http://"), "app": "38", "token": "secret", "unit": "C"});
        assert_eq!(made.connect(&hub, None, answers.as_object().cloned().unwrap()).await.unwrap()["found"], 1);
        let key = made.all()[0].link().id + ":5";
        let id = add(&hub, "hubitat", &key).await.id;
        until(&hub, &id, |d| d.state.get("lock") == Some(&json!(true))).await;
        // After every order the hub looks what has come of it. This lock has jammed on the way.
        *says.lock().unwrap() = "unknown";
        hub.command(&id, "lock", json!(false)).await.unwrap();
        assert_eq!(*asked.lock().unwrap(), ["5/unlock"]);
        let d = until(&hub, &id, |d| !d.state.contains_key("lock")).await;
        assert!(d.online && d.state["battery"] == 80.0);
    }

    #[test]
    fn every_kind_of_device_with_its_readings_and_orders() {
        for (capabilities, commands, attributes, kind, state) in [
            (
                &["Bulb"][..],
                &["on", "setLevel", "setColorTemperature", "setColor"][..],
                json!({"switch": "on", "level": 40, "colorTemperature": 2700, "hue": 0, "saturation": 100, "colorMode": "RGB"}),
                "light",
                json!({"on": true, "brightness": 40.0, "color": "#ff0000"}),
            ),
            (
                &["Outlet"],
                &["on"],
                json!({"switch": "off", "power": 3.5, "energy": 1.2, "voltage": 230, "amperage": 0.1}),
                "plug",
                json!({"on": false, "power": 3.5, "energy": 1.2, "voltage": 230.0, "current": 0.1}),
            ),
            (&[], &["on"], json!({"switch": "on"}), "switch", json!({"on": true})),
            (&[], &["setSpeed"], json!({"switch": "on", "speed": "medium"}), "freshener", json!({"on": true, "fan_mode": "medium"})),
            (&[], &["setVolume"], json!({"volume": 30, "mute": "muted"}), "media", json!({"volume": 30.0, "mute": true})),
            (
                &[],
                &["open", "stopPositionChange", "setPosition"],
                json!({"windowShade": "partially open", "position": 50}),
                "cover",
                json!({"status": "open", "position": 50.0}),
            ),
            (&[], &["open", "stopPositionChange"], json!({"windowShade": "partially open"}), "cover", json!({"status": "stopped"})),
            (&[], &["open"], json!({"door": "closing"}), "gate", json!({"status": "closing"})),
            (&[], &["open"], json!({"valve": "open"}), "valve", json!({"on": true})),
            (&[], &[], json!({"naturalGas": "clear", "carbonMonoxide": "detected"}), "gas_leak", json!({"gas_leak": true})),
            (&[], &[], json!({"naturalGas": "unknown", "carbonMonoxide": "clear"}), "gas_leak", json!({"gas_leak": null})),
            (&[], &[], json!({"naturalGas": "unknown", "carbonMonoxide": "detected"}), "gas_leak", json!({"gas_leak": true})),
            (
                &[],
                &["open", "setPosition"],
                json!({"windowShade": "partially open", "position": null}),
                "cover",
                json!({"status": "stopped", "position": null}),
            ),
            (&[], &[], json!({"presence": "present"}), "motion", json!({"occupancy": true})),
            (
                &[],
                &[],
                json!({"temperature": 68, "humidity": 40, "battery": 90}),
                "climate_sensor",
                json!({"temperature": 20.0, "humidity": 40.0, "battery": 90.0}),
            ),
            (&[], &[], json!({"power": 500}), "meter", json!({"power": 500.0})),
            (&[], &[], json!({"battery": 5}), "other", json!({"battery": 5.0})),
        ] {
            assert_eq!(says(&device(capabilities, commands, attributes)), (kind, state));
        }
        let mut d = added(&device(&[], &["open"], json!({"valve": "open"})));
        let told = |d: &Device, cap: &str, v: Value| order(d, "C", cap, &v).unwrap().join(" ");
        assert_eq!([true, false].map(|on| told(&d, "on", json!(on))), ["open", "close"]);
        d.config["valve"] = json!(false);
        for (cap, value, sent) in [
            ("on", json!(false), "off"),
            ("lock", json!(true), "lock"),
            ("mute", json!(false), "unmute"),
            ("action", json!("stop"), "stopPositionChange"),
            ("action", json!("open"), "open"),
            ("position", json!(30), "setPosition 30"),
            ("brightness", json!(49.6), "setLevel 50"),
            ("volume", json!(20), "setVolume 20"),
            ("color_temp", json!(3000), "setColorTemperature 3000"),
            ("mode", json!("heat"), "setThermostatMode heat"),
            ("fan_mode", json!("high"), "setSpeed high"),
            ("target_temperature", json!(21), "setHeatingSetpoint 21"),
        ] {
            assert_eq!(told(&d, cap, value), sent);
        }
        assert!(order(&d, "C", "tilt", &json!(1)).is_err());
    }

    #[test]
    fn a_thermostat_is_told_in_its_own_degrees() {
        let modes = r#"["off","heat","cool","emergency heat"]"#;
        let now = json!({"thermostatMode": "cool", "heatingSetpoint": 68, "coolingSetpoint": 77, "supportedThermostatModes": modes});
        let t = device(&["Thermostat"], &["setThermostatMode"], now);
        assert_eq!(says(&t), ("thermostat", json!({"mode": "cool", "target_temperature": 25.0})));
        assert_eq!(t.caps[0].options, ["off", "heat", "cool"]);
        let fan = |orders: &[&str]| {
            let now = json!({"thermostatFanMode": "auto", "supportedThermostatFanModes": ["auto", "on"]});
            let t = device(&["Thermostat"], orders, now);
            t.caps.iter().find(|c| c.id == "fan_mode").map(|c| (c.options.join(" "), c.writable)).unwrap()
        };
        assert_eq!(fan(&["setThermostatMode", "setThermostatFanMode"]), ("auto on".into(), true));
        assert_eq!(fan(&["setThermostatMode"]), ("auto on".into(), false));
        assert_eq!(t.caps.iter().find(|c| c.id == "target_temperature").unwrap().step, Some(ONE_F), "every whole degree of theirs");
        assert_eq!(order(&added(&t), "F", "target_temperature", &json!(24)).unwrap(), ["setCoolingSetpoint", "75"]);
        assert_eq!(order(&added(&t), "C", "target_temperature", &json!(24.5)).unwrap(), ["setCoolingSetpoint", "24.5"]);
        let cooler = Device { kind: "ac".into(), ..added(&t) };
        assert_eq!(
            order(&cooler, "F", "fan_mode", &json!("circulate")).unwrap(),
            ["setThermostatFanMode", "circulate"],
            "whatever its owner calls it"
        );
    }

    #[test]
    fn a_door_that_does_not_know_whether_it_is_closed_takes_that_back() {
        let door = device(&["ContactSensor"], &[], json!({"contact": "unknown", "battery": 79}));
        assert_eq!(says(&door), ("contact", json!({"contact": null, "battery": 79.0})));
        assert_eq!(says(&device(&[], &["open"], json!({"door": "unknown"}))), ("gate", json!({"status": null})));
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
