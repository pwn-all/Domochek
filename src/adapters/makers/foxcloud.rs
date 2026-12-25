//! Fox ESS inverters and batteries through FoxCloud, with the owner's key:
//! https://www.foxesscloud.com/public/i18n/en/OpenApiDocument.html
//! An inverter may be asked about 1440 times a day and every question once a second; two questions every 3 minutes make 960.
//! Signs: each power and each total of theirs has one direction and is positive.
use super::*;
use crate::adapters::mqtt::entities::num;
use md5::Md5;

#[derive(Default)]
pub struct FoxCloud {
    api: Option<String>,
}

const SERVERS: [(&str, &str); 2] = [("eu", "https://www.foxesscloud.com"), ("us", "https://portal.foxesscloud.us")];
const ASKED: [&str; 11] = [
    "pvPower",
    "PVEnergyTotal",
    "batChargePower",
    "batDischargePower",
    "SoC",
    "chargeEnergyToTal",
    "dischargeEnergyToTal",
    "gridConsumptionPower",
    "feedinPower",
    "gridConsumption",
    "feedin",
];

/// Their text says "\r\n"; their program signs these four characters, not a line break.
fn sign(path: &str, key: &str, at: i64) -> String {
    hex::encode(Md5::digest(format!(r"{path}\r\n{key}\r\n{at}")))
}

fn things(device: &Value, said: &Value) -> Vec<Thing> {
    let Some(sn) = device["deviceSN"].as_str() else { return vec![] };
    let name = device["stationName"].as_str().filter(|n| !n.is_empty()).unwrap_or("Fox ESS");
    let of = |variable: &str| num(&said["datas"].as_array()?.iter().find(|d| d["variable"] == variable)?["value"]);
    let watts = |variable: &str| of(variable).map(|kw| kw * 1000.);
    let flow = |plus: &str, minus: &str| watts(plus).zip(watts(minus)).map(|(plus, minus)| plus - minus);
    let mut out = vec![
        part(sn, name, "solar", watts("pvPower"), [of("PVEnergyTotal"), None]),
        part(sn, name, "meter", flow("gridConsumptionPower", "feedinPower"), [of("gridConsumption"), of("feedin")]),
    ];
    if of("SoC").is_some_and(|soc| device["hasBattery"] == true || device["hasBattery"] != false && soc > 0.) {
        let mut battery =
            part(sn, name, "battery", flow("batChargePower", "batDischargePower"), [of("chargeEnergyToTal"), of("dischargeEnergyToTal")]);
        battery.says(Capability::number("soc", "%"), json!(of("SoC")));
        out.push(battery);
    }
    out.retain(|t| !t.state.is_empty());
    for t in &mut out {
        t.model = device["deviceType"].as_str().map(|m| format!("Fox ESS {m}"));
        // 1 online, 2 fault, 3 offline.
        t.online = device["status"] != 3;
    }
    out
}

impl FoxCloud {
    async fn ask(&self, http: &Client, link: &Link, path: &str, body: Value) -> Result<Value> {
        let (key, at) = (link.get("key"), now_ms());
        let request = http.post(format!("{}{path}", server(&self.api, link, &SERVERS)?)).header("token", key).header("lang", "en");
        let mut said = json(request.header("timestamp", at).header("signature", sign(path, key, at)).json(&body)).await?;
        match said["errno"].as_i64() {
            Some(0) => Ok(said["result"].take()),
            Some(40400) => bail!(BUSY),
            Some(n) => bail!("FoxCloud refused with error {n}. Check the API key and the region."),
            None => bail!("The answer makes no sense. Is this the right address?"),
        }
    }
}

#[async_trait]
impl Maker for FoxCloud {
    fn about(&self) -> About {
        let needs = vec![Need { value: Some("eu".into()), ..ask("region", "Region: eu or us") }, secret("key", "API key")];
        About { id: "foxcloud", name: "Fox ESS (FoxCloud)", cloud: true, kind: "solar", needs, mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = self.ask(http, link, "/op/v0/device/list", json!({"currentPage": 1, "pageSize": 100})).await?;
        // shortcut: the first 50 inverters, which is what one question may be about; ask again when somebody has more.
        let devices: Vec<&Value> = all["data"].as_array().into_iter().flatten().take(50).collect();
        if devices.is_empty() {
            return Ok(vec![]);
        }
        let sns: Vec<&Value> = devices.iter().map(|d| &d["deviceSN"]).collect();
        let said = self.ask(http, link, "/op/v1/device/real/query", json!({"sns": sns, "variables": ASKED})).await?;
        let of = |d: &Value| said.as_array().into_iter().flatten().find(|s| s["deviceSN"] == d["deviceSN"]).cloned().unwrap_or_default();
        Ok(devices.into_iter().flat_map(|d| things(d, &of(d))).collect())
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!(GONE)
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(180)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hybrid_inverter_has_three_parts() {
        // Computed with the maker's published Python line, there is no worked example.
        assert_eq!(sign("/op/v0/device/list", "made-up-key", 1_700_000_000_000), "0ab5a9ae1995774f138abd3ab8f4e191");
        let device = json!({"deviceSN": "60BX1", "stationName": "Home", "status": 1, "hasBattery": true, "deviceType": "H3-10.0-E"});
        let datas: Vec<Value> = [1.5, 2000., 0., 0.8, 64., 300., 280., 0.25, 0., 1000., 700.]
            .iter()
            .zip(ASKED)
            .map(|(v, k)| json!({"variable": k, "value": v}))
            .collect();
        let list = things(&device, &json!({"deviceSN": "60BX1", "datas": datas}));
        let of = |i: usize| (list[i].key.as_str(), Value::Object(list[i].state.clone()));
        assert_eq!(of(0), ("60BX1:solar", json!({"power": 1500.0, "energy": 2000.0})));
        assert_eq!(of(1), ("60BX1:meter", json!({"power": 250.0, "energy": 1000.0, "energy_export": 700.0})));
        assert_eq!(of(2), ("60BX1:battery", json!({"power": -800.0, "energy": 300.0, "energy_export": 280.0, "soc": 64.0})));
        assert!(things(&device, &Value::Null).is_empty() && things(&json!({}), &json!({"datas": [1]})).is_empty());
    }
}
