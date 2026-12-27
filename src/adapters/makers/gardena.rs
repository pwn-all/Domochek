//! GARDENA smart system through the maker's cloud: "GARDENA smart system API" v2,
//! https://developer.husqvarnagroup.cloud/apis/gardena-smart-system-api, read in the OpenAPI document that
//! https://github.com/py-smart-gardena/hass-gardena-smart-system (Apache-2.0) keeps.
//! An application may ask 700 times a week, 100 times a day. So the whole garden is asked for four times a day and kept
//! here; a socket tells every change of it.
use super::{
    husqvarna::{LOGIN, MOW, follow, needs, status, token, with},
    *,
};
use tokio::time::{Instant, sleep_until};

pub struct Gardena {
    login: String,
    api: String,
    /// What is known of each link.
    gardens: Mutex<HashMap<String, Garden>>,
    asking: tokio::sync::Mutex<()>,
}
impl Default for Gardena {
    fn default() -> Self {
        Self { login: LOGIN.into(), api: "https://api.smart.gardena.dev/v2".into(), gardens: Mutex::default(), asking: Default::default() }
    }
}

#[derive(Default)]
struct Garden {
    asked: i64,
    /// For a while nobody has heard what changed.
    missed: bool,
    /// Every part of every device by `<type>:<id>`.
    parts: Map<String, Value>,
}

const SIX_HOURS: i64 = 6 * 3_600_000;
/// Not at once, or a bad line would use up the questions of the day.
const TWO_HOURS: i64 = SIX_HOURS / 3;

fn learn(parts: &mut Map<String, Value>, item: &Value) -> bool {
    let (Some(kind), Some(id)) = (item["type"].as_str(), item["id"].as_str().filter(|id| plain(id))) else { return false };
    let key = format!("{}:{id}", kind.to_lowercase());
    if let Some(old) = parts.get_mut(&key).and_then(|old| old["attributes"].as_object_mut()) {
        // A message may bring only what changed.
        old.extend(item["attributes"].as_object().cloned().unwrap_or_default());
    } else if parts.len() < 1000 {
        parts.insert(key, item.clone());
    }
    true
}

fn mowing(activity: &str, state: &str, last: &str) -> Option<&'static str> {
    Some(match activity {
        _ if state == "ERROR" => "error",
        "OK_CUTTING" | "OK_CUTTING_TIMER_OVERRIDDEN" | "OK_LEAVING" | "INITIATE_NEXT_ACTION" => "mowing",
        "OK_SEARCHING" => "returning",
        "OK_CHARGING" => "charging",
        "PAUSED" | "PAUSED_IN_CS" | "STOPPED_IN_GARDEN" => "paused",
        a if a.starts_with("PARKED") => "docked",
        "NONE" if last.starts_with("PARKED") => "docked",
        "NONE" => "paused",
        _ => return None,
    })
}

