//! SmartHQ, the "digital twin" of GE Appliances (GE, Hotpoint, Café, Monogram, Haier in the US): https://docs.smarthq.com
//! An appliance is a list of services, each with its state, limits and commands. The names of domains, of the parts of a fridge and of
//! some fields come from GE's own integration (BSD): https://github.com/geappliances/geappliances-smarthq-integration
use super::*;
use crate::adapters::mqtt::entities::num;
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

pub struct SmartHq {
    /// Where the owner signs in, and where the appliances are.
    pub accounts: String,
    pub api: String,
}
impl Default for SmartHq {
    fn default() -> Self {
        Self { accounts: "https://accounts.brillion.geappliances.com".into(), api: "https://client.mysmarthq.com".into() }
    }
}

const PREFIX: &str = "cloud.smarthq.";

/// `cloud.smarthq.<what>.<rest>` → `<rest>`
fn after<'a>(v: &'a Value, what: &str) -> &'a str {
    v.as_str().and_then(|s| s.strip_prefix(PREFIX)?.strip_prefix(what)?.strip_prefix('.')).unwrap_or_default()
}

fn kind(of: &str) -> &'static str {
    const KINDS: [(&str, &str); 19] = [
        ("dishwasher", "dishwasher"),
        ("dishdrawer", "dishwasher"),
        ("dryer", "dryer"),
        ("washer", "washer"),
        ("laundry", "washer"),
        ("microwave", "microwave"),
        ("airconditioner", "ac"),
        ("zoneline", "ac"),
        ("dehumidifier", "dehumidifier"),
        ("waterheater", "boiler"),
        ("fan", "freshener"),
        ("coffee", "coffee_machine"),
        ("espresso", "coffee_machine"),
        ("oven", "stove"),
        ("range", "stove"),
        ("cooktop", "stove"),
        ("advantium", "stove"),
        ("smoker", "stove"),
        ("grower", "planter"),
    ];
    KINDS.iter().find(|(word, _)| of.contains(word)).map_or("appliance", |(_, kind)| kind)
}

/// Fahrenheit where the service knows it: these are American appliances, and their steps are whole degrees of it.
fn degrees(state: &Value, name: &str) -> Option<f64> {
    let field = |unit: &str| if name.is_empty() { unit.to_lowercase() } else { format!("{name}{unit}") };
    let get = |unit: &str| celsius(&state[field(unit)], &unit[..1]).or_else(|| celsius(&state[format!("{}Converted", field(unit))], &unit[..1]));
    get("Fahrenheit").or_else(|| get("Celsius"))
}
fn target(id: &str, config: &Value, name: &str) -> Capability {
    let limit = |end: &str| celsius(&config[if name.is_empty() { format!("fahrenheit{end}") } else { format!("{name}Fahrenheit{end}") }], "F");
    Capability { min: limit("Minimum"), max: limit("Maximum"), ..Capability::number(id, "°C").writable() }
}

fn mode(raw: &str) -> String {
    match raw {
        "fanonly" => "fan_only".into(),
        "auto.twotemperature" => "heat_cool".into(),
        "cool.energysaver" => "eco".into(),
        "highdemand" => "high_demand".into(),
        _ => raw.replace('.', "_"),
    }
}

/// One of several words, whose full names are kept for the command.
fn choose(t: &mut Thing, id: &str, what: &str, list: &Value, now: &Value) {
    let all: Vec<_> = list.as_array().into_iter().flatten().filter(|v| !matches!(after(v, what), "" | "unknown")).take(64).collect();
    let words: Vec<String> = all.iter().map(|v| mode(after(v, what))).collect();
    if !words.is_empty() {
        let cap = Capability::list(id, "enum", &words.iter().map(String::as_str).collect::<Vec<_>>()).writable();
        t.can(cap.clone());
        t.says(cap, json!(Some(mode(after(now, what))).filter(|w| !w.is_empty())));
        t.config.insert(format!("{id}_words"), words.into_iter().zip(all.into_iter().cloned()).collect());
    }
}

