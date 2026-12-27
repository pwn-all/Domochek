//! Rachio watering controllers and hose timers through the maker's cloud: https://rachio.readme.io
//! An owner may ask 3500 times a day. Every minute takes two questions: how everything is, and what one controller or one
//! base station waters right now; several of them take turns.
use super::*;

pub struct Rachio {
    api: String,
    valves: String,
    turns: Turns,
}
impl Default for Rachio {
    fn default() -> Self {
        Self { api: "https://api.rach.io/1/public".into(), valves: "https://cloud-rest.rach.io/valve".into(), turns: Turns::default() }
    }
}

/// The zones of all controllers. Only the one whose schedule was asked for says whether it waters.
fn zones(person: &Value, asked: &str, schedule: &Value, now: i64) -> Vec<Thing> {
    let mut out = vec![];
    for c in person["devices"].as_array().into_iter().flatten().take(50) {
        let Some(id) = c["id"].as_str() else { continue };
        for z in c["zones"].as_array().into_iter().flatten().filter(|z| z["enabled"] != false).take(100) {
            let Some(zone) = z["id"].as_str() else { continue };
            let on = schedule["status"] == "PROCESSING" && schedule["zoneId"] == zone;
            let ends = schedule["zoneStartDate"]
                .as_i64()
                .zip(schedule["zoneDuration"].as_i64())
                .map(|(at, s)| at.saturating_add(s.saturating_mul(1000)).saturating_sub(now) as f64 / 1000.);
            let mut t = sprinkler(zone, z["name"].as_str().unwrap_or("Rachio"), (id == asked).then_some(on), ends, 180.);
            t.model = c["model"].as_str().map(|m| format!("Rachio {m}"));
            t.online = c["status"] != "OFFLINE";
            t.config.insert("controller".into(), json!(id));
            out.push(t);
        }
    }
    out
}

fn valves(base: &str, all: &Value, now: i64) -> Vec<Thing> {
    let valve = |v: &Value| {
        let said = &v["state"]["reportedState"];
        let water = &said["lastWateringAction"];
        let start = water["start"].as_str().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok());
        let ends = start
            .zip(water["durationSeconds"].as_i64())
            .map(|(at, s)| at.timestamp_millis().saturating_add(s.saturating_mul(1000)).saturating_sub(now) as f64 / 1000.);
        let mut t = sprinkler(
            v["id"].as_str()?,
            v["name"].as_str().unwrap_or("Rachio"),
            Some(water.is_object() && ends.is_none_or(|left| left > 0.)),
            ends,
            180.,
        );
        if let Some(sec) = said["defaultRuntimeSeconds"].as_f64().filter(|s| *s >= 60.) {
            t.state.insert("duration".into(), json!((sec / 60.).round().min(180.)));
        }
        let low = match said["batteryStatus"].as_str() {
            Some("GOOD") => json!(false),
            Some("LOW" | "REPLACE") => json!(true),
            _ => Value::Null,
        };
        t.says(Capability { name: Some("Battery is low".into()), ..Capability::bool("battery_low") }, low);
        t.model = Some("Rachio Smart Hose Timer".into());
        t.online = said["connected"] != false;
        t.config.insert("base".into(), json!(base));
        Some(t)
    };
    all["valves"].as_array().into_iter().flatten().take(50).filter_map(valve).collect()
}

impl Rachio {
    async fn get(&self, http: &Client, link: &Link, url: String) -> Result<Value> {
        json(http.get(url).bearer_auth(link.get("key"))).await
    }
    async fn person(&self, http: &Client, link: &Link) -> Result<Value> {
        self.get(http, link, format!("{}/person/{}", self.api, link.get("person"))).await
    }
    async fn schedule(&self, http: &Client, link: &Link, controller: &str) -> Result<Value> {
        ensure!(plain(controller), GONE);
        self.get(http, link, format!("{}/device/{controller}/current_schedule", self.api)).await
    }
    async fn timers(&self, http: &Client, link: &Link, base: &str) -> Result<Vec<Thing>> {
        ensure!(plain(base), GONE);
        Ok(valves(base, &self.get(http, link, format!("{}/listValves/{base}", self.valves)).await?, now_ms()))
    }
}

