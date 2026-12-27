//! Daikin Onecta, the maker's cloud for Europe: https://developer.cloud.daikineurope.com
//! The portal opens only after a sign-in; its pages were read in the copies kept at
//! https://github.com/jwillemsen/daikin_onecta/tree/master/docs/onecta-api (fan direction, sensors), and the envelope of
//! the list of devices in the test data there. Facts only, that project is under the GPL.
//! An app of the owner may ask 200 times a day (some say 150): 144 questions are left to the clock.
use super::*;

pub struct Daikin {
    login: String,
    api: String,
    sent: Sent,
}
impl Default for Daikin {
    fn default() -> Self {
        Self {
            login: "https://idp.onecta.daikineurope.com/v1/oidc".into(),
            api: "https://api.onecta.daikineurope.com/v1".into(),
            sent: Sent::default(),
        }
    }
}

const SCOPE: &str = "openid onecta:basic.integration offline_access";
const MODES: [(&str, &str); 5] = [("auto", "auto"), ("heating", "heat"), ("cooling", "cool"), ("dry", "dry"), ("fanOnly", "fan_only")];

/// Rare modes keep the maker's names.
fn word(theirs: &str) -> &str {
    MODES.iter().find(|m| m.0 == theirs).map_or(theirs, |m| m.1)
}
fn theirs(word: &str) -> &str {
    MODES.iter().find(|m| m.1 == word).map_or(word, |m| m.0)
}
fn texts(v: &Value) -> Vec<&str> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

/// What an address is made of has to be harmless.
fn plain(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')))
}

fn thing(gateway: &Value, point: &Value) -> Option<Thing> {
    let (id, part) = (plain(&gateway["id"])?, plain(&point["embeddedId"])?);
    let operation = point["operationMode"]["value"].as_str().unwrap_or_default();
    let mut modes = vec!["off"];
    modes.extend(texts(&point["operationMode"]["values"]).into_iter().map(word));
    let of = &point["temperatureControl"]["value"]["operationModes"][operation]["setpoints"];
    let target = wished(of);
    let air = ["cool", "dry", "fan_only"].iter().any(|m| modes.contains(m)) && target != Some("leavingWaterTemperature");
    // An Altherma warms water for the floor, whatever it is told to keep.
    let water = target == Some("leavingWaterTemperature") || point["sensoryData"]["value"]["leavingWaterTemperature"].is_object();
    let kind = match air {
        _ if water => "heat_pump",
        true => "ac",
        false => "thermostat",
    };
    let name = point["name"]["value"].as_str().filter(|n| !n.is_empty()).unwrap_or("Daikin");
    let mut t = Thing::new(format!("{id}:{part}"), name, kind);
    t.model = gateway["deviceModel"].as_str().map(|m| format!("Daikin {m}"));
    t.online = gateway["isCloudConnectionUp"]["value"] != false;
    let on = point["onOffMode"]["value"] == "on";
    t.says(Capability::list("mode", "enum", &modes).writable(), if on { word(operation) } else { "off" });
    if let Some(name) = target {
        let one = &of[name];
        let cap = Capability::number("target_temperature", "°C");
        let cap = Capability { min: one["minValue"].as_f64(), max: one["maxValue"].as_f64(), step: one["stepValue"].as_f64(), ..cap };
        t.says(Capability { writable: one["settable"] == true, ..cap }, one["value"].clone());
    } else {
        // It must not go on showing the one for cooling.
        t.state.insert("target_temperature".into(), Value::Null);
    }
    let fan = &point["fanControl"]["value"]["operationModes"][operation];
    let (speed, fixed) = (&fan["fanSpeed"]["currentMode"], &fan["fanSpeed"]["modes"]["fixed"]);
    let mut speeds: Vec<String> = vec![];
    for s in texts(&speed["values"]) {
        match s {
            // Its speeds have numbers.
            "fixed" => {
                speeds.extend((fixed["minValue"].as_u64().unwrap_or(1)..=fixed["maxValue"].as_u64().unwrap_or(0).min(20)).map(|n| n.to_string()))
            }
            s => speeds.push(s.into()),
        }
    }
    if !speeds.is_empty() {
        let now = if speed["value"] == "fixed" { fixed["value"].as_u64().map(|n| n.to_string()) } else { speed["value"].as_str().map(String::from) };
        t.says(Capability { options: speeds, ..Capability::list("fan_mode", "enum", &[]).writable() }, json!(now));
    }
    let blades = |way: &str| {
        let one = &fan["fanDirection"][way]["currentMode"];
        texts(&one["values"]).contains(&"swing").then(|| one["value"].as_str().unwrap_or_default())
    };
    let (up, side) = (blades("vertical"), blades("horizontal"));
    let swings: &[&str] = match (up, side) {
        (Some(_), Some(_)) => &["off", "vertical", "horizontal", "both"],
        (Some(_), None) => &["off", "vertical"],
        (None, Some(_)) => &["off", "horizontal"],
        _ => &[],
    };
    if !swings.is_empty() {
        let now = match (up == Some("swing"), side == Some("swing")) {
            (true, true) => "both",
            (true, _) => "vertical",
            (_, true) => "horizontal",
            _ => "off",
        };
        t.says(Capability::list("swing_mode", "enum", swings).writable(), now);
    }
    let sensors = &point["sensoryData"]["value"];
    let n = Capability::number;
    t.says(n("temperature", "°C"), sensors["roomTemperature"]["value"].clone());
    t.says(n("humidity", "%"), sensors["roomHumidity"]["value"].clone());
    t.says(Capability { name: Some("Outdoor temperature".into()), ..n("outdoor_temperature", "°C") }, sensors["outdoorTemperature"]["value"].clone());
    t.says(
        Capability { name: Some("Flow temperature".into()), ..n("supply_temperature", "°C") },
        sensors["leavingWaterTemperature"]["value"].clone(),
    );
    // The limits and choices of every mode, for the moment after it was told another one.
    let all = ["embeddedId", "name", "onOffMode", "operationMode", "temperatureControl", "fanControl"];
    let all = Map::from_iter(all.map(|k| (k.to_string(), point[k].clone())));
    let known = [("gateway", json!(id)), ("part", json!(part)), ("point", json!(all))];
    t.config.extend(known.map(|(k, v)| (k.into(), v)));
    Some(t)
}