/// One service of an appliance. `config.how` keeps which service, and which of its commands, is behind what can be set.
fn service(t: &mut Thing, how: &mut Map<String, Value>, s: &Value) {
    let (of, domain, part) = (after(&s["serviceType"], "service"), after(&s["domainType"], "domain"), after(&s["serviceDeviceType"], "device"));
    let (state, config) = (&s["state"], &s["config"]);
    let takes = |command: &str| s["supportedCommands"].as_array().is_some_and(|l| l.iter().any(|c| after(c, "command") == command));
    let mut can = |id: &str, command: &str| {
        let service = json!({"serviceId": s["serviceId"], "serviceType": s["serviceType"], "domainType": s["domainType"], "serviceDeviceType": s["serviceDeviceType"], "command": command});
        how.entry(id).or_insert(service);
    };
    let (n, bool) = (Capability::number, Capability::bool);
    let named = |id: &str, name: &str| Capability { name: Some(name.into()), ..Capability::bool(id) };
    let action = |t: &mut Thing, word: &str| match t.caps.iter_mut().find(|c| c.id == "action") {
        Some(c) if c.options.iter().any(|o| o == word) => {}
        Some(c) => c.options.push(word.into()),
        None => t.can(Capability::list("action", "action", &[word]).writable()),
    };
    match of {
        "laundry.state.v1" | "dishwasher.state.v1" | "cooking.state.v1" => {
            let word = match after(&state["runStatus"], "type.runstatus") {
                "active" | "running.480p" | "running.720p" => Some("running"),
                "delayed" => Some("delayed"),
                "paused" => Some("paused"),
                "endofcycle" => Some("done"),
                "idle" | "off" | "standby" | "stopped" => Some("idle"),
                _ => None,
            };
            let cap = Capability::list("status", "enum", &["idle", "delayed", "running", "paused", "done"]);
            t.can(cap.clone());
            t.says(cap, json!(word));
            t.says(bool("contact"), state["doorOpen"].clone());
            let cycle = Some(after(&state["cycle"], "type.laundry.cycle").replace('.', "_")).filter(|c| !c.is_empty());
            t.says(Capability { kind: "text".into(), ..n("program", "") }, json!(cycle));
            for word in ["start", "pause", "resume", "stop"] {
                let command = format!("{of}.{word}");
                if takes(&command) {
                    can(word, &command);
                    if word != "resume" {
                        action(t, word);
                    }
                }
            }
        }
        // Reset to factory settings is a trigger too, so only these two.
        "trigger" if matches!(domain, "start" | "stop") && takes("trigger.do") => {
            can(domain, "trigger.do");
            action(t, domain);
        }
        "cycletimer" => t.says(n("remaining", "min"), json!(num(&state["secondsRemaining"]).map(|s| (s / 60.).ceil()))),
        "temperature" if takes("temperature.set") => {
            let id = match part {
                "refrigerator.freshfood" => "target_temperature",
                "refrigerator.freezer" => "freezer_temperature",
                _ => return,
            };
            let cap = Capability { name: (id == "freezer_temperature").then(|| "Freezer".into()), ..target(id, config, "") };
            t.says(cap, json!(degrees(state, "")));
            can(id, "temperature.set");
        }
        "temperature" if !domain.contains("outdoor") && (domain.contains("ambient") || domain.contains("measurement")) && t.kind != "stove" => {
            t.says(n("temperature", "°C"), json!(degrees(state, "")))
        }
        "thermostat.v1" => {
            let set = takes("thermostat.v1.set");
            // Most have a switch of their own as well, which counts.
            if !t.state.contains_key("on") {
                t.says(Capability { writable: set, ..bool("on") }, state["on"].clone());
            }
            choose(t, "mode", "type.thermostatmode", &config["supportedModes"], &state["mode"]);
            choose(t, "fan_mode", "type.fanspeed", &config["supportedFanSpeeds"], &state["fanSpeed"]);
            if config["supportsSwing"] == true {
                let word = state["swing"].as_bool().map(|on| if on { "on" } else { "off" });
                t.says(Capability::list("swing_mode", "enum", &["off", "on"]).writable(), json!(word));
            }
            let side = if after(&state["mode"], "type.thermostatmode") == "heat" { "heat" } else { "cool" };
            t.says(target("target_temperature", config, side), json!(degrees(state, side)));
            t.says(n("humidity", "%"), json!(num(&state["humidity"])));
            if set {
                ["on", "mode", "fan_mode", "swing_mode", "target_temperature"].iter().for_each(|id| can(id, "thermostat.v1.set"));
            }
        }
        "waterheater.v1" => {
            choose(t, "mode", "type.waterheatermode", &config["supportedModes"], &state["mode"]);
            t.says(target("target_temperature", config, "setpoint"), json!(degrees(state, "setpoint")));
            if takes("waterheater.v1.set") {
                ["mode", "target_temperature"].iter().for_each(|id| can(id, "waterheater.v1.set"));
            }
        }
        "toggle" => {
            let mut cap = match (domain, part) {
                ("power", _) => bool("on"),
                ("controls.lock", _) => Capability { setting: true, ..bool("child_lock") },
                ("door", _) => bool("contact"),
                ("turbo", "refrigerator.freezer") => named("superfrost", "Fast freezing"),
                ("turbo", "refrigerator.freshfood") => named("supercool", "Fast cooling"),
                _ => return,
            };
            cap.writable = takes("toggle.set") && domain != "door";
            if cap.writable {
                can(&cap.id, "toggle.set");
            }
            t.says(cap, state["on"].clone());
        }
        "door" => {
            let all = state.as_object().into_iter().flatten();
            let mut doors: Vec<bool> = all.filter(|(k, _)| k.ends_with("Open")).filter_map(|(_, v)| v.as_bool()).collect();
            doors.extend(state["doorState"].as_str().map(|s| s == "open"));
            // Each compartment may have a service of its own.
            doors.extend(t.state.get("contact").and_then(Value::as_bool));
            if !doors.is_empty() {
                t.state.insert("contact".into(), json!(doors.contains(&true)));
                t.can(bool("contact"));
            }
        }
        "power.usage" => t.says(n("power", "W"), json!(num(&state["instantaneousPower"]))),
        "meter" => {
            let value = num(&state["meterValue"]);
            match after(&config["meterUnits"], "type.meterunits") {
                // They say kWh and mean Wh, as GE's own integration knows.
                "kwh" => t.says(n("energy", "kWh"), json!(value.map(|v| v / 1000.))),
                "volts" => t.says(n("voltage", "V"), json!(value)),
                "amps" => t.says(n("current", "A"), json!(value)),
                _ => {}
            }
        }
        _ => {}
    }
}

