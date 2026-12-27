//! Viessmann boilers, heat pumps, ViCare radiator thermostats and room sensors through the maker's cloud:
//! https://developer.viessmann-climatesolutions.com/start/faq.html (sign-in, limits). The page with the list of features needs
//! a browser, so names of features and commands come from https://github.com/openviess/PyViCare (Apache-2.0), facts only.
//! The free plan allows 1450 questions in 24 hours; one brings everything behind a gateway.
use super::*;
use base64::prelude::*;
use std::collections::BTreeMap;

pub struct Viessmann {
    login: String,
    api: String,
    /// Since when a sum lacks one of its counters.
    short: Mutex<HashMap<String, Instant>>,
}
impl Default for Viessmann {
    fn default() -> Self {
        let (login, api) = ("https://iam.viessmann-climatesolutions.com/idp/v3", "https://api.viessmann-climatesolutions.com/iot/v2");
        Self { login: login.into(), api: api.into(), short: Mutex::default() }
    }
}

/// What one device says: its features by name.
struct Said<'a>(HashMap<&'a str, &'a Value>);

impl Said<'_> {
    fn get(&self, feature: &str, property: &str) -> &Value {
        self.0.get(feature).map_or(&Value::Null, |f| &f["properties"][property]["value"])
    }
    fn number(&self, feature: &str, property: &str) -> Option<f64> {
        self.get(feature, property).as_f64().map(|v| (v * 100.).round() / 100.)
    }
    /// The parameters of a command that can be given now.
    fn command(&self, feature: &str, command: &str) -> Option<&Value> {
        let one = &self.0.get(feature)?["commands"][command];
        (one["isExecutable"] == true).then_some(&one["params"])
    }
    /// Used since New Year, for heating and hot water together, and the counters that are in this sum. New boilers sum it up, older
    /// ones list the years.
    fn used(&self, what: &str, unit: &str) -> Option<(f64, Vec<String>)> {
        let list = |way: &str, parts: &[&str], of: &dyn Fn(&str) -> Option<f64>| {
            let all: Vec<_> = parts.iter().filter_map(|p| Some((of(p)?, format!("{way}{p}")))).collect();
            let sum = all.iter().map(|(n, _)| n).sum::<f64>();
            (!all.is_empty()).then(|| ((sum * 1000.).round() / 1000., all.into_iter().map(|(_, name)| name).collect()))
        };
        let new = |part: &str| {
            let name = format!("heating.{what}.consumption.summary.{part}");
            let year = &self.0.get(name.as_str())?["properties"]["currentYear"];
            year["value"].as_f64().filter(|_| year["unit"] == unit)
        };
        let old = |part: &str| {
            let one = &self.0.get(format!("heating.{what}.consumption.{part}").as_str())?["properties"];
            one["year"]["value"][0].as_f64().filter(|_| one["year"]["unit"] == unit || one["unit"]["value"] == unit)
        };
        list("summary.", &["heating", "dhw", "cooling"], &new).or_else(|| list("", &["total"], &old)).or_else(|| list("", &["heating", "dhw"], &old))
    }
}

fn named(cap: Capability, name: &str) -> Capability {
    Capability { name: Some(name.into()), ..cap }
}

/// A temperature that can be set, and how: feature, command and what the command calls the number.
fn dial(t: &mut Thing, said: &Said, feature: &str, property: &str, command: &str, param: &str) {
    let mut cap = Capability::number("target_temperature", "°C");
    if let Some(params) = said.command(feature, command) {
        let limits = &params[param]["constraints"];
        (cap.min, cap.max, cap.step) = (limits["min"].as_f64(), limits["max"].as_f64(), limits["stepping"].as_f64());
        cap.writable = true;
        t.config.insert("dial".into(), json!([feature, command, param]));
    }
    t.says(cap, said.number(feature, property));
}

