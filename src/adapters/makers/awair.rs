//! Awair air monitors over the Local API, which the owner switches on in the Awair app: https://docs.developer.getawair.com/
//! The two addresses and the names of the fields come from the test data of Home Assistant's Awair integration.
use super::*;

pub struct Awair;

const STRANGE: &str = "The answer makes no sense. Is this the right address?";

fn thing(id: &str, air: &Value) -> Thing {
    // "awair-element_24947"
    let model = id.split('_').next().unwrap_or_default().trim_start_matches("awair").trim_start_matches('-');
    let model: String = model.chars().take(1).flat_map(char::to_uppercase).chain(model.chars().skip(1)).collect();
    let mut t = Thing::new(id, format!("Awair {model}").trim_end(), "climate_sensor");
    t.model = Some(t.name.clone());
    let n = Capability::number;
    for (cap, field) in [
        (Capability { name: Some("Awair Score".into()), ..n("score", "") }.range(0., 100.), "score"),
        (n("temperature", "°C"), "temp"),
        (n("humidity", "%"), "humid"),
        (n("co2", "ppm"), "co2"),
        (n("voc", "ppb"), "voc"),
        (n("pm25", "µg/m³"), "pm25"),
    ] {
        t.says(cap, json!(air[field].as_f64()));
    }
    t
}

#[async_trait]
impl Maker for Awair {
    fn about(&self) -> About {
        About { id: "awair", name: "Awair", cloud: false, kind: "climate_sensor", needs: vec![host()], mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        let config = json(http.get(link.url("http", "/settings/config/data")?)).await.map_err(|e| match e.to_string() {
            silent if silent == SILENT => e,
            _ => anyhow::anyhow!("This monitor does not answer the hub. Switch on “Local API” for it in the Awair app."),
        })?;
        let id = config["device_uuid"].as_str().filter(|id| !id.is_empty()).context(STRANGE)?;
        Ok(Step::Done(Map::from_iter([("device".into(), json!(id))])))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let t = thing(link.get("device"), &json(http.get(link.url("http", "/air-data/latest")?)).await?);
        ensure!(!t.state.is_empty(), STRANGE);
        Ok(vec![t])
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!(GONE)
    }
    fn tells(&self) -> Option<&'static str> {
        Some("device")
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(30)
    }
    /// It announces itself as a web page, like many others, so its name decides.
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        let (tx, mut pages) = tokio::sync::mpsc::channel::<(String, String)>(16);
        let pick = async {
            while let Some((host, name)) = pages.recv().await {
                if name.to_lowercase().starts_with("awair") {
                    let _ = found.send((host, name)).await;
                }
            }
        };
        tokio::join!(browse("_http._tcp.local.", tx), pick).0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_monitor_says_what_it_measures() {
        let t = thing(
            "awair-element_101",
            &json!({"timestamp": "2026-01-02T03:04:05.000Z", "score": 91, "temp": 21.4, "humid": 40.2, "co2": 612, "pm25": 3}),
        );
        assert_eq!((t.key.as_str(), t.name.as_str()), ("awair-element_101", "Awair Element"));
        assert_eq!(Value::Object(t.state), json!({"score": 91.0, "temperature": 21.4, "humidity": 40.2, "co2": 612.0, "pm25": 3.0}));
        assert_eq!(thing("awair_7", &json!({"temp": "warm"})).name, "Awair");
    }

    #[tokio::test]
    async fn a_monitor_whose_local_api_is_off() {
        use crate::adapters::makers::tests::{added, maker, state};
        let link = |at: &str| super::super::lifx::tests::link(at.trim_start_matches("http://"), &[]);
        let (at, _) = maker(|_, q| match q {
            "GET /settings/config/data" => json!({"device_uuid": "awair-omni_7"}),
            _ => json!({"temp": 21.4, "voc": 120}),
        })
        .await;
        let (http, mut there) = (Client::new(), link(&at));
        let Step::Done(keys) = Awair.connect(&http, &there).await.unwrap() else { panic!() };
        there.keys.extend(keys);
        let t = Awair.list(&http, &there).await.unwrap().remove(0);
        assert_eq!((t.key.as_str(), state(&t)), ("awair-omni_7", json!({"temperature": 21.4, "voc": 120.0})));
        assert!(Awair.command(&http, &there, &added(&t), "on", &json!(true)).await.is_err());
        let (off, _) = maker(|_, _| json!(404)).await;
        assert!(Awair.connect(&http, &link(&off)).await.err().unwrap().to_string().contains("Switch on “Local API”"));
        assert_eq!(Awair.connect(&http, &link("127.0.0.1:1")).await.err().unwrap().to_string(), SILENT);
        let (other, _) = maker(|_, _| json!(["hello"])).await;
        assert_eq!(Awair.connect(&http, &link(&other)).await.err().unwrap().to_string(), STRANGE);
        assert_eq!(Awair.list(&http, &link(&other)).await.err().unwrap().to_string(), STRANGE);
    }
}
