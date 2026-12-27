//! Nanoleaf panels and lamps, OpenAPI: https://nanoleaf.atlassian.net/wiki/spaces/nlapid/pages/2789310530
//! The token is a part of every address, so addresses never go into an error or the log.
use super::*;
use crate::adapters::mqtt::entities::{color, color_command, rgb};

pub struct Nanoleaf;

fn url(link: &Link, path: &str) -> Result<String> {
    Ok(format!("http://{}/api/v1/{}/{path}", link.at(16021)?, link.get("token")))
}

fn lamp(v: &Value) -> Option<Thing> {
    let (s, n) = (&v["state"], Capability::number);
    let mut t = Thing::new(v["serialNo"].as_str()?, v["name"].as_str().unwrap_or("Nanoleaf"), "light");
    t.model = v["model"].as_str().map(|m| format!("Nanoleaf {m}"));
    t.says(Capability::bool("on").writable(), s["on"]["value"].clone());
    t.says(n("brightness", "%").writable().range(1., 100.), s["brightness"]["value"].clone());
    if let (Some(low), Some(high)) = (s["ct"]["min"].as_f64(), s["ct"]["max"].as_f64()) {
        t.can(n("color_temp", "K").writable().range(low, high));
        // It goes on telling the last one while it shows a colour or an effect.
        let white = s["colorMode"] != "hs" && s["colorMode"] != "effect";
        t.state.insert("color_temp".into(), if white { s["ct"]["value"].clone() } else { Value::Null });
    }
    if s["hue"].is_object() {
        t.can(Capability { kind: "text".into(), ..n("color", "").writable() });
        let hs = (s["colorMode"] == "hs").then(|| color("hs", &json!([s["hue"]["value"], s["sat"]["value"]])));
        t.state.insert("color".into(), json!(hs));
    }
    let effects: Vec<&str> = v["effects"]["effectsList"].as_array().into_iter().flatten().filter_map(Value::as_str).take(256).collect();
    if !effects.is_empty() {
        t.can(Capability::list("effect", "enum", &effects).writable());
        let now = v["effects"]["select"].as_str().filter(|e| s["colorMode"] == "effect" && effects.contains(e));
        t.state.insert("effect".into(), json!(now));
    }
    Some(t)
}

/// What to put where, in this order.
fn requests(on: bool, cap: &str, value: &Value) -> Result<Vec<(&'static str, Value)>> {
    let round = |v: &Value| v.as_f64().unwrap_or_default().round() as i64;
    let set = |what: &str, v: Value| ("state", json!({what: {"value": v}}));
    Ok(match cap {
        "on" => vec![set("on", value.clone())],
        "brightness" if on => vec![set("brightness", json!(round(value)))],
        "brightness" => vec![set("on", json!(true)), set("brightness", json!(round(value)))],
        "color_temp" => vec![set("ct", json!(round(value)))],
        "color" => {
            let hs = color_command("hs", rgb(value).context("Use a color such as #ff8000.")?);
            vec![set("hue", json!(round(&hs["h"]))), set("sat", json!(round(&hs["s"])))]
        }
        "effect" => vec![("effects", json!({"select": value}))],
        _ => bail!(GONE),
    })
}