/// `words` are theirs and ours; what has none is shown as it is.
fn modes(t: &mut Thing, said: &Said, feature: &str, words: &[(&str, &str)]) {
    let params = said.command(feature, "setMode");
    let mut theirs: Vec<&str> =
        params.map(|p| &p["mode"]["constraints"]["enum"]).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    let now = said.get(feature, "value").as_str();
    // Where heating alone is possible too, both of them cannot be called the same.
    let both = theirs.contains(&"heating");
    let word = |m: &str| words.iter().find(|w| w.0 == m && !(both && m == "dhwAndHeating")).map_or(m, |w| w.1).to_string();
    let writable = !theirs.is_empty();
    theirs.extend(now.filter(|m| !theirs.contains(m)));
    let cap = Capability { writable, options: theirs.iter().map(|m| word(m)).collect(), ..Capability::list("mode", "enum", &[]) };
    t.says(cap, now.map(word));
    t.config.extend([("modes".into(), theirs.iter().map(|m| (word(m), json!(m))).collect()), ("mode".into(), json!(feature))]);
}

const CIRCUIT: [(&str, &str); 4] = [("standby", "off"), ("heating", "heat"), ("cooling", "cool"), ("dhwAndHeating", "heat")];

fn boiler(key: &str, name: &str, said: &Said) -> Thing {
    let mut t = Thing::new(key, name, "boiler");
    let n = Capability::number;
    let first = |features: &[&str]| features.iter().find_map(|f| said.number(f, "value"));
    let tank = first(&["heating.dhw.sensors.temperature.dhwCylinder", "heating.dhw.sensors.temperature.hotWaterStorage"]);
    t.says(n("water_temperature", "°C"), tank);
    dial(&mut t, said, "heating.dhw.temperature.main", "value", "setTargetTemperature", "temperature");
    modes(&mut t, said, "heating.dhw.operating.modes.active", &[]);
    let now = "heating.dhw.oneTimeCharge";
    let boost =
        Capability { writable: said.0.get(now).is_some_and(|f| f["commands"]["activate"].is_object()), ..Capability::bool("hot_water_boost") };
    t.says(named(boost, "More hot water"), said.get(now, "active").as_bool());
    t.says(named(n("outdoor_temperature", "°C"), "Outdoor temperature"), first(&["heating.sensors.temperature.outside"]));
    let flow = first(&["heating.boiler.sensors.temperature.commonSupply", "heating.secondaryCircuit.sensors.temperature.supply"]);
    t.says(named(n("supply_temperature", "°C"), "Flow temperature"), flow);
    t.says(named(n("return_temperature", "°C"), "Return temperature"), first(&["heating.sensors.temperature.return"]));
    t.says(named(Capability::bool("burner"), "Burner"), said.get("heating.burners.0", "active").as_bool());
    t.says(named(n("heating_power", "%"), "Heating power"), first(&["heating.burners.0.modulation"]));
    t.says(named(Capability::bool("compressor"), "Compressor"), said.get("heating.compressors.0", "active").as_bool());
    t.says(named(n("water_pressure", "bar"), "Water pressure"), first(&["heating.sensors.pressure.supply"]));
    // A machine with both is a hybrid, and what burns something stays a boiler.
    if t.state.contains_key("compressor") && !t.state.contains_key("burner") {
        t.kind = "heat_pump".into()
    }
    for (cap, used) in [(n("energy", "kWh"), said.used("power", "kilowattHour")), (n("gas", "m³"), said.used("gas", "cubicMeter"))] {
        let Some((sum, counters)) = used else { continue };
        t.config.insert(format!("{}_of", cap.id), json!(counters));
        t.says(cap, sum);
    }
    t
}

fn circuit(key: &str, i: &str, said: &Said) -> Thing {
    let at = |rest: &str| format!("heating.circuits.{i}{rest}");
    let name = said.get(&at(""), "name").as_str().filter(|n| !n.is_empty()).map_or_else(|| "Heating circuit".into(), String::from);
    let mut t = Thing::new(format!("{key}:c{i}"), name, "thermostat");
    let n = Capability::number;
    modes(&mut t, said, &at(".operating.modes.active"), &CIRCUIT);
    let program = said.get(&at(".operating.programs.active"), "value").as_str().filter(|p| plain(p));
    if let Some(p) = program {
        dial(&mut t, said, &at(&format!(".operating.programs.{p}")), "temperature", "setTemperature", "targetTemperature");
    }
    // One without a temperature must not leave the dial of the one before, which would go on changing that.
    t.config.entry("dial").or_insert(Value::Null);
    t.state.entry("target_temperature").or_insert(Value::Null);
    t.says(Capability { kind: "text".into(), ..n("program", "") }, program);
    t.says(n("temperature", "°C"), said.number(&at(".sensors.temperature.room"), "value"));
    t.says(named(n("supply_temperature", "°C"), "Flow temperature"), said.number(&at(".sensors.temperature.supply"), "value"));
    t
}

