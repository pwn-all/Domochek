//! Philips Hue bridge, CLIP API v2: https://developers.meethue.com/develop/hue-api-v2/
use super::*;
use crate::adapters::mqtt::entities::{color, color_command, dimmed, rgb};

pub struct Hue;

fn ask_bridge(http: &Client, link: &Link, method: reqwest::Method, path: &str) -> Result<RequestBuilder> {
    Ok(http.request(method, link.url("https", path)?).header("hue-application-key", link.get("username")))
}

/// What one light tells and can do.
fn shines(t: &mut Thing, r: &Value) {
    t.config.insert("light".into(), r["id"].clone());
    t.says(Capability::bool("on").writable(), r["on"]["on"].clone());
    let brightness = r["dimming"]["brightness"].as_f64().map(dimmed);
    t.says(Capability::number("brightness", "%").writable().range(1., 100.), json!(brightness));
    let warmth = &r["color_temperature"];
    if warmth.is_object() {
        let k = |v: &Value| v.as_f64().filter(|m| *m > 0.).map(|m| (1e6 / m).round());
        let limits = &warmth["mirek_schema"];
        let (low, high) = (k(&limits["mirek_maximum"]).unwrap_or(2000.), k(&limits["mirek_minimum"]).unwrap_or(6500.));
        let cap = Capability::number("color_temp", "K").writable().range(low, high);
        t.can(cap.clone());
        t.says(cap, json!(k(&warmth["mirek"])));
    }
    let cap = Capability { kind: "text".into(), ..Capability::number("color", "").writable() };
    t.says(cap, color("xy", &r["color"]["xy"]).unwrap_or(Value::Null));
}

/// All devices out of the bridge's one list of resources.
fn things(all: &Value) -> Vec<Thing> {
    let list = all["data"].as_array().map(Vec::as_slice).unwrap_or_default();
    let by_id: HashMap<&str, &Value> = list.iter().filter_map(|r| Some((r["id"].as_str()?, r))).collect();
    let mut out = vec![];
    for device in list.iter().filter(|r| r["type"] == "device") {
        let Some(id) = device["id"].as_str() else { continue };
        let mut t = Thing::new(format!("hue:{id}"), device["metadata"]["name"].as_str().unwrap_or("Philips Hue"), "other");
        t.model = device["product_data"]["product_name"].as_str().map(String::from);
        let mut more: Vec<Thing> = vec![];
        // Of several lights always the same one is the lamp itself, in whatever order the bridge names them.
        let lights = device["services"].as_array().into_iter().flatten().filter_map(|s| s["rid"].as_str());
        let first = lights.filter(|rid| by_id.get(rid).is_some_and(|r| r["type"] == "light")).min();
        for service in device["services"].as_array().into_iter().flatten() {
            let Some(r) = service["rid"].as_str().and_then(|rid| by_id.get(rid)) else { continue };
            let mut kind = |k: &str| {
                if t.kind == "other" {
                    t.kind = k.into()
                }
            };
            match r["type"].as_str().unwrap_or_default() {
                "light" => {
                    let plug = device["metadata"]["archetype"] == "plug";
                    kind(if plug { "plug" } else { "light" });
                    if first.is_some_and(|first| r["id"] != first) {
                        // A lamp of two lights, such as front and back: each is switched for itself.
                        let own = r["metadata"]["name"].as_str().filter(|own| *own != t.name);
                        let name = own.map_or_else(|| format!("{} {}", t.name, more.len() + 2), String::from);
                        let mut one = Thing::new(format!("hue:{id}:{}", r["id"].as_str().unwrap_or_default()), name, &t.kind);
                        shines(&mut one, r);
                        more.push(one);
                    } else {
                        shines(&mut t, r);
                    }
                }
                "motion" | "camera_motion" => {
                    kind("motion");
                    t.says(Capability::bool("motion"), r["motion"]["motion_report"]["motion"].clone());
                }
                "temperature" => {
                    kind("climate_sensor");
                    t.says(Capability::number("temperature", "°C"), r["temperature"]["temperature_report"]["temperature"].clone());
                }
                "light_level" => {
                    // 10000 · log₁₀(lux) + 1
                    let lux = r["light"]["light_level_report"]["light_level"].as_f64().map(|v| 10f64.powf((v - 1.) / 10000.).round());
                    t.says(Capability::number("illuminance", "lx"), json!(lux));
                }
                "contact" => {
                    kind("contact");
                    t.knows(Capability::bool("contact"), json!(r["contact_report"]["state"].as_str().map(|s| s == "no_contact")));
                }
                "device_power" => t.says(Capability::number("battery", "%"), r["power_state"]["battery_level"].clone()),
                "zigbee_connectivity" => t.online = r["status"] != "connectivity_issue" && r["status"] != "disconnected",
                _ => {}
            }
        }
        // A presence sensor is found by its movement, not by its thermometer.
        if t.state.contains_key("motion") {
            t.kind = "motion".into();
        }
        let (model, online) = (t.model.clone(), t.online);
        if t.caps.iter().any(|c| c.id != "battery") {
            out.push(t);
        }
        out.extend(more.into_iter().map(|one| Thing { model: model.clone(), online, ..one }));
    }
    out
}

