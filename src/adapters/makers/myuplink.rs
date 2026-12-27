//! myUplink, the cloud of NIBE heat pumps and their sister brands: https://api.myuplink.com/swagger/index.html
//! Which number is which reading, and that a new value is sent as it is shown, comes from the test data and the code of
//! https://github.com/home-assistant/core (components/myuplink, Apache-2.0), facts only.
//! A pump has hundreds of numbers, most of them settings for the installer: only what a household needs is taken.
use super::*;

pub struct MyUplink {
    api: String,
}
impl Default for MyUplink {
    fn default() -> Self {
        Self { api: "https://api.myuplink.com".into() }
    }
}

struct Point {
    cap: &'static str,
    /// `bool` and `enum` have no unit.
    unit: &'static str,
    name: &'static str,
    /// The best one first.
    ids: &'static [&'static str],
    /// How the maker marks it in pumps with other numbers.
    category: &'static str,
}
const fn point(cap: &'static str, unit: &'static str, name: &'static str, ids: &'static [&'static str], category: &'static str) -> Point {
    Point { cap, unit, name, ids, category }
}
const PUMP: [Point; 9] = [
    point("water_temperature", "°C", "", &["40013", "40014"], "sh-hwTemp"),
    point("mode", "enum", "", &["47041"], ""),
    point("hot_water_boost", "bool", "More hot water", &["50004"], ""),
    point("ventilation_boost", "bool", "More ventilation", &["50005"], ""),
    point("outdoor_temperature", "°C", "Outdoor temperature", &["40004"], "sh-outdoorTemp"),
    point("supply_temperature", "°C", "Flow temperature", &["40008"], "sh-supplyTemp"),
    point("return_temperature", "°C", "Return temperature", &["40012"], "sh-returnTemp"),
    point("compressor_frequency", "Hz", "Compressor speed", &["41778", "44701"], ""),
    point("heating_offset", "", "Heating curve shift", &["47011"], "sh-indoorSpOffsHeat"),
];
/// Only where a room sensor hangs on the wall.
const ROOM: [Point; 2] = [point("temperature", "°C", "", &["40033"], ""), point("target_temperature", "°C", "", &["47398"], "")];

fn id(p: &Value) -> Option<&str> {
    p["parameterId"].as_str().filter(|id| id.bytes().all(|b| b.is_ascii_digit()))
}
/// An input without a sensor reads -32768.
fn value(p: &Value) -> Option<f64> {
    p["value"].as_f64().filter(|v| *v > -3000.)
}

fn thing(key: String, name: &str, kind: &str, table: &[Point], points: &[Value]) -> Thing {
    let mut t = Thing::new(key, name, kind);
    let mut orders = Map::new();
    for want in table {
        let known = want.ids.iter().find_map(|i| points.iter().find(|p| id(p) == Some(i) && value(p).is_some()));
        let marked = || {
            points.iter().find(|p| p["smartHomeCategories"].as_array().is_some_and(|c| c.iter().any(|c| c == want.category)) && value(p).is_some())
        };
        let Some(p) = known.or_else(marked) else { continue };
        let (Some(now), Some(id)) = (value(p), id(p)) else { continue };
        let mut order = json!({"id": id});
        let (mut cap, now) = match want.unit {
            "bool" => (Capability::bool(want.cap), json!(now != 0.)),
            "enum" => {
                let word = |text: &str| if text == "economy" { "eco".to_string() } else { text.replace(' ', "_") };
                let all = p["enumValues"].as_array().into_iter().flatten().take(30);
                let all: Vec<_> = all.filter_map(|e| Some((word(e["text"].as_str()?), e["value"].as_str()?.to_string()))).collect();
                let now = all.iter().find(|(_, v)| v.parse() == Ok(now)).map(|(w, _)| w.clone());
                order["values"] = all.iter().map(|(w, v)| (w.clone(), json!(v))).collect();
                (Capability { options: all.into_iter().map(|(w, _)| w).collect(), ..Capability::list(want.cap, "enum", &[]) }, json!(now))
            }
            unit => {
                // Limits come before the scale, the value after it.
                let scale = p["scaleValue"].as_str().and_then(|s| s.parse::<f64>().ok()).unwrap_or(1.);
                let limit = |k: &str| p[k].as_f64().map(|v| (v * scale * 1000.).round() / 1000.);
                (
                    Capability { min: limit("minValue"), max: limit("maxValue"), step: limit("stepValue"), ..Capability::number(want.cap, unit) },
                    json!(now),
                )
            }
        };
        cap.name = (!want.name.is_empty()).then(|| want.name.into());
        cap.writable = p["writable"] == true;
        cap.setting = want.cap == "heating_offset";
        t.says(cap, now);
        orders.insert(want.cap.into(), order);
    }
    // One bad answer of the cloud must not make it forget what to ask for.
    if !orders.is_empty() {
        t.config.insert("orders".into(), Value::Object(orders));
    }
    t
}

/// A heat pump, and the room it heats if it feels it.
fn things(system: &Value, device: &Value, points: &[Value]) -> Vec<Thing> {
    let Some(key) = device["id"].as_str().filter(|id| plain(id)) else { return vec![] };
    let model = device["product"]["name"].as_str().filter(|n| !n.is_empty());
    let mut pump = thing(key.into(), model.unwrap_or("myUplink"), "heat_pump", &PUMP, points);
    let fault = Capability { name: Some("Fault".into()), ..Capability::bool("failure") };
    pump.says(fault, system["hasAlarm"].as_bool());
    let mut out = vec![pump];
    let room = thing(format!("{key}:room"), system["name"].as_str().unwrap_or("myUplink"), "thermostat", &ROOM, points);
    out.extend(Some(room).filter(|r| r.state.contains_key("temperature")));
    for t in &mut out {
        t.model = model.map(String::from);
        t.online = device["connectionState"] != "Disconnected";
        t.config.insert("device".into(), json!(key));
    }
    out
}

fn order(d: &Device, cap: &str, value: &Value) -> Result<Value> {
    let order = &d.config["orders"][cap];
    let new = match value {
        Value::Bool(on) => json!(if *on { "1" } else { "0" }),
        Value::String(word) => order["values"][word].clone(),
        n => json!(n.to_string()),
    };
    ensure!(new.is_string(), GONE);
    Ok(Value::Object(Map::from_iter([(order["id"].as_str().context(GONE)?.into(), new)])))
}

impl MyUplink {
    async fn token(&self, http: &Client, link: &Link, form: &[(&str, &str)]) -> Result<Map<String, Value>> {
        let me = [("client_id", link.get("client")), ("client_secret", link.get("secret"))];
        renewed(http.post(format!("{}/oauth/token", self.api)).form(&[&me, form].concat())).await
    }
    /// Every pump of the account, or only those that were added, with the numbers that are read from them.
    async fn pumps(&self, http: &Client, link: &Link, only: Option<HashMap<String, HashSet<String>>>) -> Result<Vec<Thing>> {
        let get = |path: String| json(http.get(format!("{}/v2/{path}", self.api)).bearer_auth(link.get("access")));
        let all = get("systems/me?page=1&itemsPerPage=100".into()).await?;
        let mut out = vec![];
        for s in all["systems"].as_array().into_iter().flatten().take(20) {
            for d in s["devices"].as_array().into_iter().flatten().take(20) {
                let Some(id) = d["id"].as_str().filter(|id| plain(id)) else { continue };
                let which = match only.as_ref().map(|o| o.get(id)) {
                    Some(None) => continue,
                    Some(Some(ids)) => format!("?parameters={}", ids.iter().map(String::as_str).collect::<Vec<_>>().join(",")),
                    None => String::new(),
                };
                let points = get(format!("devices/{id}/points{which}")).await;
                // While it is only read, one bad answer does not mean that its room is gone.
                let points = if only.is_some() { points } else { lacking(points) }?;
                out.extend(things(s, d, points.as_array().map(Vec::as_slice).unwrap_or_default()));
            }
        }
        Ok(out)
    }
}

#[async_trait]
impl Maker for MyUplink {
    fn about(&self) -> About {
        let needs = vec![ask("client", "Client ID"), secret("secret", "Client Secret"), ask("redirect", "Return address")];
        About { id: "myuplink", name: "myUplink (NIBE)", cloud: true, kind: "heat_pump", needs, mdns: None }
    }
    async fn connect(&self, _: &Client, link: &Link) -> Result<Step> {
        let query = [
            ("response_type", "code"),
            ("client_id", link.get("client")),
            ("redirect_uri", link.get("redirect")),
            ("scope", "READSYSTEM WRITESYSTEM offline_access"),
            ("state", &link.id),
        ];
        let url = reqwest::Url::parse_with_params(&format!("{}/oauth/authorize", self.api), query)?;
        Ok(Step::Agree { url: url.into(), code: None, keys: Map::new() })
    }
    async fn finish(&self, http: &Client, link: &Link, code: &str) -> Result<Option<Map<String, Value>>> {
        self.token(http, link, &[("grant_type", "authorization_code"), ("code", code), ("redirect_uri", link.get("redirect"))]).await.map(Some)
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        self.token(http, link, &[("grant_type", "refresh_token"), ("refresh_token", link.get("refresh"))]).await
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        self.pumps(http, link, None).await
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let mut only: HashMap<String, HashSet<String>> = HashMap::new();
        for d in devices {
            let ids = d.config["orders"].as_object().into_iter().flatten().filter_map(|(_, o)| o["id"].as_str().map(String::from));
            only.entry(d.config["device"].as_str().unwrap_or_default().into()).or_default().extend(ids);
        }
        self.pumps(http, link, Some(only)).await
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let id = d.config["device"].as_str().filter(|id| plain(id)).context(GONE)?;
        let request = http.patch(format!("{}/v2/devices/{id}/points", self.api)).bearer_auth(link.get("access"));
        let (status, body) = answer(request.json(&order(d, cap, value)?)).await?;
        ensure!(status != StatusCode::FORBIDDEN, "myUplink does not allow changes. Look in its app whether they need a paid subscription.");
        good(status, body).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::added, *};
    use axum::{
        Json, Router,
        extract::RawQuery,
        http::StatusCode,
        routing::{get, post},
    };
    use std::sync::atomic::{AtomicBool, Ordering};

    fn number(id: &str, value: f64, categories: &[&str]) -> Value {
        json!({"parameterId": id, "value": value, "writable": false, "smartHomeCategories": categories, "scaleValue": "0.1", "enumValues": []})
    }
    fn points() -> Vec<Value> {
        let choices = json!([{"value": "4", "text": "smart control"}, {"value": "0", "text": "economy"}, {"value": "1", "text": "normal"}]);
        vec![
            number("40014", 44.4, &["sh-hwTemp"]),
            number("40013", 46., &[]),
            number("40047", -32768., &["sh-supplyTemp"]),
            number("40071", 31.3, &["sh-supplyTemp"]),
            number("40033", 21.2, &[]),
            json!({"parameterId": "47398", "value": 20.5, "writable": true, "minValue": 50, "maxValue": 350, "stepValue": 5, "scaleValue": "0.1"}),
            json!({"parameterId": "47041", "value": 0, "writable": true, "enumValues": choices}),
            json!({"parameterId": "50004", "value": 1, "writable": true}),
            json!({"parameterId": "48711", "parameterName": "for the installer", "value": -25, "writable": true}),
            json!({"parameterId": 5}),
        ]
    }
    fn systems() -> Value {
        json!({"systems": [{"name": "Cabin", "hasAlarm": false, "devices": [{"id": "pump-1", "connectionState": "Connected", "product": {"name": "F730"}}]}]})
    }

    #[test]
    fn a_pump_and_the_room_it_feels() {
        let s = &systems()["systems"][0];
        let all = things(s, &s["devices"][0], &points());
        let short: Vec<_> = all.iter().map(|t| (t.key.as_str(), t.name.as_str(), t.kind.as_str(), Value::Object(t.state.clone()))).collect();
        let pump = json!({"water_temperature": 46., "mode": "eco", "hot_water_boost": true, "supply_temperature": 31.3, "failure": false});
        let room = json!({"temperature": 21.2, "target_temperature": 20.5});
        assert_eq!(short, [("pump-1", "F730", "heat_pump", pump), ("pump-1:room", "Cabin", "thermostat", room)]);
        let dial = all[1].caps.iter().find(|c| c.id == "target_temperature").unwrap();
        assert_eq!((dial.min, dial.max, dial.step, dial.writable), (Some(5.), Some(35.), Some(0.5), true));

        let of = |i: usize, cap: &str, v: Value| order(&added(&all[i]), cap, &v).unwrap();
        assert_eq!(of(0, "mode", json!("smart_control")), json!({"47041": "4"}));
        assert_eq!(of(0, "hot_water_boost", json!(false)), json!({"50004": "0"}));
        assert_eq!(of(1, "target_temperature", json!(21.5)), json!({"47398": "21.5"}));
        assert!(order(&added(&all[0]), "mode", &json!("party")).is_err());
        assert_eq!(things(s, &s["devices"][0], &points()[..2]).len(), 1, "no room sensor, no thermostat");
    }

    #[tokio::test]
    async fn only_what_is_shown_is_asked_for() {
        let asked = Arc::new(Mutex::new(vec![]));
        let (reads, logins) = (asked.clone(), asked.clone());
        let busy = Arc::new(AtomicBool::new(false));
        let full = busy.clone();
        let questions = get(move |RawQuery(q): RawQuery| async move {
            reads.lock().unwrap().push(q.unwrap_or_default());
            if full.load(Ordering::Relaxed) { Err(StatusCode::SERVICE_UNAVAILABLE) } else { Ok(Json(points())) }
        });
        let app = Router::new()
            .route(
                "/oauth/token",
                post(move |body: String| async move {
                    logins.lock().unwrap().push(body);
                    Json(json!({"access_token": "a", "refresh_token": "r", "expires_in": 3600}))
                }),
            )
            .route("/v2/systems/me", get(|| async { Json(systems()) }))
            .route("/v2/devices/pump-1/points", questions.patch(|| async { StatusCode::FORBIDDEN }));
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (maker, http) = (MyUplink { api: format!("http://{}", server.local_addr().unwrap()) }, Client::new());
        tokio::spawn(async move { axum::serve(server, app).await });
        let answers = [("client", "me"), ("secret", "s"), ("redirect", "https://hub.local/agreed")].map(|(k, v)| (k.into(), json!(v)));
        let mut link = Link { answers: Map::from_iter(answers), ..Default::default() };
        link.keys = maker.finish(&http, &link, "c0de").await.unwrap().unwrap();
        let room = added(&maker.list(&http, &link).await.unwrap()[1]);
        maker.read(&http, &link, std::slice::from_ref(&room)).await.unwrap();
        busy.store(true, Ordering::Relaxed);
        assert!(maker.read(&http, &link, std::slice::from_ref(&room)).await.is_err() && maker.list(&http, &link).await.is_ok());
        let refused = maker.command(&http, &link, &room, "target_temperature", &json!(21)).await.unwrap_err().to_string();
        assert!(refused.contains("paid subscription"), "{refused}");
        let asked = asked.lock().unwrap();
        assert!(asked[0].starts_with("client_id=me&client_secret=s&grant_type=authorization_code&code=c0de&"));
        assert_eq!(asked[1], "");
        assert!(["parameters=40033,47398", "parameters=47398,40033"].contains(&asked[2].as_str()), "{}", asked[2]);
    }

    #[tokio::test]
    async fn the_page_of_the_maker_and_new_keys() {
        use super::super::tests::{maker, since};
        let (at, asked) = maker(|_, _| json!({"access_token": "A", "refresh_token": "R", "expires_in": 3600})).await;
        let uplink = MyUplink { api: at.clone() };
        let mut link =
            super::super::lifx::tests::link("", &[("client", "c"), ("secret", "s"), ("redirect", "https://hub.local/agreed"), ("refresh", "r")]);
        link.id = "l1".into();
        let Step::Agree { url, code: None, .. } = uplink.connect(&Client::new(), &link).await.unwrap() else { panic!() };
        assert_eq!(
            url,
            format!(
                "{at}/oauth/authorize?response_type=code&client_id=c&redirect_uri=https%3A%2F%2Fhub.local%2Fagreed&scope=READSYSTEM+WRITESYSTEM+offline_access&state=l1"
            )
        );
        assert_eq!(uplink.renew(&Client::new(), &link).await.unwrap()["refresh"], "R");
        assert_eq!(since(&asked), ["POST /oauth/token client_id=c&client_secret=s&grant_type=refresh_token&refresh_token=r"]);
    }
}
