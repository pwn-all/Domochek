//! Hunter Douglas PowerView, sold as Luxaflex in Europe. Generation 3: the gateway's own OpenAPI "PowerView Gen3 Gateway" 1.10.0.
//! Generation 2: "PowerView Hub API" 2.0.0. The stop command of generation 2, which rail a top-down blind counts from, how far slats turn and
//! what the battery steps mean come from aiopvapi (BSD-3-Clause, https://github.com/sander76/aio-powerview-api).
use super::*;
use crate::adapters::driven;
use base64::{Engine, prelude::BASE64_STANDARD};

pub struct PowerView;

const THIRD: &str = "_PowerView-G3._tcp.local.";
const SECOND: &str = "_powerview._tcp.local.";
/// What can move, in the order of generation 2's numbers, and what we call it.
const PARTS: [(&str, &str); 3] = [("primary", "position"), ("secondary", "second_position"), ("tilt", "tilt")];

fn third(link: &Link) -> bool {
    link.get("generation") == "3"
}

/// How far open a part is, in percent. Generation 2 counts to 65535, and its closed blinds are often a step or two above zero.
/// `quarter`: slats that turn by 90° are open at half of that. Those that turn by 180° are open in the middle and closed at both ends (`light`).
fn open(v: &Value, part: usize, quarter: bool) -> Option<f64> {
    let share = match v["posKind1"].is_null() {
        true => v[PARTS[part].0].as_f64()?,
        false => {
            let i = [1, 2].into_iter().find(|i| v[format!("posKind{i}")] == part + 1)?;
            v[format!("position{i}")].as_f64()? / if quarter && part == 2 { 32767. } else { 65535. }
        }
    };
    Some(share.clamp(0., 1.) * 100.)
}

/// How much light slats let through that turn by 180°.
fn light(turned: f64) -> f64 {
    100. - (turned - 50.).abs() * 2.
}

fn thing(link: &Link, v: &Value) -> Option<Thing> {
    let id = v["id"].as_u64()?;
    let coded = v["name"].as_str().and_then(|n| String::from_utf8(BASE64_STANDARD.decode(n).ok()?).ok());
    let name = v["ptName"].as_str().map(String::from).or(coded).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| "PowerView".into());
    let mut t = Thing::new(format!("{}:{id}", link.get("serial")), name, "cover");
    let positions = &v["positions"];
    // A blind that hangs from below is closed at the top; one that only turns its slats has nothing else to open.
    let can = v["capabilities"].as_u64();
    let (topdown, first) = (can == Some(6), if can == Some(5) { 2 } else { 0 });
    let quarter = !third(link) && matches!(can, Some(1 | 9));
    t.config = Map::from_iter([("id".into(), json!(id)), ("topdown".into(), json!(topdown)), ("first".into(), json!(first))]);
    t.config.insert("quarter".into(), json!(quarter));
    let open = |part| open(positions, part, quarter);
    let [status, action] = driven(true);
    t.can(action);
    // Some hubs of generation 2 report the slats under the number of the blind.
    let main = open(first).or_else(|| open(0));
    // Slats that turn only while the blind is down are named alone then.
    let main = main.or_else(|| (matches!(can, Some(1 | 9 | 10)) && open(2).is_some()).then_some(0.)).map(|p| if topdown { 100. - p } else { p });
    let main = main.map(|p| if first == 2 { light(p) } else { p }.round());
    t.says(status, json!(main.map(|p| if p > 0. { "open" } else { "closed" })));
    let range = |id: &str| Capability::number(id, "%").writable().range(0., 100.);
    t.says(range("position"), json!(main));
    // Generation 3 tells a number for every part, also for those the blind does not have. "Twist" is the one that hides its slats.
    let has = [true, can.is_none_or(|c| c >= 7), can.is_none_or(|c| matches!(c, 1 | 2 | 4 | 9 | 10)) || v["type"] == 44];
    for (part, name) in [(1, "Second rail or fabric"), (2, "Slats")] {
        if part != first && (has[part] || !third(link)) {
            t.says(Capability { name: Some(name.into()), ..range(PARTS[part].1) }, json!(open(part).map(f64::round)));
        }
    }
    // 4 on the older hub is a plug; the steps stand for up to 20, 50 and 100 %.
    let steps = v["batteryStatus"].as_u64().filter(|_| v["powerType"] != 1);
    let least = if third(link) { 0 } else { 1 };
    let battery = steps.filter(|s| (least..=3).contains(s)).map(|s| [0, 20, 50, 100][s as usize]);
    t.says(Capability::number("battery", "%"), json!(battery));
    Some(t)
}

