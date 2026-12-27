//! TVs and speakers of all makers that follow the UPnP AV standard (DLNA MediaRenderer), Sonos included. Services
//! RenderingControl:1 and AVTransport:1. Sonos calls this interface unsupported: https://github.com/svrooij/sonos-api-docs
//! shortcut: a Sonos speaker in a group always says "playing" and leaves play and pause to the first one of the group,
//! read ZoneGroupTopology when somebody groups them.
use super::*;
use reqwest::Url;
use roxmltree::{Document, Node};
use sha1::{Digest, Sha1};
use std::collections::BTreeSet;

pub const RENDERER: &str = "urn:schemas-upnp-org:device:MediaRenderer:1";
const STRANGE: &str = "The answer makes no sense. Is this the right address?";
/// They have connectors of their own that can do more.
const OTHERS: [&str; 5] = ["LG Electronics", "Sony", "Denon", "Marantz", "Roku"];

#[derive(Default)]
pub struct Upnp {
    /// What answered at which address. The port of a device may change whenever it starts, so this is not kept for long.
    seen: Mutex<HashMap<String, Vec<Described>>>,
}

/// What a device says about itself at the place it gave over SSDP.
#[derive(Debug, Clone, Default)]
pub struct Described {
    pub name: String,
    pub maker: String,
    pub model: Option<String>,
    /// The same for as long as the device exists.
    pub udn: String,
    pub xml: String,
    /// `volume` and `player`: the type of the service and where it takes commands. `range` of the volume.
    config: Map<String, Value>,
    /// Where RenderingControl says how loud it can be.
    limits: Option<Url>,
}