#[async_trait]
impl Maker for Rachio {
    fn about(&self) -> About {
        About { id: "rachio", name: "Rachio", cloud: true, kind: "sprinkler", needs: vec![secret("key", "API key")], mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        let me = self.get(http, link, format!("{}/person/info", self.api)).await?;
        let id = me["id"].as_str().filter(|id| plain(id)).context("Check the API key.")?;
        Ok(Step::Done(Map::from_iter([("person".into(), json!(id))])))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let mut out = zones(&self.person(http, link).await?, "", &Value::Null, 0);
        let bases = lacking(self.get(http, link, format!("{}/listBaseStations/{}", self.valves, link.get("person"))).await)?;
        for id in bases["baseStations"].as_array().into_iter().flatten().take(20).filter_map(|b| b["id"].as_str()) {
            out.extend(self.timers(http, link, id).await?);
        }
        Ok(out)
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let of = |k: &str| devices.iter().filter_map(|d| d.config[k].as_str().map(String::from)).collect::<HashSet<_>>();
        let (controllers, bases) = (of("controller"), of("base"));
        let turn = self.turns.next(controllers.iter().chain(&bases).map(String::as_str)).context(GONE)?;
        let mut out = vec![];
        if !controllers.is_empty() {
            let schedule = if controllers.contains(turn) { self.schedule(http, link, turn).await? } else { Value::Null };
            out = zones(&self.person(http, link).await?, turn, &schedule, now_ms());
        }
        if bases.contains(turn) {
            out.extend(self.timers(http, link, turn).await?);
        }
        // Whose turn it is not stays as it was.
        for d in devices.iter().filter(|d| d.config["base"].as_str().is_some_and(|b| b != turn)) {
            out.push(Thing::skipped(d));
        }
        Ok(out)
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        ensure!(cap == "on", GONE);
        let on = *value == true;
        let (url, body, whose) = match (d.config["base"].as_str(), d.config["controller"].as_str()) {
            (Some(b), _) if on => (format!("{}/startWatering", self.valves), json!({"valveId": d.key, "durationSeconds": lasting(d)}), b),
            (Some(b), _) => (format!("{}/stopWatering", self.valves), json!({"valveId": d.key}), b),
            (_, Some(c)) if on => (format!("{}/zone/start", self.api), json!({"id": d.key, "duration": lasting(d)}), c),
            // shortcut: Rachio stops a controller, not a zone, so what waits behind this zone is stopped as well
            (_, Some(c)) => {
                // Another zone that waters now goes on.
                let now = self.schedule(http, link, c).await?;
                if now["status"] == "PROCESSING" && now["zoneId"].as_str().is_some_and(|zone| zone != d.key) {
                    return Ok(());
                }
                (format!("{}/device/stop_water", self.api), json!({"id": c}), c)
            }
            _ => bail!(GONE),
        };
        bytes(http.put(url).bearer_auth(link.get("key")).json(&body)).await?;
        self.turns.hurry(whose);
        Ok(())
    }
    fn keeps(&self) -> Option<&'static str> {
        Some("duration")
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::added, *};
    use axum::{
        Json, Router,
        extract::Path,
        http::Uri,
        routing::{get, put},
    };

    fn person() -> Value {
        json!({"id": "p", "devices": [
            {"id": "c1", "status": "ONLINE", "model": "GEN3", "zones": [
                {"id": "z1", "name": "Front", "enabled": true}, {"id": "z2", "name": "Back", "enabled": true}, {"id": "z3", "enabled": false}]},
            {"id": "c2", "status": "OFFLINE", "zones": [{"id": "z4", "name": "Barn"}]}]})
    }

    #[test]
    fn only_the_controller_that_was_asked_knows() {
        let schedule = json!({"status": "PROCESSING", "zoneId": "z2", "zoneStartDate": 1_000_000, "zoneDuration": 300});
        let all = zones(&person(), "c1", &schedule, 1_060_000);
        let short: Vec<_> = all.iter().map(|t| (t.key.as_str(), t.online, t.state.get("on"), t.state.get("remaining"))).collect();
        let (on, off) = (json!(true), json!(false));
        let (four, none) = (json!(4.), json!(0.));
        assert_eq!(short, [("z1", true, Some(&off), Some(&none)), ("z2", true, Some(&on), Some(&four)), ("z4", false, None, None)]);

        let timers = json!({"valves": [
            {"id": "v1", "name": "Hose", "state": {"reportedState": {"connected": true, "defaultRuntimeSeconds": 1200, "batteryStatus": "LOW",
                "lastWateringAction": {"start": "2026-05-01T06:00:00Z", "durationSeconds": 600}}}},
            {"id": "v2", "state": {}}, {}]});
        let at = chrono::DateTime::parse_from_rfc3339("2026-05-01T06:08:00Z").unwrap().timestamp_millis();
        let all = valves("b1", &timers, at);
        assert_eq!(Value::Object(all[0].state.clone()), json!({"on": true, "remaining": 2., "duration": 20., "battery_low": true}));
        assert_eq!((all.len(), all[1].state["on"].clone()), (2, off));
    }

