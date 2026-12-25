//! inexogy, formerly Discovergy, a German operator of smart meters: https://api.inexogy.com/docs/
//! The description names no units for power and gas. That they are milliwatts and thousandths of a cubic metre is known from Home
//! Assistant (Apache-2.0) and evcc (MIT). Signs: power is OBIS 1.25, + when it comes from the grid; `energy` is register 1.8.0 and
//! `energyOut` 2.8.0, both totals.
use super::*;
use crate::adapters::mqtt::entities::num;

pub struct Inexogy {
    login: String,
    api: String,
}
impl Default for Inexogy {
    fn default() -> Self {
        Self {
            login: "https://idp.inexogy.com/realms/inexogy-general/protocol/openid-connect/token".into(),
            api: "https://api.inexogy.com/public/v1".into(),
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
        let get =
            |path: &str| http.get(format!("{}/{path}", self.api)).bearer_auth(link.get("access")).header("Accept", "application/json, text/plain");
        let mut out = vec![];
        // One after another: only one connection is allowed at a time.
        for meter in json(get("meters")).await?.as_array().into_iter().flatten().take(20) {
            let Some(id) = meter["meterId"].as_str() else { continue };
            let said = lacking(json(get("last_reading").query(&[("meterId", id)])).await)?;
            out.extend(thing(meter, &said));
        }
        Ok(out)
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
        let said = json!({"time": 1, "values": {"power": -1_250_500, "energy": 12_345_678_900_000i64, "energyOut": 50_000_000_000i64}});
        let t = thing(&meter, &said).unwrap();
        assert_eq!((t.name.as_str(), t.kind.as_str()), ("inexogy 1ESY1", "meter"));
        assert_eq!(Value::Object(t.state), json!({"power": -1250.5, "energy": 1234.56789, "energy_export": 5.0}));
        let gas = json!({"meterId": "g", "measurementType": "GAS"});
        let t = thing(&gas, &json!({"values": {"volume": 1_234_560}})).unwrap();
        assert_eq!((t.kind.as_str(), Value::Object(t.state)), ("gas_meter", json!({"gas": 1234.56})));
        assert!(thing(&meter, &Value::Null).unwrap().state.is_empty() && thing(&json!({"meterId": "h"}), &said).is_none());
    }
}
