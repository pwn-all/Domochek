//! Bang & Olufsen products of the Mozart platform in the home network: https://github.com/bang-olufsen/mozart-open-api
//! (MIT, mozart-api 6.5.0.26). Where the notifications come from is in the maker's own client in the same repository.
use super::*;
use reqwest::Method;

pub struct Beo {
    /// Where it sends its notifications.
    news: u16,
}
impl Default for Beo {
    fn default() -> Self {
        Self { news: 9339 }
    }
}

async fn call(http: &Client, link: &Link, method: Method, path: &str, body: Value) -> Result<Value> {
    let request = http.request(method, link.url("http", &format!("/api/v1/{path}"))?);
    json(if body.is_null() { request } else { request.json(&body) }).await
}

fn thing(link: &Link, s: &Value, sources: &Value, battery: &Value) -> Thing {
    let name = Some(link.get("name")).filter(|n| !n.is_empty()).unwrap_or("Bang & Olufsen");
    let mut t = Thing::new(link.get("jid"), name, "media");
    let on = s["powerState"]["value"].as_str().map(|p| p == "on");
    let status = match s["playback"]["state"]["value"].as_str() {
        _ if on == Some(false) => "off",
        Some("started" | "buffering") => "playing",
        Some("paused") => "paused",
        _ => "idle",
    };
    t.says(Capability::bool("on").writable(), json!(on));
    t.says(Capability::list("status", "enum", &["off", "idle", "playing", "paused"]), status);
    let volume = &s["volume"];
    // Its owner may have set how loud it may get.
    let most = volume["maximum"]["level"].as_f64().filter(|m| (1. ..=100.).contains(m)).unwrap_or(100.);
    t.says(Capability::number("volume", "%").writable().range(0., most), json!(volume["level"]["level"].as_f64()));
    t.says(Capability::bool("mute").writable(), json!(volume["muted"]["muted"].as_bool()));
    let track = &s["playback"]["metadata"];
    let what = [&track["title"], &track["organization"]].into_iter().filter_map(Value::as_str).find(|v| !v.is_empty());
    let title = if status == "off" { String::new() } else { playing(track["artistName"].as_str(), what) };
    t.says(Capability { kind: "text".into(), ..Capability::number("title", "") }, title);

    let mut names = Map::new();
    for source in sources["items"].as_array().into_iter().flatten().filter(|s| s["isEnabled"] == true && s["isPlayable"] == true).take(50) {
        // The id becomes a part of an address.
        let Some(id) = source["id"].as_str().filter(|id| plain(id)) else { continue };
        let name = source["name"].as_str().filter(|n| !n.is_empty() && !names.contains_key(*n)).unwrap_or(id);
        names.insert(name.into(), json!(id));
    }
    if !names.is_empty() {
        let options: Vec<&str> = names.keys().map(String::as_str).collect();
        let source = names.iter().find(|(_, id)| **id == s["source"]["id"]).map_or("", |(name, _)| name);
        t.says(Capability::list("source", "enum", &options).writable(), source);
        t.config.insert("sources".into(), Value::Object(names));
    }
    t.can(Capability::list("action", "action", &["play", "pause", "stop", "next", "previous"]).writable());
    if battery["state"] != "BatteryNotPresent" {
        t.says(Capability::number("battery", "%"), json!(battery["batteryLevel"].as_f64()));
    }
    t
}

fn order(config: &Value, cap: &str, value: &Value) -> Result<(Method, String, Value)> {
    let play = |command: &str| (Method::POST, format!("playback/command/{command}"), Value::Null);
    Ok(match (cap, value.as_str()) {
        ("on", _) if value == true => bail!("This speaker can only be switched off from here. To wake it up, choose a source."),
        ("on", _) => (Method::PUT, "state/standby".into(), Value::Null),
        ("volume", _) => (Method::PUT, "sound/volume/level".into(), json!({"level": steps(value, &json!([0, 100]))})),
        ("mute", _) => (Method::PUT, "sound/volume/mute".into(), json!({"muted": value})),
        ("source", Some(name)) => {
            let id = config["sources"][name].as_str().context("This input is gone. Choose another one.")?;
            (Method::POST, format!("playback/sources/active/{id}"), Value::Null)
        }
        ("action", Some("next")) => play("skip"),
        ("action", Some("previous")) => play("prev"),
        ("action", Some(command @ ("play" | "pause" | "stop"))) => play(command),
        _ => bail!(GONE),
    })
}

