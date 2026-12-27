//! Zendure SolarFlow, zenSDK: https://github.com/Zendure/zenSDK. Read only: a command has to name
//! the serial number, and the report is not documented to hold it.
use super::*;

pub struct Zendure;

/// It counts no energy itself, so the hub does it from the power.
fn things(id: &str, v: &Value) -> Vec<Thing> {
    let p = &v["properties"];
    let watts = |k: &str| p[k].as_f64();
    let part = |kind: &str, watts: Option<f64>| {
        let mut t = Thing::new(format!("{id}:{kind}"), format!("Zendure {kind}"), kind);
        t.says(Capability::number("power", "W"), json!(watts));
        t
    };
    // Named from the inverter's side: "output" goes into the packs.
    let mut battery = part("battery", watts("outputPackPower").zip(watts("packInputPower")).map(|(charge, discharge)| charge - discharge));
    battery.says(Capability::number("soc", "%"), p["electricLevel"].clone());
    let mut out = vec![battery, part("solar", watts("solarInputPower"))];
    out.retain(|t| !t.state.is_empty());
    out
}

#[async_trait]
impl Maker for Zendure {
    fn about(&self) -> About {
        About { id: "zendure", name: "Zendure", cloud: false, kind: "battery", needs: vec![host()], mdns: Some("_zendure._tcp.local.") }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let v = json(http.get(link.url("http", "/properties/report")?)).await?;
        ensure!(v["properties"].is_object(), "The answer makes no sense. Is this the right address?");
        Ok(things(&link.id, &v))
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!(GONE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charge_and_discharge_are_one_power() {
        let list = things(
            "x",
            &json!({"properties": {"electricLevel": 64, "outputPackPower": 0, "packInputPower": 310, "solarInputPower": 45, "packState": 2}}),
        );
        assert_eq!(Value::Object(list[0].state.clone()), json!({"power": -310.0, "soc": 64}));
        assert_eq!((list[1].key.as_str(), list[1].kind.as_str(), &list[1].state["power"]), ("x:solar", "solar", &json!(45.0)));
        assert!(things("x", &json!({"properties": {}})).is_empty());
    }

    #[tokio::test]
    async fn a_battery_is_read_at_its_address() {
        use super::super::tests::{added, maker, since};
        let (at, asked) = maker(|_, _| json!({"properties": {"electricLevel": 64, "outputPackPower": 200, "packInputPower": 0}})).await;
        let (http, link) = (Client::new(), super::super::lifx::tests::link(at.trim_start_matches("http://"), &[]));
        let t = Zendure.list(&http, &link).await.unwrap().remove(0);
        assert_eq!((&t.state["power"], since(&asked)), (&json!(200.0), vec!["GET /properties/report".to_string()]));
        assert!(Zendure.command(&http, &link, &added(&t), "power", &json!(1)).await.is_err());
    }
}
