//! Deye through DeyeCloud's OpenAPI, described at https://eu1-developer.deyecloud.com/v2/api-docs, with an app of the owner's own.
//! The description names the fields of a station without saying what they mean. The names of an inverter's measurements, that
//! `wirePower` and `TotalGridPower` are + when buying, and that powers are watts come from ha-deyecloud-bridge, ha-deyecloud and
//! deye-bot (all MIT). `batteryPower` is not used: these projects disagree about its sign.
use super::*;
use crate::adapters::mqtt::entities::num;

#[derive(Default)]
pub struct DeyeCloud {
    api: Option<String>,
}

const SERVERS: [(&str, &str); 3] = [
    ("eu", "https://eu1-developer.deyecloud.com"),
    ("us", "https://us1-developer.deyecloud.com"),
    ("india", "https://india-developer.deyecloud.com"),
];

fn things(station: &Value, now: &Value, inverters: &[Value], mut serials: Vec<&str>) -> Vec<Thing> {
    let Some(id) = station["id"].as_i64().map(|n| n.to_string()) else { return vec![] };
    let name = station["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Deye");
    // All inverters or none: a sum without one of them would fall back.
    let sum = |key: &str, unit: &str| {
        let one = |i: &Value| {
            let said = i["dataList"].as_array()?.iter().find(|d| d["key"] == key && d["unit"] == unit)?;
            num(&said["value"]).filter(|n| unit != "kWh" || *n > 0.)
        };
        inverters.iter().map(one).collect::<Option<Vec<f64>>>().filter(|all| !all.is_empty()).map(|all| all.iter().sum::<f64>())
    };
    let kwh = |key: &str| sum(key, "kWh");
    let mut out = vec![part(&id, name, "solar", num(&now["generationPower"]), [kwh("TotalActiveProduction"), None])];
    // One that is empty is still there.
    if let Some(soc) = num(&now["batterySOC"]).filter(|soc| *soc > 0. || kwh("TotalChargeEnergy").is_some()) {
        // Only one of the two is there while the battery works.
        let watts = match (num(&now["chargePower"]), num(&now["dischargePower"])) {
            (None, None) => None,
            (charge, discharge) => Some(charge.unwrap_or(0.) - discharge.unwrap_or(0.)),
        };
        let mut battery = part(&id, name, "battery", watts, [kwh("TotalChargeEnergy"), kwh("TotalDischargeEnergy")]);
        battery.says(Capability::number("soc", "%"), soc);
        out.push(battery);
    }
    let grid = num(&now["wirePower"]).or_else(|| sum("TotalGridPower", "W"));
    out.push(part(&id, name, "meter", grid, [kwh("TotalEnergyBuy"), kwh("TotalEnergySell")]));
    out.retain(|t| !t.state.is_empty());
    // 0 offline, 1 online, 2 alert.
    let online = station["deviceListItems"].as_array().into_iter().flatten().any(|d| d["connectStatus"] != 0);
    // One inverter more brings along all it has ever made.
    serials.sort_unstable();
    for t in &mut out {
        t.online = online;
        t.config.extend(["energy_of", "energy_export_of"].map(|of| (of.into(), json!(serials))));
    }
    out
}

impl DeyeCloud {
    async fn ask(&self, http: &Client, link: &Link, path: &str, body: Value) -> Result<Value> {
        let request = http.post(format!("{}/v1.0/{path}", server(&self.api, link, &SERVERS)?)).json(&body);
        let said = json(if path.starts_with("account") { request } else { request.bearer_auth(link.get("access")) }).await?;
        if said["success"] != true {
            let code = said["code"].as_str().unwrap_or("-");
            bail!("DeyeCloud refused with error {code}. Check the region, the app and the account.");
        }
        Ok(said)
    }
}