fn change(cap: &str, value: &Value) -> Result<Value> {
    Ok(match cap {
        "on" => json!({"on": {"on": value}}),
        "brightness" => json!({"on": {"on": true}, "dimming": {"brightness": value}}),
        "color_temp" => json!({"color_temperature": {"mirek": (1e6 / value.as_f64().unwrap_or(2700.).max(1.)).round().clamp(50., 1000.) as u32}}),
        "color" => json!({"color": {"xy": color_command("xy", rgb(value).context("Use a color such as #ff8000.")?)}}),
        _ => bail!(GONE),
    })
}

#[async_trait]
impl Maker for Hue {
    fn about(&self) -> About {
        About { id: "hue", name: "Philips Hue", cloud: false, kind: "light", needs: vec![host()], mdns: Some("_hue._tcp.local.") }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        let said = json(http.post(link.url("https", "/api")?).json(&json!({"devicetype": "domochek#hub", "generateclientkey": true}))).await?;
        let key = &said[0]["success"]["username"];
        ensure!(said[0]["error"]["type"] != 101, "Press the round button on the bridge, then connect within 30 seconds.");
        ensure!(key.is_string(), "The bridge refused. Try again.");
        Ok(Step::Done(Map::from_iter([("username".into(), key.clone())])))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        Ok(things(&json(ask_bridge(http, link, reqwest::Method::GET, "/clip/v2/resource")?).await?))
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let path = format!("/clip/v2/resource/light/{}", d.config["light"].as_str().filter(|id| plain(id)).context(GONE)?);
        json(ask_bridge(http, link, reqwest::Method::PUT, &path)?.json(&change(cap, value)?)).await.map(drop)
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(60)
    }
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let request = ask_bridge(http, link, reqwest::Method::GET, "/eventstream/clip/v2")?;
        stream(request, Duration::from_secs(3600), &tx, |said| if said.data.is_empty() { vec![] } else { vec![Change::Look] }).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lamps_and_sensors_out_of_one_list() {
        let all = json!({"errors": [], "data": [
            {"id": "d1", "type": "device", "metadata": {"name": "Hallway", "archetype": "sultan_bulb"}, "product_data": {"product_name": "Hue color lamp"},
             "services": [{"rid": "l1", "rtype": "light"}, {"rid": "z1", "rtype": "zigbee_connectivity"}]},
            {"id": "l1", "type": "light", "on": {"on": true}, "dimming": {"brightness": 49.8},
             "color_temperature": {"mirek": null, "mirek_valid": false, "mirek_schema": {"mirek_minimum": 153, "mirek_maximum": 500}},
             "color": {"xy": {"x": 0.7006, "y": 0.2993}}},
            {"id": "z1", "type": "zigbee_connectivity", "status": "connected"},
            {"id": "d2", "type": "device", "metadata": {"name": "Porch", "archetype": "unknown_archetype"}, "product_data": {"product_name": "Hue outdoor motion sensor"},
             "services": [{"rid": "t2", "rtype": "temperature"}, {"rid": "m2", "rtype": "motion"}, {"rid": "p2", "rtype": "device_power"}, {"rid": "i2", "rtype": "light_level"}]},
            {"id": "t2", "type": "temperature", "temperature": {"temperature_report": {"temperature": 4.12}}},
            {"id": "m2", "type": "motion", "motion": {"motion_report": {"motion": false}}},
            {"id": "p2", "type": "device_power", "power_state": {"battery_level": 74}},
            {"id": "i2", "type": "light_level", "light": {"light_level_report": {"light_level": 20001}}},
            {"id": "d3", "type": "device", "metadata": {"name": "Bridge"}, "services": [{"rid": "b3", "rtype": "bridge"}]},
        ]});
        let list = things(&all);
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].kind.as_str(), &list[0].state["on"], &list[0].state["brightness"]), ("light", &json!(true), &json!(50.0)));
        assert!(
            list[0].state["color"].as_str().unwrap().starts_with("#ff") && list[0].caps.iter().any(|c| c.id == "color_temp" && c.max == Some(6536.))
        );
        assert_eq!(list[1].kind, "motion");
        assert_eq!(Value::Object(list[1].state.clone()), json!({"temperature": 4.12, "motion": false, "battery": 74, "illuminance": 100.0}));
        // A lamp of two lights is two lights, and the same one is always the first.
        let two = things(&json!({"data": [
            {"id": "d1", "type": "device", "metadata": {"name": "Twilight"}, "product_data": {"product_name": "Hue"}, "services": [{"rid": "g"}, {"rid": "f"}, {"rid": "z"}]},
            {"id": "f", "type": "light", "metadata": {"name": "Twilight"}, "on": {"on": true}}, {"id": "g", "type": "light", "metadata": {"name": "Twilight"}, "on": {"on": false}},
            {"id": "z", "type": "zigbee_connectivity", "status": "connectivity_issue"}]}));
        let short: Vec<_> = two.iter().map(|t| (t.key.as_str(), t.name.as_str(), t.online, &t.config["light"], &t.state["on"])).collect();
        assert_eq!(short, [("hue:d1", "Twilight", false, &json!("f"), &json!(true)), ("hue:d1:g", "Twilight 2", false, &json!("g"), &json!(false))]);
        assert_eq!(change("color_temp", &json!(2700)).unwrap(), json!({"color_temperature": {"mirek": 370}}));
    }

    #[tokio::test]
    async fn from_the_round_button_to_the_news() {
        use crate::adapters::makers::tests::{added, boxed, since, state};
        let all = json!({"data": [
            {"id": "d1", "type": "device", "metadata": {"name": "Plug", "archetype": "plug"}, "services": [{"rid": "l1"}, {"rid": "z1"}, {"rid": "gone"}]},
            {"id": "l1", "type": "light", "on": {"on": true}, "color_temperature": {"mirek": 370}}, {"id": "z1", "type": "zigbee_connectivity", "status": "connectivity_issue"},
            {"id": "d2", "type": "device", "metadata": {"name": "Door"}, "services": [{"rid": "c1"}]}, {"id": "c1", "type": "contact", "contact_report": {"state": "no_contact"}}, {"type": "device"}]});
        let (host, asked) = boxed(move |h, q| match q {
            r#"POST /api {"devicetype":"domochek#hub","generateclientkey":true}"# => json!([{"success": {"username": "k"}}]),
            _ if h.get("hue-application-key").is_none_or(|k| k != "k") => json!(403),
            "GET /clip/v2/resource" => all.clone(),
            "GET /eventstream/clip/v2" => json!(": hi\n\nid: 1:0\ndata: [{\"type\":\"update\"}]\n\n"),
            _ => json!({"data": []}),
        })
        .await;
        let (http, mut link) = (at_home().unwrap(), super::super::lifx::tests::link(host, &[]));
        assert_eq!(Hue.list(&http, &link).await.unwrap_err().to_string(), SIGN_IN);
        let Step::Done(keys) = Hue.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys.extend(keys);
        let found = Hue.list(&http, &link).await.unwrap();
        let short: Vec<_> = found.iter().map(|t| (t.name.as_str(), t.kind.as_str(), t.online, state(t))).collect();
        assert_eq!(short, [("Plug", "plug", false, json!({"on": true, "color_temp": 2703.0})), ("Door", "contact", true, json!({"contact": true}))]);
        since(&asked);
        for (cap, v, sent) in [
            ("on", json!(false), r#"{"on":{"on":false}}"#),
            ("brightness", json!(40), r#"{"dimming":{"brightness":40},"on":{"on":true}}"#),
            ("color", json!("#ff0000"), r#"{"color":{"xy":{"x":0.7006062331309042,"y":0.2993009868421053}}}"#),
        ] {
            Hue.command(&http, &link, &added(&found[0]), cap, &v).await.unwrap();
            assert_eq!(since(&asked), [format!("PUT /clip/v2/resource/light/l1 {sent}")]);
        }
        assert!(
            Hue.command(&http, &link, &added(&found[0]), "dance", &json!(1)).await.is_err()
                && Hue.command(&http, &link, &added(&found[1]), "on", &json!(true)).await.is_err()
        );
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        Hue.listen(&http, &link, tx).await.unwrap();
        assert!(matches!(rx.recv().await, Some(Change::Look)) && rx.recv().await.is_none());
        for (answer, says) in [(json!([{"error": {"type": 101}}]), "Press the round button"), (json!({}), "The bridge refused.")] {
            let (host, _) = boxed(move |_, _| answer.clone()).await;
            assert!(Hue.connect(&http, &super::super::lifx::tests::link(host, &[])).await.err().unwrap().to_string().starts_with(says));
        }
    }
}
