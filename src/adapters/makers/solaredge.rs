//! SolarEdge through its monitoring API, for inverters without Modbus in the home network. The maker's document
//! (se_monitoring_api.pdf) refused to be downloaded, so paths and fields come from Home Assistant (Apache-2.0) and aiosolaredge
//! (MIT). A site may be asked about 300 times a day: the flow every 5½ minutes and the total every hour make 286.
//! Signs: every power is positive, and `connections` name the direction.
use super::*;
use crate::adapters::mqtt::entities::num;

pub struct SolarEdge {
    api: String,
    known: Mutex<HashMap<String, Known>>,
}
impl Default for SolarEdge {
    fn default() -> Self {
        Self { api: "https://monitoringapi.solaredge.com".into(), known: Mutex::default() }
    }
}

/// What was said about a site, so that the next question can be spared.
#[derive(Clone, Default)]
struct Known {
    at: i64,
    flows: bool,
    overview: Value,
}

const HOUR: i64 = 3_600_000;

fn things(site: &str, flow: &Value, overview: &Value) -> Vec<Thing> {
    let wh = |of: &str| num(&overview[of]["energy"]).unwrap_or(0.);
    // Now and then it says 0, or less than for this year.
    let total = Some(wh("lifeTimeData")).filter(|all| ["lastYearData", "lastMonthData", "lastDayData"].iter().all(|part| wh(part) <= *all));
    let total = [total.map(|n| n / 1000.), None];
    let Some(ways) = flow["connections"].as_array() else {
        return vec![part(site, "SolarEdge", "solar", num(&overview["currentPower"]["power"]), total)];
    };
    let to = |what: &str| ways.iter().filter_map(|w| w["to"].as_str()).any(|to| to.eq_ignore_ascii_case(what));
    let unit = match flow["unit"].as_str() {
        Some("W") => Some(1.),
        Some("kW") => Some(1000.),
        _ => None,
    };
    let watts = |what: &str| num(&flow[what]["currentPower"]).zip(unit).map(|(n, unit)| n * unit);
    let mut out = vec![part(site, "SolarEdge", "solar", watts("PV"), total)];
    if flow["STORAGE"].is_object() {
        let mut battery = part(site, "SolarEdge", "battery", watts("STORAGE").map(|w| if to("STORAGE") { w } else { 0. - w }), [None; 2]);
        battery.says(Capability::number("soc", "%"), flow["STORAGE"]["chargeLevel"].clone());
        out.push(battery);
    }
    if flow["GRID"].is_object() {
        out.push(part(site, "SolarEdge", "meter", watts("GRID").map(|w| if to("GRID") { 0. - w } else { w }), [None; 2]));
    }
    out
}

impl SolarEdge {
    /// Everything of the site, and whether its total was asked for just now.
    async fn site(&self, http: &Client, link: &Link) -> Result<(Vec<Thing>, bool)> {
        let site = link.get("site");
        ensure!(site.bytes().all(|b| b.is_ascii_digit()), "The site ID consists of digits only.");
        let get = |what: &str| json(http.get(format!("{}/site/{site}/{what}", self.api)).query(&[("api_key", link.get("key"))]));
        let mut known = self.known.lock().unwrap().get(site).cloned().unwrap_or_default();
        let due = now_ms() - known.at > HOUR;
        // A site without a meter has no flow; that it got one is noticed within the hour.
        let flow = if due || known.flows { get("currentPowerFlow").await?["siteCurrentPowerFlow"].clone() } else { Value::Null };
        known.flows = flow["connections"].is_array();
        let fresh = due || !known.flows;
        if fresh {
            known.overview = get("overview").await?["overview"].clone();
        }
        if due {
            known.at = now_ms();
        }
        self.known.lock().unwrap().insert(site.into(), known.clone());
        Ok((things(site, &flow, &known.overview), fresh))
    }
}