/// Which of the temperatures of a mode is the one to keep.
fn wished(of: &Value) -> Option<&'static str> {
    ["roomTemperature", "leavingWaterTemperature"].into_iter().find(|t| of[t]["value"].is_number())
}

type Patch = (&'static str, Value);
/// Characteristics to change and what to send for each, and the device as it is before the first and after every one. Each is a request, so what is right already is left out.
fn change(d: &Device, cap: &str, value: &Value) -> Result<(Vec<Patch>, Vec<Value>)> {
    let point = &d.config["point"];
    let said = value.as_str().unwrap_or_default();
    let operation = point["operationMode"]["value"].as_str().unwrap_or_default();
    let (mut out, mut then) = (vec![], vec![point.clone()]);
    let mut set = |name: &'static str, rest: &str, v: Value| {
        let path = if rest.is_empty() { String::new() } else { format!("/operationModes/{operation}/{rest}") };
        let at = if rest.is_empty() { format!("/{name}/value") } else { format!("/{name}/value{path}/value") };
        let mut next = then[then.len() - 1].clone();
        if let Some(now) = next.pointer_mut(&at) {
            *now = v.clone();
        }
        then.push(next);
        out.push((name, if rest.is_empty() { json!({"value": v}) } else { json!({"path": path, "value": v}) }));
    };
    let fan = &point["fanControl"]["value"]["operationModes"][operation];
    match cap {
        "mode" if said == "off" => set("onOffMode", "", json!("off")),
        "mode" => {
            if theirs(said) != operation {
                set("operationMode", "", json!(theirs(said)));
            }
            if point["onOffMode"]["value"] != "on" {
                set("onOffMode", "", json!("on"));
            }
        }
        "target_temperature" => {
            let name = wished(&point["temperatureControl"]["value"]["operationModes"][operation]["setpoints"]).context(NO_WARMTH)?;
            set("temperatureControl", &format!("setpoints/{name}"), value.clone());
        }
        "fan_mode" => match said.parse::<u64>() {
            Ok(n) => {
                set("fanControl", "fanSpeed/modes/fixed", json!(n));
                if fan["fanSpeed"]["currentMode"]["value"] != "fixed" {
                    set("fanControl", "fanSpeed/currentMode", json!("fixed"));
                }
            }
            Err(_) => set("fanControl", "fanSpeed/currentMode", value.clone()),
        },
        "swing_mode" => {
            for way in ["vertical", "horizontal"] {
                let (swing, now) = ([way, "both"].contains(&said), &fan["fanDirection"][way]["currentMode"]);
                let can = texts(&now["values"]).contains(&"swing");
                // Another mode may have had blades to swing.
                ensure!(!swing || can, "{value} is not an option of “{cap}”");
                if can && (now["value"] == "swing") != swing {
                    set("fanControl", &format!("fanDirection/{way}/currentMode"), json!(if swing { "swing" } else { "stop" }));
                }
            }
        }
        _ => bail!(GONE),
    }
    Ok((out, then))
}

