//! SONOFF iHost and NSPanel Pro (eWeLink CUBE) in the home network, open API v2: https://ewelink.cc/ewelink-cube/introduce-open-api/document/
//! What the document leaves open and is assumed here: `contact` and `detect` of a door sensor are true while the door is open.
//! It does not say which end of a curtain `percentage` counts from, so curtains only open, stop and close.
use super::*;
use crate::adapters::mqtt::entities::{num, rgb};
use reqwest::Method;

pub struct Cube;

fn ask_gateway(http: &Client, link: &Link, method: Method, path: &str) -> Result<RequestBuilder> {
    Ok(http.request(method, link.url("http", &format!("/open-api/v2/rest/{path}"))?).bearer_auth(link.get("token")))
}
fn data(mut answer: Value) -> Result<Value> {
    match answer["error"].as_i64() {
        Some(0) => Ok(answer["data"].take()),
        Some(401) => bail!(SIGN_IN),
        _ => bail!("The gateway refused. Is the device connected?"),
    }
}

// shortcut: percent between warm and cold, the document names no kelvins, ask the owner if a lamp is far off
const WARM: (f64, f64) = (2700., 6500.);

fn thing(d: &Value) -> Option<Thing> {
    let category = d["display_category"].as_str().unwrap_or_default();
    let kind = match category {
        "plug" => "plug",
        "light" => "light",
        "curtain" => "cover",
        "contactSensor" => "contact",
        "motionSensor" => "motion",
        "temperatureSensor" | "humiditySensor" | "temperatureAndHumiditySensor" => "climate_sensor",
        "waterLeakDetector" => "leak",
        "smokeDetector" => "smoke",
        "fan" | "fanLight" => "freshener",
        "airConditioner" => "ac",
        "thermostat" => "thermostat",
        "switch" => "switch",
        _ => "other",
    };
    let mut t = Thing::new(d["serial_number"].as_str().filter(|s| plain(s))?, d["name"].as_str().unwrap_or("iHost"), kind);
    t.model = Some(format!("{} {}", d["manufacturer"].as_str().unwrap_or_default(), d["model"].as_str().unwrap_or_default()).trim().into());
    t.online = d["online"] != false;
    let s = &d["state"];
    t.config.insert("toggle".into(), json!(s["toggle"].is_object()));
    let on = |v: &Value| json!(v.as_str().map(|w| w == "on"));
    let (bool, n) = (Capability::bool, Capability::number);
    for c in d["capabilities"].as_array().into_iter().flatten().take(200) {
        // "1100": the first bit says that it can be controlled.
        let set = c["permission"] == "readWrite" || c["permission"].as_str().is_some_and(|p| p.len() == 4 && p.starts_with('1'));
        let what = c["capability"].as_str().unwrap_or_default();
        let part = &s[what];
        let hundredth = |k: &str| json!(num(&part[k]).map(|v| v / 100.));
        let (cap, value) = match what {
            "power" if !s["toggle"].is_object() => (bool("on"), on(&part["powerState"])),
            "toggle" => {
                // One entry for each channel.
                let Some(name) = c["name"].as_str().filter(|n| matches!(*n, "1" | "2" | "3" | "4")) else { continue };
                let id = if name == "1" { "on".into() } else { format!("on_{name}") };
                (bool(&id), on(&part[name]["toggleState"]))
            }
            "brightness" => (n("brightness", "%").range(1., 100.), json!(num(&part["brightness"]))),
            "color-temperature" => {
                let v = num(&part["colorTemperature"]).map(|v| (WARM.0 + v / 100. * (WARM.1 - WARM.0)).round());
                (n("color_temp", "K").range(WARM.0, WARM.1), json!(v))
            }
            "color-rgb" => {
                let one = |k: &str| num(&part[k]).map(|v| v.clamp(0., 255.) as u8);
                let hex = one("red").zip(one("green")).zip(one("blue")).map(|((r, g), b)| format!("#{r:02x}{g:02x}{b:02x}"));
                (Capability { kind: "text".into(), ..n("color", "") }, json!(hex))
            }
            "motor-control" => (Capability::list("action", "action", &["open", "stop", "close"]), Value::Null),
            "child-lock" => (Capability { setting: true, ..bool("child_lock") }, on(&part["powerState"])),
            "detect" | "contact" | "motion" | "water-leak" | "smoke" => {
                let id = match (what, category) {
                    ("detect", "motionSensor") | ("motion", _) => "motion",
                    ("detect", "waterLeakDetector") | ("water-leak", _) => "leak",
                    ("detect", "smokeDetector") | ("smoke", _) => "smoke",
                    ("detect", "contactSensor") | ("contact", _) => "contact",
                    _ => continue,
                };
                let key = if what == "detect" {
                    "detected"
                } else if what == "water-leak" {
                    "waterLeak"
                } else {
                    what
                };
                (bool(id), json!(part[key].as_bool()))
            }
            "temperature" => (n("temperature", "°C"), json!(num(&part["temperature"]))),
            "humidity" => (n("humidity", "%"), json!(num(&part["humidity"]))),
            // Minus one when it is not known.
            "battery" => (n("battery", "%"), json!(num(&part["battery"]).filter(|v| *v >= 0.))),
            "co2" => (n("co2", "ppm"), json!(num(&part["co2"]))),
            "illumination" => (n("illuminance", "lx"), json!(num(&part["illumination"]))),
            "barometric-pressure" => (n("pressure", "hPa"), json!(num(&part["barometricPressure"]))),
            "voltage" => (n("voltage", "V"), hundredth("voltage")),
            "electric-current" => (n("current", "A"), hundredth("electric-current")),
            "electric-power" => (n("power", "W"), hundredth("electric-power")),
            _ => continue,
        };
        let cap = Capability { writable: set, ..cap };
        t.can(cap.clone());
        if what == "battery" && !part["battery"].is_null() { t.knows(cap, value) } else { t.says(cap, value) }
    }
    (!t.caps.is_empty()).then_some(t)
}