fn thing(d: &Value) -> Option<Thing> {
    let id = d["deviceId"].as_str().filter(|id| plain(id))?;
    let name = d["nickname"].as_str().or(d["name"].as_str()).filter(|n| !n.is_empty()).unwrap_or("GE");
    let mut t = Thing::new(id, name, kind(after(&d["deviceType"], "device")));
    t.model = d["model"].as_str().map(String::from);
    t.online = d["presence"] != "OFFLINE";
    let mut how = Map::new();
    d["services"].as_array().into_iter().flatten().take(500).for_each(|s| service(&mut t, &mut how, s));
    // What takes no command is only a reading.
    t.caps.iter_mut().filter(|c| c.kind != "action" && !how.contains_key(&c.id)).for_each(|c| c.writable = false);
    t.config.insert("how".into(), Value::Object(how));
    // GE says next to nothing about its ovens; an empty device helps nobody.
    Some(t).filter(|t| !t.caps.is_empty())
}

/// The body of a command.
fn order(d: &Device, cap: &str, value: &Value) -> Result<Value> {
    let how = |id: &str| d.config["how"].get(id);
    let is = |what: &str, word: &str| d.state.get(what).is_some_and(|s| s == word);
    let word = value.as_str().unwrap_or_default();
    let how = match cap {
        "action" if word == "start" && is("status", "paused") => how("resume").or(how("start")),
        "action" => how(word),
        _ => how(cap),
    };
    let how = how.context(GONE)?;
    let of = how["command"].as_str().context(GONE)?;
    let mut command = json!({"commandType": format!("{PREFIX}command.{of}")});
    let (field, value) = match cap {
        "action" => ("", Value::Null),
        "mode" | "fan_mode" => {
            let full = d.config[&format!("{cap}_words")].get(word).context(GONE)?;
            (if cap == "mode" { "mode" } else { "fanSpeed" }, full.clone())
        }
        "swing_mode" => ("swing", json!(value == "on")),
        "target_temperature" | "freezer_temperature" => {
            let field = match of {
                "thermostat.v1.set" if is("mode", "heat") => "heatFahrenheit",
                "thermostat.v1.set" => "coolFahrenheit",
                "waterheater.v1.set" => "setpointFahrenheit",
                _ => "fahrenheit",
            };
            (field, json!(fahrenheit(value)))
        }
        _ => ("on", value.clone()),
    };
    if !field.is_empty() {
        command[field] = value;
    }
    Ok(json!({"kind": "service#command", "deviceId": d.key, "serviceType": how["serviceType"], "domainType": how["domainType"],
        "serviceDeviceType": how["serviceDeviceType"], "command": command}))
}

