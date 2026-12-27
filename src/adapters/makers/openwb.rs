//! openWB 2.x over its simpleAPI in the home network: https://wiki.openwb.de/doku.php?id=openwb:vc:2.3.x:simpleapi
//! Units, signs and the names of the charging modes in the answers come from https://github.com/openWB/core (GPL, facts only) and
//! https://github.com/tmp-hallenser/ha-openwb2 (MIT): totals are Wh; meter + from the grid, battery + charging, solar − producing.
use super::*;

pub struct OpenWb;

const API: &str = "/openWB/simpleAPI/simpleapi.php";

/// What a part is called in the list, the question for all of its values, and what it is in the hub.
const PARTS: [(&str, &str, &str, &str); 4] = [
    ("chargepoint", "get_chargepoint_all", "ev_charger", "openWB"),
    ("counter", "get_counter", "meter", "openWB meter"),
    ("battery", "battery", "battery", "openWB battery"),
    ("pv", "pv", "solar", "openWB solar"),
];
/// The mode in the answers, in the orders, and here.
const MODES: [(&str, &str, &str); 5] = [
    ("instant_charging", "instant", "instant"),
    ("pv_charging", "pv", "solar"),
    ("eco_charging", "eco", "eco"),
    ("scheduled_charging", "target", "scheduled"),
    ("stop", "stop", "stop"),
];

fn thing(link: &str, name: &str, v: &Value) -> Option<Thing> {
    let (part, id) = name.rsplit_once('_')?;
    let (_, _, kind, title) = PARTS.into_iter().find(|p| p.0 == part)?;
    // It has no serial numbers, but the numbers it gives its parts stay.
    id.parse::<u32>().ok()?;
    let mut t = Thing::new(format!("{link}:{name}"), v["config_name"].as_str().filter(|n| !n.is_empty()).unwrap_or(title), kind);
    let n = |key: &str| v[key].as_f64().or_else(|| v[key].as_str()?.parse().ok());
    let kwh = |key: &str| json!(n(key).filter(|wh| *wh > 0.).map(|wh| wh / 1000.));
    let way = if part == "pv" { -1. } else { 1. };
    t.says(Capability::number("power", "W"), json!(n("power").map(|w| w * way + 0.)));
    t.says(Capability::number("energy", "kWh"), kwh(if part == "pv" { "exported" } else { "imported" }));
    if part == "counter" || part == "battery" {
        t.says(Capability::number("energy_export", "kWh"), kwh("exported"));
    }
    if part == "battery" {
        t.says(Capability::number("soc", "%"), json!(n("soc")));
    }
    if part == "chargepoint" {
        t.config.insert("id".into(), json!(id));
        let status = match (n("fault_state"), v["charge_state"] == true, v["plug_state"] == true) {
            (Some(2.), ..) => "error",
            (_, true, _) => "charging",
            (_, _, true) => "ready",
            _ => "idle",
        };
        t.says(Capability::list("status", "enum", &["idle", "ready", "charging", "error"]), status);
        t.says(Capability::bool("on").writable(), json!(v["manual_lock"].as_bool().map(|locked| !locked)));
        let mode = Capability { name: Some("Charging mode".into()), ..Capability::list("charge_mode", "enum", &MODES.map(|m| m.2)) };
        t.says(mode.writable(), json!(MODES.iter().find(|m| v["chargemode"] == m.0).map(|m| m.2)));
        let amps = Capability { name: Some("Current limit".into()), step: Some(1.), ..Capability::number("current_limit", "A") };
        t.says(amps.writable().range(6., 32.), json!(n("instant_charging_current")));
        // 0 also stands for a car that does not tell.
        t.knows(Capability::number("soc", "%"), json!(n("soc").filter(|p| *p > 0. && *p <= 100.)));
    }
    Some(t)
}

fn change(cap: &str, value: &Value) -> Result<(&'static str, String)> {
    Ok(match cap {
        "on" => ("chargepoint_lock", if value == true { "0" } else { "1" }.into()),
        "charge_mode" => ("set_chargemode", MODES.iter().find(|m| value == m.2).context(GONE)?.1.into()),
        "current_limit" => ("chargecurrent", value.as_f64().context(GONE)?.clamp(6., 32.).round().to_string()),
        _ => bail!(GONE),
    })
}

/// Its user management is the only thing that refuses anybody.
fn open<T>(said: Result<T>) -> Result<T> {
    said.map_err(|e| match e.to_string() == SIGN_IN {
        true => anyhow::anyhow!("The openWB wants a user and a password, which the hub cannot give yet. Switch off its user management."),
        false => e,
    })
}