fn room(key: &str, model: &str, said: &Said) -> Thing {
    let valve = said.0.contains_key("trv.temperature");
    let name = said.get("device.name", "name").as_str().filter(|n| !n.is_empty()).unwrap_or(model);
    let mut t = Thing::new(key, name, if valve { "thermostat" } else { "climate_sensor" });
    let n = Capability::number;
    dial(&mut t, said, "trv.temperature", "value", "setTargetTemperature", "temperature");
    t.says(n("temperature", "°C"), said.number("device.sensors.temperature", "value"));
    t.says(n("humidity", "%"), said.number("device.sensors.humidity", "value"));
    t.says(named(n("valve", "%"), "Valve opening"), said.number("trv.valve.position", "position"));
    t.says(n("battery", "%"), said.number("device.power.battery", "level"));
    t
}

/// Everything behind one gateway. `models` are its devices as the list of installations has them.
fn things(installation: &str, gateway: &str, models: &Value, answer: &Value) -> Vec<Thing> {
    let mut devices: BTreeMap<&str, Said> = BTreeMap::new();
    for f in answer["data"].as_array().into_iter().flatten().take(5000).filter(|f| f["isEnabled"] != false) {
        if let (Some(name), Some(d)) = (f["feature"].as_str(), f["deviceId"].as_str().filter(|d| plain(d))) {
            devices.entry(d).or_insert_with(|| Said(HashMap::new())).0.insert(name, f);
        }
    }
    let mut out = vec![];
    for (id, said) in devices.iter().take(100) {
        let model = models.as_array().into_iter().flatten().find(|d| d["id"] == *id).and_then(|d| d["modelId"].as_str());
        let key = format!("{gateway}:{id}");
        let mut own = vec![];
        if said.0.keys().any(|f| f.starts_with("heating.")) {
            own.push(boiler(&key, model.unwrap_or("Viessmann"), said));
            let circuits = said.get("heating.circuits", "enabled").as_array().into_iter().flatten().filter_map(Value::as_str);
            own.extend(circuits.filter(|i| plain(i)).take(8).map(|i| circuit(&key, i, said)));
        } else {
            own.push(room(&key, model.unwrap_or("Viessmann"), said));
        }
        for mut t in own.into_iter().filter(|t| !t.caps.is_empty()) {
            t.model = model.map(|m| format!("Viessmann {m}"));
            t.config.extend([("installation", installation), ("gateway", gateway), ("device", id)].map(|(k, v)| (k.into(), json!(v))));
            out.push(t);
        }
    }
    out
}

/// Feature, command and its parameters.
fn order(d: &Device, cap: &str, value: &Value) -> Result<(String, String, Value)> {
    let text = |v: &Value| v.as_str().map(String::from).context(GONE);
    let c = &d.config;
    Ok(match cap {
        "target_temperature" => {
            (text(&c["dial"][0]).context(NO_WARMTH)?, text(&c["dial"][1])?, Value::Object(Map::from_iter([(text(&c["dial"][2])?, value.clone())])))
        }
        "mode" => (text(&c["mode"])?, "setMode".into(), json!({"mode": text(&c["modes"][value.as_str().context(GONE)?])?})),
        "hot_water_boost" => ("heating.dhw.oneTimeCharge".into(), if *value == true { "activate" } else { "deactivate" }.into(), json!({})),
        _ => bail!(GONE),
    })
}

const AWAY: &str = "The heating is not connected to the internet right now.";

/// Their errors carry the reason inside.
async fn ask_it(link: &Link, request: RequestBuilder) -> Result<Value> {
    let (status, body) = answer(request.bearer_auth(link.get("access"))).await?;
    let said: Value = serde_json::from_slice(&body).unwrap_or_default();
    match said["errorType"].as_str() {
        Some("DEVICE_COMMUNICATION_ERROR") => bail!(AWAY),
        Some("PACKAGE_NOT_PAID_FOR") => bail!("Viessmann gives this only with a paid plan."),
        _ => good(status, body).map(|_| said),
    }
}

