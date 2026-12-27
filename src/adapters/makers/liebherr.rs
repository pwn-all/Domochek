//! Liebherr SmartDevice HomeAPI (beta), cooling only: https://home-api.smartdevice.liebherr.com/swagger-ui/index.html
use super::*;

const API: &str = "https://home-api.smartdevice.liebherr.com";

pub struct Liebherr {
    pub api: String,
}
impl Default for Liebherr {
    fn default() -> Self {
        Self { api: API.into() }
    }
}

/// An appliance out of the list of its controls. The number in an id is that of the zone, from the top.
fn thing(key: &str, name: &str, controls: &Value) -> Thing {
    let mut t = Thing::new(key, name, "appliance");
    let mut orders = Map::new();
    for c in controls.as_array().into_iter().flatten().take(50) {
        let zone = c["zoneId"].as_u64().unwrap_or(0).min(99);
        let numbered = |id: &str| if zone == 0 { id.to_string() } else { format!("{id}_{}", zone + 1) };
        let (id, path) = match (c["type"].as_str(), c["name"].as_str()) {
            (Some("TemperatureControl"), _) => {
                let degrees = |v: &Value| v.as_f64().map(|n| if c["unit"] == "°F" { ((n - 32.) / 0.18).round() / 10. } else { n });
                t.says(Capability::number(&numbered("temperature"), "°C"), json!(degrees(&c["value"])));
                let id = numbered("target_temperature");
                let (Some(min), Some(max)) = (degrees(&c["min"]), degrees(&c["max"])) else { continue };
                let cap = Capability { step: Some(1.), ..Capability::number(&id, "°C").writable().range(min.ceil(), max.floor()) };
                t.can(cap.clone());
                t.says(cap, json!(degrees(&c["target"])));
                (id, "temperature")
            }
            (Some("ToggleControl"), Some(name)) => {
                let (id, label, path) = match name {
                    "supercool" => (numbered("supercool"), "Fast cooling", "supercool"),
                    "superfrost" => (numbered("superfrost"), "Fast freezing", "superfrost"),
                    "nightmode" => ("night_mode".into(), "Night mode", "nightmode"),
                    "partymode" => ("party_mode".into(), "Party mode", "partymode"),
                    _ => continue,
                };
                let twice = t.caps.iter().any(|c| c.name.as_deref() == Some(label));
                let label = if twice { format!("{label} {}", zone + 1) } else { label.into() };
                t.says(Capability { name: Some(label), ..Capability::bool(&id).writable() }, json!(c["value"].as_bool()));
                (id, path)
            }
            _ => continue,
        };
        orders.insert(id, json!({"path": path, "zone": zone}));
    }
    t.config.insert("orders".into(), Value::Object(orders));
    t
}

/// Which control, and the body.
fn request<'a>(d: &'a Device, cap: &str, value: &Value) -> Result<(&'a str, Value)> {
    let order = &d.config["orders"][cap];
    let path = order["path"].as_str().context(GONE)?;
    let body = match path {
        "temperature" => json!({"zoneId": order["zone"], "target": value.as_f64().context(GONE)?.round() as i64, "unit": "°C"}),
        "nightmode" | "partymode" => json!({"value": value}),
        _ => json!({"zoneId": order["zone"], "value": value}),
    };
    Ok((path, body))
}

impl Liebherr {
    fn ask(&self, http: &Client, link: &Link, path: &str) -> RequestBuilder {
        http.get(format!("{}/v1/{path}", self.api)).header("api-key", link.get("key"))
    }
    async fn appliance(&self, http: &Client, link: &Link, key: &str, name: &str) -> Result<Thing> {
        match json(self.ask(http, link, &format!("devices/{key}/controls"))).await {
            Ok(controls) => Ok(thing(key, name, &controls)),
            // “Device is not reachable”, or not in this household any more.
            Err(e) if [": 404", ": 412"].iter().any(|code| e.to_string().ends_with(code)) => {
                Ok(Thing { online: false, ..Thing::new(key, name, "appliance") })
            }
            Err(e) => Err(e),
        }
    }
}

fn ids(all: &Value) -> impl Iterator<Item = (&str, &Value)> {
    all.as_array().into_iter().flatten().filter_map(|d| Some((d["deviceId"].as_str().filter(|id| plain(id))?, d))).take(50)
}

