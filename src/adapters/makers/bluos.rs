//! Players that work with BluOS (Bluesound, NAD and others) in the home network, "BluOS Custom Integration API",
//! version 1.7: https://bluos.io/wp-content/uploads/2025/06/BluOS-Custom-Integration-API_v1.7.pdf
//! Its terms do not let an integration carry the name BluOS, only say that it works with it.
use super::*;
use tokio::time::{Instant, sleep_until};

#[derive(Default)]
pub struct BluOs {
    /// The turns of the questions, by address: the same one may be asked again only after a second.
    asked: Mutex<HashMap<String, Instant>>,
}

const STRANGE: &str = "The answer makes no sense. Is this the right address?";

/// A player: who and how loud it is from /SyncStatus, what plays from /Status. In a group the latter is that of the first
/// player, so its volume is not this one's.
/// shortcut: in a group a volume that was changed elsewhere shows with the next change of what plays, long-poll
/// /SyncStatus as well when that is missed
fn thing(sync: &str, status: &str) -> Result<Thing> {
    let (sync, status) = (upnp::parse(sync)?, upnp::parse(status)?);
    let me = |name: &str| sync.root_element().attribute(name).filter(|v| !v.is_empty());
    let now = |tag: &str| upnp::text(status.root_element(), tag);
    // Several players in one box differ only by their port.
    let port = me("id").and_then(|id| id.rsplit_once(':')).map(|(_, port)| port).filter(|p| *p != "11000");
    let mut t = Thing::new([me("mac"), port].into_iter().flatten().collect::<Vec<_>>().join(":"), me("name").unwrap_or("Player"), "media");
    ensure!(me("mac").is_some(), STRANGE);
    t.model = Some([me("brand"), me("modelName")].into_iter().flatten().collect::<Vec<_>>().join(" ")).filter(|m| !m.is_empty());
    let state = match now("state").as_deref() {
        Some("play" | "stream" | "connecting") => Some("playing"),
        Some("pause") => Some("paused"),
        Some("stop") => Some("idle"),
        _ => None,
    };
    t.says(Capability::list("status", "enum", &["idle", "playing", "paused"]), json!(state));
    let muted = me("mute") == Some("1");
    let level = me("muteVolume").filter(|_| muted).or(me("volume")).and_then(|v| v.parse::<f64>().ok());
    // -1: the line out has a fixed level.
    if let Some(level) = level.filter(|v| *v >= 0.) {
        t.says(Capability::number("volume", "%").writable().range(0., 100.), level);
        t.says(Capability::bool("mute").writable(), muted);
    }
    let line = |n: u8| now(&format!("twoline_title{n}")).or(now(&format!("title{n}")));
    t.says(Capability { kind: "text".into(), ..Capability::number("title", "") }, playing(line(1).as_deref(), line(2).as_deref()));
    t.can(Capability::list("action", "action", &["play", "pause", "stop", "next", "previous"]).writable());
    let battery = sync.descendants().find(|n| n.has_tag_name("battery")).and_then(|b| b.attribute("level")?.parse::<f64>().ok());
    t.says(Capability::number("battery", "%"), json!(battery));
    Ok(t)
}

fn order(cap: &str, value: &Value) -> Result<String> {
    Ok(match (cap, value.as_str()) {
        ("volume", _) => format!("Volume?level={}&tell_slaves=0", steps(value, &json!([0, 100]))),
        ("mute", _) => format!("Volume?mute={}&tell_slaves=0", if value == true { 1 } else { 0 }),
        ("action", Some("play")) => "Play".into(),
        ("action", Some("pause")) => "Pause".into(),
        ("action", Some("stop")) => "Stop".into(),
        ("action", Some("next")) => "Skip".into(),
        ("action", Some("previous")) => "Back".into(),
        _ => bail!(GONE),
    })
}

impl BluOs {
    /// With an `etag`, the answer comes when it differs from the one that had it, or after 100 seconds.
    async fn page(&self, http: &Client, link: &Link, path: &str, etag: Option<&str>) -> Result<String> {
        let url = format!("http://{}/{path}", link.at(11000)?);
        let turn = {
            let (mut asked, now) = (self.asked.lock().unwrap(), Instant::now());
            let turn = asked.get(&url).map_or(now, |last| (*last + Duration::from_secs(1)).max(now));
            asked.insert(url.clone(), turn);
            turn
        };
        sleep_until(turn).await;
        let mut request = http.get(url);
        if let Some(etag) = etag {
            request = request.query(&[("timeout", "100"), ("etag", etag)]).timeout(Duration::from_secs(110));
        }
        Ok(String::from_utf8_lossy(&bytes(request).await?).into_owned())
    }
}