#[async_trait]
impl Maker for DeyeCloud {
    fn about(&self) -> About {
        let needs = vec![
            Need { value: Some("eu".into()), ..ask("region", "Region: eu, us or india") },
            ask("app", "AppId"),
            secret("secret", "AppSecret"),
            ask("user", "Email of the DeyeCloud account"),
            secret("password", "Password"),
        ];
        About { id: "deyecloud", name: "DeyeCloud", cloud: true, kind: "solar", needs, mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        self.renew(http, link).await.map(Step::Done)
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        let app = link.get("app");
        ensure!(plain(app), "The AppId consists of digits only.");
        let password = hex::encode(Sha256::digest(link.get("password")));
        let body = json!({"appSecret": link.get("secret"), "email": link.get("user"), "password": password});
        let said = self.ask(http, link, &format!("account/token?appId={app}"), body).await?;
        let access = said["accessToken"].as_str().unwrap_or_default().trim_start_matches("Bearer ");
        tokens(&json!({"access_token": access, "expires_in": said["expiresIn"]}))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let mut stations = vec![];
        for page in 1..=5 {
            let mut some = self.ask(http, link, "station/listWithDevice", json!({"page": page, "size": 10})).await?;
            let some = some["stationList"].as_array_mut().map(std::mem::take).unwrap_or_default();
            let last = some.len() < 10;
            stations.extend(some);
            if last {
                break;
            }
        }
        let mut out = vec![];
        for station in &stations {
            let devices = station["deviceListItems"].as_array().into_iter().flatten();
            let inverters = devices.filter(|d| d["deviceType"].as_str().is_some_and(|t| t.contains("INVERTER")));
            // shortcut: 10 inverters a station, which is what one question may be about; its totals are left out when there are more.
            let sns: Vec<&Value> = inverters.map(|d| &d["deviceSn"]).collect();
            let now = self.ask(http, link, "station/latest", json!({"stationId": station["id"]})).await?;
            let mut said = Value::Null;
            if (1..=10).contains(&sns.len()) {
                said = lacking(self.ask(http, link, "device/latest", json!({"deviceList": sns})).await)?;
            }
            let said = said["deviceDataList"].as_array().filter(|a| a.len() == sns.len()).cloned().unwrap_or_default();
            out.extend(things(station, &now, &said, sns.iter().filter_map(|sn| sn.as_str()).collect()));
        }
        Ok(out)
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!(GONE)
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(300)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::served;
    use super::*;
    use axum::{Json, Router, http::HeaderMap, routing::post};

    #[tokio::test]
    async fn from_the_account_to_the_readings() {
        let data = |sn: &str, buy: &str| {
            let list = [("TotalActiveProduction", "100.5", "kWh"), ("TotalEnergyBuy", buy, "kWh"), ("SOC", "50", "%")];
            json!({"deviceSn": sn, "dataList": list.map(|(k, v, u)| json!({"key": k, "value": v, "unit": u}))})
        };
        let both = json!({"success": true, "deviceDataList": [data("I1", "7"), data("I2", "8")]});
        let app = Router::new()
            .route(
                "/v1.0/account/token",
                post(|Json(v): Json<Value>| async move {
                    let hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
                    Json(json!({"success": v["password"] == hash, "code": "1", "accessToken": "a1", "expiresIn": "5183999"}))
                }),
            )
            .route(
                "/v1.0/station/listWithDevice",
                post(|h: HeaderMap| async move {
                    let item = |sn: &str, kind: &str| json!({"deviceSn": sn, "deviceType": kind, "connectStatus": 1});
                    let items = [item("C", "COLLECTOR"), item("I1", "INVERTER"), item("I2", "INVERTER")];
                    Json(json!({"success": h["authorization"] == "Bearer a1", "stationList": [{"id": 42, "name": "Home", "deviceListItems": items}]}))
                }),
            )
            .route(
                "/v1.0/station/latest",
                post(|| async {
                    Json(json!({"success": true, "generationPower": 900.0, "batterySOC": 76.0, "chargePower": null, "dischargePower": 410.0,
                        "wirePower": -300.0, "batteryPower": 410.0}))
                }),
            )
            .route(
                "/v1.0/device/latest",
                post(move |Json(v): Json<Value>| async move {
                    assert_eq!(v, json!({"deviceList": ["I1", "I2"]}));
                    Json(both)
                }),
            );
        let maker = DeyeCloud { api: Some(served(app).await) };
        let answers = [("app", "2024"), ("password", "abc")].map(|(k, v)| (k.into(), json!(v)));
        let mut link = Link { answers: Map::from_iter(answers), ..Default::default() };
        let Step::Done(keys) = maker.connect(&Client::new(), &link).await.unwrap() else { panic!() };
        assert!(keys["until"].as_i64().unwrap() > now_ms());
        link.keys = keys;
        let list = maker.list(&Client::new(), &link).await.unwrap();
        assert!(list.iter().all(|t| t.online));
        let of = |i: usize| (list[i].key.as_str(), Value::Object(list[i].state.clone()));
        assert_eq!(of(0), ("42:solar", json!({"power": 900.0, "energy": 201.0})));
        assert_eq!(list[0].config["energy_of"], json!(["I1", "I2"]));
        assert_eq!(of(1), ("42:battery", json!({"power": -410.0, "soc": 76.0})));
        assert_eq!(of(2), ("42:meter", json!({"power": -300.0, "energy": 15.0})));
        assert!(things(&json!({"id": 1}), &Value::Null, &[], vec![]).is_empty());
        link.answers["password"] = json!("wrong");
        let error = maker.renew(&Client::new(), &link).await.unwrap_err().to_string();
        assert!(error.starts_with("DeyeCloud refused with error 1.") && !error.contains("wrong"));
    }
}
