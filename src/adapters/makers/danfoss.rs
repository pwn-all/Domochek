//! Danfoss Ally radiator thermostats, Icon2 room thermostats and room sensors through the maker's cloud:
//! https://developer.danfoss.com (the Ally API; its pages open only after a sign-in). Addresses, codes and their units come
//! from https://github.com/William-De71/gladys-danfoss-ally and https://github.com/bgaechter/danfoss-ally-rs (Apache-2.0), facts only.
use super::*;

pub struct Danfoss {
    api: String,
}
impl Default for Danfoss {
    fn default() -> Self {
        Self { api: "https://api.danfoss.com".into() }
    }
}

/// Theirs, ours, and which setting holds the temperature of that mode.
const MODES: [(&str, &str, &str); 6] = [
    ("manual", "heat", "manual_mode_fast"),
    ("at_home", "comfort", "at_home_setting"),
    ("leaving_home", "eco", "leaving_home_setting"),
    ("pause", "off", "pause_setting"),
    ("holiday", "away", "holiday_setting"),
    ("holiday_sat", "holiday_sat", "at_home_setting"),
];

fn thing(d: &Value) -> Option<Thing> {
    let id = d["id"].as_str().filter(|id| plain(id))?;
    let said: HashMap<&str, &Value> =
        d["status"].as_array().into_iter().flatten().take(200).filter_map(|s| Some((s["code"].as_str()?, &s["value"]))).collect();
    let number = |v: &Value| v.as_f64().or_else(|| v.as_str()?.parse().ok());
    let part = |code: &str, of: f64| said.get(code).and_then(|v| number(v)).map(|v| v / of);
    let mode = MODES.iter().find(|m| said.get("mode").is_some_and(|v| **v == m.0));
    // The first room thermostats have one temperature for everything.
    let single = said.contains_key("temp_set") && MODES.iter().any(|m| !said.contains_key(m.2));
    let own = mode.map(|m| m.2).filter(|_| !single);
    let setting = own.into_iter().chain(["temp_set", "manual_mode_fast"]).find(|code| said.contains_key(code));
    let mut t = Thing::new(id, d["name"].as_str().unwrap_or("Danfoss Ally"), if setting.is_some() { "thermostat" } else { "climate_sensor" });
    t.model = d["device_type"].as_str().map(String::from);
    t.online = d["online"] != false;
    let n = Capability::number;
    t.says(n("temperature", "°C"), part("temp_current", 10.).or(part("local_temperature", 100.)));
    t.says(n("humidity", "%"), part("humidity_value", 10.));
    if setting.is_none() && t.state.is_empty() {
        // The gateway, a repeater.
        return None;
    }
    if let Some(code) = setting {
        let of = |code: &str, otherwise: f64| part(code, 10.).filter(|v| (5. ..=35.).contains(v)).unwrap_or(otherwise);
        let cap = n("target_temperature", "°C").writable().range(of("lower_temp", 5.), of("upper_temp", 35.));
        t.says(Capability { step: Some(0.5), ..cap }, part(code, 10.));
        t.config.insert("setting".into(), json!(code));
    }
    if let Some(v) = said.get("mode") {
        t.says(Capability::list("mode", "enum", &["heat", "comfort", "eco", "away", "off"]).writable(), mode.map_or((*v).clone(), |m| json!(m.1)));
    }
    if said.get("floor_sensor").is_some_and(|v| **v == true) {
        t.says(Capability { name: Some("Floor temperature".into()), ..n("floor_temperature", "°C") }, part("MeasuredValue", 10.));
    } else if said.contains_key("floor_sensor") {
        t.state.insert("floor_temperature".into(), Value::Null);
    }
    t.says(Capability { name: Some("Heating power".into()), ..n("heating_power", "%") }, part("pi_heating_demand", 1.));
    let open = said.get("window_state").map(|v| **v == "open");
    t.says(Capability { name: Some("Open window".into()), ..Capability::bool("open_window") }, open);
    t.says(Capability { setting: true, ..Capability::bool("child_lock").writable() }, said.get("child_lock").and_then(|v| v.as_bool()));
    t.says(n("battery", "%"), part("battery_percentage", 1.));
    Some(t)
}

fn order(d: &Device, cap: &str, value: &Value, now: &str) -> Result<Value> {
    let one = |code: &str, value: Value| json!({"code": code, "value": value});
    let commands = match cap {
        "target_temperature" => {
            let code = d.config["setting"].as_str().context(GONE)?;
            vec![one(code, json!((value.as_f64().context(GONE)? * 2.).round() as i64 * 5))]
        }
        "child_lock" => vec![one(cap, value.clone())],
        "mode" => {
            let mode = MODES.iter().find(|m| value == m.1).context(GONE)?.0;
            // A switch by hand counts from the moment it was made.
            let click = match mode {
                "at_home" => Some("010000"),
                "leaving_home" => Some("000101"),
                _ => None,
            };
            [one("mode", json!(mode))].into_iter().chain(click.map(|kind| one("last_click_time", json!(format!("{now}{kind}"))))).collect()
        }
        _ => bail!(GONE),
    };
    Ok(json!({"commands": commands}))
}

