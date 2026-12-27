//! Ginlong Solis inverters through SolisCloud, by "SolisCloud Platform API Document V2.0", of which a copy is kept at
//! https://github.com/hultenvp/soliscloud_api (MIT). Data is new every 5 minutes.
//! Signs: the power of the grid is negative when buying (the document says so of its EPM, for the same reading). The battery's
//! power has no sign; the current of the battery has, it is negative when discharging, by
//! https://github.com/hultenvp/solis-sensor (Apache-2.0).
use super::*;
use crate::adapters::mqtt::entities::num;
use base64::{Engine, prelude::BASE64_STANDARD};
use md5::Md5;
use sha1::Sha1;

pub struct SolisCloud {
    api: String,
}
impl Default for SolisCloud {
    fn default() -> Self {
        Self { api: "https://www.soliscloud.com:13333".into() }
    }
}

const JSON: &str = "application/json;charset=UTF-8";
const PATH: &str = "/v1/api/inverterDetailList";

fn hmac_sha1(key: &[u8], data: &[u8]) -> [u8; 20] {
    let mut block = [0; 64];
    match key.len() {
        0..=64 => block[..key.len()].copy_from_slice(key),
        _ => block[..20].copy_from_slice(&Sha1::digest(key)),
    }
    let inner = Sha1::new().chain_update(block.map(|b| b ^ 0x36)).chain_update(data).finalize();
    Sha1::new().chain_update(block.map(|b| b ^ 0x5c)).chain_update(inner).finalize().into()
}

fn digest(body: &str) -> String {
    BASE64_STANDARD.encode(Md5::digest(body))
}

/// Watts or kWh: each number of theirs has its unit next to it, and the unit grows with the number.
fn read(v: &Value, field: &str) -> Option<f64> {
    let times = match v[format!("{field}Str")].as_str()? {
        "W" | "VA" | "kWh" => 1.,
        "kW" | "MWh" => 1e3,
        "MW" | "GWh" => 1e6,
        _ => return None,
    };
    num(&v[field]).map(|n| n * times)
}

fn things(v: &Value) -> Vec<Thing> {
    let Some(sn) = v["sn"].as_str().filter(|s| !s.is_empty()) else { return vec![] };
    let name = [&v["stationName"], &v["name"]].into_iter().filter_map(Value::as_str).find(|n| !n.is_empty()).unwrap_or("Solis");
    let storage = v["type"] == 2;
    // What leaves a storage inverter may come from its battery, so its panels are counted one by one.
    let panels = || (1..=32).filter_map(|n| read(v, &format!("pow{n}"))).reduce(|a, b| a + b);
    let watts = if storage { panels() } else { read(v, "pac") };
    let mut out = vec![part(sn, name, "solar", watts, [read(v, "eTotal"), None])];
    // One that is empty is still there.
    let filled = read(v, "batteryTotalChargeEnergy").is_some_and(|kwh| kwh > 0.);
    if let Some(soc) = num(&v["batteryCapacitySoc"]).filter(|soc| storage && (*soc > 0. || filled)) {
        let current = num(&v["storageBatteryCurrent"]).unwrap_or(0.);
        // Without a direction the power is not worth showing, and the one before must not go on being counted.
        let watts = read(v, "batteryPower").map(f64::abs).filter(|w| *w == 0. || current != 0.).map(|w| w.copysign(current));
        let mut battery = part(sn, name, "battery", watts, [read(v, "batteryTotalChargeEnergy"), read(v, "batteryTotalDischargeEnergy")]);
        if watts.is_none() {
            battery.state.insert("power".into(), Value::Null);
        }
        battery.says(Capability::number("soc", "%"), soc);
        out.push(battery);
    }
    let totals = [read(v, "gridPurchasedTotalEnergy"), read(v, "gridSellTotalEnergy")];
    // An inverter without a meter says 0 for all of it.
    if totals.iter().flatten().any(|kwh| *kwh > 0.) {
        out.push(part(sn, name, "meter", read(v, "psum").map(|w| 0. - w), totals));
    }
    for t in &mut out {
        t.model = v["model"].as_str().map(|m| format!("Solis {m}"));
        // 1 online, 2 offline, 3 alarm.
        t.online = v["state"] != 2;
    }
    out
}