#[async_trait]
impl Maker for Nanoleaf {
    fn about(&self) -> About {
        About { id: "nanoleaf", name: "Nanoleaf", cloud: false, kind: "light", needs: vec![host()], mdns: Some("_nanoleafapi._tcp.local.") }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        let said = json(http.post(format!("http://{}/api/v1/new", link.at(16021)?))).await.map_err(|e| match e.to_string().as_str() {
            SIGN_IN => anyhow::anyhow!("Hold the on/off button for 5 to 7 seconds until the light flashes, then connect within 30 seconds."),
            _ => e,
        })?;
        let token = said["auth_token"].as_str().unwrap_or_default();
        ensure!(!token.is_empty() && token.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)), "The lamp refused. Try again.");
        Ok(Step::Done(Map::from_iter([("token".into(), json!(token))])))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        Ok(lamp(&json(http.get(url(link, "")?)).await?).into_iter().collect())
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        for (path, body) in requests(d.state.get("on") == Some(&json!(true)), cap, value)? {
            bytes(http.put(url(link, path)?).json(&body)).await?;
        }
        Ok(())
    }
    /// Only the panels tell their changes, the single lamps have to be asked.
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(15)
    }
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let request = http.get(url(link, "events?id=1,3")?);
        stream(request, Duration::from_secs(3600), &tx, |said| if said.data.is_empty() { vec![] } else { vec![Change::Look] }).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panels_with_an_effect_and_in_one_colour() {
        let mut all = json!({"name": "Canvas", "serialNo": "S19124C1234", "model": "NL29", "effects": {"select": "Snowfall", "effectsList": ["Snowfall", "Forest"]},
            "state": {"brightness": {"value": 100, "max": 100, "min": 0}, "colorMode": "effect", "ct": {"value": 3000, "max": 6500, "min": 1200},
                      "hue": {"value": 0, "max": 360, "min": 0}, "on": {"value": true}, "sat": {"value": 0, "max": 100, "min": 0}}});
        let t = lamp(&all).unwrap();
        assert_eq!(Value::Object(t.state), json!({"on": true, "brightness": 100, "color_temp": null, "color": null, "effect": "Snowfall"}));
        assert!(t.caps.iter().any(|c| c.id == "color_temp" && (c.min, c.max) == (Some(1200.), Some(6500.))));
        all["state"]["colorMode"] = json!("hs");
        all["state"]["sat"]["value"] = json!(100);
        let t = lamp(&all).unwrap();
        assert_eq!((&t.state["color"], &t.state["effect"], &t.state["color_temp"]), (&json!("#ff0000"), &Value::Null, &Value::Null));
        all["state"]["colorMode"] = json!("ct");
        let t = lamp(&all).unwrap();
        assert_eq!((&t.state["color"], &t.state["color_temp"]), (&Value::Null, &json!(3000)));
        assert!(lamp(&json!({"state": []})).is_none());
    }

    #[test]
    fn commands_as_documented() {
        let of = |on, cap, v| requests(on, cap, &v).unwrap();
        assert_eq!(of(true, "on", json!(true)), [("state", json!({"on": {"value": true}}))]);
        assert_eq!(
            of(false, "brightness", json!(40.0)),
            [("state", json!({"on": {"value": true}})), ("state", json!({"brightness": {"value": 40}}))]
        );
        assert_eq!(of(true, "color", json!("#00ff00")), [("state", json!({"hue": {"value": 120}})), ("state", json!({"sat": {"value": 100}}))]);
        assert_eq!(of(true, "effect", json!("Snowfall")), [("effects", json!({"select": "Snowfall"}))]);
    }

    #[tokio::test]
    async fn from_the_button_to_a_warm_light() {
        use crate::adapters::makers::tests::{added, maker, since};
        let lamp = json!({"name": "Bulb", "serialNo": "S1", "state": {"on": {"value": false}, "ct": {"value": 3000, "min": 1200, "max": 6500}}});
        let (at, asked) = maker(move |_, q| match q {
            "POST /api/v1/new" => json!({"auth_token": "t0ken"}),
            "GET /api/v1/t0ken/" => lamp.clone(),
            "GET /api/v1/t0ken/events?id=1,3" => json!("id: 1\ndata: {\"events\":[]}\n\nid: 3\n\n"),
            q if q.starts_with("PUT /api/v1/t0ken/") => json!(204),
            _ => json!(401),
        })
        .await;
        let (http, mut link) = (Client::new(), super::super::lifx::tests::link(at.trim_start_matches("http://"), &[]));
        let Step::Done(keys) = Nanoleaf.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys.extend(keys);
        let d = added(&Nanoleaf.list(&http, &link).await.unwrap()[0]);
        since(&asked);
        Nanoleaf.command(&http, &link, &d, "color_temp", &json!(2700.4)).await.unwrap();
        Nanoleaf.command(&http, &link, &d, "brightness", &json!(30)).await.unwrap();
        assert_eq!(
            since(&asked),
            [r#"{"ct":{"value":2700}}"#, r#"{"on":{"value":true}}"#, r#"{"brightness":{"value":30}}"#]
                .map(|b| format!("PUT /api/v1/t0ken/state {b}"))
        );
        assert!(Nanoleaf.command(&http, &link, &d, "dance", &json!(1)).await.is_err());
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        Nanoleaf.listen(&http, &link, tx).await.unwrap();
        assert!(matches!(rx.recv().await, Some(Change::Look)) && rx.recv().await.is_none());
        for (answer, says) in [
            (json!(401), "Hold the on/off button"),
            (json!(500), "The answer was an error: 500"),
            (json!({"auth_token": "../x"}), "The lamp refused."),
            (json!([]), "The lamp refused."),
        ] {
            let (at, _) = maker(move |_, _| answer.clone()).await;
            let link = super::super::lifx::tests::link(at.trim_start_matches("http://"), &[]);
            assert!(Nanoleaf.connect(&http, &link).await.err().unwrap().to_string().starts_with(says));
        }
    }
}
