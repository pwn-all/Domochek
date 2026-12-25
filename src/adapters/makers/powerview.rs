//! Hunter Douglas PowerView, sold as Luxaflex in Europe. Generation 3: the gateway's own OpenAPI "PowerView Gen3 Gateway" 1.10.0.
//! Generation 2: "PowerView Hub API" 2.0.0. The stop command of generation 2, which rail a top-down blind counts from and what the battery
//! steps mean come from aiopvapi (BSD-3-Clause, https://github.com/sander76/aio-powerview-api).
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
fn open(v: &Value, part: usize) -> Option<f64> {
    let share = match v["posKind1"].is_null() {
        true => v[PARTS[part].0].as_f64()?,
        false => {
            let i = [1, 2].into_iter().find(|i| v[format!("posKind{i}")] == part + 1)?;
            v[format!("position{i}")].as_f64()? / 65535.
        }
    };
    let percent = share.clamp(0., 1.) * 100.;
    Some(if percent < 1. { 0. } else { percent.round() })
}

fn thing(link: &Link, v: &Value) -> Option<Thing> {
    let id = v["id"].as_u64()?;
    let coded = v["name"].as_str().and_then(|n| String::from_utf8(BASE64_STANDARD.decode(n).ok()?).ok());
    let name = v["ptName"].as_str().map(String::from).or(coded).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| "PowerView".into());
    let mut t = Thing::new(format!("{}:{id}", link.get("serial")), name, "cover");
    let positions = &v["positions"];
    // A blind that hangs from below is closed at the top; one that only turns its slats has nothing else to open.
    let (topdown, first) = (v["capabilities"] == 6, if v["capabilities"] == 5 { 2 } else { 0 });
    t.config = Map::from_iter([("id".into(), json!(id)), ("topdown".into(), json!(topdown)), ("first".into(), json!(first))]);
    let [status, action] = driven(true);
    t.can(action);
    // Some hubs of generation 2 report the slats under the number of the blind.
    let main = open(positions, first).or_else(|| open(positions, 0)).map(|p| if topdown { 100. - p } else { p });
    t.says(status, json!(main.map(|p| if p > 0. { "open" } else { "closed" })));
    let range = |id: &str| Capability::number(id, "%").writable().range(0., 100.);
    t.says(range("position"), json!(main));
    for (part, name) in [(1, "Second rail or fabric"), (2, "Slats")] {
        if part != first {
            t.says(Capability { name: Some(name.into()), ..range(PARTS[part].1) }, json!(open(positions, part)));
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
    let share = if part == 0 && d.config["topdown"] == true { 100. - percent } else { percent } / 100.;
    Ok(match third {
        true => (format!("/home/shades/positions?ids={id}"), json!({"positions": {PARTS[part].0: share}})),
        false => {
            let positions = json!({"posKind1": part + 1, "position1": (share * 65535.).round() as u32});
            (format!("/api/shades/{id}"), json!({"shade": {"positions": positions}}))
        }
    })
}

/// What an event of generation 3 means for this blind.
fn moving(t: &Thing, said: &Value) -> Option<Change> {
    let first = t.config["first"].as_u64()? as usize;
    let (from, to) = (open(&said["currentPositions"], first)?, open(&said["targetPositions"], first)?);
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
            json(http.get(link.url("http", "/api/shades")?)).await?["shadeData"].take()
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
        assert_eq!(Value::Object(old.state.clone()), json!({"status": "closed", "position": 0.0, "second_position": 100.0}));
        let below = of("3", json!({"id": 8, "capabilities": 6, "powerType": 1, "batteryStatus": 0, "positions": {"primary": 1}}));
        assert_eq!(Value::Object(below.state.clone()), json!({"status": "closed", "position": 0.0}));
        assert!(thing(&Link::default(), &json!({"id": "7"})).is_none());

        let sent = |third, t: &Thing, cap, v| order(third, &added(t), cap, &v).unwrap();
        assert_eq!(sent(true, &new, "tilt", json!(25)), ("/home/shades/positions?ids=12".into(), json!({"positions": {"tilt": 0.25}})));
        assert_eq!(sent(true, &below, "action", json!("open")).1, json!({"positions": {"primary": 0.0}}));
        assert_eq!(
            sent(false, &old, "position", json!(50)),
            ("/api/shades/7".into(), json!({"shade": {"positions": {"posKind1": 1, "position1": 32768}}}))
        );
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
}