#[async_trait]
impl Maker for SolisCloud {
    fn about(&self) -> About {
        let needs = vec![ask("key", "API ID"), secret("secret", "API secret")];
        About { id: "soliscloud", name: "SolisCloud", cloud: true, kind: "solar", needs, mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        // shortcut: the first 100 inverters, ask for more pages when somebody has more.
        let body = r#"{"pageNo":1,"pageSize":100}"#;
        let (md5, date) = (digest(body), chrono::Utc::now().format("%a, %d %b %Y %H:%M:%S GMT").to_string());
        let signed = BASE64_STANDARD.encode(hmac_sha1(link.get("secret").as_bytes(), format!("POST\n{md5}\n{JSON}\n{date}\n{PATH}").as_bytes()));
        let request = http.post(format!("{}{PATH}", self.api)).header("Content-MD5", md5).header("Content-Type", JSON).header("Date", date);
        let said = json(request.header("Authorization", format!("API {}:{signed}", link.get("key"))).body(body)).await?;
        let code = said["code"].as_str().unwrap_or("-");
        ensure!(code == "0", "SolisCloud refused with error {code}. Check the API ID and the API secret.");
        Ok(said["data"]["records"].as_array().into_iter().flatten().flat_map(things).collect())
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!(GONE)
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(150)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_signed_as_published() {
        // The document's example, and the second one of RFC 2202.
        assert_eq!(digest(r#"{"pageNo":1,"pageSize":10}"#), "kxdxk7rbAsrzSIWgEwhH4w==");
        assert_eq!(hex::encode(hmac_sha1(b"Jefe", b"what do ya want for nothing?")), "effcdf6ae5eb2fa2d27416d5f184df9c259a7c79");
    }

    #[test]
    fn units_and_signs() {
        let mut v = json!({"sn": "10F", "stationName": "Home", "type": 2, "state": 1, "pac": 3.1, "pacStr": "kW", "eTotal": 12.5, "eTotalStr": "MWh",
            "pow1": 1500, "pow1Str": "W", "pow2": 0.5, "pow2Str": "kW", "batteryCapacitySoc": 80, "batteryPower": 1.1, "batteryPowerStr": "kW",
            "storageBatteryCurrent": -21.5, "batteryTotalChargeEnergy": 900, "batteryTotalChargeEnergyStr": "kWh", "psum": -0.4, "psumStr": "kW",
            "gridPurchasedTotalEnergy": 2, "gridPurchasedTotalEnergyStr": "MWh"});
        let states = |v: &Value| things(v).into_iter().map(|t| (t.kind, Value::Object(t.state))).collect::<Vec<_>>();
        let expected = [
            ("solar".to_string(), json!({"power": 2000.0, "energy": 12500.0})),
            ("battery".into(), json!({"power": -1100.0, "energy": 900.0, "soc": 80.0})),
            ("meter".into(), json!({"power": 400.0, "energy": 2000.0})),
        ];
        assert_eq!(states(&v), expected);
        (v["storageBatteryCurrent"], v["type"], v["psumStr"]) = (json!(3), json!(1), json!("?"));
        assert_eq!(states(&v)[1..], [("meter".into(), json!({"energy": 2000.0}))]);
        assert_eq!(states(&v)[0].1["power"], 3100.0);
        v["type"] = json!(2);
        assert_eq!(states(&v)[1].1["power"], 1100.0);
        v["storageBatteryCurrent"] = json!(0);
        assert_eq!(states(&v)[1].1, json!({"power": null, "energy": 900.0, "soc": 80.0}), "it charges or it does not, nobody knows");
        assert!(things(&json!({"state": 1})).is_empty());
    }

    #[tokio::test]
    async fn an_account_is_asked_with_a_signature() {
        use super::super::tests::{added, maker, since};
        let (at, asked) = maker(|h, q| {
            let of = |k: &str| h[k].to_str().unwrap();
            let text =
                format!("POST\n{}\n{}\n{}\n{PATH}", digest(q.split_once(' ').unwrap().1.split_once(' ').unwrap().1), of("content-type"), of("date"));
            let right = of("authorization") == format!("API me:{}", BASE64_STANDARD.encode(hmac_sha1(b"hush", text.as_bytes())));
            let inverter = json!({"sn": "10F", "type": 1, "state": 2, "model": "S5", "pac": 0.002, "pacStr": "MW"});
            if right { json!({"code": "0", "data": {"records": [inverter, 7]}}) } else { json!({"code": "Z0001"}) }
        })
        .await;
        let (solis, http) = (SolisCloud { api: at }, Client::new());
        let link = |secret: &str| super::super::lifx::tests::link("", &[("key", "me"), ("secret", secret)]);
        let all = solis.list(&http, &link("hush")).await.unwrap();
        assert_eq!((all.len(), &all[0].state["power"], all[0].online, all[0].model.as_deref()), (1, &json!(2000.0), false, Some("Solis S5")));
        assert_eq!(since(&asked), [r#"POST /v1/api/inverterDetailList {"pageNo":1,"pageSize":100}"#]);
        assert!(solis.list(&http, &link("wrong")).await.unwrap_err().to_string().starts_with("SolisCloud refused with error Z0001."));
        assert!(solis.command(&http, &link("hush"), &added(&all[0]), "power", &json!(1)).await.is_err());
        assert_eq!(
            hex::encode(hmac_sha1(&[0xaa; 80], b"Test Using Larger Than Block-Size Key - Hash Key First")),
            "aa4ae5e15272d00e95705637ce8a3b55ed402112",
            "RFC 2202, a long key"
        );
    }
}