impl Daikin {
    async fn token(&self, http: &Client, link: &Link, form: &[(&str, &str)]) -> Result<Option<Map<String, Value>>> {
        let me = [("client_id", link.get("client")), ("client_secret", link.get("secret"))];
        granted(http.post(format!("{}/token", self.login)).form(&[&me, form].concat())).await
    }
}

#[async_trait]
impl Maker for Daikin {
    fn about(&self) -> About {
        let needs = vec![ask("client", "Client ID"), secret("secret", "Client Secret"), ask("redirect", "Return address")];
        About { id: "daikin", name: "Daikin Onecta", cloud: true, kind: "ac", needs, mdns: None }
    }
    async fn connect(&self, _: &Client, link: &Link) -> Result<Step> {
        let query = [
            ("response_type", "code"),
            ("client_id", link.get("client")),
            ("redirect_uri", link.get("redirect")),
            ("scope", SCOPE),
            ("state", &link.id),
        ];
        let url = reqwest::Url::parse_with_params(&format!("{}/authorize", self.login), query)?;
        Ok(Step::Agree { url: url.into(), code: None, keys: Map::new() })
    }
    async fn finish(&self, http: &Client, link: &Link, code: &str) -> Result<Option<Map<String, Value>>> {
        self.token(http, link, &[("grant_type", "authorization_code"), ("code", code), ("redirect_uri", link.get("redirect"))]).await
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        self.token(http, link, &[("grant_type", "refresh_token"), ("refresh_token", link.get("refresh"))]).await?.context(SIGN_IN)
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = json(http.get(format!("{}/gateway-devices", self.api)).bearer_auth(link.get("access"))).await?;
        let mut out = vec![];
        for g in all.as_array().into_iter().flatten().take(100) {
            let points = g["managementPoints"].as_array().into_iter().flatten();
            out.extend(points.filter(|p| p["managementPointType"] == "climateControl").filter_map(|p| thing(g, p)));
        }
        Ok(out)
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let id = |k: &str| plain(&d.config[k]).context(GONE);
        let base = format!("{}/gateway-devices/{}/management-points/{}/characteristics", self.api, id("gateway")?, id("part")?);
        let mut refused = Ok(());
        self.sent
            .after(d, "point", async |d| {
                let (all, then) = change(&d, cap, value)?;
                for (i, (name, body)) in all.iter().enumerate() {
                    let answer = bytes(http.patch(format!("{base}/{name}")).bearer_auth(link.get("access")).json(body)).await;
                    if let Err(e) = answer {
                        ensure!(i > 0, e);
                        // What it has taken before that holds all the same.
                        refused = Err(e);
                        return Ok(then[i].clone());
                    }
                }
                Ok(then[all.len()].clone())
            })
            .await?;
        refused
    }
    /// For longer than anybody waits, its cloud goes on telling the mode before.
    fn remembers(&self) -> bool {
        true
    }
    fn becomes(&self, d: &Device, mode: &Value) -> Option<Thing> {
        thing(&json!({"id": d.config["gateway"]}), change(d, "mode", mode).ok()?.1.last()?)
    }
    /// A reading before that would hold for ten minutes.
    fn settles(&self) -> Duration {
        LAG
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(600)
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::added, *};
    use axum::{
        Json, Router,
        extract::Path,
        http::StatusCode,
        routing::{get, patch, post},
    };