#[async_trait]
impl Maker for SolarEdge {
    fn about(&self) -> About {
        let needs = vec![ask("site", "Site ID"), secret("key", "API key")];
        About { id: "solaredge", name: "SolarEdge", cloud: true, kind: "solar", needs, mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        Ok(self.site(http, link).await?.0)
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let (mut all, fresh) = self.site(http, link).await?;
        // The total of an hour ago is no news: said again, it would claim that nothing was made since.
        for t in all.iter_mut().filter(|_| !fresh) {
            if devices.iter().any(|d| d.key == t.key && d.state.contains_key("energy")) {
                t.state.remove("energy");
            }
        }
        Ok(all)
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!(GONE)
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(330)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::served;
    use super::*;
    use axum::{Json, Router, extract::Path, routing::get};

    fn flow(ways: Value) -> Value {
        json!({"unit": "kW", "connections": ways, "GRID": {"status": "Active", "currentPower": 1.2}, "LOAD": {"currentPower": 1.0},
            "PV": {"currentPower": 3.0}, "STORAGE": {"status": "Charging", "currentPower": 0.8, "chargeLevel": 55}})
    }

    #[test]
    fn connections_give_the_signs() {
        let overview = json!({"lifeTimeData": {"energy": 5_000_000.0}, "lastYearData": {"energy": 7.0}, "currentPower": {"power": 12.0}});
        let states = |f: Value, o: &Value| things("1", &f, o).into_iter().map(|t| Value::Object(t.state)).collect::<Vec<_>>();
        let out = flow(json!([{"from": "PV", "to": "Load"}, {"from": "PV", "to": "Storage"}, {"from": "LOAD", "to": "Grid"}]));
        let solar = json!({"power": 3000.0, "energy": 5000.0});
        assert_eq!(states(out, &overview), [solar, json!({"power": 800.0, "soc": 55}), json!({"power": -1200.0})]);
        let into = flow(json!([{"from": "GRID", "to": "Load"}, {"from": "STORAGE", "to": "Load"}]));
        let forgot = json!({"lifeTimeData": {"energy": 0.0}, "lastYearData": {"energy": 7.0}});
        assert_eq!(states(into, &forgot), [json!({"power": 3000.0}), json!({"power": -800.0, "soc": 55}), json!({"power": 1200.0})]);
        assert_eq!(states(json!({}), &overview), [json!({"power": 12.0, "energy": 5000.0})]);
    }

    #[tokio::test]
    async fn an_answer_that_is_no_object_has_no_readings() {
        for nonsense in [json!([]), json!("busy"), json!(7), Value::Null] {
            let api = served(Router::new().fallback(move || async move { Json(nonsense) })).await;
            let maker = SolarEdge { api, ..Default::default() };
            let link = Link { answers: Map::from_iter([("site".into(), json!("1"))]), ..Default::default() };
            assert!(maker.list(&Client::new(), &link).await.unwrap().iter().all(|t| t.state.is_empty()));
        }
    }

    #[tokio::test]
    async fn it_asks_no_more_than_it_may() {
        let asked = Arc::new(Mutex::new(vec![]));
        let seen = asked.clone();
        let answer = move |Path((site, what)): Path<(String, String)>| async move {
            seen.lock().unwrap().push(what.clone());
            let flow = if site == "1" { flow(json!([])) } else { json!({}) };
            Json(if what == "overview" {
                json!({"overview": {"currentPower": {"power": 5}, "lifeTimeData": {"energy": 5000}}})
            } else {
                json!({"siteCurrentPowerFlow": flow})
            })
        };
        let api = served(Router::new().route("/site/{site}/{what}", get(answer))).await;
        let maker = SolarEdge { api, ..Default::default() };
        let mut link = Link { answers: Map::from_iter([("site".into(), json!("1"))]), ..Default::default() };
        for _ in 0..2 {
            maker.list(&Client::new(), &link).await.unwrap();
        }
        assert_eq!(*asked.lock().unwrap(), ["currentPowerFlow", "overview", "currentPowerFlow"]);
        // The total is told once an hour, when it was asked for, and to whoever has none yet.
        let mut d = super::super::tests::added(&maker.list(&Client::new(), &link).await.unwrap()[0]);
        assert_eq!(d.state["energy"], 5.0);
        let of = |t: Vec<Thing>| (t[0].state.get("energy").cloned(), t[0].caps.iter().any(|c| c.id == "energy"));
        let ask = async |d: &Device| of(maker.read(&Client::new(), &link, std::slice::from_ref(d)).await.unwrap());
        assert_eq!(ask(&d).await, (None, true));
        maker.known.lock().unwrap().get_mut("1").unwrap().at -= HOUR;
        assert_eq!(ask(&d).await, (Some(json!(5.0)), true));
        d.state.remove("energy");
        assert_eq!(ask(&d).await, (Some(json!(5.0)), true));
        asked.lock().unwrap().clear();
        link.answers["site"] = json!("2");
        for _ in 0..2 {
            maker.list(&Client::new(), &link).await.unwrap();
        }
        assert_eq!(*asked.lock().unwrap(), ["currentPowerFlow", "overview", "overview"]);
        link.answers["site"] = json!("2/../3");
        assert!(maker.list(&Client::new(), &link).await.is_err());
    }
}