/// The path and what goes there.
fn order(third: bool, d: &Device, cap: &str, value: &Value) -> Result<(String, Value)> {
    let id = d.config["id"].as_u64().context(GONE)?;
    let first = d.config["first"].as_u64().unwrap_or(0) as usize;
    let part = match cap {
        "action" | "position" => first,
        _ => PARTS.iter().position(|(_, ours)| *ours == cap).context(GONE)?,
    };
    let percent = match value.as_str() {
        Some("stop") if third => return Ok((format!("/home/shades/stop?ids={id}"), json!({}))),
        Some("stop") => return Ok((format!("/api/shades/{id}"), json!({"shade": {"motion": "stop"}}))),
        Some("open") => 100.,
        Some("close") => 0.,
        _ => value.as_f64().context(GONE)?.clamp(0., 100.),
    };
    let percent = if part == 2 && first == 2 { percent / 2. } else { percent };
    let share = if part == 0 && d.config["topdown"] == true { 100. - percent } else { percent } / 100.;
    Ok(match third {
        true => (format!("/home/shades/positions?ids={id}"), json!({"positions": {PARTS[part].0: share}})),
        false => {
            let most = if part == 2 && d.config["quarter"] == true { 32767. } else { 65535. };
            let positions = json!({"posKind1": part + 1, "position1": (share * most).round() as u32});
            (format!("/api/shades/{id}"), json!({"shade": {"positions": positions}}))
        }
    })
}

/// What an event of generation 3 means for this blind.
fn moving(t: &Thing, said: &Value) -> Option<Change> {
    let first = t.config["first"].as_u64()? as usize;
    let far = |of: &str| open(&said[of], first, false).map(|p| if first == 2 { light(p) } else { p }.round());
    let (from, to) = (far("currentPositions")?, far("targetPositions")?);
    let up = if from == to { return None } else { (to > from) != (t.config["topdown"] == true) };
    let state = Map::from_iter([("status".into(), json!(if up { "opening" } else { "closing" }))]);
    Some(Change::Says { key: t.key.clone(), state })
}

