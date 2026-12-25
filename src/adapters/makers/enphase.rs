//! Enphase IQ Gateway, firmware 7 or later: the "local APIs" tech brief of January 2023. Read only.
use super::*;

pub struct Enphase;

/// The live data names no serial number, so the link's own id marks the parts. The hub counts the energy from the power.
fn things(id: &str, live: &Value) -> Vec<Thing> {
    let m = &live["meters"];
    let part = |what: &str, kind: &str, sign: f64| {
        let mut t = Thing::new(format!("{id}:{kind}"), format!("Enphase {kind}"), kind);
        t.says(Capability::number("power", "W"), json!(m[what]["agg_p_mw"].as_f64().map(|mw| 0. + sign * mw / 1000.)));
        t
    };
    let mut out = vec![part("pv", "solar", 1.), part("grid", "meter", 1.)];
    if ["enc_agg_energy", "acb_agg_energy", "soc"].iter().any(|k| m[*k].as_f64().is_some_and(|n| n > 0.)) {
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
        let live =
            json(http.get(link.url("https", "/ivp/livedata/status")?).bearer_auth(link.get("token")).header("accept", "application/json")).await?;
        // Numbers that stand still would be counted as energy for ever.
        let age = live["meters"]["last_update"].as_i64().map(|t| now_ms() / 1000 - t);
        ensure!(age.is_some_and(|sec| sec < 900), "The gateway has no fresh live data. Try again in a few minutes.");
        Ok(things(&link.id, &live))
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
        let of = |live: &Value| things("x", live).iter().map(|t| (t.kind.clone(), Value::Object(t.state.clone()))).collect::<Vec<_>>();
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
    }
}
