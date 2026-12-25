//! APsystems EZ1 micro-inverter, "Local API User Manual" V1.1.
use super::*;
use crate::adapters::mqtt::entities::num;

pub struct Ez1;

async fn ask_inverter(http: &Client, link: &Link, path: &str) -> Result<Value> {
    let mut url = reqwest::Url::parse(&link.url("http", path)?)?;
    if url.port().is_none() {
        let _ = url.set_port(Some(8050));
    }
    let v = json(http.get(url)).await?;
    ensure!(v["message"] == "SUCCESS", "The inverter refused. Look into the AP EasyPower app.");
    Ok(v)
}

fn thing(info: &Value, output: &Value, most: &Value, switch: &Value) -> Option<Thing> {
    let mut t = Thing::new(info["deviceId"].as_str()?, "APsystems EZ1", "solar");
    let sum = |a: &str, b: &str| Some(num(&output["data"][a])? + num(&output["data"][b])?);
    t.says(Capability::number("power", "W"), json!(sum("p1", "p2")));
    t.says(Capability::number("energy", "kWh"), json!(sum("te1", "te2")));
    let on = Capability::bool("on").writable();
    t.can(on.clone());
    // 0 is on.
    t.says(on, json!(num(&switch["data"]["status"]).map(|s| s == 0.)));
    if let (Some(low), Some(high)) = (num(&info["data"]["minPower"]), num(&info["data"]["maxPower"])) {
        let cap =
            Capability { name: Some("Power limit".into()), setting: true, ..Capability::number("power_limit", "W").writable().range(low, high) };
        t.says(cap, json!(num(&most["data"]["maxPower"])));
    }
    Some(t)
}

fn change(cap: &str, value: &Value) -> Result<String> {
    Ok(match cap {
        "on" => format!("/setOnOff?status={}", if value == true { 0 } else { 1 }),
        "power_limit" => format!("/setMaxPower?p={}", value.as_f64().context(GONE)?.round()),
        _ => bail!(GONE),
    })
}

#[async_trait]
impl Maker for Ez1 {
    fn about(&self) -> About {
        About { id: "ez1", name: "APsystems EZ1", cloud: false, kind: "solar", needs: vec![host()], mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let info = ask_inverter(http, link, "/getDeviceInfo").await?;
        let output = ask_inverter(http, link, "/getOutputData").await?;
        let most = ask_inverter(http, link, "/getMaxPower").await.unwrap_or_default();
        let switch = ask_inverter(http, link, "/getOnOff").await.unwrap_or_default();
        Ok(vec![thing(&info, &output, &most, &switch).context("The answer makes no sense. Is this the right address?")?])
    }
    /// The panels feed the inverter itself: that it is silent at night is no trouble to report.
    async fn read(&self, http: &Client, link: &Link, _: &[Device]) -> Result<Vec<Thing>> {
        match self.list(http, link).await {
            Err(e) if e.to_string() == SILENT => Ok(vec![]),
            r => r,
        }
    }
    async fn command(&self, http: &Client, link: &Link, _: &Device, cap: &str, value: &Value) -> Result<()> {
        ask_inverter(http, link, &change(cap, value)?).await.map(drop)
    }
    /// Four questions each time.
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(20)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_inputs_are_one_inverter() {
        let info = json!({"data": {"deviceId": "E07000000001", "devVer": "EZ1 1.0.0", "minPower": "30", "maxPower": "800"}, "message": "SUCCESS", "deviceId": "E07000000001"});
        let output = json!({"data": {"p1": 120, "e1": 0.5, "te1": 10.25, "p2": 130, "e2": 0.5, "te2": 12.5}, "message": "SUCCESS", "deviceId": "E07000000001"});
        let t = thing(&info, &output, &json!({"data": {"maxPower": "600"}}), &json!({"data": {"status": "0"}})).unwrap();
        assert_eq!(Value::Object(t.state), json!({"power": 250.0, "energy": 22.75, "on": true, "power_limit": 600.0}));
        assert!(t.caps.iter().any(|c| c.id == "power_limit" && (c.min, c.max) == (Some(30.), Some(800.))));
        assert!(thing(&Value::Null, &output, &Value::Null, &Value::Null).is_none());
        assert_eq!(change("on", &json!(false)).unwrap(), "/setOnOff?status=1");
        assert_eq!(change("power_limit", &json!(600.0)).unwrap(), "/setMaxPower?p=600");
    }
}