#[async_trait]
impl Maker for BluOs {
    fn about(&self) -> About {
        let mdns = Some("_musc._tcp.local.");
        About { id: "bluos", name: "Players that work with BluOS", cloud: false, kind: "media", needs: vec![host()], mdns }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        Ok(vec![thing(&self.page(http, link, "SyncStatus", None).await?, &self.page(http, link, "Status", None).await?)?])
    }
    async fn command(&self, http: &Client, link: &Link, _: &Device, cap: &str, value: &Value) -> Result<()> {
        bytes(http.get(format!("http://{}/{}", link.at(11000)?, order(cap, value)?))).await.map(drop)
    }
    /// The long question of `listen` brings the changes, and the maker does not want more questions beside it. It says
    /// nothing about the volume of a player in a group: less than an hour here means one look after every order.
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(3599)
    }
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let (mut etag, mut version, mut sync) = (None, None, String::new());
        loop {
            let status = self.page(http, link, "Status", etag.as_deref()).await?;
            let now = {
                let doc = upnp::parse(&status)?;
                etag = Some(doc.root_element().attribute("etag").filter(|e| !e.is_empty()).context(STRANGE)?.to_string());
                upnp::text(doc.root_element(), "syncStat")
            };
            let anew = sync.is_empty() || now != version;
            if anew {
                sync = self.page(http, link, "SyncStatus", None).await?;
                version = now;
            }
            let mut t = thing(&sync, &status)?;
            // These may have changed since that page was read.
            t.state.retain(|k, _| anew || !["volume", "mute", "battery"].contains(&k.as_str()));
            tx.send(Change::Says { key: t.key, state: t.state }).await?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, extract::Query, routing::get};

    const SYNC: &str = r#"<SyncStatus etag="5" volume="12" name="Hall" modelName="NODE" brand="Bluesound" mac="02:00:00:00:00:02" id="10.0.0.2:11000"><battery level="80"/></SyncStatus>"#;

    #[tokio::test]
    async fn a_long_question_brings_the_changes() {
        let asked = Arc::new(Mutex::new(vec![]));
        let log = asked.clone();
        let status = move |Query(q): Query<HashMap<String, String>>| async move {
            log.lock().unwrap().push((Instant::now(), q.get("etag").cloned()));
            match q.get("etag").map(String::as_str) {
                None => {
                    r#"<status etag="a b"><state>stream</state><syncStat>5</syncStat><title1>Radio One</title1><title2>News</title2><volume>99</volume></status>"#
                }
                Some("a b") => r#"<status etag="c"><state>pause</state><syncStat>5</syncStat><title1>Radio One</title1></status>"#,
                Some(_) => std::future::pending().await,
            }
        };
        let app = Router::new().route("/Status", get(status)).route("/SyncStatus", get(|| async { SYNC }));
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let link = Link { answers: Map::from_iter([("host".into(), json!(server.local_addr().unwrap().to_string()))]), ..Default::default() };
        tokio::spawn(async move { axum::serve(server, app).await.unwrap() });

        let (maker, http) = (BluOs::default(), at_home().unwrap());
        let t = maker.list(&http, &link).await.unwrap().remove(0);
        assert_eq!((t.key.as_str(), t.name.as_str(), t.model.as_deref()), ("02:00:00:00:00:02", "Hall", Some("Bluesound NODE")));
        assert_eq!(Value::Object(t.state), json!({"status": "playing", "volume": 12.0, "mute": false, "title": "Radio One – News", "battery": 80.0}));
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        tokio::select! {
            r = maker.listen(&http, &link, tx) => panic!("the connection was lost: {r:?}"),
            _ = async {
                rx.recv().await;
                let Some(Change::Says { state, .. }) = rx.recv().await else { panic!() };
                assert_eq!(Value::Object(state), json!({"status": "paused", "title": "Radio One"}), "nothing new about its volume");
            } => {}
        }
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 3);
        assert!(asked.windows(2).all(|two| two[1].0 - two[0].0 >= Duration::from_millis(950)));
    }

    #[test]
    fn a_muted_player_and_one_with_a_fixed_level() {
        let muted =
            thing(r#"<SyncStatus mac="A" id="10.0.0.2:11010" volume="0" mute="1" muteVolume="11"><battery level="60"/></SyncStatus>"#, "<status/>")
                .unwrap();
        assert_eq!(muted.key, "A:11010");
        assert_eq!(Value::Object(muted.state), json!({"volume": 11.0, "mute": true, "title": "", "battery": 60.0}));
        assert!(!thing(r#"<SyncStatus mac="A" volume="-1"/>"#, "<status/>").unwrap().state.contains_key("volume"));
        assert!(thing("<SyncStatus/>", "<status/>").is_err());
        assert_eq!(order("volume", &json!(30)).unwrap(), "Volume?level=30&tell_slaves=0");
        assert_eq!(order("action", &json!("next")).unwrap(), "Skip");
    }

    #[tokio::test]
    async fn every_order_goes_to_the_player() {
        use super::super::tests::{added, maker, since};
        let (at, asked) = maker(|_, _| json!("<state>stop</state>")).await;
        let link = super::super::lifx::tests::link(at.trim_start_matches("http://"), &[]);
        let t = thing(SYNC, "<status><state>stop</state></status>").unwrap();
        assert_eq!(t.state["status"], "idle");
        assert!(!thing(SYNC, "<status><state>dance</state></status>").unwrap().state.contains_key("status"));
        for (cap, value, path) in [
            ("mute", json!(true), "Volume?mute=1&tell_slaves=0"),
            ("mute", json!(false), "Volume?mute=0&tell_slaves=0"),
            ("action", json!("play"), "Play"),
            ("action", json!("pause"), "Pause"),
            ("action", json!("stop"), "Stop"),
            ("action", json!("previous"), "Back"),
        ] {
            BluOs::default().command(&Client::new(), &link, &added(&t), cap, &value).await.unwrap();
            assert_eq!(since(&asked), [format!("GET /{path}")]);
        }
        assert!(BluOs::default().command(&Client::new(), &link, &added(&t), "action", &json!("dance")).await.is_err() && since(&asked).is_empty());
    }
}
