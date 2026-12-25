//! Philips Hue bridge, CLIP API v2: https://developers.meethue.com/develop/hue-api-v2/
use super::*;
use crate::adapters::mqtt::entities::{color, color_command, rgb};

pub struct Hue;

fn ask_bridge(http: &Client, link: &Link, method: reqwest::Method, path: &str) -> Result<RequestBuilder> {
    Ok(http.request(method, link.url("https", path)?).header("hue-application-key", link.get("username")))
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
                    t.config.insert("light".into(), r["id"].clone());
                    t.says(Capability::bool("on").writable(), r["on"]["on"].clone());
                    let brightness = r["dimming"]["brightness"].as_f64().map(f64::round);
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
                    t.says(Capability::bool("contact"), json!(r["contact_report"]["state"].as_str().map(|s| s == "no_contact")));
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
        if t.caps.iter().any(|c| c.id != "battery") {
            out.push(t);
        }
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
        let path = format!("/clip/v2/resource/light/{}", d.config["light"].as_str().context(GONE)?);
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
        assert_eq!(change("color_temp", &json!(2700)).unwrap(), json!({"color_temperature": {"mirek": 370}}));
    }
}