/// Writes a message into what is known of all devices, and says what is different now.
fn heard(all: &mut [Value], said: &Value) -> Vec<Change> {
    match said["kind"].as_str().unwrap_or_default() {
        "pubsub#service" => {
            let Some(d) = all.iter_mut().find(|d| d["deviceId"].is_string() && d["deviceId"] == said["deviceId"]) else { return vec![Change::Look] };
            let was = thing(d);
            let of = |s: &&mut Value| ["serviceType", "domainType", "serviceDeviceType"].iter().all(|k| s[*k] == said[*k]);
            let Some(s) = d["services"].as_array_mut().into_iter().flatten().find(of) else { return vec![] };
            s["state"] = said["state"].clone();
            was.zip(thing(d)).map(|(was, now)| news(&was, &now)).unwrap_or_default()
        }
        "pubsub#presence" | "pubsub#device" => vec![Change::Look],
        _ => vec![],
    }
}

impl SmartHq {
    async fn ask(&self, http: &Client, link: &Link, path: &str) -> Result<Value> {
        json(http.get(format!("{}/v2/{path}", self.api)).bearer_auth(link.get("access"))).await
    }
    /// The list alone does not say what the devices are doing.
    async fn devices(&self, http: &Client, link: &Link) -> Result<Vec<Value>> {
        let list = self.ask(http, link, "device").await?;
        let mut out = vec![];
        for id in list["devices"].as_array().into_iter().flatten().filter_map(|d| d["deviceId"].as_str()).filter(|id| plain(id)).take(50) {
            out.push(self.ask(http, link, &format!("device/{id}")).await?);
        }
        Ok(out)
    }
    fn form<'a>(&self, link: &'a Link, more: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
        [&[("client_id", link.get("client")), ("client_secret", link.get("secret"))], more].concat()
    }
}

