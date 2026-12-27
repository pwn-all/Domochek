//! Roku players and TVs, External Control Protocol: https://developer.roku.com/dev/docs/external-control-api
//! READ ONLY on purpose: that page says "ECP commands may not be sent from 3rd-party platforms".
//! `/query/active-app` is not on the page; it is known from https://github.com/ctalkington/python-rokuecp.
use super::{
    upnp::{parse, text},
    *,
};

pub struct Roku;

async fn query(http: &Client, link: &Link, what: &str) -> Result<String> {
    let url = format!("http://{}/query/{what}", link.at(8060)?);
    Ok(String::from_utf8_lossy(&bytes(http.get(url)).await?).into_owned())
}

/// Puts the three answers together; an empty one says nothing.
fn thing(info: &str, player: &str, app: &str) -> Result<Thing> {
    let info = parse(info)?;
    let info = info.root_element();
    let mut t = Thing::new(text(info, "serial-number").context("The answer makes no sense. Is this the right address?")?, "Roku", "tv");
    t.model = text(info, "model-name");
    t.name = text(info, "user-device-name").or(t.model.clone()).unwrap_or(t.name);
    let on = text(info, "power-mode").map(|m| m == "PowerOn");
    let player = parse(player).ok();
    let player = player.as_ref().map(|d| d.root_element());
    let status = match player.and_then(|p| p.attribute("state")) {
        _ if on == Some(false) => "off",
        Some("play") => "playing",
        Some("pause") => "paused",
        _ => "idle",
    };
    let app = parse(app).ok().and_then(|d| text(d.root_element(), "app"));
    let title = player.and_then(|p| p.descendants().find(|n| n.has_tag_name("plugin"))?.attribute("name").map(String::from)).or(app);
    t.says(Capability::bool("on"), json!(on));
    t.says(Capability::list("status", "enum", &["off", "idle", "playing", "paused"]), status);
    let title = title.filter(|_| on != Some(false)).unwrap_or_default();
    t.says(Capability { kind: "text".into(), ..Capability::number("title", "") }, title);
    Ok(t)
}

#[async_trait]
impl Maker for Roku {
    fn about(&self) -> About {
        About { id: "roku", name: "Roku", cloud: false, kind: "tv", needs: vec![host()], mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let info = query(http, link, "device-info").await?;
        // The owner may have forbidden these two on the device; the first one always answers.
        let (player, app) = (query(http, link, "media-player").await, query(http, link, "active-app").await);
        Ok(vec![thing(&info, &player.unwrap_or_default(), &app.unwrap_or_default())?])
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!("Roku does not let other systems control its devices.")
    }
    fn silence(&self) -> Option<Map<String, Value>> {
        Some(Map::from_iter([("on".into(), json!(false)), ("status".into(), json!("off")), ("title".into(), json!(""))]))
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(10)
    }
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<Heard>(16);
        let name = async {
            while let Some(one) = rx.recv().await {
                let Some(serial) = one.usn.strip_prefix("uuid:roku:ecp:") else { continue };
                if found.send((one.ip, format!("Roku {serial}"))).await.is_err() {
                    break;
                }
            }
        };
        tokio::select! {
            r = ssdp("roku:ecp", tx) => r,
            _ = name => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_on() {
        let info = "<device-info><serial-number>1GU48T017973</serial-number><model-name>Roku 3</model-name><user-device-name>My Roku 3</user-device-name><power-mode>PowerOn</power-mode></device-info>";
        let player =
            r#"<player error="false" state="play"><plugin bandwidth="44692475 bps" id="dev" name="MultiLive"/><position>6916 ms</position></player>"#;
        let t = thing(info, player, "").unwrap();
        assert_eq!((t.key.as_str(), t.name.as_str(), t.model.as_deref()), ("1GU48T017973", "My Roku 3", Some("Roku 3")));
        assert_eq!(Value::Object(t.state), json!({"on": true, "status": "playing", "title": "MultiLive"}));
        assert!(t.caps.iter().all(|c| !c.writable));
        let home = thing(info, r#"<player error="false" state="close"/>"#, "<active-app><app>Roku</app></active-app>").unwrap();
        assert_eq!((&home.state["status"], &home.state["title"]), (&json!("idle"), &json!("Roku")));
        assert_eq!(
            Value::Object(thing(&info.replace("PowerOn", "Ready"), "", "").unwrap().state),
            json!({"on": false, "status": "off", "title": ""})
        );
        assert!(thing("<html/>", "", "").is_err());
    }

    #[tokio::test]
    async fn one_that_tells_little_and_takes_no_orders() {
        use crate::adapters::makers::tests::{added, maker, state};
        let (at, _) = maker(|_, q| match q {
            "GET /query/device-info" => json!("<device-info><serial-number>1</serial-number><model-name>Roku 3</model-name></device-info>"),
            "GET /query/media-player" => json!(r#"<player state="pause"/>"#),
            _ => json!(403),
        })
        .await;
        let (http, link) = (Client::new(), super::super::lifx::tests::link(at.trim_start_matches("http://"), &[]));
        let t = Roku.list(&http, &link).await.unwrap().remove(0);
        assert_eq!((t.name.as_str(), state(&t)), ("Roku 3", json!({"status": "paused", "title": ""})), "whether it is on, it did not say");
        assert!(Roku.command(&http, &link, &added(&t), "on", &json!(false)).await.is_err());
        assert_eq!(Value::Object(Roku.silence().unwrap()), json!({"on": false, "status": "off", "title": ""}));
    }
}
