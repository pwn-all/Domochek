//! inexogy, formerly Discovergy, a German operator of smart meters: https://api.inexogy.com/docs/
//! The description names no units for power and gas. That they are milliwatts and thousandths of a cubic metre is known from Home
//! Assistant (Apache-2.0) and evcc (MIT). Signs: power is OBIS 1.25, + when it comes from the grid; `energy` is register 1.8.0 and
//! `energyOut` 2.8.0, both totals.
use super::*;
use crate::adapters::mqtt::entities::num;

pub struct Inexogy {
    login: String,
    api: String,
    /// Of which moment the last reading of a meter was.
    told: Mutex<HashMap<String, i64>>,
}
impl Default for Inexogy {
    fn default() -> Self {
        Self {
            login: "https://idp.inexogy.com/realms/inexogy-general/protocol/openid-connect/token".into(),
            api: "https://api.inexogy.com/public/v1".into(),
            told: Default::default(),
        }
    }
}

fn thing(meter: &Value, said: &Value) -> Option<Thing> {
    let (id, v) = (meter["meterId"].as_str()?, &said["values"]);
    let gas = match meter["measurementType"].as_str()? {
        "ELECTRICITY" => false,
        "GAS" => true,
        _ => return None,
    };
    let serial = meter["fullSerialNumber"].as_str().unwrap_or_default();
    let mut t = Thing::new(id, format!("inexogy {serial}").trim(), if gas { "gas_meter" } else { "meter" });
    // The last reading is told for ever, also when the meter has long lost its connection. Some send only every quarter of an hour.
    let silent = if gas { 24 } else { 1 } * 3_600_000;
    t.online = said["time"].as_i64().is_none_or(|at| now_ms() - at < silent);
    let total = |field: &str, unit: f64| num(&v[field]).map(|n| n / unit).filter(|n| *n > 0.);
    if gas {
        t.says(Capability::number("gas", "m³"), json!(total("volume", 1000.)));
        return Some(t);
    }
    let scale = num(&meter["kWhScalingFactor"]).filter(|s| *s > 0.).unwrap_or(1e10);
    t.says(Capability::number("power", "W"), json!(num(&v["power"]).map(|mw| mw / 1000.)));
    t.says(Capability::number("energy", "kWh"), json!(total("energy", scale)));
    t.says(Capability::number("energy_export", "kWh"), json!(total("energyOut", scale)));
    Some(t)
}

impl Inexogy {
    /// The meters, and of which moment their readings are.
    async fn readings(&self, http: &Client, link: &Link) -> Result<Vec<(Thing, Option<i64>)>> {
        let get =
            |path: &str| http.get(format!("{}/{path}", self.api)).bearer_auth(link.get("access")).header("Accept", "application/json, text/plain");
        let mut out = vec![];
        // One after another: only one connection is allowed at a time.
        for meter in json(get("meters")).await?.as_array().into_iter().flatten().take(20) {
            let Some(id) = meter["meterId"].as_str() else { continue };
            let said = lacking(json(get("last_reading").query(&[("meterId", id)])).await)?;
            out.extend(thing(meter, &said).map(|t| (t, said["time"].as_i64())));
        }
        Ok(out)
    }
}

