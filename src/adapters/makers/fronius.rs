//! Fronius inverters, Solar API V1 (document 42,0410,2012): in the home network, read only, no password.
use super::*;

pub struct Fronius;

async fn data(http: &Client, link: &Link, path: &str) -> Result<Value> {
    match json(http.get(link.url("http", &format!("/solar_api/v1/{path}"))?)).await {
        Ok(v) => Ok(v["Body"]["Data"].clone()),
        Err(e) if e.to_string().ends_with(": 404") => bail!("Switch on the Solar API on the inverter's own page, under Communication."),
        Err(e) => Err(e),
    }
}

/// The interface names no serial number, so the link's own id marks the parts.
fn things(id: &str, flow: &Value, meters: &Value) -> Vec<Thing> {
    let site = &flow["Site"];
    // Some firmware answers with garbage near 8e252.
    let sane = |v: &Value| v.as_f64().filter(|n| n.abs() < 1e11);
    let part = |kind: &str| Thing::new(format!("{id}:{kind}"), format!("Fronius {kind}"), kind);

    // The yield is counted from the power: with a battery, E_Total is not what the panels gave.
    let mut solar = part("solar");
    let made = if site["P_PV"].is_null() { Some(0.) } else { sane(&site["P_PV"]) }; // null in the dark
    solar.says(Capability::number("power", "W"), json!(made));
    let mut out = vec![solar];

    if let Some(watts) = sane(&site["P_Grid"]) {
        let mut meter = part("meter");
        meter.says(Capability::number("power", "W"), watts);
        // 0: where the house meets the grid. The others measure a part of the house.
        if let Some(m) = meters.as_object().into_iter().flat_map(|all| all.values()).find(|m| m["Meter_Location_Current"].as_f64() == Some(0.)) {
            let kwh = |v: &Value| json!(sane(v).map(|wh| wh / 1000.));
            meter.says(Capability::number("energy", "kWh"), kwh(&m["EnergyReal_WAC_Plus_Absolute"]));
            meter.says(Capability::number("energy_export", "kWh"), kwh(&m["EnergyReal_WAC_Minus_Absolute"]));
        }
        out.push(meter);
    }

    // Without a battery a GEN24 may still say 0 % and "disabled".
    let soc =
        flow["Inverters"].as_object().into_iter().flat_map(|all| all.values()).find(|i| i["SOC"].is_number() && i["Battery_Mode"] != "disabled");
    if soc.is_some() || site["P_Akku"].is_number() {
        let mut battery = part("battery");
        // Theirs is − for charging.
        let watts = if site["P_Akku"].is_null() { Some(0.) } else { sane(&site["P_Akku"]).map(|w| 0. - w) };
        battery.says(Capability::number("power", "W"), json!(watts));
        battery.says(Capability::number("soc", "%"), soc.map(|i| i["SOC"].clone()).unwrap_or_default());
        out.push(battery);
    }
    out
}

#[async_trait]
impl Maker for Fronius {
    fn about(&self) -> About {
        About { id: "fronius", name: "Fronius", cloud: false, kind: "solar", needs: vec![host()], mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let flow = data(http, link, "GetPowerFlowRealtimeData.fcgi").await?;
        ensure!(flow["Site"].is_object(), "The answer makes no sense. Is this the right address?");
        let meters = data(http, link, "GetMeterRealtimeData.cgi?Scope=System").await.unwrap_or_default();
        Ok(things(&link.id, &flow, &meters))
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!(GONE)
    }
    /// It wants 4 seconds between questions, and there are two.
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(10)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_inverter_is_panels_a_meter_and_a_battery() {
        let mut flow = json!({"Inverters": {"1": {"Battery_Mode": "normal", "DT": 99, "E_Total": 7604385.5, "P": 506, "SOC": 55}},
            "Site": {"E_Total": 7604385.5, "Meter_Location": "grid", "P_Akku": -384.5, "P_Grid": -511.5, "P_Load": 5.99, "P_PV": 941.6}});
        let meters = json!({"0": {"Meter_Location_Current": 0, "PowerReal_P_Sum": -25.53, "EnergyReal_WAC_Plus_Absolute": 19838697, "EnergyReal_WAC_Minus_Absolute": 1642802}});
        let state = |t: &Thing| (t.key.clone(), t.kind.clone(), Value::Object(t.state.clone()));
        let list = things("x", &flow, &meters);
        assert_eq!(state(&list[0]), ("x:solar".into(), "solar".into(), json!({"power": 941.6})));
        assert_eq!(state(&list[1]).2, json!({"power": -511.5, "energy": 19838.697, "energy_export": 1642.802}));
        assert_eq!(state(&list[2]), ("x:battery".into(), "battery".into(), json!({"power": 384.5, "soc": 55})));

        // At night, without a meter, on a GEN24 that invents a battery.
        flow["Site"] = json!({"P_Akku": null, "P_Grid": null, "P_PV": null});
        flow["Inverters"]["1"] = json!({"Battery_Mode": "disabled", "SOC": 0.0});
        let list = things("x", &flow, &Value::Null);
        assert_eq!((list.len(), state(&list[0]).2), (1, json!({"power": 0.0})));
        flow["Site"]["P_PV"] = json!(8.43e252);
        assert!(things("x", &flow, &Value::Null)[0].state.is_empty());
    }

    #[tokio::test]
    async fn an_inverter_without_its_solar_api_and_one_with_a_meter_in_the_house() {
        use super::super::tests::{added, maker, state};
        let (at, _) = maker(|_, q| match q {
            "GET /solar_api/v1/GetPowerFlowRealtimeData.fcgi" => json!({"Body": {"Data": {"Site": {"P_PV": 10, "P_Grid": 5}}}}),
            _ => json!({"Body": {"Data": {"0": {"Meter_Location_Current": 1, "EnergyReal_WAC_Plus_Absolute": 1000}}}}),
        })
        .await;
        let link = |at: &str| super::super::lifx::tests::link(at.trim_start_matches("http://"), &[]);
        let http = Client::new();
        let all = Fronius.list(&http, &link(&at)).await.unwrap();
        assert_eq!(
            (state(&all[0]), state(&all[1])),
            (json!({"power": 10.0}), json!({"power": 5.0})),
            "a meter inside the house does not count what the grid gives"
        );
        assert!(Fronius.command(&http, &link(&at), &added(&all[0]), "power", &json!(1)).await.is_err());
        for (answer, says) in
            [(json!(404), "Switch on the Solar API"), (json!(500), "The answer was an error: 500"), (json!("[]"), "The answer makes no sense.")]
        {
            let (at, _) = maker(move |_, _| answer.clone()).await;
            let e = Fronius.list(&http, &link(&at)).await.unwrap_err().to_string();
            assert!(e.starts_with(says), "{e}");
        }
    }
}