pub fn parse(xml: &str) -> Result<Document<'_>> {
    ensure!(xml.len() < 1 << 20, STRANGE);
    // The parser refuses a DTD by default, so entities cannot expand.
    Document::parse(xml).ok().context(STRANGE)
}
/// The text of the first `tag` inside.
pub fn text(node: Node, tag: &str) -> Option<String> {
    let text = node.descendants().find(|n| n.tag_name().name() == tag)?.text()?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

impl Described {
    fn read(xml: String, location: &str) -> Result<Self> {
        let place = Url::parse(location)?;
        let host = place.host_str().unwrap_or_default().to_string();
        let mut d = Self::default();
        {
            // The device itself comes first, a renderer inside it later.
            let doc = parse(&xml)?;
            let root = doc.root_element();
            d.udn = text(root, "UDN").context(STRANGE)?;
            d.maker = text(root, "manufacturer").unwrap_or_default();
            d.model = text(root, "modelName");
            d.name = text(root, "friendlyName").unwrap_or_default();
            // Some put their address into the name, and that may change.
            if d.name.contains(&host) {
                d.name = d.name.replace(&host, "").trim_matches([' ', '-', '(', ')']).into();
            }
            if d.name.is_empty() {
                d.name = d.model.clone().unwrap_or_else(|| "UPnP".into());
            }
            let own = |path: String| place.join(&path).ok().filter(|u| u.host_str() == Some(&host));
            for (id, service) in [("volume", ":RenderingControl:"), ("player", ":AVTransport:")] {
                let is = |n: &Node| n.tag_name().name() == "service" && text(*n, "serviceType").is_some_and(|t| t.contains(service));
                let Some(node) = doc.descendants().find(is) else { continue };
                let Some(control) = text(node, "controlURL").and_then(own) else { continue };
                d.config.insert(id.into(), json!([text(node, "serviceType"), control.as_str()]));
                if id == "volume" {
                    d.limits = text(node, "SCPDURL").and_then(own);
                }
            }
        }
        d.xml = xml;
        Ok(d)
    }
    fn of(&self, key: &str) -> &Value {
        self.config.get(key).unwrap_or(&Value::Null)
    }
    /// A name that no other device in the home has: two TVs of one model call themselves the same.
    fn called(&self) -> String {
        format!("{} ({})", self.name, &hex::encode(Sha1::digest(&self.udn))[..4])
    }
}

async fn page(http: &Client, url: &str) -> Result<String> {
    Ok(String::from_utf8_lossy(&bytes(http.get(url)).await?).into_owned())
}

/// For `Maker::find`: everyone who answers as `st` and `fits`, with a name that stays.
pub async fn seek(st: &str, found: Sender<(String, String)>, fits: impl Fn(&Described) -> bool) -> Result<()> {
    let http = at_home()?;
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Heard>(64);
    let look = async {
        while let Some(one) = rx.recv().await {
            let Ok(Ok(xml)) = timeout(Duration::from_secs(2), page(&http, &one.location)).await else { continue };
            if let Ok(d) = Described::read(xml, &one.location)
                && fits(&d)
                && found.send((one.ip, d.called())).await.is_err()
            {
                break;
            }
        }
    };
    tokio::select! {
        r = ssdp(st, tx) => r,
        _ = look => Ok(()),
    }
}

/// Everyone who answers as `st` at the address of a link, asked for so long that all of them had the time.
pub async fn at(http: &Client, st: &str, link: &Link) -> Result<Vec<Described>> {
    let ip = link.ip().await?.to_string();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Heard>(64);
    let mut places = BTreeSet::new();
    let hear = async {
        while let Some(one) = rx.recv().await {
            if one.ip == ip && places.len() < 8 {
                places.insert(one.location);
            }
        }
    };
    let _ = timeout(Duration::from_millis(2500), async { tokio::join!(ssdp(st, tx), hear) }).await;
    let mut out = vec![];
    for place in places {
        out.extend(page(http, &place).await.and_then(|xml| Described::read(xml, &place)).ok());
    }
    Ok(out)
}

/// How far the volume goes, out of the description of RenderingControl.
fn range(xml: &str) -> Option<Value> {
    let doc = parse(xml).ok()?;
    let volume = doc.descendants().find(|n| n.tag_name().name() == "stateVariable" && text(*n, "name").as_deref() == Some("Volume"))?;
    let end = |tag| text(volume, tag)?.parse::<f64>().ok();
    Some(json!([end("minimum")?, end("maximum")?]))
}

fn envelope(kind: &str, action: &str, args: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/"><s:Body><u:{action} xmlns:u="{kind}"><InstanceID>0</InstanceID>{args}</u:{action}></s:Body></s:Envelope>"#
    )
}
async fn call(http: &Client, service: &Value, action: &str, args: &str) -> Result<String> {
    let (kind, url) = service[0].as_str().zip(service[1].as_str()).context("This device cannot do that.")?;
    let request = http.post(url).header("Content-Type", r#"text/xml; charset="utf-8""#).header("SOAPACTION", format!("\"{kind}#{action}\""));
    Ok(String::from_utf8_lossy(&bytes(request.body(envelope(kind, action, args))).await?).into_owned())
}
const MASTER: &str = "<Channel>Master</Channel>";

/// Puts the four answers together; an empty one says nothing.
fn thing(d: &Described, volume: &str, mute: &str, transport: &str, position: &str) -> Thing {
    let value = |xml: &str, tag: &str| text(parse(xml).ok()?.root_element(), tag);
    let mut t = Thing::new(d.udn.clone(), &d.name, "media");
    (t.model, t.config) = (d.model.clone(), d.config.clone());
    let level = json!(value(volume, "CurrentVolume").and_then(|v| v.parse::<f64>().ok()));
    t.says(Capability::number("volume", "%").writable().range(0., 100.), percent(&level, d.of("range")));
    let muted = value(mute, "CurrentMute").map(|m| ["1", "true", "yes"].contains(&m.to_lowercase().as_str()));
    t.says(Capability::bool("mute").writable(), json!(muted));
    if d.config.contains_key("player") {
        let status = value(transport, "CurrentTransportState").and_then(|s| match s.as_str() {
            "PLAYING" => Some("playing"),
            "PAUSED_PLAYBACK" => Some("paused"),
            "STOPPED" | "NO_MEDIA_PRESENT" => Some("idle"),
            _ => None,
        });
        t.says(Capability::list("status", "enum", &["idle", "playing", "paused"]), json!(status));
        // What is on is described by XML inside the XML.
        let track = value(position, "TrackMetaData").unwrap_or_default();
        let title = playing(value(&track, "creator").as_deref(), value(&track, "title").as_deref());
        t.says(Capability { kind: "text".into(), ..Capability::number("title", "") }, if status == Some("idle") { "" } else { &title });
        t.can(Capability::list("action", "action", &["play", "pause", "stop", "next", "previous"]).writable());
    }
    t
}

/// The service, its action and what the action needs to know.
fn order(cap: &str, value: &Value, range: &Value) -> Result<(&'static str, &'static str, String)> {
    Ok(match (cap, value.as_str()) {
        ("volume", _) => ("volume", "SetVolume", format!("{MASTER}<DesiredVolume>{}</DesiredVolume>", steps(value, range))),
        ("mute", _) => ("volume", "SetMute", format!("{MASTER}<DesiredMute>{}</DesiredMute>", (value == true) as u8)),
        ("action", Some("play")) => ("player", "Play", "<Speed>1</Speed>".into()),
        ("action", Some("pause")) => ("player", "Pause", String::new()),
        ("action", Some("stop")) => ("player", "Stop", String::new()),
        ("action", Some("next")) => ("player", "Next", String::new()),
        ("action", Some("previous")) => ("player", "Previous", String::new()),
        _ => bail!(GONE),
    })
}

impl Upnp {
    async fn places(&self, http: &Client, link: &Link) -> Result<Vec<Described>> {
        if let Some(list) = self.seen.lock().unwrap().get(link.get("host")) {
            return Ok(list.clone());
        }
        let mut list = at(http, RENDERER, link).await?;
        list.retain(|d| !d.config.is_empty());
        for d in &mut list {
            if let Some(url) = &d.limits {
                let limits = page(http, url.as_str()).await.ok().and_then(|xml| range(&xml));
                d.config.insert("range".into(), json!(limits));
            }
        }
        ensure!(!list.is_empty(), SILENT);
        self.seen.lock().unwrap().insert(link.get("host").into(), list.clone());
        Ok(list)
    }
}

#[async_trait]
impl Maker for Upnp {
    fn about(&self) -> About {
        About { id: "upnp", name: "UPnP / DLNA", cloud: false, kind: "media", needs: vec![host()], mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let mut out = vec![];
        for d in self.places(http, link).await? {
            let (volume, player) = (d.of("volume"), d.of("player"));
            let answers = async {
                anyhow::Ok([
                    lacking(call(http, volume, "GetVolume", MASTER).await)?,
                    lacking(call(http, volume, "GetMute", MASTER).await)?,
                    lacking(call(http, player, "GetTransportInfo", "").await)?,
                    lacking(call(http, player, "GetPositionInfo", "").await)?,
                ])
            };
            match answers.await {
                // Something else answers there now, or its services have moved: it is looked for again.
                Ok(all) if all.iter().all(String::is_empty) => {
                    self.seen.lock().unwrap().remove(link.get("host"));
                    bail!(SILENT);
                }
                Ok([volume, mute, transport, position]) => out.push(thing(&d, &volume, &mute, &transport, &position)),
                Err(e) => {
                    self.seen.lock().unwrap().remove(link.get("host"));
                    return Err(e);
                }
            }
        }
        Ok(out)
    }
    async fn command(&self, http: &Client, _: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let (service, action, args) = order(cap, value, &d.config["range"])?;
        call(http, &d.config[service], action, &args).await.map(drop)
    }
    // shortcut: asked, not told: UPnP events need a web server on the hub's side, add one if 10 s are too slow
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(10)
    }
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        seek(RENDERER, found, |d| !musiccast::mine(d) && !OTHERS.iter().any(|o| d.maker.contains(o))).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, http::HeaderMap, routing::post};

    const SPEAKER: &str = r#"<?xml version="1.0"?><root xmlns="urn:schemas-upnp-org:device-1-0"><device>
        <deviceType>urn:schemas-upnp-org:device:ZonePlayer:1</deviceType><friendlyName>127.0.0.1 - Sonos Play:1</friendlyName>
        <manufacturer>Sonos, Inc.</manufacturer><modelName>Sonos Play:1</modelName><UDN>uuid:RINCON_1</UDN>
        <deviceList><device><friendlyName>Sonos Play:1 Media Renderer</friendlyName><UDN>uuid:RINCON_1_MR</UDN><serviceList>
        <service><serviceType>urn:schemas-upnp-org:service:RenderingControl:1</serviceType><controlURL>/MediaRenderer/RenderingControl/Control</controlURL><SCPDURL>/xml/RenderingControl1.xml</SCPDURL></service>
        <service><serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType><controlURL>/MediaRenderer/AVTransport/Control</controlURL></service>
        </serviceList></device></deviceList></device></root>"#;

    #[test]
    fn a_description_is_read_and_stays_at_home() {
        let d = Described::read(SPEAKER.into(), "http://127.0.0.1:1400/xml/device_description.xml").unwrap();
        assert_eq!((d.name.as_str(), d.udn.as_str(), d.maker.as_str()), ("Sonos Play:1", "uuid:RINCON_1", "Sonos, Inc."));
        assert_eq!(d.config["player"][1], "http://127.0.0.1:1400/MediaRenderer/AVTransport/Control");
        assert_eq!(d.limits.as_ref().unwrap().path(), "/xml/RenderingControl1.xml");
        let twin = Described { udn: "uuid:RINCON_2".into(), ..d.clone() };
        assert_ne!(d.called(), twin.called());
        let elsewhere = SPEAKER.replace("<controlURL>/", "<controlURL>http://203.0.113.9/");
        assert!(Described::read(elsewhere, "http://127.0.0.1/").unwrap().config.is_empty());
        let bare = Described { config: Map::new(), ..d.clone() };
        assert!(thing(&bare, "", "?", "", "").caps.is_empty());
        assert!(Described::read("<!DOCTYPE x><root/>".into(), "http://127.0.0.1/").is_err());
        let scpd = r#"<scpd><serviceStateTable><stateVariable><name>Mute</name></stateVariable><stateVariable><name>Volume</name>
            <allowedValueRange><minimum>0</minimum><maximum>50</maximum><step>1</step></allowedValueRange></stateVariable></serviceStateTable></scpd>"#;
        assert_eq!(range(scpd), Some(json!([0., 50.])));
    }

    #[tokio::test]
    async fn a_speaker_plays_and_is_turned_down() {
        let asked = Arc::new(Mutex::new(vec![]));
        let log = asked.clone();
        let app = Router::new().route("/{*path}", post(move |headers: HeaderMap, body: String| async move {
            let action = headers["soapaction"].to_str().unwrap().trim_matches('"').split_once('#').unwrap().1.to_string();
            let answer = match action.as_str() {
                "GetVolume" => "<CurrentVolume>20</CurrentVolume>",
                "GetMute" => "<CurrentMute>0</CurrentMute>",
                "GetTransportInfo" => "<CurrentTransportState>PLAYING</CurrentTransportState>",
                "GetPositionInfo" => "<TrackMetaData>&lt;DIDL-Lite xmlns:dc=\"d\"&gt;&lt;item&gt;&lt;dc:title&gt;So What&lt;/dc:title&gt;&lt;dc:creator&gt;Miles Davis&lt;/dc:creator&gt;&lt;/item&gt;&lt;/DIDL-Lite&gt;</TrackMetaData>",
                _ => { log.lock().unwrap().push(body); "" }
            };
            format!(r#"<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body><r>{answer}</r></s:Body></s:Envelope>"#)
        }));
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = server.local_addr().unwrap().to_string();
        tokio::spawn(async move { axum::serve(server, app).await });

        let mut d = Described::read(SPEAKER.into(), &format!("http://{host}/")).unwrap();
        d.config.insert("range".into(), json!([0, 50]));
        let maker = Upnp { seen: Mutex::new(HashMap::from([(host.clone(), vec![d])])) };
        let link = Link { answers: Map::from_iter([("host".into(), json!(host))]), ..Default::default() };
        let http = at_home().unwrap();
        let t = maker.list(&http, &link).await.unwrap().remove(0);
        assert_eq!(Value::Object(t.state), json!({"volume": 40.0, "mute": false, "status": "playing", "title": "Miles Davis – So What"}));

        let (service, action, args) = order("volume", &json!(30), &t.config["range"]).unwrap();
        call(&http, &t.config[service], action, &args).await.unwrap();
        assert!(asked.lock().unwrap()[0].contains(r#"<u:SetVolume xmlns:u="urn:schemas-upnp-org:service:RenderingControl:1"><InstanceID>0</InstanceID><Channel>Master</Channel><DesiredVolume>15</DesiredVolume></u:SetVolume>"#));
    }

    #[tokio::test]
    async fn every_button_and_what_a_tv_without_a_name_says() {
        use crate::adapters::makers::tests::{maker, since};
        let (at, asked) = maker(|_, q| if q.contains("SetVolume") { json!(500) } else { json!("") }).await;
        let nameless = SPEAKER.replace("127.0.0.1 - Sonos Play:1", " (127.0.0.1)");
        let d = Described::read(nameless, &format!("{at}/")).unwrap();
        assert_eq!(d.name, "Sonos Play:1", "its model, if the name is only an address");
        let answer = |state: &str| format!("<r><CurrentTransportState>{state}</CurrentTransportState></r>");
        let track = r#"<r><TrackMetaData>&lt;a&gt;&lt;title&gt;News&lt;/title&gt;&lt;/a&gt;</TrackMetaData></r>"#;
        for (theirs, ours) in [
            ("PAUSED_PLAYBACK", json!({"status": "paused", "title": "News"})),
            ("STOPPED", json!({"status": "idle", "title": ""})),
            ("NO_MEDIA_PRESENT", json!({"status": "idle", "title": ""})),
            ("TRANSITIONING", json!({"title": "News"})),
        ] {
            assert_eq!(Value::Object(thing(&d, "", "", &answer(theirs), track).state), ours, "{theirs}");
        }
        let t = thing(&d, "", "", "", "");
        let device = crate::adapters::makers::tests::added(&t);
        let (upnp, http, link) = (Upnp::default(), at_home().unwrap(), Link::default());
        for (cap, value, sent) in [
            ("mute", json!(true), "SetMute<Channel>Master</Channel><DesiredMute>1</DesiredMute>"),
            ("mute", json!(false), "SetMute<Channel>Master</Channel><DesiredMute>0</DesiredMute>"),
            ("action", json!("play"), "Play<Speed>1</Speed>"),
            ("action", json!("pause"), "Pause"),
            ("action", json!("stop"), "Stop"),
            ("action", json!("next"), "Next"),
            ("action", json!("previous"), "Previous"),
        ] {
            upnp.command(&http, &link, &device, cap, &value).await.unwrap();
            let (place, body) = since(&asked).remove(0).split_once(" <").map(|(a, b)| (a.to_string(), b.to_string())).unwrap();
            let (name, args) = body.split_once("<u:").unwrap().1.split_once("</u:").unwrap().0.split_once(' ').unwrap();
            assert_eq!(format!("{name}{}", args.split_once("</InstanceID>").unwrap().1), sent);
            assert_eq!(place, format!("POST /MediaRenderer/{}/Control", if cap == "mute" { "RenderingControl" } else { "AVTransport" }));
        }
        assert!(upnp.command(&http, &link, &device, "action", &json!("dance")).await.is_err());
        assert!(upnp.command(&http, &link, &device, "volume", &json!(5)).await.is_err());
    }

    /// The next question looks for it again.
    #[tokio::test]
    async fn a_speaker_that_moved_is_forgotten() {
        let host = "127.0.0.1:1".to_string();
        let d = Described::read(SPEAKER.into(), &format!("http://{host}/")).unwrap();
        let upnp = Upnp { seen: Mutex::new(HashMap::from([(host.clone(), vec![d])])) };
        let link = Link { answers: Map::from_iter([("host".into(), json!(host))]), ..Default::default() };
        assert!(upnp.list(&at_home().unwrap(), &link).await.is_err() && upnp.seen.lock().unwrap().is_empty());
        // Nor does it count as there when only something else answers at its place.
        let host = crate::adapters::makers::tests::served(Router::new()).await.replace("http://", "");
        let d = Described::read(SPEAKER.into(), &format!("http://{host}/")).unwrap();
        upnp.seen.lock().unwrap().insert(host.clone(), vec![d]);
        let link = Link { answers: Map::from_iter([("host".into(), json!(host))]), ..Default::default() };
        assert!(upnp.list(&at_home().unwrap(), &link).await.is_err() && upnp.seen.lock().unwrap().is_empty());
    }
}