/// The `state` for one change.
fn request(d: &Device, cap: &str, value: &Value) -> Result<Value> {
    let on = if value == true { "on" } else { "off" };
    Ok(match cap {
        "on" if d.config["toggle"] == true => json!({"toggle": {"1": {"toggleState": on}}}),
        "on_2" | "on_3" | "on_4" => json!({"toggle": {&cap[3..]: {"toggleState": on}}}),
        "on" | "child_lock" => json!({if cap == "on" { "power" } else { "child-lock" }: {"powerState": on}}),
        "brightness" => json!({"brightness": {"brightness": value.as_f64().unwrap_or(100.).round() as i64}}),
        "color_temp" => {
            let part = (value.as_f64().unwrap_or(WARM.0) - WARM.0) / (WARM.1 - WARM.0) * 100.;
            json!({"color-temperature": {"colorTemperature": part.round().clamp(0., 100.) as i64}})
        }
        "color" => {
            let [r, g, b] = rgb(value).context("Use a color such as #ff8000.")?;
            json!({"color-rgb": {"red": r, "green": g, "blue": b}})
        }
        "action" => json!({"motor-control": {"motorControl": value}}),
        _ => bail!(GONE),
    })
}

#[async_trait]
impl Maker for Cube {
    fn about(&self) -> About {
        About { id: "cube", name: "SONOFF iHost", cloud: false, kind: "switch", needs: vec![host()], mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        let said = json(http.get(link.url("http", "/open-api/v2/rest/bridge/access_token?app_name=My%20Home")?)).await?;
        ensure!(
            said["error"] != 401,
            "Open the page of the gateway in a browser, press “Done” in the message there, then connect again within 5 minutes."
        );
        let token = said["data"]["token"].clone();
        ensure!(token.is_string(), "The gateway refused. Try again.");
        Ok(Step::Done(Map::from_iter([("token".into(), token)])))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = data(json(ask_gateway(http, link, Method::GET, "devices")?).await?)?;
        Ok(all["device_list"].as_array().into_iter().flatten().take(500).filter_map(thing).collect())
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let body = json!({"state": request(d, cap, value)?});
        data(json(ask_gateway(http, link, Method::PUT, &format!("devices/{}", d.key))?.json(&body)).await?).map(drop)
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(60)
    }
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let url = link.url("http", "/open-api/v2/sse/bridge")?;
        let request = http.get(url).query(&[("access_token", link.get("token"))]);
        stream(request, Duration::from_secs(3600), &tx, |said| if said.data.is_empty() { vec![] } else { vec![Change::Look] }).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(category: &str, capabilities: &[(&str, &str, &str)], state: Value) -> (Value, Device) {
        let capabilities: Vec<_> = capabilities.iter().map(|(c, p, name)| json!({"capability": c, "permission": p, "name": name})).collect();
        let d = json!({"serial_number": "ABCDEFGHIJK", "name": "My Device", "manufacturer": "SONOFF", "model": "X", "display_category": category,
            "capabilities": capabilities, "state": state, "online": true});
        let t = thing(&d).unwrap();
        let d = json!({"id": "d", "name": "", "kind": t.kind, "adapter": "cube", "key": t.key, "config": t.config, "capabilities": t.caps});
        (Value::Object(t.state), serde_json::from_value(d).unwrap())
    }

    #[test]
    fn readings_and_commands() {
        let (state, d) = made("switch", &[("power", "readWrite", ""), ("rssi", "read", "")], json!({"power": {"powerState": "on"}}));
        assert_eq!((state, d.capabilities.len(), d.capabilities[0].writable), (json!({"on": true}), 1, true));
        assert_eq!(request(&d, "on", &json!(false)).unwrap(), json!({"power": {"powerState": "off"}}));

        let two = json!({"toggle": {"1": {"toggleState": "on"}, "2": {"toggleState": "off"}}, "electric-power": {"electric-power": 5050}});
        let (state, d) =
            made("switch", &[("power", "1100", ""), ("toggle", "1100", "1"), ("toggle", "1100", "2"), ("electric-power", "0100", "")], two);
        assert_eq!((state, d.capabilities[2].writable), (json!({"on": true, "on_2": false, "power": 50.5}), false));
        assert_eq!(request(&d, "on", &json!(false)).unwrap(), json!({"toggle": {"1": {"toggleState": "off"}}}));
        assert_eq!(request(&d, "on_2", &json!(true)).unwrap(), json!({"toggle": {"2": {"toggleState": "on"}}}));

        let sensors = [("temperature", "0100", ""), ("humidity", "0100", ""), ("battery", "0100", "")];
        let (state, _) = made(
            "temperatureAndHumiditySensor",
            &sensors,
            json!({"temperature": {"temperature": 26.5}, "humidity": {"humidity": 50}, "battery": {"battery": -1}}),
        );
        assert_eq!(state, json!({"temperature": 26.5, "humidity": 50.0, "battery": null}));
        assert_eq!(made("waterLeakDetector", &[("detect", "0100", "")], json!({"detect": {"detected": true}})).0, json!({"leak": true}));

        let lamp = json!({"brightness": {"brightness": 80}, "color-temperature": {"colorTemperature": 100}, "color-rgb": {"red": 255, "green": 0, "blue": 255}});
        let (state, d) = made("light", &[("brightness", "1100", ""), ("color-temperature", "1100", ""), ("color-rgb", "1100", "")], lamp);
        assert_eq!(state, json!({"brightness": 80.0, "color_temp": 6500.0, "color": "#ff00ff"}));
        assert_eq!(request(&d, "color_temp", &json!(4600)).unwrap(), json!({"color-temperature": {"colorTemperature": 50}}));
        assert_eq!(request(&d, "color", &json!("#ff00ff")).unwrap(), json!({"color-rgb": {"red": 255, "green": 0, "blue": 255}}));
        assert!(thing(&json!({"serial_number": "../x", "capabilities": 5})).is_none());
    }

    #[test]
    fn every_category_and_reading() {
        for (theirs, ours) in [
            ("plug", "plug"),
            ("curtain", "cover"),
            ("contactSensor", "contact"),
            ("motionSensor", "motion"),
            ("smokeDetector", "smoke"),
            ("fanLight", "freshener"),
            ("airConditioner", "ac"),
            ("thermostat", "thermostat"),
            ("button", "other"),
        ] {
            assert_eq!(made(theirs, &[("power", "1100", "")], json!({})).1.kind, ours);
        }
        let all = [
            ("child-lock", "1100", ""),
            ("co2", "0100", ""),
            ("illumination", "0100", ""),
            ("barometric-pressure", "0100", ""),
            ("voltage", "0100", ""),
            ("electric-current", "0100", ""),
            ("motion", "0100", ""),
            ("water-leak", "0100", ""),
            ("smoke", "0100", ""),
            ("contact", "0100", ""),
            ("toggle", "1100", "9"),
            ("detect", "0100", ""),
        ];
        let said = json!({"child-lock": {"powerState": "off"}, "co2": {"co2": 700}, "illumination": {"illumination": 120}, "barometric-pressure": {"barometricPressure": 1010}, "voltage": {"voltage": 23050},
            "electric-current": {"electric-current": 45}, "motion": {"motion": true}, "water-leak": {"waterLeak": false}, "smoke": {"smoke": false}, "contact": {"contact": true}, "detect": {"detected": true}});
        let ours = json!({"child_lock": false, "co2": 700.0, "illuminance": 120.0, "pressure": 1010.0, "voltage": 230.5, "current": 0.45, "motion": true, "leak": false, "smoke": false, "contact": true});
        assert_eq!(made("other", &all, said).0, ours);
        for (category, id) in [("motionSensor", "motion"), ("smokeDetector", "smoke"), ("contactSensor", "contact")] {
            assert_eq!(made(category, &[("detect", "0100", "")], json!({"detect": {"detected": true}})).0, json!({id: true}));
        }
    }

    #[tokio::test]
    async fn from_the_button_on_its_page_to_a_command() {
        use crate::adapters::makers::tests::{added, maker, since};
        let (at, asked) = maker(|h, q| match q {
            q if q.contains("access_token?") => json!({"error": 0, "data": {"token": "t"}}),
            q if q.contains("/sse/") => json!("event: device#v2#updateDeviceState\ndata: {}\n\nevent: hello\n\n"),
            _ if h.get("authorization").is_none_or(|a| a != "Bearer t") => json!({"error": 401}),
            q if q.starts_with("GET") => json!({"error": 0, "data": {"device_list": [{"serial_number": "abc", "name": "Curtain", "display_category": "curtain", "online": false,
                "capabilities": [{"capability": "motor-control", "permission": "1100"}, {"capability": "brightness", "permission": "1100"}]}, {}]}}),
            q if q.contains("stop") => json!({"error": 110000}),
            _ => json!({"error": 0, "data": {}}),
        })
        .await;
        let (http, mut link) =
            (Client::new(), Link { answers: Map::from_iter([("host".into(), json!(at.trim_start_matches("http://")))]), ..Default::default() });
        let Step::Done(keys) = Cube.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys = keys;
        let found = Cube.list(&http, &link).await.unwrap();
        assert_eq!((found.len(), found[0].kind.as_str(), found[0].online), (1, "cover", false));
        let d = added(&found[0]);
        since(&asked);
        Cube.command(&http, &link, &d, "action", &json!("open")).await.unwrap();
        Cube.command(&http, &link, &d, "brightness", &json!(40.4)).await.unwrap();
        assert_eq!(
            since(&asked),
            [
                r#"PUT /open-api/v2/rest/devices/abc {"state":{"motor-control":{"motorControl":"open"}}}"#,
                r#"PUT /open-api/v2/rest/devices/abc {"state":{"brightness":{"brightness":40}}}"#,
            ]
        );
        assert!(Cube.command(&http, &link, &d, "action", &json!("stop")).await.unwrap_err().to_string().starts_with("The gateway refused."));
        assert!(Cube.command(&http, &link, &d, "dance", &json!(1)).await.is_err());
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        Cube.listen(&http, &link, tx).await.unwrap();
        assert!(matches!(rx.recv().await, Some(Change::Look)) && rx.recv().await.is_none(), "one piece of news, one look");
        link.keys.clear();
        assert_eq!(Cube.list(&http, &link).await.unwrap_err().to_string(), SIGN_IN);
        for (answer, says) in [
            (json!({"error": 401}), "Open the page of the gateway"),
            (json!({"error": 0}), "The gateway refused. Try again."),
            (json!([1]), "The gateway refused. Try again."),
        ] {
            let (at, _) = maker(move |_, _| answer.clone()).await;
            let link = Link { answers: Map::from_iter([("host".into(), json!(at.trim_start_matches("http://")))]), ..Default::default() };
            assert!(Cube.connect(&http, &link).await.err().unwrap().to_string().starts_with(says));
        }
    }
}