#[async_trait]
impl Maker for Beo {
    fn about(&self) -> About {
        About { id: "beo", name: "Bang & Olufsen", cloud: false, kind: "media", needs: vec![host()], mdns: Some("_bangolufsen._tcp.local.") }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        let me = call(http, link, Method::GET, "beolink/self", Value::Null).await?;
        let jid = me["jid"].as_str().filter(|j| !j.is_empty()).context("The answer makes no sense. Is this the right address?")?;
        Ok(Step::Done(Map::from_iter([("jid".into(), json!(jid)), ("name".into(), json!(me["friendlyName"].as_str()))])))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let get = |path| call(http, link, Method::GET, path, Value::Null);
        let state = get("state").await?;
        let (sources, battery) = (lacking(get("playback/sources").await)?, lacking(get("battery").await)?);
        Ok(vec![thing(link, &state, &sources, &battery)])
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let (method, path, body) = order(&d.config, cap, value)?;
        call(http, link, method, &path, body).await.map(drop)
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(60)
    }
    async fn listen(&self, _: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let mut ws = home_socket(&format!("ws://{}:{}/", link.ip().await?, self.news)).await?;
        loop {
            let said: Value = serde_json::from_str(&message(&mut ws).await?).unwrap_or_default();
            // The progress of a track comes every second and changes nothing we show.
            if said["eventType"].as_str().is_some_and(|e| e != "WebSocketEventPlaybackProgress") {
                tx.send(Change::Look).await?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_speaker_says_what_it_plays() {
        let link =
            Link { keys: Map::from_iter([("jid".into(), json!("1.2.3@products.example")), ("name".into(), json!("Study"))]), ..Default::default() };
        let mut state = json!({
            "playback": {"metadata": {"title": "Blue", "artistName": "Somebody"}, "state": {"value": "started"}},
            "powerState": {"value": "on"}, "source": {"id": "lineIn"},
            "volume": {"level": {"level": 25}, "muted": {"muted": false}, "maximum": {"level": 80}}});
        let sources = json!({"items": [{"id": "lineIn", "name": "Line-In", "isEnabled": true, "isPlayable": true},
            {"id": "tidal", "name": "Tidal", "isEnabled": false, "isPlayable": true}, {"id": "../x", "name": "x", "isEnabled": true, "isPlayable": true}]});
        let t = thing(&link, &state, &sources, &json!({"batteryLevel": 0, "state": "BatteryNotPresent"}));
        assert_eq!((t.key.as_str(), t.name.as_str()), ("1.2.3@products.example", "Study"));
        assert_eq!(
            Value::Object(t.state),
            json!({"on": true, "status": "playing", "volume": 25.0, "mute": false, "title": "Somebody – Blue", "source": "Line-In"})
        );
        assert_eq!(t.caps.iter().find(|c| c.id == "volume").unwrap().max, Some(80.));
        assert_eq!(t.config["sources"], json!({"Line-In": "lineIn"}));

        state["powerState"]["value"] = json!("networkStandby");
        let t = thing(&link, &state, &Value::Null, &json!({"batteryLevel": 71, "state": "BatteryMedium"}));
        assert_eq!((&t.state["status"], &t.state["title"], &t.state["battery"]), (&json!("off"), &json!(""), &json!(71.0)));
    }

    #[test]
    fn orders() {
        let config = json!({"sources": {"Line-In": "lineIn"}});
        let told = |cap, value| order(&config, cap, &value).map(|(method, path, body)| format!("{method} {path} {body}"));
        assert_eq!(told("volume", json!(30.4)).unwrap(), r#"PUT sound/volume/level {"level":30}"#);
        assert_eq!(told("source", json!("Line-In")).unwrap(), "POST playback/sources/active/lineIn null");
        assert_eq!(told("action", json!("previous")).unwrap(), "POST playback/command/prev null");
        assert_eq!(told("on", json!(false)).unwrap(), "PUT state/standby null");
        assert!(told("on", json!(true)).is_err() && told("source", json!("Radio")).is_err());
    }
}
