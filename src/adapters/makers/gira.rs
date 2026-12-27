//! Gira X1, HomeServer and FacilityServer: "Gira IoT REST API" v2 of July 2020,
//! https://download.gira.com/data3/Gira_IoT_REST_API_v2_EN.pdf. What a blind's numbers mean (0 is up, 100 % is closed) is
//! the KNX standard for these data points, not said by Gira.
use super::*;
use crate::adapters::mqtt::entities::{num, rgb};
use reqwest::Method;

pub struct Gira {
    scheme: &'static str,
}
impl Default for Gira {
    fn default() -> Self {
        Self { scheme: "https" }
    }
}

const WRONG: &str = "The Gira server does not know this user name and password.";
const LOCKED: &str = "The Gira server is being set up right now. It will be tried again later.";

fn judged((status, body): (StatusCode, Vec<u8>)) -> Result<Value> {
    match status.as_u16() {
        // What it calls a token that it does not know.
        422 => bail!(SIGN_IN),
        423 => bail!(LOCKED),
        _ => Ok(serde_json::from_slice(&good(status, body)?).unwrap_or_default()),
    }
}

impl Gira {
    async fn ask(&self, http: &Client, link: &Link, method: Method, path: &str, body: Option<Value>) -> Result<Value> {
        let request = http.request(method, link.url(self.scheme, &format!("/api/v2/{path}"))?).query(&[("token", link.get("token"))]);
        judged(answer(if let Some(body) = body { request.json(&body) } else { request }).await?)
    }
}

/// One function of the owner's project, with the values of its data points by their ids.
fn thing(link: &Link, function: &Value, values: &Value) -> Option<Thing> {
    let uid = function["uid"].as_str().filter(|uid| plain(uid))?;
    let channel = function["channelType"].as_str()?.strip_prefix("de.gira.schema.channels.")?;
    let point = |name: &str| function["dataPoints"].as_array().into_iter().flatten().take(50).find(|p| p["name"] == name);
    let text = |name: &str| {
        let uid = &point(name)?["uid"];
        values["values"].as_array().into_iter().flatten().find(|v| v["uid"] == *uid).map(|v| v["value"].clone())
    };
    let n = |name: &str| text(name).as_ref().and_then(num);
    let yes = |name: &str| json!(n(name).map(|v| v != 0.));
    let share = |name: &str| n(name).map(|v| v.clamp(0., 100.).round());

    // The ids are short and only good within one server.
    let mut t = Thing::new(format!("gira:{}:{uid}", link.id), function["displayName"].as_str().unwrap_or("Gira"), "other");
    t.model = Some(channel.trim_start_matches("KNX.").to_string());
    // What a point says, if the function has it. It can be told only what the project allows.
    let mut add = |name: &str, cap: Capability, value: Value| {
        if let Some(p) = point(name) {
            let cap = Capability { writable: cap.writable && p["canWrite"] != false, ..cap };
            t.can(cap.clone());
            t.says(cap, value);
        }
    };
    let (on, percent) = (Capability::bool("on").writable(), |id: &str| Capability::number(id, "%").writable().range(0., 100.));
    let kind = match channel {
        "Switch" | "KNX.Dimmer" | "DimmerRGBW" | "DimmerWhite" => {
            add("OnOff", on, yes("OnOff"));
            add("Brightness", percent("brightness"), json!(share("Brightness")));
            let kelvin = Capability::number("color_temp", "K").writable().range(2000., 6500.);
            add("Color-Temperature", kelvin, json!(n("Color-Temperature")));
            let part = |name: &str| share(name).map(|v| (v * 2.55).round() as u8);
            let color = part("Red").zip(part("Green")).zip(part("Blue")).map(|((r, g), b)| format!("#{r:02x}{g:02x}{b:02x}"));
            add("Red", Capability { kind: "text".into(), ..Capability::number("color", "").writable() }, json!(color));
            "light"
        }
        "BlindWithPos" => {
            let stops = point("Step-Up-Down").is_some_and(|p| p["canWrite"] != false);
            let ways: &[&str] = if stops { &["open", "stop", "close"] } else { &["open", "close"] };
            add("Up-Down", Capability::list("action", "action", ways).writable(), Value::Null);
            add("Position", percent("position"), json!(share("Position").map(|p| 100. - p)));
            "cover"
        }
        "RoomTemperatureSwitchable" | "KNX.HeatingCoolingSwitchable" | "KNX.FanCoil" => {
            let target = Capability { step: Some(0.5), ..Capability::number("target_temperature", "°C") }.writable();
            let sauna = function["functionType"].as_str().is_some_and(|f| f.ends_with("SaunaHeating"));
            add("Current", Capability::number("temperature", "°C"), json!(n("Current")));
            add("Set-Point", if sauna { target.range(30., 110.) } else { target.range(5., 35.) }, json!(n("Set-Point")));
            add("OnOff", on, yes("OnOff"));
            if channel == "KNX.FanCoil" { "ac" } else { "thermostat" }
        }
        "Binary" => {
            add("Binary", Capability::bool("on"), yes("Binary"));
            "other"
        }
        "Temperature" => {
            add("Temperature", Capability::number("temperature", "°C"), json!(n("Temperature")));
            "climate_sensor"
        }
        // The unit is in the owner's head: the server does not know it.
        "DWord" | "Integer" | "Float" | "Byte" | "Percent" => {
            let value = Capability::number("value", if channel == "Percent" { "%" } else { "" });
            add(channel, Capability { name: Some("Value".into()), ..value }, json!(n(channel)));
            "other"
        }
        _ => return None,
    };
    t.kind = kind.into();
    t.config.insert("function".into(), function.clone());
    (!t.caps.is_empty()).then_some(t)
}

