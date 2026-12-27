//! sonnenBatterie, JSON API v2; its description is on the device itself at /api/doc.html.
use super::*;
use crate::adapters::mqtt::entities::num;

pub struct Sonnen;

/// The status names no serial number, so the link's own id marks the parts. The hub counts the energy from the power.
fn things(id: &str, v: &Value, token: bool) -> Vec<Thing> {
    let part = |kind: &str, watts: Option<f64>| {
        let mut t = Thing::new(format!("{id}:{kind}"), format!("sonnen {kind}"), kind);
        t.says(Capability::number("power", "W"), json!(watts));
        t
    };
    // Theirs is + for discharging and for feeding the grid.
    let mut battery = part("battery", v["Pac_total_W"].as_f64().map(|w| 0. - w));
    battery.says(Capability::number("soc", "%"), v["USOC"].clone());
    if token {
        let cap = Capability::number("reserve", "%").writable().range(0., 100.);
        battery.says(Capability { name: Some("Kept for a power cut".into()), setting: true, ..cap }, json!(num(&v["BackupBuffer"])));
    }
    let mut out = vec![battery, part("solar", v["Production_W"].as_f64()), part("meter", v["GridFeedIn_W"].as_f64().map(|w| 0. - w))];
    out.retain(|t| !t.state.is_empty());
    out
}

/// It takes 0 or 5–100.
fn reserve(value: &Value) -> Value {
    let n = value.as_f64().unwrap_or(0.).round();
    json!({"EM_USOC": (if n > 0. { n.clamp(5., 100.) } else { 0. }).to_string()})
}

#[async_trait]
impl Maker for Sonnen {
    fn about(&self) -> About {
        let needs = vec![host(), Need { optional: true, ..secret("token", "API token (only needed to change the reserve)") }];
        About { id: "sonnen", name: "sonnen", cloud: false, kind: "battery", needs, mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let v = json(http.get(link.url("http", "/api/v2/status")?)).await?;
        ensure!(v["USOC"].is_number(), "The answer makes no sense. Is this the right address?");
        Ok(things(&link.id, &v, !link.get("token").is_empty()))
    }
    async fn command(&self, http: &Client, link: &Link, _: &Device, _: &str, value: &Value) -> Result<()> {
        let request = http.put(link.url("http", "/api/v2/configurations")?).header("Auth-Token", link.get("token")).json(&reserve(value));
        match bytes(request).await {
            Err(e) if e.to_string() == SIGN_IN => bail!("The battery refused. Check the token and allow writing on its page “Software-Integration”."),
            r => r.map(drop),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_are_turned_and_the_reserve_is_kept_in_range() {
        let v = json!({"BackupBuffer": "20", "Consumption_W": 0, "GridFeedIn_W": -3, "OperatingMode": "2", "Pac_total_W": 7, "Production_W": 0, "RSOC": 21, "USOC": 12});
        let list = things("x", &v, true);
        let of = |i: usize| (list[i].key.as_str(), Value::Object(list[i].state.clone()));
        assert_eq!(of(0), ("x:battery", json!({"power": -7.0, "soc": 12, "reserve": 20.0})));
        assert_eq!((of(1), of(2)), (("x:solar", json!({"power": 0.0})), ("x:meter", json!({"power": 3.0}))));
        assert!(!things("x", &v, false)[0].state.contains_key("reserve"));
        assert_eq!([0, 3, 20].map(|n| reserve(&json!(n))["EM_USOC"].clone()), ["0", "5", "20"]);
    }

    #[tokio::test]
    async fn only_who_has_the_token_changes_the_reserve() {
        use super::super::tests::{added, maker, since};
        let (at, asked) = maker(|h, q| match q {
            "GET /api/v2/status" => json!({"USOC": 50, "BackupBuffer": "20"}),
            _ if h["auth-token"] == "right" => json!({"EM_USOC": "30"}),
            _ => json!(401),
        })
        .await;
        let (http, link) = (Client::new(), |token: &str| super::super::lifx::tests::link(at.trim_start_matches("http://"), &[("token", token)]));
        let t = Sonnen.list(&http, &link("right")).await.unwrap().remove(0);
        assert_eq!((&t.state["reserve"], Sonnen.list(&http, &link("")).await.unwrap()[0].state.get("reserve")), (&json!(20.0), None));
        since(&asked);
        Sonnen.command(&http, &link("right"), &added(&t), "reserve", &json!(30)).await.unwrap();
        assert_eq!(since(&asked), [r#"PUT /api/v2/configurations {"EM_USOC":"30"}"#]);
        assert!(
            Sonnen
                .command(&http, &link("wrong"), &added(&t), "reserve", &json!(30))
                .await
                .unwrap_err()
                .to_string()
                .starts_with("The battery refused.")
        );
    }
}
