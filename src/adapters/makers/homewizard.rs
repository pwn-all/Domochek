//! HomeWizard Energy: https://api-documentation.homewizard.com. API v1 where the device has it, v2 for the battery, which has nothing else.
use super::*;

pub struct HomeWizard;

fn ask_device(http: &Client, link: &Link, method: reqwest::Method, path: &str) -> Result<RequestBuilder> {
    Ok(match link.get("token") {
        "" => http.request(method, link.url("http", path)?),
        token => http.request(method, link.url("https", path)?).bearer_auth(token).header("X-Api-Version", "2"),
    })
}

/// `about` is what the device said of itself at the first contact.
fn things(about: &Value, data: &Value, socket: &Value) -> Vec<Thing> {
    let Some(serial) = about["serial"].as_str() else { return vec![] };
    let product = about["product_type"].as_str().unwrap_or_default();
    let kind = match product {
        "HWE-SKT" => "plug",
        "HWE-BAT" => "battery",
        "HWE-WTR" => "water_meter",
        _ => "meter",
    };
    let mut t = Thing::new(serial, about["product_name"].as_str().unwrap_or("HomeWizard"), kind);
    t.model = Some(product.into());
    t.says(Capability::bool("on").writable(), socket["power_on"].clone());
    // + is from the grid and into the battery, as in the hub. The second name is the one of v2.
    for (cap, unit, old, new) in [
        ("power", "W", "active_power_w", "power_w"),
        ("energy", "kWh", "total_power_import_kwh", "energy_import_kwh"),
        ("energy_export", "kWh", "total_power_export_kwh", "energy_export_kwh"),
        ("soc", "%", "", "state_of_charge_pct"),
    ] {
        t.says(Capability::number(cap, unit), data.get(old).or(data.get(new)).cloned().unwrap_or_default());
    }
    t.says(Capability::number("water", "m³"), data["total_liter_m3"].clone());
    t.says(Capability::number("flow", "m³/h"), json!(data["active_liter_lpm"].as_f64().map(|n| n * 0.06)));
    let mut out = vec![t];
    let mut volume = |key: String, name: &str, kind: &str, cap: &str, v: &Value| {
        let mut t = Thing::new(key, name, kind);
        t.says(Capability::number(cap, "m³"), v.clone());
        out.push(t);
    };
    if data["total_gas_m3"].is_number() {
        volume(format!("{serial}:gas"), "Gas meter", "gas_meter", "gas", &data["total_gas_m3"]);
    }
    // Other meters that report through the electricity meter.
    for m in data["external"].as_array().into_iter().flatten().take(20) {
        if let (Some(id), Some(of)) = (m["unique_id"].as_str(), m["type"].as_str())
            && of.contains("water")
            && m["unit"] == "m3"
        {
            volume(format!("{serial}:{id}"), "Water meter", "water_meter", "water", &m["value"]);
        }
    }
    out.retain(|t| !t.state.is_empty());
    out
}