#[async_trait]
impl Maker for OpenWb {
    fn about(&self) -> About {
        About { id: "openwb", name: "openWB", cloud: false, kind: "ev_charger", needs: vec![host()], mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let url = link.url("http", API)?;
        // Before version 2.3 there is no such list; “auto” then stands for the first of each.
        let parts = open(lacking(json(http.get(&url).query(&[("list_components", "all")])).await))?;
        let ids = |part: &str| match parts[part].as_array() {
            Some(ids) => ids.iter().filter_map(Value::as_u64).take(8).map(|id| id.to_string()).collect(),
            None => vec!["auto".to_string()],
        };
        let ids = PARTS.map(|p| (p.1, ids(p.0)));
        let mut out = vec![];
        for i in 0..ids.iter().map(|p| p.1.len()).max().unwrap_or_default() {
            let asked: Vec<_> = ids.iter().filter_map(|(question, ids)| Some((*question, ids.get(i)?))).collect();
            let said = open(json(http.get(&url).query(&asked)).await)?;
            out.extend(said.as_object().into_iter().flatten().filter_map(|(name, v)| thing(&link.id, name, v)));
        }
        ensure!(!out.is_empty(), "The answer makes no sense. Is this the right address?");
        Ok(out)
    }
    async fn command(&self, http: &Client, link: &Link, device: &Device, cap: &str, value: &Value) -> Result<()> {
        let (order, value) = change(cap, value)?;
        let id = device.config["id"].as_str().context(GONE)?;
        let said = open(json(http.post(link.url("http", API)?).form(&[(order, value.as_str()), ("chargepoint_nr", id)])).await)?;
        ensure!(said["success"] == true, "The openWB refused. Look at the charge point on its page.");
        Ok(())
    }
    fn every(&self, _: usize) -> Duration {
        // Each part is a question of its own.
        Duration::from_secs(10)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::makers::tests::added;
    use axum::{Json, Router, extract::RawQuery, routing::get};

    #[tokio::test]
    async fn two_charge_points_and_the_house_are_read_and_one_is_set() {
        let orders = Arc::new(Mutex::new(vec![]));
        let log = orders.clone();
        let read = async |RawQuery(q): RawQuery| {
            let point = |power: i32, mode: &str| {
                json!({"power": power, "imported": 5400000, "config_name": "Garage", "fault_state": 0, "plug_state": true, "charge_state": power > 0,
                    "manual_lock": false, "chargemode": mode, "instant_charging_current": 16, "soc": 0})
            };
            Json(match q.unwrap_or_default().as_str() {
                "list_components=all" => json!({"chargepoint": [3, 7], "battery": [2], "pv": [1], "counter": [0], "consumer": [], "io": []}),
                "get_chargepoint_all=3&get_counter=0&battery=2&pv=1" => json!({
                    "chargepoint_3": point(7200, "pv_charging"),
                    "counter_0": {"power": -350.5, "imported": 1200000, "exported": 800500},
                    "battery_2": {"power": 900, "soc": 64, "imported": 50000, "exported": 45000},
                    "pv_1": {"power": -8450, "exported": 9000000}}),
                "get_chargepoint_all=7" => json!({"chargepoint_7": point(0, "stop")}),
                q => panic!("{q}"),
            })
        };
        let write = async move |body: String| {
            log.lock().unwrap().push(body.clone());
            Json(json!({"success": !body.starts_with("chargecurrent"), "message": ""}))
        };
        let app = Router::new().route(API, get(read).post(write));
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = json!(server.local_addr().unwrap().to_string());
        tokio::spawn(async move { axum::serve(server, app).await });
        let link = Link { id: "l".into(), answers: Map::from_iter([("host".into(), host)]), ..Default::default() };
        let http = Client::new();
        let list = OpenWb.list(&http, &link).await.unwrap();
        let state = |key: &str| Value::Object(list.iter().find(|t| t.key == key).unwrap().state.clone());
        let point =
            json!({"power": 7200.0, "energy": 5400.0, "status": "charging", "on": true, "charge_mode": "solar", "current_limit": 16.0, "soc": null});
        assert_eq!((list.len(), state("l:chargepoint_3")), (5, point));
        assert_eq!((&state("l:chargepoint_7")["status"], &state("l:chargepoint_7")["charge_mode"]), (&json!("ready"), &json!("stop")));
        assert_eq!(state("l:counter_0"), json!({"power": -350.5, "energy": 1200.0, "energy_export": 800.5}));
        assert_eq!(state("l:battery_2"), json!({"power": 900.0, "soc": 64.0, "energy": 50.0, "energy_export": 45.0}));
        assert_eq!(state("l:pv_1"), json!({"power": 8450.0, "energy": 9000.0}));

        let d = added(list.iter().find(|t| t.key == "l:chargepoint_7").unwrap());
        OpenWb.command(&http, &link, &d, "charge_mode", &json!("scheduled")).await.unwrap();
        OpenWb.command(&http, &link, &d, "on", &json!(false)).await.unwrap();
        assert!(OpenWb.command(&http, &link, &d, "current_limit", &json!(40)).await.unwrap_err().to_string().contains("refused"));
        let told = ["set_chargemode=target&chargepoint_nr=7", "chargepoint_lock=1&chargepoint_nr=7", "chargecurrent=32&chargepoint_nr=7"];
        assert_eq!(*orders.lock().unwrap(), told);
    }

    #[tokio::test]
    async fn an_old_one_a_locked_one_and_every_state() {
        use super::super::{
            lifx::tests::link,
            tests::{maker, since},
        };
        let of = |more: Value| thing("l", "chargepoint_3", &more).unwrap();
        for (said, status) in [(json!({"fault_state": 2, "charge_state": true}), "error"), (json!({"plug_state": false}), "idle")] {
            assert_eq!(of(said).state["status"], status);
        }
        assert!(change("dance", &json!(1)).is_err() && change("charge_mode", &json!("dance")).is_err());
        let (at, asked) = maker(|_, q| if q.contains("list_components") { json!(404) } else { json!({"counter_0": {"power": 5}}) }).await;
        let http = Client::new();
        assert_eq!(OpenWb.list(&http, &link(at.trim_start_matches("http://"), &[])).await.unwrap()[0].kind, "meter");
        assert!(
            since(&asked)[1].contains("get_chargepoint_all=auto&get_counter=auto&battery=auto&pv=auto"),
            "before version 2.3 nobody tells the numbers"
        );
        for (status, says) in [(401, "The openWB wants a user and a password"), (429, BUSY)] {
            let (at, _) = maker(move |_, _| json!(status)).await;
            assert!(OpenWb.list(&http, &link(at.trim_start_matches("http://"), &[])).await.unwrap_err().to_string().starts_with(says));
        }
    }
}