    fn gateways() -> Value {
        json!([{"id": "0000-0102", "deviceModel": "dx4", "isCloudConnectionUp": {"value": true}, "managementPoints": [
            {"embeddedId": "gateway", "managementPointType": "gateway"},
            {"embeddedId": "climateControl", "managementPointType": "climateControl", "name": {"value": "Lounge"},
             "onOffMode": {"settable": true, "values": ["on", "off"], "value": "off"},
             "operationMode": {"settable": true, "value": "cooling", "values": ["fanOnly", "cooling", "dry"]},
             "sensoryData": {"value": {"roomTemperature": {"unit": "°C", "value": 25.6}}},
             "fanControl": {"value": {"operationModes": {"cooling": {
                "fanSpeed": {"currentMode": {"value": "auto", "values": ["auto", "fixed"]}, "modes": {"fixed": {"value": 1, "minValue": 1, "maxValue": 3}}},
                "fanDirection": {"vertical": {"currentMode": {"value": "stop", "values": ["stop", "swing", "windNice"]}}}}}}},
             "temperatureControl": {"value": {"operationModes": {"cooling": {"setpoints": {
                "roomTemperature": {"settable": true, "value": 21, "unit": "°C", "stepValue": 0.1, "minValue": 16, "maxValue": 32}}}}}}}]}])
    }

    #[test]
    fn a_management_point_is_an_air_conditioner() {
        let all = gateways();
        let t = thing(&all[0], &all[0]["managementPoints"][1]).unwrap();
        assert_eq!((t.key.as_str(), t.kind.as_str(), t.name.as_str()), ("0000-0102:climateControl", "ac", "Lounge"));
        let state = json!({"mode": "off", "target_temperature": 21, "fan_mode": "auto", "swing_mode": "off", "temperature": 25.6});
        assert_eq!(Value::Object(t.state.clone()), state);
        let cap = |id: &str| t.caps.iter().find(|c| c.id == id).unwrap().clone();
        assert_eq!(
            (cap("mode").options, cap("fan_mode").options),
            (["off", "fan_only", "cool", "dry"].map(String::from).into(), ["auto", "1", "2", "3"].map(String::from).into())
        );
        assert_eq!((cap("target_temperature").min, cap("target_temperature").writable), (Some(16.), true));

        let mut d = added(&t);
        let of = |cap: &str, v: Value| change(&d, cap, &v).unwrap().0;
        assert_eq!(of("mode", json!("cool")), [("onOffMode", json!({"value": "on"}))]);
        assert_eq!(of("mode", json!("dry")), [("operationMode", json!({"value": "dry"})), ("onOffMode", json!({"value": "on"}))]);
        assert_eq!(
            of("target_temperature", json!(22)),
            [("temperatureControl", json!({"path": "/operationModes/cooling/setpoints/roomTemperature", "value": 22}))]
        );
        assert_eq!(of("fan_mode", json!("2")).len(), 2);
        assert_eq!(
            of("swing_mode", json!("vertical")),
            [("fanControl", json!({"path": "/operationModes/cooling/fanDirection/vertical/currentMode", "value": "swing"}))]
        );
        assert!(of("swing_mode", json!("off")).is_empty());
        // Told a moment ago, and not in its answers yet.
        let mut tell = |cap: &str, v: Value| {
            let (all, then) = change(&d, cap, &v).unwrap();
            d.config["point"] = then[all.len()].clone();
            all
        };
        assert_eq!(tell("mode", json!("dry")).len(), 2);
        assert_eq!(tell("mode", json!("cool")), [("operationMode", json!({"value": "cooling"}))]);
        assert_eq!((tell("swing_mode", json!("vertical")).len(), &tell("swing_mode", json!("off"))[0].1["value"]), (1, &json!("stop")));
        assert_eq!((tell("fan_mode", json!("2")).len(), tell("fan_mode", json!("3")).len()), (2, 1));

        let altherma = json!({"embeddedId": "climateControlMainZone", "onOffMode": {"value": "on"}, "operationMode": {"value": "heating", "values": ["heating", "cooling"]},
            "sensoryData": {"value": {"leavingWaterTemperature": {"value": 33}, "outdoorTemperature": {"value": 4}}},
            "temperatureControl": {"value": {"operationModes": {"heating": {"setpoints": {"roomTemperature": {"value": 21}}}}}}});
        let t = thing(&all[0], &altherma).unwrap();
        let state = json!({"mode": "heat", "target_temperature": 21, "outdoor_temperature": 4, "supply_temperature": 33});
        assert_eq!((t.kind.as_str(), Value::Object(t.state)), ("heat_pump", state));
    }

