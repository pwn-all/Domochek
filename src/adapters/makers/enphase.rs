//! Enphase IQ Gateway, firmware 7 or later: the "local APIs" tech brief of January 2023. Read only.
use super::*;

pub struct Enphase;

/// The live data names no serial number, so the link's own id marks the parts. The hub counts the energy from the power.
/// `battery`: there is one, also when it is empty.
fn things(id: &str, live: &Value, battery: bool) -> Vec<Thing> {
    let m = &live["meters"];
    let part = |what: &str, kind: &str, sign: f64| {
        let mut t = Thing::new(format!("{id}:{kind}"), format!("Enphase {kind}"), kind);
        t.says(Capability::number("power", "W"), json!(m[what]["agg_p_mw"].as_f64().map(|mw| 0. + sign * mw / 1000.)));
        t
    };
    let mut out = vec![part("pv", "solar", 1.), part("grid", "meter", 1.)];
    if battery || ["enc_agg_energy", "acb_agg_energy", "soc"].iter().any(|k| m[*k].as_f64().is_some_and(|n| n > 0.)) {
        // Theirs is − for charging.
        let mut battery = part("storage", "battery", -1.);
        battery.says(Capability::number("soc", "%"), m["soc"].clone());
        out.push(battery);
    }
    out.retain(|t| !t.state.is_empty());
    out
}

#[async_trait]
impl Maker for Enphase {
    fn about(&self) -> About {
        let needs = vec![host(), secret("token", "Access token")];
        // The service name comes from other clients, not from the brief.
        About { id: "enphase", name: "Enphase", cloud: false, kind: "solar", needs, mdns: Some("_enphase-envoy._tcp.local.") }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        self.read(http, link, &[]).await
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let status = link.url("https", "/ivp/livedata/status")?;
        let read = async || json(http.get(&status).bearer_auth(link.get("token")).header("accept", "application/json")).await;
        let mut live = read().await?;
        // It measures on only while somebody looks, and stops by itself: their app switches this on as well.
        if live["connection"]["sc_stream"] == "disabled" {
            let watch = http.post(link.url("https", "/ivp/livedata/stream")?).bearer_auth(link.get("token")).json(&json!({"enable": 1}));
            if let Err(e) = json(watch).await {
                tracing::debug!("enphase: {e:#}");
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
            live = read().await?;
        }
        // Numbers that stand still would be counted as energy for ever.
        let age = live["meters"]["last_update"].as_i64().map(|t| (now_ms() / 1000).saturating_sub(t));
        ensure!(age.is_some_and(|sec| sec < 900), "The gateway has no fresh live data. Try again in a few minutes.");
        Ok(things(&link.id, &live, devices.iter().any(|d| d.key == format!("{}:battery", link.id))))
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!(GONE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn milliwatts_become_watts_with_the_signs_of_the_hub() {
        let mut live = json!({"connection": {"sc_stream": "enabled"}, "meters": {"last_update": 1654221647, "soc": 100, "enc_agg_soc": 100, "enc_agg_energy": 24800,
            "acb_agg_energy": 0, "pv": {"agg_p_mw": 329549}, "storage": {"agg_p_mw": -220800}, "grid": {"agg_p_mw": 0}, "load": {"agg_p_mw": 108749}}});
        let of = |live: &Value| things("x", live, false).iter().map(|t| (t.kind.clone(), Value::Object(t.state.clone()))).collect::<Vec<_>>();
        assert_eq!(
            of(&live),
            [
                ("solar".into(), json!({"power": 329.549})),
                ("meter".into(), json!({"power": 0.0})),
                ("battery".into(), json!({"power": 220.8, "soc": 100})),
            ]
        );
        live["meters"] = json!({"soc": 0, "enc_agg_energy": 0, "pv": {"agg_p_mw": 329549}, "storage": {"agg_p_mw": 0}});
        assert_eq!(of(&live).len(), 1);
        assert_eq!(
            Value::Object(things("x", &live, true)[1].state.clone()),
            json!({"power": 0.0, "soc": 0}),
            "an empty one that was added is still there"
        );
    }

    #[tokio::test]
    async fn numbers_that_stand_still_are_not_believed() {
        use super::super::tests::{added, boxed};
        let watched = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (at, _) = boxed(move |h, q| match h["authorization"].to_str().unwrap() {
            "Bearer asleep" if q.starts_with("POST /ivp/livedata/stream") => {
                watched.store(q.ends_with(r#"{"enable":1}"#), std::sync::atomic::Ordering::Relaxed);
                json!({"sc_stream": "enabled"})
            }
            "Bearer asleep" => {
                let on = watched.load(std::sync::atomic::Ordering::Relaxed);
                let (says, t) = if on { ("enabled", now_ms() / 1000) } else { ("disabled", 1000) };
                json!({"connection": {"sc_stream": says}, "meters": {"last_update": t, "pv": {"agg_p_mw": 7000}}})
            }
            "Bearer t" => json!({"meters": {"last_update": now_ms() / 1000, "pv": {"agg_p_mw": 5000}}}),
            "Bearer old" => json!({"meters": {"last_update": now_ms() / 1000 - 1000, "pv": {"agg_p_mw": 5000}}}),
            _ => json!(401),
        })
        .await;
        let (http, link) = (at_home().unwrap(), |token: &str| super::super::lifx::tests::link(&at, &[("token", token)]));
        let t = Enphase.list(&http, &link("t")).await.unwrap().remove(0);
        assert_eq!(t.state["power"], 5.0);
        assert_eq!(Enphase.list(&http, &link("asleep")).await.unwrap()[0].state["power"], 7.0, "it is woken first");
        assert!(Enphase.list(&http, &link("old")).await.unwrap_err().to_string().starts_with("The gateway has no fresh live data."));
        assert_eq!(Enphase.list(&http, &link("x")).await.unwrap_err().to_string(), SIGN_IN);
        assert!(Enphase.command(&http, &link("t"), &added(&t), "power", &json!(1)).await.is_err());
    }
}
