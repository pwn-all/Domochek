//! Growatt through its OpenAPI V1 with the owner's token. The maker's document at https://www.showdoc.com.cn/262556420217021/0
//! opens only with JavaScript; paths, error numbers and fields come from the client PyPi_GrowattServer (MIT), which follows it,
//! units from Home Assistant (Apache-2.0). The same question may be asked every 5 minutes (error 10012).
//! Signs: each power has one direction and is positive; "toUser" comes from the grid, "toGrid" goes there.
use super::*;
use crate::adapters::mqtt::entities::num;

#[derive(Default)]
pub struct GrowattCloud {
    api: Option<String>,
    /// Answers of the last five minutes: a device is read right after it was found.
    said: Mutex<HashMap<String, (i64, Value)>>,
    /// Those whose meter has said something: a home that sells nothing may take nothing either for a moment.
    metered: Mutex<HashSet<String>>,
}

const SERVERS: [(&str, &str); 4] = [
    ("eu", "https://openapi.growatt.com"),
    ("us", "https://openapi-us.growatt.com"),
    ("au", "https://openapi-au.growatt.com"),
    ("cn", "https://openapi-cn.growatt.com"),
];
const PAUSE: i64 = 300_000;

/// What the two families call the same things.
struct Names {
    charge: &'static [&'static str],
    discharge: &'static [&'static str],
    soc: &'static str,
    charged: &'static str,
    discharged: &'static str,
    bought: &'static str,
    sold: &'static str,
    bought_total: Option<&'static str>,
    sold_total: &'static str,
}
const MIN: Names = Names {
    charge: &["bdc1ChargePower", "bdc2ChargePower"],
    discharge: &["bdc1DischargePower", "bdc2DischargePower"],
    soc: "bmsSoc",
    charged: "echargeTotal",
    discharged: "edischargeTotal",
    bought: "pacToUserTotal",
    sold: "pacToGridTotal",
    bought_total: Some("etoUserTotal"),
    sold_total: "etoGridTotal",
};
const SPH: Names = Names {
    charge: &["pcharge1"],
    discharge: &["pdischarge1"],
    soc: "bmsSOC",
    charged: "echarge1Total",
    discharged: "edischarge1Total",
    bought: "pacToUserR",
    sold: "pacToGridTotal",
    bought_total: None,
    sold_total: "etogridTotal",
};

/// `known`: its meter was there before.
fn things(sn: &str, name: &str, n: &Names, v: &Value, known: bool) -> Vec<Thing> {
    let of = |field: &str| num(&v[field]);
    let sum = |fields: &[&str]| fields.iter().filter_map(|f| of(f)).reduce(|a, b| a + b);
    let mut out = vec![part(sn, name, "solar", of("ppv"), [of("epvTotal"), None])];
    if let Some(soc) = of(n.soc).filter(|soc| *soc > 0. || of(n.charged).is_some_and(|kwh| kwh > 0.)) {
        let watts = sum(n.charge).zip(sum(n.discharge)).map(|(charge, discharge)| charge - discharge);
        let mut battery = part(sn, name, "battery", watts, [of(n.charged), of(n.discharged)]);
        battery.says(Capability::number("soc", "%"), soc);
        out.push(battery);
    }
    let totals = [n.bought_total.and_then(of), of(n.sold_total)];
    let now = of(n.bought).zip(of(n.sold));
    // Without a meter all of it is 0.
    if known || totals.iter().flatten().chain(now.iter().flat_map(|(a, b)| [a, b])).any(|n| *n > 0.) {
        out.push(part(sn, name, "meter", now.map(|(bought, sold)| bought - sold), totals));
    }
    out.retain(|t| !t.state.is_empty());
    out
}

impl GrowattCloud {
    async fn ask(&self, http: &Client, link: &Link, path: &str, id: Option<(&str, &str)>) -> Result<Value> {
        // By the token, or a wrong one would seem to be right.
        let key = format!("{} {} {path} {}", link.get("region"), link.get("token"), id.map_or("", |i| i.1));
        let old = self.said.lock().unwrap().get(&key).filter(|(at, _)| now_ms() - at < PAUSE).map(|(_, v)| v.clone());
        if let Some(old) = old {
            return Ok(old);
        }
        let url = format!("{}/v1/{path}", server(&self.api, link, &SERVERS)?);
        // What a device says now is asked for with a form.
        let request = if path.ends_with("last_data") { http.post(url).form(id.as_slice()) } else { http.get(url).query(id.as_slice()) };
        let mut said = json(request.header("token", link.get("token"))).await?;
        match num(&said["error_code"]).map(|n| n as i64) {
            Some(0) => {}
            Some(10011) => bail!("Growatt does not accept the token. Check it and the region."),
            Some(10012) => bail!(BUSY),
            Some(n) => bail!("Growatt refused with error {n}."),
            None => bail!("The answer makes no sense. Is this the right address?"),
        }
        let data = said["data"].take();
        self.said.lock().unwrap().insert(key, (now_ms(), data.clone()));
        Ok(data)
    }
}