#[async_trait]
impl Maker for HomeWizard {
    fn about(&self) -> About {
        About { id: "homewizard", name: "HomeWizard", cloud: false, kind: "meter", needs: vec![host()], mdns: Some("_hwenergy._tcp.local.") }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        // The battery tells its token only while somebody presses its button, and nothing by which it can be told from another.
        if !link.get("token").is_empty() {
            return Ok(Step::Done(link.keys.clone()));
        }
        match json(http.get(link.url("http", "/api")?)).await {
            Ok(about) if about["serial"].is_string() => return Ok(Step::Done(Map::from_iter([("about".into(), about)]))),
            Err(e) if e.to_string() == SIGN_IN => bail!("Switch on the local API in the HomeWizard app: Settings, Meters, then this device."),
            _ => {}
        }
        let request = http.post(link.url("https", "/api/user")?).header("X-Api-Version", "2").json(&json!({"name": "local/domochek"}));
        match json(request).await {
            Ok(v) if v["token"].is_string() => {
                // No answer of v2 is documented to hold the serial number, so the link's own id marks the battery.
                let about = json!({"serial": link.id, "product_type": "HWE-BAT", "product_name": "HomeWizard battery"});
                Ok(Step::Done(Map::from_iter([("token".into(), v["token"].clone()), ("about".into(), about)])))
            }
            Err(e) if e.to_string() == SIGN_IN => bail!("Press the button on the device, then connect again."),
            Err(e) => Err(e),
            _ => bail!("The answer makes no sense. Is this the right address?"),
        }
    }
    fn tells(&self) -> Option<&'static str> {
        Some("about.serial")
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let about = link.keys.get("about").context(SIGN_IN)?;
        let get = |path: &str| ask_device(http, link, reqwest::Method::GET, path);
        let data = json(get(if link.get("token").is_empty() { "/api/v1/data" } else { "/api/measurement" })?).await?;
        let mut socket = Value::Null;
        if about["product_type"] == "HWE-SKT" {
            // It wants half a second between questions.
            sleep(Duration::from_millis(500)).await;
            socket = json(get("/api/v1/state")?).await?;
        }
        Ok(things(about, &data, &socket))
    }
    async fn command(&self, http: &Client, link: &Link, _: &Device, _: &str, value: &Value) -> Result<()> {
        json(ask_device(http, link, reqwest::Method::PUT, "/api/v1/state")?.json(&json!({"power_on": value}))).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, routing::get};

    fn states(list: &[Thing]) -> Vec<(&str, &str, Value)> {
        list.iter().map(|t| (t.key.as_str(), t.kind.as_str(), Value::Object(t.state.clone()))).collect()
    }

    #[test]
    fn a_meter_brings_gas_and_water_along() {
        let about =
            json!({"product_type": "HWE-P1", "product_name": "P1 Meter", "serial": "3c39e7aabbcc", "firmware_version": "5.18", "api_version": "v1"});
        let data = json!({"total_power_import_kwh": 13779.338, "total_power_export_kwh": 0, "active_power_w": -543, "active_power_l1_w": -676, "total_gas_m3": 2569.646,
            "external": [{"unique_id": "w1", "type": "water_meter", "timestamp": 210606140010i64, "value": 12.5, "unit": "m3"}, {"unique_id": "h1", "type": "heat_meter", "value": 1, "unit": "GJ"}]});
        assert_eq!(
            states(&things(&about, &data, &Value::Null)),
            [
                ("3c39e7aabbcc", "meter", json!({"power": -543, "energy": 13779.338, "energy_export": 0})),
                ("3c39e7aabbcc:gas", "gas_meter", json!({"gas": 2569.646})),
                ("3c39e7aabbcc:w1", "water_meter", json!({"water": 12.5})),
            ]
        );
        let water =
            things(&json!({"product_type": "HWE-WTR", "serial": "w"}), &json!({"total_liter_m3": 123.456, "active_liter_lpm": 10}), &Value::Null);
        assert_eq!(states(&water), [("w", "water_meter", json!({"water": 123.456, "flow": 0.6}))]);
        let about = json!({"product_type": "HWE-BAT", "serial": "x"});
        let data = json!({"energy_import_kwh": 123.456, "energy_export_kwh": 120.5, "power_w": 123, "voltage_v": 230, "state_of_charge_pct": 50, "cycles": 123});
        let all = json!({"power": 123, "energy": 123.456, "energy_export": 120.5, "soc": 50});
        assert_eq!(states(&things(&about, &data, &Value::Null)), [("x", "battery", all)]);
    }

    #[tokio::test]
    async fn a_socket_is_connected_and_switched() {
        let on = Arc::new(Mutex::new(false));
        let (now, then) = (on.clone(), on.clone());
        let app = Router::new()
            .route("/api", get(|| async { Json(json!({"product_type": "HWE-SKT", "product_name": "Energy Socket", "serial": "3c39e7ddeeff"})) }))
            .route("/api/v1/data", get(|| async { Json(json!({"active_power_w": 12.5, "total_power_import_kwh": 3.1})) }))
            .route(
                "/api/v1/state",
                get(|| async move { Json(json!({"power_on": *now.lock().unwrap(), "switch_lock": false})) }).put(|Json(v): Json<Value>| async move {
                    *then.lock().unwrap() = v["power_on"] == true;
                    Json(v)
                }),
            );
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut link = Link { answers: Map::from_iter([("host".into(), json!(server.local_addr().unwrap().to_string()))]), ..Default::default() };
        tokio::spawn(async move { axum::serve(server, app).await });
        let http = Client::builder().no_proxy().build().unwrap();
        let Step::Done(keys) = HomeWizard.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys = keys;
        let list = HomeWizard.list(&http, &link).await.unwrap();
        assert_eq!(states(&list), [("3c39e7ddeeff", "plug", json!({"on": false, "power": 12.5, "energy": 3.1}))]);
        let d = serde_json::from_value(json!({"id": "s", "name": "s", "kind": "plug", "adapter": "homewizard", "capabilities": []})).unwrap();
        HomeWizard.command(&http, &link, &d, "on", &json!(true)).await.unwrap();
        assert!(*on.lock().unwrap());
    }

    /// A router that has started anew may have dealt the addresses out the other way round.
    #[tokio::test]
    async fn it_is_told_from_another_by_its_serial_number() {
        let app = Router::new().route("/api", get(|| async { Json(json!({"product_type": "HWE-SKT", "serial": "b"})) }));
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let answers = Map::from_iter([("host".into(), json!(server.local_addr().unwrap().to_string()))]);
        tokio::spawn(async move { axum::serve(server, app).await });
        let hub = Hub::new(crate::db::Db::memory(), std::env::temp_dir()).unwrap();
        let maker = Made::new(&hub, Box::new(HomeWizard)).unwrap();
        let link = |keys: Value| Link { answers: answers.clone(), keys: serde_json::from_value(keys).unwrap(), ..Default::default() };
        for (keys, other) in [
            (json!({"about": {"serial": "a"}}), true),
            (json!({"about": {"serial": "b"}}), false),
            (json!({"token": "t", "about": {"serial": "link"}}), false),
        ] {
            assert_eq!(maker.another(&link(keys.clone())).await, other, "{keys}");
        }
    }
}