#[async_trait]
impl Maker for Inexogy {
    fn about(&self) -> About {
        let needs = vec![ask("user", "Email of the inexogy account"), secret("password", "Password")];
        About { id: "inexogy", name: "inexogy (Discovergy)", cloud: true, kind: "meter", needs, mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        self.renew(http, link).await.map(Step::Done)
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        let (user, password) = (link.get("user"), link.get("password"));
        let form = [("grant_type", "password"), ("client_id", "public-api-direct"), ("username", user), ("password", password)];
        renewed(http.post(&self.login).form(&form)).await
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        Ok(self.readings(http, link).await?.into_iter().map(|(t, _)| t).collect())
    }
    /// Many meters send only every quarter of an hour. Said again in between, their totals would claim that nothing was used since, and
    /// all of it would count for the next moment, whose price may be another.
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let all = self.readings(http, link).await?;
        let mut told = self.told.lock().unwrap();
        let news = |(mut t, at): (Thing, Option<i64>)| {
            if at.is_some_and(|at| told.insert(t.key.clone(), at) == Some(at)) {
                // One that was only just added has not been told anything yet.
                let d = devices.iter().find(|d| d.key == t.key);
                t.state.retain(|cap, _| cap == "power" || d.is_some_and(|d| d.state.get(cap).is_none_or(Value::is_null)));
            }
            t
        };
        Ok(all.into_iter().map(news).collect())
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!(GONE)
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(30)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meters_for_electricity_and_gas() {
        let meter = json!({"meterId": "abc", "fullSerialNumber": "1ESY1", "measurementType": "ELECTRICITY", "kWhScalingFactor": 10_000_000_000i64});
        let said =
            json!({"time": now_ms() - 16 * 60_000, "values": {"power": -1_250_500, "energy": 12_345_678_900_000i64, "energyOut": 50_000_000_000i64}});
        let t = thing(&meter, &said).unwrap();
        assert_eq!((t.name.as_str(), t.kind.as_str()), ("inexogy 1ESY1", "meter"));
        assert_eq!(Value::Object(t.state), json!({"power": -1250.5, "energy": 1234.56789, "energy_export": 5.0}));
        let gas = json!({"meterId": "g", "measurementType": "GAS"});
        let t = thing(&gas, &json!({"values": {"volume": 1_234_560}})).unwrap();
        assert_eq!((t.kind.as_str(), Value::Object(t.state)), ("gas_meter", json!({"gas": 1234.56})));
        let old = json!({"time": now_ms() - 3 * 3_600_000, "values": {"power": 1000, "volume": 1000}});
        assert_eq!([&meter, &gas].map(|m| thing(m, &old).unwrap().online), [false, true], "it has not said anything for three hours");
        assert!(thing(&meter, &Value::Null).unwrap().state.is_empty() && thing(&json!({"meterId": "h"}), &said).is_none());
    }

    #[tokio::test]
    async fn an_account_signs_in_and_its_meters_are_read() {
        use super::super::tests::{added, maker, since, state};
        let now = now_ms();
        let (at, asked) = maker(move |_, q| match q {
                q if q.starts_with("POST /login") && q.contains("password=right") => json!({"access_token": "A", "expires_in": 300}),
                q if q.starts_with("POST /login") => json!(401),
                "GET /meters" => json!([{"meterId": "abc", "measurementType": "ELECTRICITY"}, {"meterId": "w", "measurementType": "WATER"}, {"meterId": "g", "measurementType": "GAS"}, 7]),
                "GET /last_reading?meterId=abc" => json!({"time": now, "values": {"power": 1000, "energy": 20_000_000_000i64}}),
                "GET /last_reading?meterId=g" => json!(404),
                _ => json!({}),
            })
            .await;
        let (inexogy, http) = (Inexogy { login: format!("{at}/login"), api: at, told: Default::default() }, Client::new());
        let link = |password: &str| super::super::lifx::tests::link("", &[("user", "me"), ("password", password), ("access", "A")]);
        let Step::Done(keys) = inexogy.connect(&http, &link("right")).await.unwrap() else { panic!() };
        assert_eq!(
            (&keys["access"], since(&asked)),
            (&json!("A"), vec!["POST /login grant_type=password&client_id=public-api-direct&username=me&password=right".to_string()])
        );
        assert_eq!(inexogy.connect(&http, &link("wrong")).await.err().unwrap().to_string(), SIGN_IN);
        let all = inexogy.list(&http, &link("right")).await.unwrap();
        assert_eq!(
            all.iter().map(|t| (t.kind.as_str(), state(t))).collect::<Vec<_>>(),
            [("meter", json!({"power": 1.0, "energy": 2.0})), ("gas_meter", json!({}))]
        );
        let mut meter = added(&all[0]);
        for once in [json!({"power": 1.0, "energy": 2.0}), json!({"power": 1.0})] {
            assert_eq!(
                state(&inexogy.read(&http, &link("right"), &[meter.clone()]).await.unwrap()[0]),
                once,
                "the same reading is counted only once"
            );
            meter.state = once.as_object().unwrap().clone();
            meter.state.insert("energy".into(), json!(2.0));
        }
        meter.state.clear();
        let new = inexogy.read(&http, &link("right"), &[meter]).await.unwrap();
        assert_eq!(state(&new[0]), json!({"power": 1.0, "energy": 2.0}), "it was added after the others");
        assert!(inexogy.command(&http, &link("right"), &added(&all[0]), "power", &json!(1)).await.is_err());
    }
}