#[async_trait]
impl Maker for Liebherr {
    fn about(&self) -> About {
        About { id: "liebherr", name: "Liebherr", cloud: true, kind: "appliance", needs: vec![secret("key", "API key")], mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = json(self.ask(http, link, "devices")).await?;
        let mut out = vec![];
        for (id, d) in ids(&all) {
            let model = d["deviceName"].as_str();
            let name = d["nickname"].as_str().filter(|n| !n.is_empty()).or(model).unwrap_or("Liebherr");
            out.push(Thing { model: model.map(String::from), ..self.appliance(http, link, id, name).await? });
        }
        Ok(out)
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let mut out = vec![];
        for d in devices {
            out.push(self.appliance(http, link, &d.key, "").await?);
        }
        Ok(out)
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let (control, body) = request(d, cap, value)?;
        let request = http.post(format!("{}/v1/devices/{}/controls/{control}", self.api, d.key)).header("api-key", link.get("key"));
        match bytes(request.json(&body)).await {
            Err(e) if e.to_string().ends_with(": 404") || e.to_string().ends_with(": 412") => {
                bail!("The appliance cannot be reached. Check it in the SmartDevice app.")
            }
            Err(e) if e.to_string().ends_with(": 400") || e.to_string().ends_with(": 422") => bail!("The appliance does not allow this right now."),
            r => r.map(drop),
        }
    }
    fn every(&self, _: usize) -> Duration {
        // The limit exists but is not published; the stream tells everything.
        Duration::from_secs(600)
    }
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let all = json(self.ask(http, link, "devices")).await?;
        // shortcut: one that joins the account later is only asked about until the hub starts again, look again if that is too slow
        let each = ids(&all).map(|(id, _)| {
            let tx = tx.clone();
            async move {
                loop {
                    let request = self.ask(http, link, &format!("sse/devices/{id}/controls"));
                    // A sign of life comes every 30 seconds. One that is out of reach must not silence the others.
                    let _ = stream(request, Duration::from_secs(120), &tx, |said| heard(id, said)).await;
                    sleep(Duration::from_secs(60)).await;
                }
            }
        });
        futures_util::future::join_all(each).await;
        Ok(())
    }
}