#[async_trait]
impl Maker for SmartHq {
    fn about(&self) -> About {
        let needs = vec![ask("client", "Client ID"), secret("secret", "Client Secret"), ask("redirect", "Return address")];
        About { id: "smarthq", name: "SmartHQ", cloud: true, kind: "appliance", needs, mdns: None }
    }
    async fn connect(&self, _: &Client, link: &Link) -> Result<Step> {
        let query = [
            ("response_type", "code"),
            ("client_id", link.get("client")),
            ("redirect_uri", link.get("redirect")),
            // Without this there is no refresh token.
            ("access_type", "offline"),
            ("state", link.id.as_str()),
        ];
        let url = reqwest::Url::parse_with_params(&format!("{}/oauth2/auth", self.accounts), query)?;
        Ok(Step::Agree { url: url.into(), code: None, keys: Map::new() })
    }
    async fn finish(&self, http: &Client, link: &Link, code: &str) -> Result<Option<Map<String, Value>>> {
        let form = self.form(link, &[("grant_type", "authorization_code"), ("code", code), ("redirect_uri", link.get("redirect"))]);
        granted(http.post(format!("{}/oauth2/token", self.accounts)).form(&form)).await
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        let form = self.form(link, &[("grant_type", "refresh_token"), ("refresh_token", link.get("refresh"))]);
        renewed(http.post(format!("{}/oauth2/token", self.accounts)).form(&form)).await
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        Ok(self.devices(http, link).await?.iter().filter_map(thing).collect())
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let body = order(d, cap, value)?;
        if value == "start" {
            // Whether it may be started changes with every turn of its knob.
            ensure!(plain(&d.key), GONE);
            let now = self.ask(http, link, &format!("device/{}", d.key)).await?;
            let same = |s: &&Value| ["serviceType", "domainType", "serviceDeviceType"].iter().all(|k| s[*k] == body[*k]);
            let state = now["services"].as_array().and_then(|l| l.iter().find(same)).map_or(&Value::Null, |s| &s["state"]);
            ensure!(state["disabled"] != true && state["remoteEnable"] != false && state["canStart"] != false, REMOTE);
        }
        bytes(http.post(format!("{}/v2/command", self.api)).bearer_auth(link.get("access")).json(&body)).await.map(drop)
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(600)
    }
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let mut all = self.devices(http, link).await?;
        let at = self.ask(http, link, "websocket").await?;
        // The address carries a key, so it stays out of the error.
        let mut ws = cloud_socket(theirs(at["endpoint"].as_str().context(SILENT)?, &self.api, &[])?).await?;
        let choose = json!({"kind": "websocket#pubsub", "action": "pubsub", "pubsub": true, "services": true, "presence": true, "alerts": false, "commands": false});
        ws.send(Message::Text(choose.to_string().into())).await.ok().context(SILENT)?;
        let mut asked = false;
        loop {
            let Ok(message) = timeout(Duration::from_secs(60), ws.next()).await else {
                ensure!(!asked, SILENT);
                asked = true;
                let ping = json!({"kind": "websocket#ping", "action": "ping", "id": new_id()});
                ws.send(Message::Text(ping.to_string().into())).await.ok().context(SILENT)?;
                continue;
            };
            asked = false;
            if let Message::Text(text) = message.context(SILENT)?.ok().context(SILENT)? {
                for change in heard(&mut all, &serde_json::from_str(&text).unwrap_or_default()) {
                    tx.send(change).await?;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::added, *};

    fn device(of: &str, services: Value) -> Value {
        json!({"kind": "device#item", "deviceId": "173e3b45", "deviceType": format!("cloud.smarthq.device.{of}"), "nickname": "Mine", "presence": "ONLINE", "services": services})
    }
    /// A service with short names, as `<service>/<domain>/<part>`.
    fn part(names: &str, commands: &[&str], state: Value, config: Value) -> Value {
        let n: Vec<&str> = names.split('/').collect();
        let commands: Vec<String> = commands.iter().map(|c| format!("cloud.smarthq.command.{c}")).collect();
        json!({"serviceType": format!("cloud.smarthq.service.{}", n[0]), "domainType": format!("cloud.smarthq.domain.{}", n[1]), "serviceDeviceType": format!("cloud.smarthq.device.{}", n[2]),
            "supportedCommands": commands, "state": state, "config": config})
    }

    #[test]
    fn a_dryer_and_a_dishwasher() {
        let cycle = json!({"cycle": "cloud.smarthq.type.laundry.cycle.cottons", "runStatus": "cloud.smarthq.type.runstatus.running.480p"});
        let d = device(
            "dryer",
            json!([
                part("laundry.state.v1/laundry/dryer", &[], cycle, json!({})),
                part("cycletimer/laundry/dryer", &[], json!({"secondsRemaining": 3468}), json!({})),
                part("trigger/start/dryer", &["trigger.do"], json!({"disabled": true}), json!({})),
                part("trigger/factory.reset/dryer", &["trigger.do"], json!({}), json!({}))
            ]),
        );
        let t = thing(&d).unwrap();
        assert_eq!(
            (t.kind.as_str(), Value::Object(t.state.clone())),
            ("dryer", json!({"status": "running", "program": "cottons", "remaining": 58.0}))
        );
        assert_eq!(t.caps.iter().find(|c| c.id == "action").unwrap().options, ["start"]);

        let commands = ["dishwasher.state.v1.start", "dishwasher.state.v1.stop"];
        let d = device(
            "dishwasher",
            json!([part(
                "dishwasher.state.v1/dishwasher/dishwasher",
                &commands,
                json!({"runStatus": "cloud.smarthq.type.runstatus.endofcycle"}),
                json!({})
            )]),
        );
        let t = thing(&d).unwrap();
        assert_eq!(t.state["status"], "done");
        let mut want = json!({"kind": "service#command", "deviceId": "173e3b45", "serviceType": "cloud.smarthq.service.dishwasher.state.v1", "domainType": "cloud.smarthq.domain.dishwasher",
            "serviceDeviceType": "cloud.smarthq.device.dishwasher", "command": {"commandType": "cloud.smarthq.command.dishwasher.state.v1.start"}});
        assert_eq!(order(&added(&t), "action", &json!("start")).unwrap(), want);
        want["command"]["commandType"] = json!("cloud.smarthq.command.dishwasher.state.v1.stop");
        assert_eq!(order(&added(&t), "action", &json!("stop")).unwrap(), want);
        assert!(thing(&json!({"deviceId": "../x"})).is_none() && thing(&Value::Null).is_none());
    }

    #[test]
    fn an_air_conditioner_that_is_switched_on_elsewhere() {
        let state = json!({"on": false, "mode": "cloud.smarthq.type.thermostatmode.cool", "fanSpeed": "cloud.smarthq.type.fanspeed.low", "coolFahrenheit": 72});
        let modes = ["cool", "fanonly", "cool.energysaver"].map(|m| format!("cloud.smarthq.type.thermostatmode.{m}"));
        let config = json!({"supportedModes": modes, "supportedFanSpeeds": ["cloud.smarthq.type.fanspeed.low", "cloud.smarthq.type.fanspeed.high"], "coolFahrenheitMinimum": 64, "coolFahrenheitMaximum": 86});
        let mut all = vec![device(
            "airconditioner",
            json!([
                part("toggle/power/airconditioner", &["toggle.set"], json!({"on": false}), json!({})),
                part("thermostat.v1/thermostat/airconditioner", &["thermostat.v1.set"], state, config),
                part("temperature/indoor.ambient/airconditioner", &[], json!({"fahrenheit": 77}), json!({}))
            ]),
        )];
        let t = thing(&all[0]).unwrap();
        assert_eq!(
            Value::Object(t.state.clone()),
            json!({"on": false, "mode": "cool", "fan_mode": "low", "target_temperature": 22.2, "temperature": 25.0})
        );
        let d = added(&t);
        assert_eq!(
            order(&d, "mode", &json!("eco")).unwrap()["command"],
            json!({"commandType": "cloud.smarthq.command.thermostat.v1.set", "mode": "cloud.smarthq.type.thermostatmode.cool.energysaver"})
        );
        assert_eq!(order(&d, "target_temperature", &json!(20)).unwrap()["command"]["coolFahrenheit"], 68);
        assert_eq!(order(&d, "on", &json!(true)).unwrap()["command"], json!({"commandType": "cloud.smarthq.command.toggle.set", "on": true}));

        // Without the command it can only be looked at.
        let mut deaf = all[0].clone();
        deaf["services"][1]["supportedCommands"] = json!([]);
        assert!(thing(&deaf).unwrap().caps.iter().all(|c| c.writable == (c.id == "on")));

        let said = json!({"kind": "pubsub#service", "deviceId": "173e3b45", "deviceType": "cloud.smarthq.device.airconditioner", "serviceType": "cloud.smarthq.service.toggle",
            "domainType": "cloud.smarthq.domain.power", "serviceDeviceType": "cloud.smarthq.device.airconditioner", "config": {}, "state": {"on": true}, "statePrevious": {"on": false}});
        assert!(
            matches!(&heard(&mut all, &said)[..], [Change::Says { key, state }] if key == "173e3b45" && Value::Object(state.clone()) == json!({"on": true}))
        );
        assert!(heard(&mut all, &said).is_empty() && matches!(heard(&mut all, &json!({"kind": "pubsub#presence"}))[..], [Change::Look]));
    }
}