    #[tokio::test]
    async fn from_the_return_address_to_a_command() {
        let asked = Arc::new(Mutex::new(Vec::<String>::new()));
        let (tokens, patches) = (asked.clone(), asked.clone());
        let app = Router::new()
            .route(
                "/token",
                post(move |body: String| async move {
                    tokens.lock().unwrap().push(body);
                    Json(json!({"access_token": "a", "refresh_token": "r", "expires_in": 3600}))
                }),
            )
            .route("/gateway-devices", get(|| async { Json(gateways()) }))
            .route(
                "/gateway-devices/{id}/management-points/{part}/characteristics/{name}",
                patch(move |Path((id, part, name)): Path<(String, String, String)>, body: String| async move {
                    let mut all = patches.lock().unwrap();
                    all.push(format!("{id} {part} {name} {body}"));
                    if all.len() == 9 { StatusCode::BAD_GATEWAY } else { StatusCode::NO_CONTENT }
                }),
            );
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}", server.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(server, app).await });
        let (daikin, http) = (Daikin { login: at.clone(), api: at.clone(), ..Default::default() }, Client::new());
        let answers = [("client", "me"), ("secret", "s"), ("redirect", "https://hub.local/agreed")].map(|(k, v)| (k.into(), json!(v)));
        let mut link = Link { id: "l1".into(), answers: Map::from_iter(answers), ..Default::default() };
        let Step::Agree { url, code: None, .. } = daikin.connect(&http, &link).await.unwrap() else { panic!() };
        let page = "/authorize?response_type=code&client_id=me&redirect_uri=https%3A%2F%2Fhub.local%2Fagreed&scope=openid+onecta%3Abasic.integration+offline_access&state=l1";
        assert_eq!(url, format!("{at}{page}"));
        link.keys = daikin.finish(&http, &link, "c0de").await.unwrap().unwrap();
        daikin.renew(&http, &link).await.unwrap();
        let t = daikin.list(&http, &link).await.unwrap().remove(0);
        let device: Device =
            serde_json::from_value(json!({"id": "d", "name": "", "kind": "ac", "adapter": "daikin", "config": t.config, "capabilities": []}))
                .unwrap();
        daikin.command(&http, &link, &device, "mode", &json!("cool")).await.unwrap();
        daikin.command(&http, &link, &device, "mode", &json!("dry")).await.unwrap();
        daikin.command(&http, &link, &device, "mode", &json!("cool")).await.unwrap();
        // It is known only as it was before all of this.
        daikin.command(&http, &link, &device, "target_temperature", &json!(22)).await.unwrap();
        let caps = |mode: &str| daikin.becomes(&device, &json!(mode)).unwrap().caps.iter().any(|c| c.id == "target_temperature");
        assert_eq!((caps("cool"), caps("dry")), (true, false));
        let expected = [
            "client_id=me&client_secret=s&grant_type=authorization_code&code=c0de&redirect_uri=https%3A%2F%2Fhub.local%2Fagreed",
            "client_id=me&client_secret=s&grant_type=refresh_token&refresh_token=r",
            r#"0000-0102 climateControl onOffMode {"value":"on"}"#,
            r#"0000-0102 climateControl operationMode {"value":"dry"}"#,
            r#"0000-0102 climateControl operationMode {"value":"cooling"}"#,
            r#"0000-0102 climateControl temperatureControl {"path":"/operationModes/cooling/setpoints/roomTemperature","value":22}"#,
        ];
        assert_eq!(*asked.lock().unwrap(), expected);
        // It takes the mode and refuses to go on, and then it is wanted as it was before.
        for (mode, taken) in [("off", true), ("dry", false), ("cool", true)] {
            assert_eq!(daikin.command(&http, &link, &device, "mode", &json!(mode)).await.is_ok(), taken, "{mode}");
        }
        let last: Vec<String> = asked.lock().unwrap()[6..].iter().map(|s| s.replace("0000-0102 climateControl ", "")).collect();
        let (on, off) = (r#"onOffMode {"value":"on"}"#, r#"onOffMode {"value":"off"}"#);
        assert_eq!(last, [off, r#"operationMode {"value":"dry"}"#, on, r#"operationMode {"value":"cooling"}"#, on]);
    }

    #[test]
    fn blades_in_both_directions_and_a_mode_without_a_temperature() {
        let gateway = json!({"id": "g"});
        let of = |up: Option<&str>, side: Option<&str>| {
            let blade = |now: Option<&str>| now.map_or(json!({}), |now| json!({"currentMode": {"value": now, "values": ["stop", "swing"]}}));
            let fan = json!({"fanSpeed": {"currentMode": {"value": "auto", "values": ["auto", "quiet"]}}, "fanDirection": {"vertical": blade(up), "horizontal": blade(side)}});
            let point = json!({"embeddedId": "climateControl", "onOffMode": {"value": "on"}, "operationMode": {"value": "fanOnly", "values": ["fanOnly"]},
                    "fanControl": {"value": {"operationModes": {"fanOnly": fan}}}});
            thing(&gateway, &point).unwrap()
        };
        for (up, side, options, now) in [
            (Some("swing"), Some("swing"), &["off", "vertical", "horizontal", "both"][..], "both"),
            (Some("swing"), Some("stop"), &["off", "vertical", "horizontal", "both"], "vertical"),
            (None, Some("swing"), &["off", "horizontal"], "horizontal"),
            (Some("stop"), None, &["off", "vertical"], "off"),
        ] {
            let t = of(up, side);
            assert_eq!(
                (&t.state["swing_mode"], &t.caps.iter().find(|c| c.id == "swing_mode").unwrap().options[..]),
                (&json!(now), &options.iter().map(|s| s.to_string()).collect::<Vec<_>>()[..])
            );
        }
        let fan = of(Some("stop"), Some("stop"));
        assert_eq!(fan.state.get("target_temperature"), Some(&Value::Null), "that of the mode before is over");
        let d = added(&fan);
        let ways = change(&d, "swing_mode", &json!("both")).unwrap().0;
        assert_eq!(
            ways.iter().map(|w| w.1["path"].as_str().unwrap()).collect::<Vec<_>>(),
            ["/operationModes/fanOnly/fanDirection/vertical/currentMode", "/operationModes/fanOnly/fanDirection/horizontal/currentMode"]
        );
        assert_eq!(
            change(&d, "fan_mode", &json!("quiet")).unwrap().0,
            [("fanControl", json!({"path": "/operationModes/fanOnly/fanSpeed/currentMode", "value": "quiet"}))]
        );
        assert!(change(&d, "target_temperature", &json!(20)).unwrap_err().to_string().starts_with("This mode has no temperature."));
        assert!(change(&d, "dance", &json!(1)).is_err());
        let still = added(&of(Some("stop"), None));
        for (way, taken) in [("horizontal", false), ("both", false), ("vertical", true), ("off", true)] {
            assert_eq!(change(&still, "swing_mode", &json!(way)).is_ok(), taken, "{way}");
        }
        let heater = json!({"embeddedId": "climateControl", "operationMode": {"value": "heating", "values": ["heating"]}});
        assert_eq!(thing(&gateway, &heater).unwrap().kind, "thermostat", "what only heats is no air conditioner");
    }
}