#[async_trait]
impl Maker for GrowattCloud {
    fn about(&self) -> About {
        let needs = vec![Need { value: Some("eu".into()), ..ask("region", "Region: eu, us, au or cn") }, secret("token", "API token")];
        About { id: "growattcloud", name: "Growatt (ShineServer)", cloud: true, kind: "solar", needs, mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        self.said.lock().unwrap().retain(|_, (at, _)| now_ms() - *at < PAUSE);
        let text = |v: &Value| v.as_str().map(String::from).or_else(|| v.as_i64().map(|n| n.to_string())).unwrap_or_default();
        let mut out = vec![];
        // shortcut: 10 plants with 10 devices each, ask for more pages if somebody has a bigger park
        for plant in self.ask(http, link, "plant/list", None).await?["plants"].as_array().into_iter().flatten().take(10) {
            let (id, name) = (text(&plant["plant_id"]), plant["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Growatt"));
            let devices = self.ask(http, link, "device/list", Some(("plant_id", &id))).await?;
            let mut own = vec![];
            for d in devices["devices"].as_array().into_iter().flatten().take(10) {
                let sn = text(&d["device_sn"]);
                let known = self.metered.lock().unwrap().contains(&sn);
                let mut parts = match d["type"].as_i64() {
                    Some(7) => things(&sn, name, &MIN, &self.ask(http, link, "device/tlx/tlx_last_data", Some(("tlx_sn", &sn))).await?, known),
                    Some(5) => {
                        let mut v = self.ask(http, link, "device/mix/mix_data_info", Some(("device_sn", &sn))).await?;
                        let now = self.ask(http, link, "device/mix/mix_last_data", Some(("mix_sn", &sn))).await?;
                        if let (Some(v), Value::Object(now)) = (v.as_object_mut(), now) {
                            v.extend(now);
                        }
                        things(&sn, name, &SPH, &v, known)
                    }
                    _ => continue,
                };
                if parts.iter().any(|t| t.kind == "meter") {
                    self.metered.lock().unwrap().insert(sn.clone());
                }
                for t in &mut parts {
                    t.model = d["model"].as_str().filter(|m| !m.is_empty()).map(|m| format!("Growatt {m}"));
                    t.online = d["lost"] != true;
                }
                own.extend(parts);
            }
            if own.is_empty() {
                // Of older inverters only the plant is known: its yield, and the power in kW.
                let v = self.ask(http, link, "plant/data", Some(("plant_id", &id))).await?;
                own.push(part(&id, name, "solar", num(&v["current_power"]).map(|kw| kw * 1000.), [num(&v["total_energy"]), None]));
            }
            out.extend(own);
        }
        Ok(out)
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        // One that was added has said something once, though the hub has started anew since.
        self.metered.lock().unwrap().extend(devices.iter().filter_map(|d| d.key.strip_suffix(":meter")).map(String::from));
        self.list(http, link).await
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!(GONE)
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(310)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::served;
    use super::*;
    use axum::{
        Json, Router,
        extract::RawQuery,
        http::HeaderMap,
        routing::{get, post},
    };

    fn states(list: Vec<Thing>) -> Vec<(String, Value)> {
        list.into_iter().map(|t| (t.key, Value::Object(t.state))).collect()
    }

    #[test]
    fn both_families() {
        let v = json!({"ppv": 2500, "epvTotal": 3000.5, "bmsSoc": 40, "bdc1ChargePower": 0, "bdc1DischargePower": 300, "bdc2DischargePower": 50,
            "echargeTotal": 10, "edischargeTotal": "9.5", "pacToUserTotal": 0, "pacToGridTotal": 120, "etoUserTotal": 77, "etoGridTotal": 88});
        let expected = [
            ("A:solar".to_string(), json!({"power": 2500.0, "energy": 3000.5})),
            ("A:battery".into(), json!({"power": -350.0, "energy": 10.0, "energy_export": 9.5, "soc": 40.0})),
            ("A:meter".into(), json!({"power": -120.0, "energy": 77.0, "energy_export": 88.0})),
        ];
        assert_eq!(states(things("A", "x", &MIN, &v, false)), expected);
        let v = json!({"ppv": 0, "pcharge1": 800, "pdischarge1": 0, "bmsSOC": 75, "pacToUserR": 900, "pacToGridTotal": 0, "etogridTotal": 5});
        let of = states(things("B", "x", &SPH, &v, false));
        assert_eq!((&of[1].1["power"], &of[2].1), (&json!(800.0), &json!({"power": 900.0, "energy_export": 5.0})));
        assert!(things("C", "x", &MIN, &Value::Null, false).is_empty());
        // A home that never sells anything, and a battery that is empty.
        let parts = |bought: u32, known| {
            let v = json!({"ppv": 0, "epvTotal": 2000, "pcharge1": 1200, "pdischarge1": 0, "bmsSOC": 0, "echarge1Total": 340, "pacToUserR": bought, "pacToGridTotal": 0, "etogridTotal": 0});
            states(things("D", "x", &SPH, &v, known)).into_iter().map(|t| (t.0, t.1["power"].clone())).collect::<Vec<_>>()
        };
        let (sun, battery, meter) =
            (("D:solar".to_string(), json!(0.0)), ("D:battery".to_string(), json!(1200.0)), |w: f64| ("D:meter".to_string(), json!(w)));
        assert_eq!(parts(850, false), [sun.clone(), battery.clone(), meter(850.)]);
        assert_eq!(parts(0, true), [sun.clone(), battery.clone(), meter(0.)]);
        assert_eq!(parts(0, false), [sun, battery], "nothing measures there");
    }

    #[tokio::test]
    async fn from_the_plants_to_the_readings_and_not_twice() {
        let asked = Arc::new(Mutex::new(0));
        let count = asked.clone();
        let says = |v: Value| Json(json!({"error_code": 0, "error_msg": "", "data": v}));
        let app = Router::new()
            .route(
                "/v1/plant/list",
                get(move |h: HeaderMap| async move {
                    *count.lock().unwrap() += 1;
                    assert_eq!(h["token"], "t0ken");
                    says(json!({"count": 2, "plants": [{"plant_id": 7, "name": "Roof"}, {"plant_id": 8, "name": "Barn"}]}))
                }),
            )
            .route(
                "/v1/device/list",
                get(move |RawQuery(q): RawQuery| async move {
                    let kind = if q.as_deref() == Some("plant_id=7") { 7 } else { 1 };
                    says(json!({"devices": [{"device_sn": "MIN1", "type": kind, "model": "MIN 5000", "lost": false}]}))
                }),
            )
            .route("/v1/device/tlx/tlx_last_data", post(move |form: String| async move { says(json!({"ppv": 100, "epvTotal": 2, "sn": form})) }))
            .route("/v1/plant/data", get(move || async move { says(json!({"current_power": 1.5, "total_energy": "20"})) }));
        let maker = GrowattCloud { api: Some(served(app).await), ..Default::default() };
        let link = Link { answers: Map::from_iter([("token".into(), json!("t0ken"))]), ..Default::default() };
        for _ in 0..2 {
            let list = states(maker.list(&Client::new(), &link).await.unwrap());
            let expected =
                [("MIN1:solar".to_string(), json!({"power": 100.0, "energy": 2.0})), ("8:solar".into(), json!({"power": 1500.0, "energy": 20.0}))];
            assert_eq!(list, expected);
        }
        assert_eq!(*asked.lock().unwrap(), 1);
        let other = Link { answers: Map::from_iter([("token".into(), json!("wrong"))]), ..link };
        assert!(maker.list(&Client::new(), &other).await.is_err(), "another token is tried");
    }

    #[tokio::test]
    async fn a_meter_that_was_added_stays_while_nothing_flows() {
        let (at, _) = super::super::tests::maker(|_, asked| {
            let data = match asked {
                a if a.contains("plant/list") => json!({"plants": [{"plant_id": 7, "name": "Roof"}]}),
                a if a.contains("device/list") => json!({"devices": [{"device_sn": "SPH1", "type": 5}]}),
                _ => json!({"ppv": 900, "epvTotal": 20, "pacToUserR": 0, "pacToGridTotal": 0, "etogridTotal": 0}),
            };
            json!({"error_code": 0, "data": data})
        })
        .await;
        let (maker, http, link) = (GrowattCloud { api: Some(at), ..Default::default() }, Client::new(), Link::default());
        let kinds = |list: Vec<Thing>| list.into_iter().map(|t| t.kind).collect::<Vec<_>>();
        assert_eq!(kinds(maker.list(&http, &link).await.unwrap()), ["solar"]);
        let meter = super::super::tests::added(&Thing::new("SPH1:meter", "", "meter"));
        assert_eq!(kinds(maker.read(&http, &link, &[meter]).await.unwrap()), ["solar", "meter"]);
    }

    #[tokio::test]
    async fn every_refusal() {
        for (answer, says) in [
            (json!({"error_code": 10011}), "Growatt does not accept the token."),
            (json!({"error_code": "10012"}), BUSY),
            (json!({"error_code": 10001}), "Growatt refused with error 10001."),
            (json!([]), "The answer makes no sense."),
        ] {
            let (at, _) = super::super::tests::maker(move |_, _| answer.clone()).await;
            let maker = GrowattCloud { api: Some(at), ..Default::default() };
            assert!(maker.list(&Client::new(), &Link::default()).await.unwrap_err().to_string().starts_with(says), "{says}");
            let d = super::super::tests::added(&Thing::new("A", "", "solar"));
            assert!(maker.command(&Client::new(), &Link::default(), &d, "power", &json!(1)).await.is_err());
        }
    }
}
