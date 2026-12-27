//! Marstek batteries, "Device Open API" Rev 4.0: JSON-RPC in single datagrams. Read only: the document does not say
//! which sign of the power charges.
use super::*;
use tokio::net::UdpSocket;

pub struct Marstek;

const PORT: u16 = 30000;

async fn ask_battery(link: &Link, method: &str, params: Value) -> Result<Value> {
    let url = reqwest::Url::parse(&link.url("http", "/")?)?;
    let socket = UdpSocket::bind("0.0.0.0:0").await?;
    socket.connect((url.host_str().unwrap_or_default(), url.port().unwrap_or(PORT))).await.ok().context(SILENT)?;
    let question = json!({"id": 1, "method": method, "params": params}).to_string();
    let mut buffer = vec![0; 8192];
    // A datagram may get lost.
    for _ in 0..3 {
        let _ = socket.send(question.as_bytes()).await;
        if let Ok(Ok(n)) = timeout(Duration::from_secs(2), socket.recv(&mut buffer)).await
            && let Ok(mut v) = serde_json::from_slice::<Value>(&buffer[..n])
        {
            ensure!(v["result"].is_object(), "The battery answered with an error. Switch on the Local API in the Marstek app.");
            return Ok(v["result"].take());
        }
    }
    bail!(SILENT)
}

fn things(mac: &str, model: &str, v: &Value) -> Vec<Thing> {
    let part = |key: String, kind: &str, watts: &str| {
        let mut t = Thing::new(key, format!("Marstek {kind}"), kind);
        t.model = Some(model.into());
        t.says(Capability::number("power", "W"), v[watts].clone());
        t
    };
    // The official example charges with bat_power 729 while ongrid_power is −796; others read the grid the other way round, so only the battery's sign is used.
    let mut battery = part(mac.into(), "battery", "bat_power");
    battery.says(Capability::number("soc", "%"), v["bat_soc"].clone());
    let kwh = |k: &str, unit: f64| json!(v[k].as_f64().map(|n| n * unit));
    // Its panels, if it has ever had any.
    let panels = v["total_pv_energy"].as_f64().is_some_and(|n| n > 0.);
    // Its counters end with the first sun, and from then on its watts are summed up.
    for sum in ["energy", "energy_export"] {
        battery.config.insert(format!("{sum}_of"), json!(if panels { "watts" } else { "grid" }));
    }
    if panels {
        battery.state.extend(["energy", "energy_export"].map(|sum| (sum.into(), Value::Null)));
        let mut solar = part(format!("{mac}:solar"), "solar", "pv_power");
        solar.says(Capability::number("energy", "kWh"), kwh("total_pv_energy", 0.01));
        return vec![battery, solar];
    }
    // Only without panels does everything that goes into the battery come from the grid.
    battery.says(Capability::number("energy", "kWh"), kwh("total_grid_input_energy", 0.001));
    battery.says(Capability::number("energy_export", "kWh"), kwh("total_grid_output_energy", 0.001));
    vec![battery]
}

#[async_trait]
impl Maker for Marstek {
    fn about(&self) -> About {
        About { id: "marstek", name: "Marstek", cloud: false, kind: "battery", needs: vec![host()], mdns: None }
    }
    async fn connect(&self, _: &Client, link: &Link) -> Result<Step> {
        let v = ask_battery(link, "Marstek.GetDevice", json!({"ble_mac": "0"})).await?;
        ensure!(v["ble_mac"].as_str().is_some_and(|m| !m.is_empty()), "The answer makes no sense. Is this the right address?");
        Ok(Step::Done(Map::from_iter([("mac".into(), v["ble_mac"].clone()), ("model".into(), v["device"].clone())])))
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        Ok(things(link.get("mac"), link.get("model"), &ask_battery(link, "ES.GetStatus", json!({"id": 0})).await?))
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!(GONE)
    }
    fn tells(&self) -> Option<&'static str> {
        Some("mac")
    }
    /// No limit is published; other clients ask once a minute.
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(60)
    }
    /// Everybody is asked at once, on the port they come with.
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        let socket = UdpSocket::bind("0.0.0.0:0").await?;
        socket.set_broadcast(true)?;
        let question = json!({"id": 0, "method": "Marstek.GetDevice", "params": {"ble_mac": "0"}}).to_string();
        let mut buffer = vec![0; 8192];
        loop {
            socket.send_to(question.as_bytes(), ("255.255.255.255", PORT)).await?;
            while let Ok(Ok((n, from))) = timeout(Duration::from_secs(2), socket.recv_from(&mut buffer)).await {
                let v: Value = serde_json::from_slice(&buffer[..n]).unwrap_or_default();
                if let (Some(model), Some(mac)) = (v["result"]["device"].as_str(), v["result"]["ble_mac"].as_str()) {
                    found.send((from.ip().to_string(), format!("Marstek {model} {mac}"))).await?;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_battery_answers_in_datagrams() {
        let device = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let mut link = Link { answers: Map::from_iter([("host".into(), json!(device.local_addr().unwrap().to_string()))]), ..Default::default() };
        tokio::spawn(async move {
            let mut buffer = [0; 1024];
            loop {
                let (n, from) = device.recv_from(&mut buffer).await.unwrap();
                let asked: Value = serde_json::from_slice(&buffer[..n]).unwrap();
                let answer = match asked["method"].as_str().unwrap() {
                    "Marstek.GetDevice" => {
                        json!({"id": 1, "src": "VenusC-123456789012", "result": {"device": "VenusC", "ver": 111, "ble_mac": "123456789012", "ip": "192.168.1.11"}})
                    }
                    _ => {
                        json!({"id": 1, "src": "VNSE3-0-2cf8ec6c466a", "result": {"id": 0, "bat_soc": 9, "bat_cap": 5120, "pv_power": 0, "ongrid_power": -796, "offgrid_power": 0,
                        "bat_power": 729, "total_pv_energy": 0, "total_grid_output_energy": 197389, "total_grid_input_energy": 272368, "total_load_energy": 0}})
                    }
                };
                device.send_to(answer.to_string().as_bytes(), from).await.unwrap();
            }
        });
        let http = Client::new();
        let Step::Done(keys) = Marstek.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys = keys;
        let list = Marstek.list(&http, &link).await.unwrap();
        assert_eq!((list.len(), list[0].key.as_str(), list[0].model.as_deref()), (1, "123456789012", Some("VenusC")));
        let t = &list[0].state;
        assert_eq!((&t["power"], &t["soc"]), (&json!(729), &json!(9)));
        assert!((t["energy"].as_f64().unwrap() - 272.368).abs() < 1e-9 && (t["energy_export"].as_f64().unwrap() - 197.389).abs() < 1e-9);

        let list = things(
            "m",
            "VenusD",
            &json!({"bat_soc": 50, "bat_power": null, "pv_power": 410, "total_pv_energy": 250, "total_grid_input_energy": 1000}),
        );
        // The counters it had without panels end here.
        assert_eq!(Value::Object(list[0].state.clone()), json!({"soc": 50, "energy": null, "energy_export": null}));
        assert_eq!((&t["energy"].is_number(), &list[0].config["energy_of"]), (&true, &json!("watts")));
        assert_eq!((list[1].key.as_str(), Value::Object(list[1].state.clone())), ("m:solar", json!({"power": 410, "energy": 2.5})));
    }
}