impl Viessmann {
    /// Leaves out a sum that lacks a counter it had before, which mostly is back in a moment. One that stays away for a day is gone,
    /// and the sum begins anew without it.
    fn whole(&self, d: &Device, t: &mut Thing) {
        for cap in ["energy", "gas"] {
            let (of, name) = (format!("{cap}_of"), format!("{} {cap}", d.key));
            let now = t.config.get(&of).and_then(Value::as_array).cloned().unwrap_or_default();
            let (still, gone): (Vec<_>, Vec<_>) = d.config[&of].as_array().into_iter().flatten().partition(|c| now.contains(c));
            let mut short = self.short.lock().unwrap();
            // With none of them left it is counted in another way now.
            if still.is_empty() || gone.is_empty() {
                short.remove(&name);
            } else if short.entry(name).or_insert_with(Instant::now).elapsed() < Duration::from_secs(86_400) {
                t.state.remove(cap);
                t.config.remove(&of);
            }
        }
    }
    async fn token(&self, http: &Client, link: &Link, form: &[(&str, &str)]) -> Result<Map<String, Value>> {
        let me = [("client_id", link.get("client"))];
        renewed(http.post(format!("{}/token", self.login)).form(&[&me, form].concat())).await
    }
    async fn gateway(&self, http: &Client, link: &Link, installation: &str, gateway: &str, models: &Value) -> Result<Vec<Thing>> {
        ensure!(plain(installation) && plain(gateway), GONE);
        let url = format!("{}/features/installations/{installation}/gateways/{gateway}/features?includeDevicesFeatures=true", self.api);
        match ask_it(link, http.get(url)).await {
            Ok(a) => Ok(things(installation, gateway, models, &a)),
            Err(e) if e.to_string() == AWAY => Ok(vec![]),
            Err(e) => Err(e),
        }
    }
}