#[async_trait]
impl Maker for Danfoss {
    fn about(&self) -> About {
        let needs = vec![ask("client", "Consumer Key"), secret("secret", "Consumer Secret")];
        About { id: "danfoss", name: "Danfoss Ally", cloud: true, kind: "thermostat", needs, mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        Ok(Step::Done(self.renew(http, link).await?))
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        let request = http.post(format!("{}/oauth2/token", self.api)).basic_auth(link.get("client"), Some(link.get("secret")));
        renewed(request.form(&[("grant_type", "client_credentials")])).await
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = json(http.get(format!("{}/ally/devices", self.api)).bearer_auth(link.get("access"))).await?;
        Ok(all["result"].as_array().into_iter().flatten().take(200).filter_map(thing).collect())
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let body = order(d, cap, value, &chrono::Local::now().format("%Y%m%d%H%M").to_string())?;
        let answer = json(http.post(format!("{}/ally/devices/{}/commands", self.api, d.key)).bearer_auth(link.get("access")).json(&body)).await?;
        ensure!(answer["result"] != false, "The thermostat did not take this. Try it in the Danfoss Ally app.");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::added, *};

    fn radiator() -> Value {
        json!({"id": "bf01", "name": "Study", "online": true, "device_type": "Danfoss Ally™ Radiator Thermostat", "status": [
            {"code": "mode", "value": "at_home"}, {"code": "at_home_setting", "value": 215}, {"code": "manual_mode_fast", "value": 180},
            {"code": "temp_current", "value": 204}, {"code": "lower_temp", "value": 50}, {"code": "upper_temp", "value": 280},
            {"code": "pi_heating_demand", "value": 35}, {"code": "window_state", "value": "close"}, {"code": "battery_percentage", "value": 80},
            {"code": "child_lock", "value": false}, {"code": "somethingnew", "value": {}}, {"value": 1}]})
    }

    #[test]
    fn tenths_of_a_degree_and_the_setting_of_the_mode() {
        let t = thing(&radiator()).unwrap();
        let state = json!({"temperature": 20.4, "target_temperature": 21.5, "mode": "comfort", "heating_power": 35., "open_window": false,
            "child_lock": false, "battery": 80.});
        assert_eq!((t.kind.as_str(), Value::Object(t.state)), ("thermostat", state));
        let sensor = json!({"id": "bf02", "status": [{"code": "local_temperature", "value": 2150}, {"code": "humidity_value", "value": 456}]});
        let t = thing(&sensor).unwrap();
        assert_eq!((t.kind.as_str(), Value::Object(t.state)), ("climate_sensor", json!({"temperature": 21.5, "humidity": 45.6})));
        assert!(thing(&json!({"id": "bf03", "device_type": "Danfoss Ally™ Gateway", "status": []})).is_none());
        assert!(thing(&json!({"id": "../x"})).is_none());
    }

    #[test]
    fn a_command_goes_to_the_setting_that_is_in_use() {
        let d = added(&thing(&radiator()).unwrap());
        let of = |cap: &str, v: Value| order(&d, cap, &v, "202612241530").unwrap()["commands"].clone();
        assert_eq!(of("target_temperature", json!(22.5)), json!([{"code": "at_home_setting", "value": 225}]));
        assert_eq!(of("mode", json!("off")), json!([{"code": "mode", "value": "pause"}]));
        let eco = json!([{"code": "mode", "value": "leaving_home"}, {"code": "last_click_time", "value": "202612241530000101"}]);
        assert_eq!(of("mode", json!("eco")), eco);
        assert_eq!(of("child_lock", json!(true)), json!([{"code": "child_lock", "value": true}]));
    }

    #[tokio::test]
    async fn an_account_is_read_and_told() {
        use super::super::tests::{maker, since};
        let (at, asked) = maker(|h, q| match q {
            q if q.starts_with("POST /oauth2/token") => {
                if h["authorization"] == "Basic azpz" {
                    json!({"access_token": "A", "expires_in": "3599"})
                } else {
                    json!(401)
                }
            }
            "GET /ally/devices" => json!({"result": [radiator(), {"id": "../x"}, 7]}),
            q => json!({"result": !q.contains("child_lock")}),
        })
        .await;
        let (danfoss, http) = (Danfoss { api: at }, Client::new());
        let link = |secret: &str| super::super::lifx::tests::link("", &[("client", "k"), ("secret", secret), ("access", "A")]);
        let Step::Done(keys) = danfoss.connect(&http, &link("s")).await.unwrap() else { panic!() };
        assert_eq!((&keys["access"], since(&asked)), (&json!("A"), vec!["POST /oauth2/token grant_type=client_credentials".to_string()]));
        assert_eq!(danfoss.connect(&http, &link("x")).await.err().unwrap().to_string(), SIGN_IN);
        let all = danfoss.list(&http, &link("s")).await.unwrap();
        let d = added(&all[0]);
        since(&asked);
        danfoss.command(&http, &link("s"), &d, "mode", &json!("comfort")).await.unwrap();
        let sent = since(&asked).remove(0);
        assert!(
            all.len() == 1
                && sent.starts_with(
                    r#"POST /ally/devices/bf01/commands {"commands":[{"code":"mode","value":"at_home"},{"code":"last_click_time","value":"20"#
                )
                && sent.ends_with(r#"010000"}]}"#),
            "{sent}"
        );
        assert!(
            danfoss
                .command(&http, &link("s"), &d, "child_lock", &json!(true))
                .await
                .unwrap_err()
                .to_string()
                .starts_with("The thermostat did not take this.")
        );
        assert!(danfoss.command(&http, &link("s"), &d, "dance", &json!(true)).await.is_err());
        let floor = json!({"id": "f", "status": [{"code": "floor_sensor", "value": true}, {"code": "MeasuredValue", "value": 240}, {"code": "temp_current", "value": 200}]});
        assert_eq!(thing(&floor).unwrap().state["floor_temperature"], 24.0);
        let pulled = json!({"id": "f", "status": [{"code": "floor_sensor", "value": false}, {"code": "MeasuredValue", "value": 240}, {"code": "temp_current", "value": 200}]});
        assert_eq!(thing(&pulled).unwrap().state.get("floor_temperature"), Some(&Value::Null));
    }
}
