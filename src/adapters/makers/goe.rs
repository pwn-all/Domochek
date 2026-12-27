//! go-eCharger, local HTTP API v2: https://github.com/goecharger/go-eCharger-API-v2
use super::*;

pub struct Goe;

const ASKED: &str = "/api/status?filter=sse,typ,fna,car,frc,amp,ama,nrg,eto";

fn thing(v: &Value) -> Option<Thing> {
    let mut t = Thing::new(v["sse"].as_str()?, v["fna"].as_str().filter(|n| !n.is_empty()).unwrap_or("go-eCharger"), "ev_charger");
    t.model = v["typ"].as_str().map(String::from);
    let status = match v["car"].as_i64() {
        Some(1) => "idle",
        Some(2) => "charging",
        // Plugged in: waiting for the car, or full.
        Some(3 | 4) => "ready",
        _ => "error",
    };
    t.says(Capability::list("status", "enum", &["idle", "ready", "charging", "error"]), status);
    // 0 leaves it to the charger, 1 keeps it off, 2 makes it charge.
    t.says(Capability::bool("on").writable(), json!(v["frc"].as_i64().map(|f| f != 1)));
    let most = v["ama"].as_f64().unwrap_or(16.).clamp(6., 32.);
    let limit =
        Capability { name: Some("Current limit".into()), step: Some(1.), ..Capability::number("current_limit", "A").writable().range(6., most) };
    t.says(limit, v["amp"].clone());
    // U ×4, I ×3, P ×4, then the power of all phases.
    t.says(Capability::number("power", "W"), v["nrg"][11].clone());
    t.says(Capability::number("energy", "kWh"), json!(v["eto"].as_f64().map(|wh| wh / 1000.)));
    Some(t)
}

fn change(cap: &str, value: &Value) -> Result<(&'static str, i64)> {
    Ok(match cap {
        "on" => ("frc", if value == true { 2 } else { 1 }),
        "current_limit" => ("amp", value.as_f64().context(GONE)?.round() as i64),
        _ => bail!(GONE),
    })
}

#[async_trait]
impl Maker for Goe {
    fn about(&self) -> About {
        // The service name comes from evcc, not from the maker.
        About { id: "goe", name: "go-e", cloud: false, kind: "ev_charger", needs: vec![host()], mdns: Some("_go-e_go-eCharger._tcp.local.") }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let v = json(http.get(link.url("http", ASKED)?)).await?;
        Ok(vec![thing(&v).context("The answer makes no sense. Is this the right address?")?])
    }
    async fn command(&self, http: &Client, link: &Link, _: &Device, cap: &str, value: &Value) -> Result<()> {
        let (key, n) = change(cap, value)?;
        let said = json(http.get(link.url("http", &format!("/api/set?{key}={n}"))?)).await?;
        // Where it does not agree, there is a text instead of `true`.
        ensure!(said[key] == true, "The charger refused. Look into the go-e app.");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_charger_is_read_and_set() {
        let mut v = json!({"sse": "237512", "typ": "go-eCharger_V4", "fna": "", "car": 2, "frc": 0, "amp": 16, "ama": 32, "eto": 1234567,
            "nrg": [230, 231, 229, 1, 15.9, 16, 16, 3657, 3696, 3664, 0, 11017, 99, 99, 99, 0]});
        let t = thing(&v).unwrap();
        assert_eq!((t.key.as_str(), t.name.as_str()), ("237512", "go-eCharger"));
        assert_eq!(Value::Object(t.state), json!({"status": "charging", "on": true, "current_limit": 16, "power": 11017, "energy": 1234.567}));
        assert!(t.caps.iter().any(|c| c.id == "current_limit" && c.max == Some(32.)));
        (v["car"], v["frc"], v["nrg"]) = (Value::Null, json!(1), json!([]));
        let t = thing(&v).unwrap();
        assert_eq!((&t.state["status"], &t.state["on"], t.state.get("power")), (&json!("error"), &json!(false), None));
        assert!(thing(&json!({})).is_none());
        assert_eq!(change("on", &json!(true)).unwrap(), ("frc", 2));
        assert_eq!(change("current_limit", &json!(10.0)).unwrap(), ("amp", 10));
    }

    #[tokio::test]
    async fn a_charger_that_answers_and_one_that_does_not_agree() {
        use super::super::tests::{added, maker, since};
        let (at, asked) = maker(|_, q| match q {
            "GET /api/set?frc=2" => json!({"frc": true}),
            q if q.starts_with("GET /api/set") => json!({"amp": "value out of range"}),
            _ => json!({"sse": "1", "car": 1}),
        })
        .await;
        let (http, link) = (Client::new(), super::super::lifx::tests::link(at.trim_start_matches("http://"), &[]));
        let t = Goe.list(&http, &link).await.unwrap().remove(0);
        assert_eq!((&t.state["status"], &thing(&json!({"sse": "1", "car": 4})).unwrap().state["status"]), (&json!("idle"), &json!("ready")));
        since(&asked);
        Goe.command(&http, &link, &added(&t), "on", &json!(true)).await.unwrap();
        assert_eq!(
            Goe.command(&http, &link, &added(&t), "current_limit", &json!(99)).await.unwrap_err().to_string(),
            "The charger refused. Look into the go-e app."
        );
        assert!(Goe.command(&http, &link, &added(&t), "dance", &json!(1)).await.is_err());
        assert_eq!(since(&asked), ["GET /api/set?frc=2", "GET /api/set?amp=99"]);
    }
}