#[async_trait]
impl Maker for Viessmann {
    fn about(&self) -> About {
        let needs = vec![ask("client", "Client ID"), ask("redirect", "Return address")];
        About { id: "viessmann", name: "Viessmann ViCare", cloud: true, kind: "boiler", needs, mdns: None }
    }
    async fn connect(&self, _: &Client, link: &Link) -> Result<Step> {
        // PKCE (RFC 7636): whoever sees the code in the return address can do nothing without this.
        let verifier = hex::encode(rand::random::<[u8; 32]>());
        let query = [
            ("response_type", "code"),
            ("client_id", link.get("client")),
            ("redirect_uri", link.get("redirect")),
            ("scope", "IoT User offline_access"),
            ("code_challenge", &BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier))),
            ("code_challenge_method", "S256"),
            ("state", &link.id),
        ];
        let url = reqwest::Url::parse_with_params(&format!("{}/authorize", self.login), query)?;
        Ok(Step::Agree { url: url.into(), code: None, keys: Map::from_iter([("verifier".into(), json!(verifier))]) })
    }
    async fn finish(&self, http: &Client, link: &Link, code: &str) -> Result<Option<Map<String, Value>>> {
        let (redirect, verifier) = (link.get("redirect"), link.get("verifier"));
        let form = [("grant_type", "authorization_code"), ("code", code), ("redirect_uri", redirect), ("code_verifier", verifier)];
        self.token(http, link, &form).await.map(Some)
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        self.token(http, link, &[("grant_type", "refresh_token"), ("refresh_token", link.get("refresh"))]).await
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = ask_it(link, http.get(format!("{}/equipment/installations?includeGateways=true", self.api))).await?;
        let mut out = vec![];
        for home in all["data"].as_array().into_iter().flatten().take(10) {
            let id = home["id"].as_i64().map(|n| n.to_string()).unwrap_or_default();
            for g in home["gateways"].as_array().into_iter().flatten().take(10) {
                out.extend(self.gateway(http, link, &id, g["serial"].as_str().unwrap_or_default(), &g["devices"]).await?);
            }
        }
        Ok(out)
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let at = |d: &Device| Some((d.config["installation"].as_str()?.to_string(), d.config["gateway"].as_str()?.to_string()));
        let mut out = vec![];
        for (home, gateway) in devices.iter().filter_map(at).collect::<HashSet<_>>() {
            out.extend(self.gateway(http, link, &home, &gateway, &Value::Null).await?);
        }
        for t in &mut out {
            if let Some(d) = devices.iter().find(|d| d.key == t.key) {
                self.whole(d, t)
            }
        }
        Ok(out)
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let id = |k: &str| d.config[k].as_str().filter(|id| plain(id)).context(GONE);
        let (feature, command, body) = order(d, cap, value)?;
        let place = format!("installations/{}/gateways/{}/devices/{}", id("installation")?, id("gateway")?, id("device")?);
        let url = format!("{}/features/{place}/features/{feature}/commands/{command}", self.api);
        ask_it(link, http.post(url).header("accept", "application/vnd.siren+json").json(&body)).await.map(drop)
    }
    /// 480 questions a day for a gateway, so three of them fit in.
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(180)
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::added, *};
    use axum::{
        Json, Router,
        http::Uri,
        routing::{get, post},
    };

    fn feature(device: &str, name: &str, properties: Value, commands: Value) -> Value {
        let properties: Map<_, _> = properties.as_object().unwrap().iter().map(|(k, v)| (k.clone(), json!({"value": v}))).collect();
        json!({"feature": name, "deviceId": device, "isEnabled": true, "properties": properties, "commands": commands})
    }
    fn dial(command: &str, param: &str, min: i64, max: i64) -> Value {
        json!({command: {"isExecutable": true, "params": {param: {"constraints": {"min": min, "max": max, "stepping": 1}}}}})
    }
    fn modes(all: &[&str]) -> Value {
        json!({"setMode": {"isExecutable": true, "params": {"mode": {"constraints": {"enum": all}}}}})
    }
    fn house() -> Value {
        let mut year = feature("0", "heating.power.consumption.summary.dhw", json!({}), json!({}));
        year["properties"]["currentYear"] = json!({"unit": "kilowattHour", "value": 100.1});
        let mut more = feature("0", "heating.power.consumption.summary.heating", json!({}), json!({}));
        more["properties"]["currentYear"] = json!({"unit": "kilowattHour", "value": 900.2});
        json!({"data": [
            feature("0", "heating.sensors.temperature.outside", json!({"value": 4.5}), json!({})),
            feature("0", "heating.dhw.sensors.temperature.dhwCylinder", json!({"value": 47.8}), json!({})),
            feature("0", "heating.dhw.temperature.main", json!({"value": 50}), dial("setTargetTemperature", "temperature", 10, 60)),
            feature("0", "heating.dhw.operating.modes.active", json!({"value": "efficient"}), modes(&["efficient", "off"])),
            feature("0", "heating.dhw.oneTimeCharge", json!({"active": false}), json!({"activate": {"isExecutable": true, "params": {}}})),
            feature("0", "heating.compressors.0", json!({"active": true}), json!({})),
            feature("0", "heating.burners.0", json!({}), json!({})),
            feature("0", "heating.gas.consumption.total", json!({"unit": "cubicMeter", "year": [321.5, 900]}), json!({})),
            year,
            more,
            feature("0", "heating.circuits", json!({"enabled": ["0", "../1"]}), json!({})),
            feature("0", "heating.circuits.0", json!({"name": "Ground floor"}), json!({})),
            feature("0", "heating.circuits.0.operating.modes.active", json!({"value": "dhwAndHeating"}), modes(&["standby", "dhw", "dhwAndHeating"])),
            feature("0", "heating.circuits.0.operating.programs.active", json!({"value": "normal"}), json!({})),
            feature("0", "heating.circuits.0.operating.programs.normal", json!({"temperature": 21}), dial("setTemperature", "targetTemperature", 3, 37)),
            feature("zigbee-01", "device.name", json!({"name": "Study"}), json!({})),
            feature("zigbee-01", "trv.temperature", json!({"value": 20.5}), dial("setTargetTemperature", "temperature", 8, 30)),
            feature("zigbee-01", "device.power.battery", json!({"level": 70}), json!({})),
            {"feature": "gateway.wifi", "properties": {}}, 7]})
    }

    #[test]
    fn a_heat_pump_its_circuit_and_a_radiator() {
        let all = things("12", "99", &json!([{"id": "0", "modelId": "Vitocal"}]), &house());
        let short: Vec<_> = all.iter().map(|t| (t.key.as_str(), t.name.as_str(), t.kind.as_str(), Value::Object(t.state.clone()))).collect();
        let pump = json!({"outdoor_temperature": 4.5, "water_temperature": 47.8, "target_temperature": 50., "mode": "efficient", "hot_water_boost": false,
            "compressor": true, "gas": 321.5, "energy": 1000.3});
        let floor = json!({"mode": "heat", "program": "normal", "target_temperature": 21.});
        let study = json!({"target_temperature": 20.5, "battery": 70.});
        let expected = [
            ("99:0", "Vitocal", "heat_pump", pump),
            ("99:0:c0", "Ground floor", "thermostat", floor),
            ("99:zigbee-01", "Study", "thermostat", study),
        ];
        assert_eq!(short, expected);
        let of = |i: usize, cap: &str, v: Value| {
            let (feature, command, body) = order(&added(&all[i]), cap, &v).unwrap();
            format!("{feature} {command} {body}")
        };
        assert_eq!(of(0, "target_temperature", json!(52)), r#"heating.dhw.temperature.main setTargetTemperature {"temperature":52}"#);
        assert_eq!(of(0, "hot_water_boost", json!(true)), "heating.dhw.oneTimeCharge activate {}");
        assert_eq!(of(1, "target_temperature", json!(22)), r#"heating.circuits.0.operating.programs.normal setTemperature {"targetTemperature":22}"#);
        assert_eq!(of(1, "mode", json!("off")), r#"heating.circuits.0.operating.modes.active setMode {"mode":"standby"}"#);
        assert_eq!(of(1, "mode", json!("heat")), r#"heating.circuits.0.operating.modes.active setMode {"mode":"dhwAndHeating"}"#);
        assert!(order(&added(&all[2]), "mode", &json!("off")).is_err());

        // With a burner, alone or beside a compressor, it is a boiler.
        let mut hybrid = house();
        hybrid["data"].as_array_mut().unwrap().push(feature("0", "heating.burners.0", json!({"active": false}), json!({})));
        assert_eq!(things("12", "99", &json!([{"id": "0"}]), &hybrid)[0].kind, "boiler");
    }

    #[tokio::test]
    async fn the_code_is_worth_nothing_without_the_verifier() {
        let asked = Arc::new(Mutex::new(vec![]));
        let (logins, orders) = (asked.clone(), asked.clone());
        let app = Router::new()
            .route(
                "/token",
                post(move |body: String| async move {
                    logins.lock().unwrap().push(body);
                    Json(json!({"access_token": "a", "refresh_token": "r", "expires_in": 3600}))
                }),
            )
            .route(
                "/equipment/installations",
                get(|| async { Json(json!({"data": [{"id": 12, "gateways": [{"serial": "99", "devices": [{"id": "0", "modelId": "Vitocal"}]}]}]})) }),
            )
            .route("/features/installations/12/gateways/99/features", get(|| async { Json(house()) }))
            .fallback(post(move |uri: Uri, body: String| async move {
                orders.lock().unwrap().push(format!("{uri} {body}"));
                Json(json!({"statusCode": 400, "errorType": "PACKAGE_NOT_PAID_FOR"}))
            }));
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}", server.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(server, app).await });
        let (maker, http) = (Viessmann { login: at.clone(), api: at, ..Default::default() }, Client::new());
        let answers = [("client", "me"), ("redirect", "https://hub.local/agreed")].map(|(k, v)| (k.into(), json!(v)));
        let mut link = Link { id: "l1".into(), answers: Map::from_iter(answers), ..Default::default() };
        let Step::Agree { url, code: None, keys } = maker.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys = keys;
        let verifier = link.get("verifier").to_string();
        assert!(url.contains(&format!("code_challenge={}", BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier)))) && !url.contains(&verifier));
        link.keys = maker.finish(&http, &link, "c0de").await.unwrap().unwrap();
        maker.renew(&http, &link).await.unwrap();
        let devices: Vec<_> = maker.list(&http, &link).await.unwrap().iter().map(added).collect();
        assert_eq!((devices.len(), maker.read(&http, &link, &devices).await.unwrap().len()), (3, 3));
        let refused = maker.command(&http, &link, &devices[1], "mode", &json!("off")).await.unwrap_err();
        assert_eq!(refused.to_string(), "Viessmann gives this only with a paid plan.");
        let back = "redirect_uri=https%3A%2F%2Fhub.local%2Fagreed";
        let order = "/features/installations/12/gateways/99/devices/0/features/heating.circuits.0.operating.modes.active/commands/setMode";
        let expected = [
            format!("client_id=me&grant_type=authorization_code&code=c0de&{back}&code_verifier={verifier}"),
            "client_id=me&grant_type=refresh_token&refresh_token=r".into(),
            format!(r#"{order} {{"mode":"standby"}}"#),
        ];
        assert_eq!(*asked.lock().unwrap(), expected);
    }

    #[test]
    fn a_sum_waits_for_all_its_counters() {
        let maker = Viessmann::default();
        let says = |without: &str| {
            let mut all = house();
            all["data"].as_array_mut().unwrap().retain(|f| without.is_empty() || !f["feature"].as_str().is_some_and(|name| name.ends_with(without)));
            things("12", "99", &Value::Null, &all).remove(0)
        };
        let of = |d: &Device, mut t: Thing| {
            maker.whole(d, &mut t);
            (t.state.get("energy").cloned(), t.state.get("gas").cloned(), t.config.contains_key("energy_of"))
        };
        let (all, less, gas) = (Some(json!(1000.3)), Some(json!(900.2)), Some(json!(321.5)));
        let d = added(&says(""));
        assert_eq!(of(&d, says("summary.dhw")), (None, gas.clone(), false));
        assert_eq!(of(&d, says("")), (all, gas.clone(), true));
        // One that was added before anybody wrote them down.
        assert_eq!(of(&Device { config: json!({}), ..d.clone() }, says("summary.dhw")), (less.clone(), gas.clone(), true));
        of(&d, says("summary.dhw"));
        maker.short.lock().unwrap().values_mut().for_each(|at| *at -= Duration::from_secs(86_400));
        assert_eq!(of(&d, says("summary.dhw")), (less, gas, true), "it does not come back");
    }

    #[test]
    fn a_programme_without_a_temperature_does_not_change_the_one_before() {
        let circuit = |house: &Value| things("12", "99", &Value::Null, house).remove(1);
        let mut d = added(&circuit(&house()));
        assert!(order(&d, "target_temperature", &json!(22)).is_ok());
        let mut other = house();
        for f in other["data"].as_array_mut().unwrap().iter_mut().filter(|f| f["feature"] == "heating.circuits.0.operating.programs.active") {
            f["properties"]["value"]["value"] = json!("standby");
        }
        let t = circuit(&other);
        assert_eq!(t.state.get("target_temperature"), Some(&Value::Null));
        d.config.as_object_mut().unwrap().extend(t.config);
        assert_eq!(order(&d, "target_temperature", &json!(22)).unwrap_err().to_string(), NO_WARMTH);
    }

    #[tokio::test]
    async fn a_heating_that_is_not_connected_right_now() {
        let (at, _) = super::super::tests::maker(|_, q| match q {
            q if q.starts_with("GET /equipment/installations") => json!({"data": [{"id": 12, "gateways": [{"serial": "99", "devices": []}]}]}),
            q if q.contains("/gateways/99/") => json!({"errorType": "DEVICE_COMMUNICATION_ERROR"}),
            _ => json!(500),
        })
        .await;
        let (maker, http, link) = (Viessmann { login: at.clone(), api: at, ..Default::default() }, Client::new(), Link::default());
        assert!(maker.list(&http, &link).await.unwrap().is_empty());
        let of = |gateway: &str| {
            let mut d = added(&Thing::new("k", "", "boiler"));
            d.config =
                json!({"installation": "12", "gateway": gateway, "device": "0", "modes": {"off": "standby"}, "mode": "m", "dial": ["f", "c", "p"]});
            d
        };
        assert!(maker.read(&http, &link, &[of("99")]).await.unwrap().is_empty(), "it counts as offline, and the link goes on");
        assert!(maker.read(&http, &link, &[of("98")]).await.is_err());
        assert_eq!(maker.command(&http, &link, &of("99"), "target_temperature", &json!(20)).await.unwrap_err().to_string(), AWAY);
        assert!(maker.command(&http, &link, &of("99"), "dance", &json!(20)).await.is_err());
    }
}