    #[tokio::test]
    async fn two_questions_a_minute_and_a_zone_that_starts() {
        let asked = Arc::new(Mutex::new(vec![]));
        let (reads, puts) = (asked.clone(), asked.clone());
        let app = Router::new()
            .route("/person/{id}", get(|Path(id): Path<String>| async move { Json(if id == "info" { json!({"id": "p"}) } else { person() }) }))
            .route(
                "/device/{id}/current_schedule",
                get(move |Path(id): Path<String>| async move {
                    let waters = if id == "c1" { json!({"status": "PROCESSING", "zoneId": "z2"}) } else { json!({}) };
                    reads.lock().unwrap().push(id);
                    Json(waters)
                }),
            )
            .fallback(put(move |uri: Uri, body: String| async move { puts.lock().unwrap().push(format!("{uri} {body}")) }));
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}", server.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(server, app).await });
        let (rachio, http) = (Rachio { api: at.clone(), valves: at, ..Default::default() }, Client::new());
        let mut link = Link::default();
        let Step::Done(keys) = rachio.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys = keys;
        // This account has no hose timers.
        let devices: Vec<_> = rachio.list(&http, &link).await.unwrap().iter().map(added).collect();
        assert_eq!(devices.len(), 3);
        rachio.command(&http, &link, &devices[2], "on", &json!(true)).await.unwrap();
        rachio.command(&http, &link, &devices[2], "on", &json!(false)).await.unwrap();
        // Just told something, it goes before the other controller.
        rachio.read(&http, &link, &devices).await.unwrap();
        assert_eq!(*asked.lock().unwrap(), [r#"/zone/start {"duration":600,"id":"z4"}"#, "c2", r#"/device/stop_water {"id":"c2"}"#, "c2"]);
        // The front was off already, and the back goes on.
        asked.lock().unwrap().clear();
        rachio.command(&http, &link, &devices[0], "on", &json!(false)).await.unwrap();
        assert_eq!(*asked.lock().unwrap(), ["c1"]);
    }

    #[tokio::test]
    async fn a_hose_timer_is_listed_and_told() {
        use super::super::tests::{maker, since};
        let (at, asked) = maker(|_, q| match q {
            "GET /person/p" => json!({"id": "p", "devices": []}),
            "GET /listBaseStations/p" => json!({"baseStations": [{"id": "b1"}]}),
            "GET /listValves/b1" => {
                json!({"valves": [{"id": "v1", "name": "Hose", "state": {"reportedState": {"connected": true, "batteryStatus": "GOOD"}}}]})
            }
            _ => json!({}),
        })
        .await;
        let (rachio, http) = (Rachio { api: at.clone(), valves: at, ..Default::default() }, Client::new());
        let link = super::super::lifx::tests::link("", &[("key", "k"), ("person", "p")]);
        let all = rachio.list(&http, &link).await.unwrap();
        let mut d = added(&all[0]);
        assert_eq!((all.len(), d.name.as_str(), &d.state["battery_low"], rachio.keeps()), (1, "Hose", &json!(false), Some("duration")));
        d.state.insert("duration".into(), json!(5));
        since(&asked);
        rachio.command(&http, &link, &d, "on", &json!(true)).await.unwrap();
        rachio.command(&http, &link, &d, "on", &json!(false)).await.unwrap();
        assert_eq!(since(&asked), [r#"PUT /startWatering {"durationSeconds":300,"valveId":"v1"}"#, r#"PUT /stopWatering {"valveId":"v1"}"#]);
        assert!(rachio.command(&http, &link, &d, "dance", &json!(true)).await.is_err());
        assert_eq!(rachio.read(&http, &link, &[d]).await.unwrap().len(), 1);
    }
}