fn heard(id: &str, said: Said) -> Vec<Change> {
    let t = thing(id, "", &serde_json::from_str(&said.data).unwrap_or_default());
    if t.state.is_empty() { vec![] } else { vec![Change::Says { key: t.key, state: t.state }] }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Put together from the fields of the schema: Liebherr publishes no whole answer.
    fn controls() -> Value {
        json!([
            {"type": "TemperatureControl", "name": "temperature", "zoneId": 0, "zonePosition": "top", "value": 5, "target": 4, "min": 3, "max": 9, "unit": "°C"},
            {"type": "TemperatureControl", "name": "temperature", "zoneId": 1, "zonePosition": "bottom", "value": 0, "target": -4, "min": -15.6, "max": 5, "unit": "°F"},
            {"type": "ToggleControl", "name": "supercool", "zoneId": 0, "zonePosition": "top", "value": false},
            {"type": "ToggleControl", "name": "superfrost", "zoneId": 1, "zonePosition": "bottom", "value": true},
            {"type": "ToggleControl", "name": "nightmode", "value": false},
            {"type": "PresentationLightControl", "value": 3, "max": 5}
        ])
    }

    #[test]
    fn controls_become_readings() {
        let t = thing("34.916.716.7", "kitchen fridge", &controls());
        let want = json!({"temperature": 5.0, "target_temperature": 4.0, "temperature_2": -17.8, "target_temperature_2": -20.0, "supercool": false, "superfrost_2": true, "night_mode": false});
        assert_eq!(Value::Object(t.state.clone()), want);
        let freezer = t.caps.iter().find(|c| c.id == "target_temperature_2").unwrap();
        assert_eq!((freezer.min, freezer.max), (Some(-26.), Some(-15.)));
        let said = Said { data: controls().to_string(), ..Default::default() };
        assert!(matches!(&heard("34.916.716.7", said)[..], [Change::Says { key, state }] if key == "34.916.716.7" && *state == t.state));
        assert!(heard("34.916.716.7", Said::default()).is_empty());
    }

    #[test]
    fn commands_name_the_zone() {
        let t = thing("1", "", &controls());
        let d: Device =
            serde_json::from_value(json!({"id": "d", "name": "", "kind": t.kind, "adapter": "liebherr", "config": t.config, "capabilities": t.caps}))
                .unwrap();
        assert_eq!(request(&d, "target_temperature_2", &json!(-20.0)).unwrap(), ("temperature", json!({"zoneId": 1, "target": -20, "unit": "°C"})));
        assert_eq!(request(&d, "superfrost_2", &json!(false)).unwrap(), ("superfrost", json!({"zoneId": 1, "value": false})));
        assert_eq!(request(&d, "night_mode", &json!(true)).unwrap(), ("nightmode", json!({"value": true})));
        assert!(request(&d, "party_mode", &json!(true)).is_err());
    }

    #[tokio::test]
    async fn an_account_and_an_appliance_out_of_reach() {
        use crate::adapters::makers::tests::{added, maker, since, state};
        let party = json!([{"type": "ToggleControl", "name": "partymode", "value": true}, {"type": "ToggleControl", "name": "childlock", "value": true},
            {"type": "ToggleControl", "name": "supercool", "zoneId": 0, "value": false}, {"type": "ToggleControl", "name": "supercool", "zoneId": 1, "value": true}]);
        let news = format!("data: {party}\n\n");
        let (at, asked) = maker(move |h, q| match q {
            _ if h["api-key"] != "k" => json!(401),
            "GET /v1/devices" => json!([{"deviceId": "1.1", "nickname": "Kitchen", "deviceName": "CBNes 9471"}, {"deviceId": "2.2", "nickname": "", "deviceName": "GNP 5255"}, {"deviceId": "../3"}, {}]),
            "GET /v1/devices/1.1/controls" => party.clone(),
            q if q.starts_with("GET /v1/devices/2.2") => json!(412),
            q if q.starts_with("GET /v1/sse/devices/1.1") => json!(news),
            q if q.ends_with("true}") => json!(422),
            q if q.contains("supercool") => json!(404),
            _ => json!(""),
        })
        .await;
        let (liebherr, http) = (Liebherr { api: at }, Client::new());
        let mut link = super::super::lifx::tests::link("", &[("key", "k")]);
        let all = liebherr.list(&http, &link).await.unwrap();
        let short: Vec<_> = all.iter().map(|t| (t.name.as_str(), t.model.as_deref(), t.online, state(t))).collect();
        assert_eq!(
            short,
            [
                ("Kitchen", Some("CBNes 9471"), true, json!({"party_mode": true, "supercool": false, "supercool_2": true})),
                ("GNP 5255", Some("GNP 5255"), false, json!({})),
            ]
        );
        assert_eq!(all[0].caps[2].name.as_deref(), Some("Fast cooling 2"));
        let d: Vec<Device> = all.iter().map(added).collect();
        assert_eq!(liebherr.read(&http, &link, &d).await.unwrap().iter().map(|t| t.online).collect::<Vec<_>>(), [true, false]);
        since(&asked);
        liebherr.command(&http, &link, &d[0], "party_mode", &json!(false)).await.unwrap();
        assert_eq!(since(&asked), [r#"POST /v1/devices/1.1/controls/partymode {"value":false}"#]);
        let refused = liebherr.command(&http, &link, &d[0], "party_mode", &json!(true)).await.unwrap_err();
        assert_eq!(refused.to_string(), "The appliance does not allow this right now.");
        let gone = liebherr.command(&http, &link, &d[0], "supercool", &json!(false)).await.unwrap_err();
        assert!(gone.to_string().starts_with("The appliance cannot be reached."));
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        tokio::select! {
            r = liebherr.listen(&http, &link, tx) => panic!("{r:?}"),
            said = rx.recv() => assert!(matches!(said, Some(Change::Says { key, state }) if key == "1.1" && state["party_mode"] == true)),
        }
        link.keys.insert("key".into(), json!("old"));
        assert_eq!(liebherr.read(&http, &link, &d).await.unwrap_err().to_string(), SIGN_IN, "a lost access is not an appliance that is off");
    }
}