/// Which data points get which values.
fn orders(cap: &str, value: &Value) -> Result<Vec<(&'static str, Value)>> {
    let number = || value.as_f64().context("a number is needed");
    let bit = |on: bool| json!(on as u8);
    Ok(match (cap, value.as_str().unwrap_or_default()) {
        ("on", _) => vec![("OnOff", bit(value == true))],
        ("brightness", _) => vec![("Brightness", json!(number()?.clamp(0., 100.)))],
        ("color_temp", _) => vec![("Color-Temperature", json!(number()?))],
        ("color", _) => {
            let parts = rgb(value).context("a color is needed")?.map(|c| json!((c as f64 / 2.55).round()));
            ["Red", "Green", "Blue"].into_iter().zip(parts).collect()
        }
        ("position", _) => vec![("Position", json!(100. - number()?.clamp(0., 100.)))],
        ("action", "open") => vec![("Up-Down", bit(false))],
        ("action", "close") => vec![("Up-Down", bit(true))],
        // One step stops a blind that moves.
        ("action", "stop") => vec![("Step-Up-Down", bit(true))],
        ("target_temperature", _) => vec![("Set-Point", json!(number()?))],
        _ => bail!("the device cannot do that"),
    })
}

#[async_trait]
impl Maker for Gira {
    fn about(&self) -> About {
        let needs = vec![host(), ask("user", "User name"), secret("password", "Password")];
        About { id: "gira", name: "Gira X1 / HomeServer", cloud: false, kind: "other", needs, mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        let info = json(http.get(link.url(self.scheme, "/api/v2/")?)).await?;
        ensure!(info["info"] == "GDS-REST-API", "There is no Gira X1 or HomeServer at this address.");
        let request = http.post(link.url(self.scheme, "/api/v2/clients")?).basic_auth(link.get("user"), Some(link.get("password")));
        let (status, body) = answer(request.json(&json!({"client": "domochek.hub"}))).await?;
        ensure!(status != StatusCode::UNAUTHORIZED, WRONG);
        let token = judged((status, body))?["token"].as_str().context(SIGN_IN)?.to_string();
        Ok(Step::Done(Map::from_iter([("token".into(), json!(token))])))
    }
    /// What there is, without its values: those cost one request each.
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let project = self.ask(http, link, Method::GET, "uiconfig?expand=dataPointFlags", None).await?;
        Ok(project["functions"].as_array().into_iter().flatten().take(2000).filter_map(|f| thing(link, f, &Value::Null)).collect())
    }
    // shortcut: it tells changes only to an HTTPS server, which the hub would have to be, use its value callbacks if asking gets too slow
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let mut out = vec![];
        for d in devices {
            let function = &d.config["function"];
            let uid = function["uid"].as_str().filter(|uid| plain(uid)).context(GONE)?;
            match self.ask(http, link, Method::GET, &format!("values/{uid}"), None).await {
                Ok(values) => out.extend(thing(link, function, &values)),
                // Only this one is gone from the project; without an answer it counts as unreachable.
                Err(e) if e.to_string().ends_with("404") => {}
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let points = d.config["function"]["dataPoints"].as_array().context(GONE)?;
        let uid = |name: &str| points.iter().find(|p| p["name"] == name).map(|p| p["uid"].clone()).context("the device cannot do that");
        let values: Result<Vec<Value>> = orders(cap, value)?.into_iter().map(|(name, v)| Ok(json!({"uid": uid(name)?, "value": v}))).collect();
        self.ask(http, link, Method::PUT, "values", Some(json!({"values": values?}))).await.map(drop)
    }
    fn every(&self, devices: usize) -> Duration {
        Duration::from_secs(devices.max(5) as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::lifx::tests::{added, link},
        *,
    };
    use axum::{
        Json, Router,
        extract::{Path, Query},
        http::HeaderMap,
        routing::{get, post},
    };

    fn function(uid: &str, name: &str, kind: &str, channel: &str, points: &[&str]) -> Value {
        let point = |(i, p): (usize, &&str)| json!({"uid": format!("{uid}{i}"), "name": p, "canRead": true, "canWrite": true, "canEvent": true});
        let points: Vec<Value> = points.iter().enumerate().map(point).collect();
        let (kind, channel) = (format!("de.gira.schema.functions.{kind}"), format!("de.gira.schema.channels.{channel}"));
        json!({"uid": uid, "displayName": name, "functionType": kind, "channelType": channel, "dataPoints": points})
    }
    fn values(uid: &str, all: &[&str]) -> Value {
        json!({"values": all.iter().enumerate().map(|(i, v)| json!({"uid": format!("{uid}{i}"), "value": v})).collect::<Vec<_>>()})
    }

    #[test]
    fn functions_become_devices() {
        let is = |f: Value, all: &[&str], kind: &str, state: Value| {
            let t = thing(&link("x", &[]), &f, &values(f["uid"].as_str().unwrap(), all)).unwrap();
            assert_eq!((t.kind.as_str(), Value::Object(t.state)), (kind, state));
        };
        let strip = function("a", "Strip", "ColoredLight", "DimmerRGBW", &["OnOff", "Brightness", "Red", "Green", "Blue"]);
        is(strip, &["1", "70.196078", "100", "0", "20"], "light", json!({"on": true, "brightness": 70.0, "color": "#ff0033"}));
        let blind = function("b", "Blind", "Covering", "BlindWithPos", &["Step-Up-Down", "Up-Down", "Position"]);
        is(blind, &["", "", "30"], "cover", json!({"position": 70.0}));
        let heat = function("c", "Bath", "KNX.HeatingCooling", "KNX.HeatingCoolingSwitchable", &["Current", "Set-Point", "Mode"]);
        is(heat, &["22.4", "23", "1"], "thermostat", json!({"temperature": 22.4, "target_temperature": 23.0}));
        is(function("d", "Rain", "BinaryStatus", "Binary", &["Binary"]), &["odd"], "other", json!({}));
        assert!(thing(&link("x", &[]), &function("e", "Party", "Scene", "SceneSet", &["Execute"]), &Value::Null).is_none());
        assert!(thing(&link("x", &[]), &json!({"uid": "../a", "channelType": 7}), &Value::Null).is_none());
    }

    fn ok(q: &HashMap<String, String>) -> bool {
        q.get("token").is_some_and(|t| t == "t0k")
    }
    #[tokio::test]
    async fn the_hub_gets_a_token_reads_and_switches() {
        let (tx, mut told) = tokio::sync::mpsc::channel(4);
        let app =
            Router::new()
                .route("/api/v2/", get(|| async { Json(json!({"info": "GDS-REST-API", "version": "2"})) }))
                .route(
                    "/api/v2/clients",
                    post(|h: HeaderMap| async move {
                        let right = h["authorization"] == "Basic bWU6c2VzYW1l";
                        if right { (StatusCode::CREATED, r#"{"token": "t0k"}"#) } else { (StatusCode::UNAUTHORIZED, "{}") }
                    }),
                )
                .route(
                    "/api/v2/uiconfig",
                    get(|q: Query<HashMap<String, String>>| async move {
                        assert_eq!(q["expand"], "dataPointFlags");
                        let lamp = function("a1", "Lamp", "KNX.Light", "KNX.Dimmer", &["OnOff", "Brightness"]);
                        let gone = function("a2", "Old", "Switch", "Switch", &["OnOff"]);
                        if ok(&q) { Ok(Json(json!({"uid": "u", "functions": [lamp, gone]}))) } else { Err(StatusCode::UNPROCESSABLE_ENTITY) }
                    }),
                )
                .route(
                    "/api/v2/values/{uid}",
                    get(|Path(uid): Path<String>| async move {
                        if uid == "a1" { Ok(Json(values("a1", &["1", "40"]))) } else { Err(StatusCode::NOT_FOUND) }
                    }),
                )
                .route(
                    "/api/v2/values",
                    axum::routing::put(move |q: Query<HashMap<String, String>>, Json(v): Json<Value>| async move {
                        assert!(ok(&q));
                        tx.send(v).await.unwrap();
                    }),
                );
        let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut one = link(tcp.local_addr().unwrap(), &[("token", "old")]);
        tokio::spawn(async move { axum::serve(tcp, app).await.unwrap() });
        let (maker, http) = (Gira { scheme: "http" }, Client::new());
        assert_eq!(maker.list(&http, &one).await.unwrap_err().to_string(), SIGN_IN);
        one.answers.extend([("user".into(), json!("me")), ("password".into(), json!("wrong"))]);
        assert_eq!(maker.connect(&http, &one).await.err().unwrap().to_string(), WRONG);
        one.answers.insert("password".into(), json!("sesame"));
        let Step::Done(keys) = maker.connect(&http, &one).await.unwrap() else { panic!() };
        one.keys = keys;

        let devices: Vec<Device> = maker.list(&http, &one).await.unwrap().iter().map(added).collect();
        assert_eq!((devices.len(), devices[0].capabilities.len()), (2, 2));
        let now = maker.read(&http, &one, &devices).await.unwrap();
        assert_eq!((now.len(), Value::Object(now[0].state.clone())), (1, json!({"on": true, "brightness": 40.0})));
        maker.command(&http, &one, &devices[0], "brightness", &json!(55)).await.unwrap();
        assert_eq!(told.recv().await.unwrap(), json!({"values": [{"uid": "a11", "value": 55.0}]}));
    }

    #[test]
    fn every_other_function_and_its_order() {
        for (channel, point, v, kind, says) in [
            ("Temperature", "Temperature", "21.5", "climate_sensor", json!({"temperature": 21.5})),
            ("Percent", "Percent", "40", "other", json!({"value": 40.0})),
            ("Float", "Float", "nothing", "other", json!({})),
            ("KNX.FanCoil", "Current", "22", "ac", json!({"temperature": 22.0})),
            ("DimmerWhite", "Color-Temperature", "3000", "light", json!({"color_temp": 3000.0})),
        ] {
            let t = thing(&link("x", &[]), &function("a", "It", "Any", channel, &[point]), &values("a", &[v])).unwrap();
            assert_eq!((t.kind.as_str(), Value::Object(t.state)), (kind, says), "{channel}");
        }
        let sauna =
            thing(&link("x", &[]), &function("a", "Sauna", "SaunaHeating", "RoomTemperatureSwitchable", &["Set-Point"]), &values("a", &["90"]))
                .unwrap();
        assert_eq!(sauna.caps[0].max, Some(110.));
        let sent = |cap: &str, v: Value| orders(cap, &v).unwrap().into_iter().map(|(name, v)| format!("{name}={v}")).collect::<Vec<_>>().join("&");
        for (cap, v, wanted) in [
            ("on", json!(true), "OnOff=1"),
            ("color_temp", json!(3000), "Color-Temperature=3000.0"),
            ("color", json!("#ff0080"), "Red=100.0&Green=0.0&Blue=50.0"),
            ("position", json!(70), "Position=30.0"),
            ("action", json!("open"), "Up-Down=0"),
            ("action", json!("close"), "Up-Down=1"),
            ("action", json!("stop"), "Step-Up-Down=1"),
            ("target_temperature", json!(21.5), "Set-Point=21.5"),
        ] {
            assert_eq!(sent(cap, v), wanted);
        }
        assert!(orders("dance", &json!(1)).is_err() && orders("brightness", &json!("a lot")).is_err());
        assert_eq!(judged((StatusCode::LOCKED, vec![])).unwrap_err().to_string(), LOCKED);
    }
}