#[async_trait]
impl Maker for PowerView {
    fn about(&self) -> About {
        About { id: "powerview", name: "PowerView / Luxaflex", cloud: false, kind: "cover", needs: vec![host()], mdns: Some(THIRD) }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        let ask = async |path: &str| json(http.get(link.url("http", path)?)).await;
        let (generation, serial) = match ask("/gateway/info").await {
            Ok(v) if v["serialNumber"].is_string() => ("3", v["serialNumber"].clone()),
            Err(e) if e.to_string() == SILENT => return Err(e),
            _ => ("2", ask("/api/userdata").await?["userData"]["serialNumber"].clone()),
        };
        ensure!(serial.as_str().is_some_and(plain), "The answer makes no sense. Is this the right address?");
        Ok(Step::Done(Map::from_iter([("generation".into(), json!(generation)), ("serial".into(), serial)])))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = if third(link) {
            let (status, body) = answer(http.get(link.url("http", "/home/shades")?)).await?;
            ensure!(status != StatusCode::BAD_REQUEST, "This is not the main gateway of the home. Enter the address of the other one.");
            serde_json::from_slice(&good(status, body)?).unwrap_or_default()
        } else {
            json(http.get(link.url("http", "/api/shades")?)).await?["shadeData"].clone()
        };
        let all = all.as_array().context("The answer makes no sense. Is this the right address?")?;
        Ok(all.iter().take(500).filter_map(|v| thing(link, v)).collect())
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let (path, body) = order(third(link), d, cap, value)?;
        let said = json(http.put(link.url("http", &path)?).json(&body)).await?;
        ensure!(said["err"].as_i64().unwrap_or(0) == 0, "The blind did not react. Check its battery and try again.");
        Ok(())
    }
    /// shortcut: a generation 2 hub does not notice a blind that was moved by hand or by its remote control, ask the blind itself
    /// (`?refresh=true`) once somebody accepts what that costs its battery
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(60)
    }
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        if !third(link) {
            return std::future::pending().await;
        }
        let all = self.list(http, link).await?;
        let events = http.get(link.url("http", "/home/shades/events?sse=true")?);
        stream(events, Duration::from_secs(3600), &tx, |said| {
            let said: Value = serde_json::from_str(&said.data).unwrap_or_default();
            let known = all.iter().find(|t| said["id"].is_u64() && t.config["id"] == said["id"]);
            match said["evt"].as_str() {
                Some("motion-started") => known.and_then(|t| moving(t, &said)).into_iter().collect(),
                Some(_) => vec![Change::Look],
                None => vec![],
            }
        })
        .await
    }
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        tokio::try_join!(browse(THIRD, found.clone()), browse(SECOND, found)).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::lifx::tests::{added, link},
        *,
    };
    use axum::{Json, Router, http::StatusCode, routing::get};

    fn of(generation: &str, v: Value) -> Thing {
        thing(&link("h", &[("generation", generation), ("serial", "A1")]), &v).unwrap()
    }

    #[test]
    fn both_generations_say_how_far_open_a_blind_is() {
        let new = of(
            "3",
            json!({"id": 12, "name": "SzE=", "ptName": "Kitchen", "capabilities": 2, "powerType": 0, "batteryStatus": 1, "positions": {"primary": 0.254, "tilt": 0.5}}),
        );
        assert_eq!((new.key.as_str(), new.name.as_str()), ("A1:12", "Kitchen"));
        assert_eq!(Value::Object(new.state.clone()), json!({"status": "open", "position": 25.0, "tilt": 50.0, "battery": 20}));
        let old = of(
            "2",
            json!({"id": 7, "name": "SGFsbA==", "batteryStatus": 4, "positions": {"posKind1": 1, "position1": 300, "posKind2": 2, "position2": 65535}}),
        );
        assert_eq!(old.name, "Hall");
        let ajar = of("2", json!({"id": 7, "positions": {"posKind1": 1, "position1": 655}}));
        assert_eq!((&ajar.state["status"], &ajar.state["position"]), (&json!("open"), &json!(1.0)), "as it was told");
        assert_eq!(Value::Object(old.state.clone()), json!({"status": "closed", "position": 0.0, "second_position": 100.0}));
        let below = of("3", json!({"id": 8, "capabilities": 6, "powerType": 1, "batteryStatus": 0, "positions": {"primary": 1}}));
        assert_eq!(Value::Object(below.state.clone()), json!({"status": "closed", "position": 0.0}));
        let turned = of("2", json!({"id": 7, "capabilities": 1, "positions": {"posKind1": 3, "position1": 32767}}));
        assert_eq!(Value::Object(turned.state.clone()), json!({"status": "closed", "position": 0.0, "tilt": 100.0}), "a quarter turn is all of it");
        let double = of("2", json!({"id": 7, "capabilities": 9, "positions": {"posKind1": 3, "position1": 32767}}));
        assert_eq!(Value::Object(double.state), json!({"status": "closed", "position": 0.0, "tilt": 100.0}));
        let every = json!({"primary": 0.5, "secondary": 0, "tilt": 0, "velocity": 0});
        let roller = |kind: u32| of("3", json!({"id": 9, "type": kind, "capabilities": 0, "positions": every}));
        assert_eq!(Value::Object(roller(6).state), json!({"status": "open", "position": 50.0}), "it has neither slats nor a second rail");
        assert_eq!(roller(44).state["tilt"], 0.0);
        for (at, status, position) in
            [(0., "closed", 0.), (0.125, "open", 25.), (0.25, "open", 50.), (0.5, "open", 100.), (0.75, "open", 50.), (1., "closed", 0.)]
        {
            let shutter = of("3", json!({"id": 9, "capabilities": 5, "positions": {"primary": 0, "tilt": at}}));
            assert_eq!(Value::Object(shutter.state.clone()), json!({"status": status, "position": position}));
            for (cap, value) in [("action", json!("open")), ("position", json!(100))] {
                assert_eq!(order(true, &added(&shutter), cap, &value).unwrap().1, json!({"positions": {"tilt": 0.5}}), "open is the middle");
            }
            let shuts = json!({"currentPositions": {"tilt": 0.5}, "targetPositions": {"tilt": 1}});
            assert!(matches!(moving(&shutter, &shuts), Some(Change::Says { state, .. }) if state["status"] == "closing"));
        }
        assert_eq!(of("2", json!({"id": 7, "capabilities": 2, "positions": {"posKind1": 3, "position1": 32767}})).state["tilt"], 50.0);
        assert!(thing(&Link::default(), &json!({"id": "7"})).is_none());

        let sent = |third, t: &Thing, cap, v| order(third, &added(t), cap, &v).unwrap();
        assert_eq!(sent(true, &new, "tilt", json!(25)), ("/home/shades/positions?ids=12".into(), json!({"positions": {"tilt": 0.25}})));
        assert_eq!(sent(true, &below, "action", json!("open")).1, json!({"positions": {"primary": 0.0}}));
        assert_eq!(
            sent(false, &old, "position", json!(50)),
            ("/api/shades/7".into(), json!({"shade": {"positions": {"posKind1": 1, "position1": 32768}}}))
        );
        assert_eq!(sent(false, &turned, "tilt", json!(100)).1, json!({"shade": {"positions": {"posKind1": 3, "position1": 32767}}}));
        assert_eq!(sent(false, &old, "action", json!("stop")).1, json!({"shade": {"motion": "stop"}}));
        let said = json!({"currentPositions": {"primary": 0.2}, "targetPositions": {"etaInSeconds": 7, "primary": 0.9}});
        assert!(matches!(moving(&below, &said), Some(Change::Says { state, .. }) if state["status"] == "closing"));
    }

    /// An older hub does not know the newer path, and that is how it is told apart.
    #[tokio::test]
    async fn the_generation_is_found_out() {
        let userdata = json!({"userData": {"serialNumber": "9F", "hubName": "SHVi"}});
        let old = Router::new().route("/api/userdata", get(move || async { Json(userdata) }));
        let new = Router::new()
            .route("/gateway/info", get(|| async { Json(json!({"fwVersion": "3.1", "serialNumber": "C3"})) }))
            .route("/home/shades", get(|| async { (StatusCode::BAD_REQUEST, Json(json!({"errMsg": "Multi-Gateway environment"}))) }));
        for (api, keys) in [(old, json!({"generation": "2", "serial": "9F"})), (new, json!({"generation": "3", "serial": "C3"}))] {
            let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let host = server.local_addr().unwrap();
            tokio::spawn(async move { axum::serve(server, api).await });
            let link = super::super::lifx::tests::connected(&PowerView, host).await;
            assert_eq!(Value::Object(link.keys.clone()), keys);
            if keys["generation"] == "3" {
                assert!(PowerView.list(&Client::new(), &link).await.unwrap_err().to_string().starts_with("This is not the main gateway"));
            }
        }
    }

    #[tokio::test]
    async fn blinds_of_both_generations_move_and_tell() {
        use crate::adapters::makers::tests::{maker, since};
        let (at, asked) = maker(|_, q| match q {
            "GET /home/shades" => {
                json!([{"id": 12, "ptName": "Kitchen", "positions": {"primary": 0.2}}, {"id": 13, "capabilities": 5, "positions": {"tilt": 0.5}}, {}])
            }
            "GET /api/shades" => json!({"shadeData": [{"id": 7, "positions": {"posKind1": 1, "position1": 65535}}]}),
            "GET /home/shades/events?sse=true" => json!(
                [
                    json!({"evt": "motion-started", "id": 12, "currentPositions": {"primary": 0.2}, "targetPositions": {"primary": 0.9}}),
                    json!({"evt": "motion-started", "id": 99}),
                    json!({"evt": "motion-stopped", "id": 12}),
                    json!({"isoDate": "now"}),
                ]
                .map(|e| format!("data: {e}\n\n"))
                .concat()
            ),
            q if q.contains("ids=13") => json!({"err": 3}),
            _ => json!({"err": 0}),
        })
        .await;
        let http = Client::new();
        let of = |generation: &str| link(at.trim_start_matches("http://"), &[("generation", generation), ("serial", "A1")]);
        let new = PowerView.list(&http, &of("3")).await.unwrap();
        assert_eq!(
            new.iter().map(|t| (t.name.as_str(), t.state["position"].as_f64())).collect::<Vec<_>>(),
            [("Kitchen", Some(20.)), ("PowerView", Some(100.))]
        );
        let old = PowerView.list(&http, &of("2")).await.unwrap().remove(0);
        since(&asked);
        PowerView.command(&http, &of("3"), &added(&new[0]), "action", &json!("close")).await.unwrap();
        PowerView.command(&http, &of("3"), &added(&new[0]), "action", &json!("stop")).await.unwrap();
        PowerView.command(&http, &of("2"), &added(&old), "action", &json!("close")).await.unwrap();
        assert_eq!(
            since(&asked),
            [
                r#"PUT /home/shades/positions?ids=12 {"positions":{"primary":0.0}}"#,
                "PUT /home/shades/stop?ids=12 {}",
                r#"PUT /api/shades/7 {"shade":{"positions":{"posKind1":1,"position1":0}}}"#,
            ]
        );
        let stuck = PowerView.command(&http, &of("3"), &added(&new[1]), "position", &json!(10)).await.unwrap_err();
        assert!(stuck.to_string().starts_with("The blind did not react."));
        assert!(PowerView.command(&http, &of("3"), &added(&new[0]), "dance", &json!(1)).await.is_err());
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        PowerView.listen(&http, &of("3"), tx).await.unwrap();
        assert!(matches!(rx.recv().await, Some(Change::Says { key, state }) if key == "A1:12" && state["status"] == "opening"));
        assert!(matches!(rx.recv().await, Some(Change::Look)) && rx.recv().await.is_none());
        let (at, _) = maker(|_, _| json!("[1]")).await;
        let odd = link(at.trim_start_matches("http://"), &[("generation", "2")]);
        assert!(PowerView.list(&http, &odd).await.is_err() && PowerView.connect(&http, &odd).await.is_err());
    }
}