fn things(parts: &Map<String, Value>, now: i64) -> Vec<Thing> {
    let owner = |part: &Value| part["relationships"]["device"]["data"]["id"].as_str().map(String::from);
    let mut out = vec![];
    for (key, part) in parts {
        let says = |name: &str| &part["attributes"][name]["value"];
        let text = |name: &str| says(name).as_str().unwrap_or_default();
        let (kind, device) = (part["type"].as_str().unwrap_or_default(), owner(part).unwrap_or_default());
        let common = &parts.get(&format!("common:{device}")).unwrap_or(&Value::Null)["attributes"];
        let name = common["name"]["value"].as_str().unwrap_or("GARDENA");
        let mut t = match kind {
            "MOWER" => {
                let mut t = Thing::new(key, name, "mower");
                t.says(status(), mowing(text("activity"), text("state"), text("lastErrorCode")));
                t.can(Capability::list("action", "action", &["start", "dock"]).writable());
                t
            }
            // One that is not connected to the watering computer.
            "VALVE" if text("state") == "UNAVAILABLE" => continue,
            "VALVE" => {
                let alone = parts.values().filter(|p| p["type"] == "VALVE" && owner(p).as_ref() == Some(&device)).count() == 1;
                let own = says("name").as_str().filter(|n| !alone && !n.is_empty()).unwrap_or(name);
                let since = part["attributes"]["duration"]["timestamp"].as_str().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok());
                let left = since.zip(says("duration").as_f64()).map(|(at, sec)| sec - (now - at.timestamp_millis()) as f64 / 1000.);
                sprinkler(key, own, says("activity").as_str().map(|a| a != "CLOSED"), left, 1440.)
            }
            "POWER_SOCKET" => {
                let mut t = Thing::new(key, name, "plug");
                let on = Capability::bool("on").writable();
                t.can(on.clone());
                t.knows(on, says("activity").as_str().filter(|a| *a != "UNKNOWN").map(|a| a != "OFF"));
                t
            }
            "SENSOR" => {
                let mut t = Thing::new(key, name, "planter");
                let n = Capability::number;
                t.says(n("soil_moisture", "%"), says("soilHumidity").as_f64());
                t.says(n("temperature", "°C"), says("soilTemperature").as_f64());
                t.says(Capability { name: Some("Air temperature".into()), ..n("air_temperature", "°C") }, says("ambientTemperature").as_f64());
                t.says(n("illuminance", "lx"), says("lightIntensity").as_f64());
                t
            }
            _ => continue,
        };
        if common["batteryState"]["value"] != "NO_BATTERY" {
            t.says(Capability::number("battery", "%"), common["batteryLevel"]["value"].as_f64());
        }
        t.model = common["modelType"]["value"].as_str().map(String::from);
        t.online = common["rfLinkState"]["value"] != "OFFLINE" && text("state") != "UNAVAILABLE";
        t.config.extend([("service".into(), part["id"].clone()), ("type".into(), json!(kind))]);
        out.push(t);
    }
    out
}

fn order(d: &Device, value: &Value) -> Result<Value> {
    let kind = d.config["type"].as_str().context(GONE)?;
    let said = |command: &str| json!({"command": command});
    let attributes = match (kind, value) {
        ("MOWER", v) if v == "start" => json!({"command": "START_SECONDS_TO_OVERRIDE", "seconds": MOW * 60}),
        ("MOWER", v) if v == "dock" => said("PARK_UNTIL_NEXT_TASK"),
        ("POWER_SOCKET", Value::Bool(true)) => said("START_OVERRIDE"),
        ("VALVE", Value::Bool(true)) => json!({"command": "START_SECONDS_TO_OVERRIDE", "seconds": lasting(d)}),
        ("POWER_SOCKET" | "VALVE", Value::Bool(false)) => said("STOP_UNTIL_NEXT_TASK"),
        _ => bail!(GONE),
    };
    Ok(json!({"data": {"id": new_id(), "type": format!("{kind}_CONTROL"), "attributes": attributes}}))
}

impl Gardena {
    /// The garden as it was at most `old` ms ago; later changes are in it.
    async fn garden(&self, http: &Client, link: &Link, old: i64) -> Result<Map<String, Value>> {
        let _one = self.asking.lock().await;
        if let Some(g) = self.gardens.lock().unwrap().get(&link.id).filter(|g| now_ms() - g.asked < if g.missed { old.min(TWO_HOURS) } else { old }) {
            return Ok(g.parts.clone());
        }
        let mut parts = Map::new();
        let all = json(with(link, http.get(format!("{}/locations", self.api)))).await?;
        for place in all["data"].as_array().into_iter().flatten().take(5) {
            let id = place["id"].as_str().filter(|id| plain(id)).context(SILENT)?;
            let answer = json(with(link, http.get(format!("{}/locations/{id}", self.api)))).await?;
            learn(&mut parts, place);
            answer["included"].as_array().into_iter().flatten().for_each(|item| {
                learn(&mut parts, item);
            });
        }
        self.gardens.lock().unwrap().insert(link.id.clone(), Garden { asked: now_ms(), missed: false, parts: parts.clone() });
        Ok(parts)
    }
    /// Where the news come from.
    async fn line(&self, http: &Client, link: &Link) -> Result<String> {
        let parts = self.garden(http, link, SIX_HOURS).await?;
        // shortcut: only the first garden of an account is heard at once, a socket for each when somebody has two
        let place = parts.values().find(|p| p["type"] == "LOCATION").context(GONE)?;
        let body = json!({"data": {"id": new_id(), "type": "WEBSOCKET", "attributes": {"locationId": place["id"]}}});
        let answer = json(with(link, http.post(format!("{}/websocket", self.api))).json(&body)).await?;
        // The address carries a key, so it stays out of the errors.
        theirs(answer["data"]["attributes"]["url"].as_str().context(GONE)?, &self.api, &[]).map(String::from)
    }
    async fn hear(&self, link: &Link, url: String, tx: &Sender<Change>) -> Result<()> {
        follow(&url, tx, |item| {
            let mut gardens = self.gardens.lock().unwrap();
            learn(&mut gardens.get_mut(&link.id)?.parts, item).then_some(Change::Look)
        })
        .await
    }
}

#[async_trait]
impl Maker for Gardena {
    fn about(&self) -> About {
        About { id: "gardena", name: "GARDENA smart system", cloud: true, kind: "sprinkler", needs: needs(), mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        Ok(Step::Done(token(http, &self.login, link).await?))
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        token(http, &self.login, link).await
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        Ok(things(&self.garden(http, link, 0).await?, now_ms()))
    }
    /// Costs nothing most of the time, so a minute between two looks is fine.
    async fn read(&self, http: &Client, link: &Link, _: &[Device]) -> Result<Vec<Thing>> {
        Ok(things(&self.garden(http, link, SIX_HOURS).await?, now_ms()))
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, _: &str, value: &Value) -> Result<()> {
        let service = d.config["service"].as_str().filter(|id| plain(id)).context(GONE)?;
        bytes(with(link, http.put(format!("{}/command/{service}", self.api))).json(&order(d, value)?)).await.map(drop)
    }
    fn keeps(&self) -> Option<&'static str> {
        Some("duration")
    }
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let started = Instant::now();
        let heard = match self.line(http, link).await {
            Ok(url) => self.hear(link, url, &tx).await,
            // Nobody has been asked yet: the way there is closed.
            Err(e) if e.to_string() == SILENT => return Err(e),
            Err(e) => Err(e),
        };
        // Every connection is one of the 100 questions of the day.
        sleep_until(started + Duration::from_secs(20 * 60)).await;
        if let Some(g) = self.gardens.lock().unwrap().get_mut(&link.id) {
            g.missed = true;
        }
        heard
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::added, *};
    use axum::{
        Json, Router,
        extract::{Path, ws::WebSocketUpgrade},
        routing::{get, post, put},
    };

    fn item(kind: &str, id: &str, attributes: Value) -> Value {
        let device = id.split(':').next();
        let attributes: Map<_, _> = attributes
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), json!({"value": v, "timestamp": "2026-05-01T06:00:00.000+00:00"})))
            .collect();
        json!({"type": kind, "id": id, "attributes": attributes, "relationships": {"device": {"data": {"id": device, "type": "DEVICE"}}}})
    }
    fn garden() -> Vec<Value> {
        let common =
            |id: &str, name: &str| item("COMMON", id, json!({"name": name, "batteryLevel": 90, "batteryState": "OK", "rfLinkState": "ONLINE"}));
        vec![
            common("aa", "Sileno"),
            item("MOWER", "aa", json!({"state": "OK", "activity": "PARKED_TIMER", "lastErrorCode": "NO_MESSAGE"})),
            common("bb", "Water Control"),
            item("VALVE", "bb:1", json!({"name": "Valve 1", "state": "OK", "activity": "MANUAL_WATERING", "duration": 900})),
            item("COMMON", "cc", json!({"name": "Pump", "batteryState": "NO_BATTERY", "batteryLevel": 0, "rfLinkState": "OFFLINE"})),
            item("POWER_SOCKET", "cc", json!({"state": "OK", "activity": "FOREVER_ON"})),
            common("dd", "Roses"),
            item("SENSOR", "dd", json!({"soilHumidity": 37, "soilTemperature": 14, "lightIntensity": 1200})),
            item("COMMON", "ee", json!({"name": "Irrigation"})),
            item("VALVE", "ee:1", json!({"name": "Hedge", "state": "OK", "activity": "CLOSED"})),
            item("VALVE", "ee:2", json!({"name": "Free", "state": "UNAVAILABLE", "activity": "CLOSED"})),
        ]
    }

    #[test]
    fn a_garden_and_what_is_told_in_it() {
        let mut parts = Map::new();
        assert!(garden().iter().all(|i| learn(&mut parts, i)) && !learn(&mut parts, &json!({"type": "VALVE", "id": "../x"})));
        let now = chrono::DateTime::parse_from_rfc3339("2026-05-01T06:05:00Z").unwrap().timestamp_millis();
        let all = things(&parts, now);
        let one = |key: &str| all.iter().find(|t| t.key == key).unwrap();
        let state = |key: &str| Value::Object(one(key).state.clone());
        assert_eq!((all.len(), state("mower:aa")), (5, json!({"status": "docked", "battery": 90.})));
        assert_eq!(state("valve:bb:1"), json!({"on": true, "remaining": 10., "duration": 10, "battery": 90.}));
        assert_eq!((one("valve:bb:1").name.as_str(), one("valve:ee:1").name.as_str()), ("Water Control", "Hedge"));
        assert_eq!((state("power_socket:cc"), one("power_socket:cc").online), (json!({"on": true}), false));
        let mut later = parts.clone();
        assert!(learn(&mut later, &item("POWER_SOCKET", "cc", json!({"activity": "UNKNOWN"}))));
        assert_eq!(things(&later, now).iter().find(|t| t.key == "power_socket:cc").unwrap().state["on"], Value::Null, "nobody knows");
        assert_eq!(state("sensor:dd"), json!({"soil_moisture": 37., "temperature": 14., "illuminance": 1200., "battery": 90.}));
        assert_eq!((mowing("NONE", "WARNING", "PARKED_DAILY_LIMIT_REACHED"), mowing("OK_CUTTING", "ERROR", "")), (Some("docked"), Some("error")));

        let of = |key: &str, v: Value| {
            let body = order(&added(one(key)), &v).unwrap();
            (body["data"]["type"].as_str().unwrap().to_string(), body["data"]["attributes"].clone())
        };
        let start = json!({"command": "START_SECONDS_TO_OVERRIDE", "seconds": 600});
        assert_eq!(of("valve:bb:1", json!(true)), ("VALVE_CONTROL".into(), start));
        assert_eq!(of("power_socket:cc", json!(false)), ("POWER_SOCKET_CONTROL".into(), json!({"command": "STOP_UNTIL_NEXT_TASK"})));
        assert_eq!(of("mower:aa", json!("dock")), ("MOWER_CONTROL".into(), json!({"command": "PARK_UNTIL_NEXT_TASK"})));
    }

    #[tokio::test]
    async fn the_garden_is_asked_for_once_and_then_heard() {
        let asked = Arc::new(Mutex::new(vec![]));
        let note = |asked: &Arc<Mutex<Vec<String>>>, what: String| asked.lock().unwrap().push(what);
        let (places, gardens, sockets, orders) = (asked.clone(), asked.clone(), asked.clone(), asked.clone());
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = server.local_addr().unwrap();
        let app = Router::new()
            .route(
                "/locations",
                get(move || async move {
                    note(&places, "locations".into());
                    Json(json!({"data": [{"id": "home", "type": "LOCATION", "attributes": {"name": "Home"}}]}))
                }),
            )
            .route(
                "/locations/{id}",
                get(move |Path(id): Path<String>| async move {
                    note(&gardens, id);
                    Json(json!({"data": {}, "included": garden()}))
                }),
            )
            .route(
                "/websocket",
                post(move |body: String| async move {
                    note(&sockets, serde_json::from_str::<Value>(&body).unwrap()["data"]["attributes"].to_string());
                    Json(json!({"data": {"attributes": {"url": format!("ws://{at}/ws"), "validity": 10}}}))
                }),
            )
            .route(
                "/ws",
                get(|ws: WebSocketUpgrade| async {
                    ws.on_upgrade(|mut s| async move {
                        let news = json!({"type": "VALVE", "id": "bb:1", "attributes": {"activity": {"value": "CLOSED"}}});
                        s.send(news.to_string().into()).await.unwrap();
                    })
                }),
            )
            .route("/command/{id}", put(move |Path(id): Path<String>| async move { note(&orders, id) }));
        tokio::spawn(async move { axum::serve(server, app).await });
        let (maker, http, link) = (Gardena { api: format!("http://{at}"), ..Default::default() }, Client::new(), Link::default());
        let valve = |all: Vec<Thing>| all.into_iter().find(|t| t.key == "valve:bb:1").unwrap();
        let device = added(&valve(maker.list(&http, &link).await.unwrap()));
        maker.command(&http, &link, &device, "on", &json!(false)).await.unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let url = maker.line(&http, &link).await.unwrap();
        assert!(maker.hear(&link, url, &tx).await.is_err(), "the server hung up");
        assert!(matches!(rx.recv().await, Some(Change::Look)));
        assert_eq!(valve(maker.read(&http, &link, &[]).await.unwrap()).state["on"], false);
        assert_eq!(*asked.lock().unwrap(), ["locations", "home", "bb:1", r#"{"locationId":"home"}"#]);
        // What a lost connection has not told is asked for again, but not every time.
        let old = |ago: i64, missed: bool| {
            let mut gardens = maker.gardens.lock().unwrap();
            let g = gardens.get_mut(&link.id).unwrap();
            (g.asked, g.missed) = (now_ms() - ago, missed);
        };
        for (ago, missed, times) in [(TWO_HOURS / 2, true, 4), (TWO_HOURS + 1, false, 4), (TWO_HOURS + 1, true, 6), (0, false, 6)] {
            old(ago, missed);
            maker.read(&http, &link, &[]).await.unwrap();
            assert_eq!(asked.lock().unwrap().len(), times, "{ago} {missed}");
        }
        // While the way there is closed it does not wait as after a question that counts.
        let away = Gardena { api: "http://127.0.0.1:1".into(), gardens: maker.gardens, ..Default::default() };
        assert!(timeout(Duration::from_secs(5), away.listen(&http, &link, tx)).await.is_ok_and(|heard| heard.is_err()));
    }

    #[test]
    fn every_word_of_a_mower_and_orders_that_make_no_sense() {
        for (theirs, ours) in [
            ("OK_CUTTING", Some("mowing")),
            ("OK_LEAVING", Some("mowing")),
            ("OK_SEARCHING", Some("returning")),
            ("OK_CHARGING", Some("charging")),
            ("PAUSED", Some("paused")),
            ("STOPPED_IN_GARDEN", Some("paused")),
            ("PARKED_TIMER", Some("docked")),
            ("NONE", Some("paused")),
            ("DANCING", None),
        ] {
            assert_eq!(mowing(theirs, "OK", "NO_MESSAGE"), ours, "{theirs}");
        }
        let mut parts = Map::new();
        garden().iter().for_each(|i| _ = learn(&mut parts, i));
        let all = things(&parts, 0);
        let of =
            |key: &str, v: Value| order(&added(all.iter().find(|t| t.key == key).unwrap()), &v).map(|b| b["data"]["attributes"]["command"].clone());
        assert_eq!(
            (of("power_socket:cc", json!(true)).unwrap(), of("mower:aa", json!("start")).unwrap()),
            (json!("START_OVERRIDE"), json!("START_SECONDS_TO_OVERRIDE"))
        );
        assert!(of("mower:aa", json!("dance")).is_err() && of("valve:bb:1", json!(5)).is_err());
    }

    #[tokio::test]
    async fn an_application_signs_in_by_itself() {
        use super::super::tests::{maker, since};
        let (at, asked) =
            maker(
                |_, q| {
                    if q.contains("client_secret=s") { json!({"access_token": "a", "expires_in": 60}) } else { json!({"error": "invalid_client"}) }
                },
            )
            .await;
        let gardena = Gardena { login: at.clone(), api: at, ..Default::default() };
        let link = |secret: &str| super::super::lifx::tests::link("", &[("client", "k"), ("secret", secret)]);
        let Step::Done(keys) = gardena.connect(&Client::new(), &link("s")).await.unwrap() else { panic!() };
        assert_eq!(
            (&keys["access"], gardena.renew(&Client::new(), &link("s")).await.unwrap().len(), gardena.keeps()),
            (&json!("a"), 2, Some("duration"))
        );
        assert!(since(&asked)[0].starts_with("POST /oauth2/token grant_type=client_credentials&client_id=k&client_secret=s"));
        assert!(gardena.renew(&Client::new(), &link("no")).await.is_err());
    }
}
