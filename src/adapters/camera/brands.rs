//! What makers offer beside ONVIF: Dahua, Hikvision and DoorBird tell what they notice in one endless answer.
use super::{
    CAMERA, Credentials, auth, body, credentials, home,
    reolink::Reolink,
    sight::{Seen, Sight, label},
};
use crate::model::{Capability, Device};
use anyhow::{Context, Result, bail, ensure};
use reqwest::{StatusCode, Url, header};
use roxmltree::Document;
use serde_json::Value;
use std::time::Duration;
use tokio::time::timeout;

pub(super) const REFUSED: &str = "The camera does not accept this username and password.";

/// A maker, where its events are, and how long it may be silent there.
const STREAMS: [(&str, &str, u64); 3] = [
    ("dahua", "/cgi-bin/eventManager.cgi?action=attach&codes=[All]&heartbeat=5", 30),
    ("hikvision", "/ISAPI/Event/notification/alertStream", 3600),
    ("doorbird", "/bha-api/monitor.cgi?ring=doorbell,motionsensor", 3600),
];

pub(super) struct Found {
    pub brand: &'static str,
    pub base: Url,
    pub model: Option<String>,
    /// The doors it can open.
    pub relays: Vec<String>,
}

/// Asks the first of these addresses that answers which maker's camera it is.
pub(super) async fn find(mut bases: Vec<String>, cred: &Credentials) -> Result<Option<Found>> {
    let client = home(Duration::from_secs(4))?;
    let mut answered = false;
    bases.dedup();
    for base in bases {
        let base = Url::parse(&base).map_err(|_| anyhow::anyhow!(CAMERA))?;
        let found = |brand| Found { brand, base: base.clone(), model: None, relays: vec![] };
        // Reolink says what it is before anybody has signed in.
        let Ok(hello) = client.get(base.join("/api.cgi?cmd=GetMdState&channel=0")?).send().await else { continue };
        answered = true;
        if small(hello).await[0]["cmd"] == "GetMdState" {
            let camera = Reolink::new(base.clone(), cred.clone(), 1)?;
            camera.sign_in().await?;
            camera.sign_out().await;
            return Ok(Some(Found { model: Some("Reolink".into()), ..found("reolink") }));
        }
        for (brand, path) in [("doorbird", "/bha-api/info.cgi"), (STREAMS[0].0, STREAMS[0].1), (STREAMS[1].0, STREAMS[1].1)] {
            let Ok(r) = auth::get(&client, base.join(path)?, cred).await else { continue };
            // More tries with a wrong password would lock the account.
            ensure!(r.status() != StatusCode::UNAUTHORIZED, REFUSED);
            let endless = r.headers().get(header::CONTENT_TYPE).is_some_and(|t| t.as_bytes().to_ascii_lowercase().starts_with(b"multipart/"));
            if brand != "doorbird" && endless && r.status().is_success() {
                return Ok(Some(found(brand)));
            }
            if brand == "doorbird"
                && let info = small(r).await
                && let Some(relays) = inside(&info, "RELAYS")
            {
                let known = |r: &&str| (1..=32).contains(&r.len()) && r.chars().all(|c| c.is_ascii_alphanumeric() || c == '@');
                let relays = relays.as_array().into_iter().flatten().filter_map(Value::as_str).filter(known).take(4).map(String::from).collect();
                let model = inside(&info, "DEVICE-TYPE").and_then(Value::as_str).unwrap_or("DoorBird").chars().take(60).collect();
                return Ok(Some(Found { model: Some(model), relays, ..found(brand) }));
            }
        }
    }
    ensure!(answered, "The camera does not answer. Check its address and switch on HTTPS in its settings.");
    Ok(None)
}

async fn small(r: reqwest::Response) -> Value {
    body(r, 64 * 1024, CAMERA).await.ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn inside<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v {
        Value::Object(o) => o.get(key).or_else(|| o.values().find_map(|v| inside(v, key))),
        Value::Array(a) => a.iter().find_map(|v| inside(v, key)),
        _ => None,
    }
}

/// Where the good video, the small video and the picture are, if only the address of the camera is known.
pub(super) fn addresses(found: &Found) -> Result<(Url, Option<Url>, Option<Url>)> {
    let (stream, sub, picture) = match found.brand {
        "reolink" => ("/Preview_01_main", "/Preview_01_sub", ""),
        "dahua" => ("/cam/realmonitor?channel=1&subtype=0", "/cam/realmonitor?channel=1&subtype=1", "/cgi-bin/snapshot.cgi?channel=1&type=0"),
        "hikvision" => ("/streaming/channels/101", "/streaming/channels/102", "/ISAPI/Streaming/channels/101/picture"),
        _ => ("/mpeg/media.amp", "", "/bha-api/image.cgi"),
    };
    let video = Url::parse(&format!("rtsp://{}", found.base.host_str().context(CAMERA)?))?;
    let at = |base: &Url, path: &str| if path.is_empty() { Ok(None) } else { base.join(path).map(Some) };
    Ok((video.join(stream)?, at(&video, sub)?, at(&found.base, picture)?))
}

/// One button for each door; those after the first are called by their number.
pub(super) fn doors(relays: &[String]) -> Vec<Capability> {
    let door = |i| match i {
        0 => Capability::list("action", "action", &["open"]).writable(),
        i => Capability { name: Some(format!("relay {}", i + 1)), ..Capability::list(&format!("action_{}", i + 1), "action", &["press"]).writable() },
    };
    (0..relays.len()).map(door).collect()
}

pub(super) async fn open(d: &Device, cap: &str) -> Result<()> {
    let n = cap.strip_prefix("action").and_then(|n| if n.is_empty() { Some(1) } else { n.strip_prefix('_')?.parse().ok() });
    let relay = d.config["relays"][n.unwrap_or(0_usize).wrapping_sub(1)].as_str().context("This camera only supports viewing.")?;
    let mut url = base(d)?.join("/bha-api/open-door.cgi")?;
    url.set_query(Some(&format!("r={relay}")));
    let r = auth::get(&home(Duration::from_secs(4))?, url, &credentials(&d.config)?).await?;
    ensure!(r.status() == StatusCode::OK, "The door was not opened. Give this user the right to do it in the DoorBird app.");
    Ok(())
}

pub(super) fn base(d: &Device) -> Result<Url> {
    d.config["base"].as_str().and_then(|b| Url::parse(b).ok()).context(CAMERA)
}

/// Which camera of a recorder this is, counted from 1.
pub(super) fn channel(d: &Device) -> u64 {
    let number = || {
        let url = Url::parse(d.config["stream"].as_str()?).ok()?;
        let last = url.path_segments()?.next_back()?.to_string();
        let asked = url.query_pairs().find(|(k, _)| k == "channel").and_then(|(_, v)| v.parse().ok());
        // Reolink: Preview_01_main, or h264Preview_01_main. Hikvision: 101 is the first stream of the first camera.
        let named = || last.split_once("Preview_")?.1.split('_').next()?.parse().ok();
        asked.or_else(named).or_else(|| last.parse::<u64>().ok().map(|n| n / 100))
    };
    number().filter(|n| *n > 0).unwrap_or(1)
}

pub(super) async fn listen(sight: &Sight, d: &Device) -> Result<()> {
    let (brand, path, quiet) = STREAMS.into_iter().find(|s| d.config["brand"] == s.0).context(CAMERA)?;
    let (client, cred) = (home(Duration::from_secs(quiet))?, credentials(&d.config)?);
    let mut r = timeout(Duration::from_secs(10), auth::get(&client, base(d)?.join(path)?, &cred)).await.context(CAMERA)??;
    ensure!(r.status() != StatusCode::UNAUTHORIZED, REFUSED);
    ensure!(r.status().is_success(), CAMERA);
    let (channel, mut buffer) = (channel(d), vec![]);
    while let Some(chunk) = r.chunk().await.map_err(|_| anyhow::anyhow!(CAMERA))? {
        buffer.extend_from_slice(&chunk);
        take(brand, channel, &mut buffer).into_iter().for_each(|seen| sight.says(&d.id, seen));
        ensure!(buffer.len() <= 1024 * 1024, "The camera sends too much.");
    }
    bail!("The camera has closed the connection.")
}

/// Takes the complete messages out of what has arrived so far. Each maker marks the end of a message by itself, and to
/// wait for the next part of the answer would hold back the bell.
fn take(brand: &str, channel: u64, buffer: &mut Vec<u8>) -> Vec<Seen> {
    let end = |rest: &[u8]| {
        let after = |mark: &[u8]| rest.windows(mark.len()).position(|w| w == mark).map(|at| at + mark.len());
        match brand {
            "hikvision" => after(b"</EventNotificationAlert>"),
            "dahua" => after(b"\n"),
            // doorbell:H
            _ => after(b":").map(|at| at + 1).filter(|at| *at <= rest.len()),
        }
    };
    let (mut from, mut out) = (0, vec![]);
    while let Some(len) = end(&buffer[from..]) {
        let text = String::from_utf8_lossy(&buffer[from..from + len]);
        match brand {
            "hikvision" => out.extend(hikvision(&text, channel).unwrap_or_default()),
            "dahua" => out.extend(dahua(&text, channel)),
            _ => out.extend(doorbird(&text)),
        }
        from += len;
    }
    buffer.drain(..from);
    out
}

/// `Code=VideoMotion;action=Start;index=0`, sometimes followed by `;data={…}`.
fn dahua(line: &str, channel: u64) -> Option<Seen> {
    let field = |key: &str| line.trim().split(';').find_map(|f| f.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v));
    // Channels are counted from 1, but here from 0.
    if field("index").and_then(|i| i.parse::<u64>().ok()).is_some_and(|i| i.checked_add(1) != Some(channel)) {
        return None;
    }
    let (code, action) = (field("Code")?, field("action")?.to_ascii_lowercase());
    let label = label("", code)?;
    matches!(action.as_str(), "start" | "stop" | "pulse").then(|| Seen { by: code.into(), label, on: action != "stop", brief: action == "pulse" })
}

fn hikvision(text: &str, channel: u64) -> Option<Vec<Seen>> {
    let doc = Document::parse(&text[text.rfind("<EventNotificationAlert")?..]).ok()?;
    // Names differ in case and namespace from one camera to the next.
    let all = |name: &'static str| {
        doc.descendants().filter(move |n| n.tag_name().name().eq_ignore_ascii_case(name)).filter_map(|n| n.text()).map(str::trim)
    };
    // A recorder counts its network cameras under the second name.
    if all("channelID").chain(all("dynChannelID")).next().and_then(|c| c.parse::<u64>().ok()).is_some_and(|c| c != channel) {
        return None;
    }
    let kind = all("eventType").next()?;
    let on = match all("eventState").next()?.to_ascii_lowercase().as_str() {
        "active" => true,
        "inactive" => false,
        _ => return None,
    };
    let topic = if kind.eq_ignore_ascii_case("PIR") { "motion" } else { kind };
    let mut labels: Vec<_> = all("detectionTarget").chain(all("targetType")).filter_map(|t| label(topic, t)).collect();
    labels.extend(label(topic, "").filter(|_| labels.is_empty()));
    labels.dedup();
    // Repeated for as long as it lasts, and not always ended.
    Some(labels.into_iter().take(8).map(|label| Seen { by: kind.to_lowercase(), label, on, brief: true }).collect())
}

fn doorbird(text: &str) -> Option<Seen> {
    let (by, state) = text.rsplit('\n').next()?.split_once(':')?;
    let on = match state {
        "H" => true,
        "L" => false,
        _ => return None,
    };
    let label = match by.trim() {
        "doorbell" => "doorbell",
        "motionsensor" => "motion",
        _ => return None,
    };
    Some(Seen { by: label.into(), label, on, brief: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same messages, however the network cuts them.
    fn heard(brand: &str, channel: u64, answer: &str) -> Vec<(&'static str, bool, bool)> {
        let whole = take(brand, channel, &mut answer.as_bytes().to_vec());
        for size in [1, 7, 100] {
            let (mut buffer, mut all) = (vec![], vec![]);
            for chunk in answer.as_bytes().chunks(size) {
                buffer.extend_from_slice(chunk);
                all.extend(take(brand, channel, &mut buffer));
            }
            assert_eq!(all, whole, "{brand} in pieces of {size}");
        }
        whole.iter().map(|s| (s.label, s.on, s.brief)).collect()
    }

    #[test]
    fn dahua_events() {
        let part = |text: &str| format!("--myboundary\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{text}\r\n", text.len());
        let answer = [
            part("Code=VideoMotion;action=Start;index=0\r\n"),
            part("heartbeat"),
            part("Code=SmartMotionHuman;action=Start;index=0;data={\n   \"Name\" : \"Zone; action=Stop\"\n}\n"),
            part("Code=SmartMotionVehicle;action=Start;index=1\r\n"),
            part("Code=CrossLineDetection;action=pulse;index=0\r\n"),
            part("Code=StorageFailure;action=Start;index=0\r\n"),
            part("Code=VideoMotion;action=Stop;index=0\r\n"),
        ];
        let expected = [("motion", true, false), ("person", true, false), ("motion", true, true), ("motion", false, false)];
        assert_eq!(heard("dahua", 1, &answer.concat()), expected);
        assert_eq!(heard("dahua", 2, &answer.concat()), [("vehicle", true, false)]);
    }

    #[test]
    fn hikvision_events() {
        let event = |kind: &str, state: &str, more: &str| {
            format!(
                "--boundary\r\nContent-Type: application/xml; charset=\"UTF-8\"\r\n\r\n<EventNotificationAlert version=\"2.0\" xmlns=\"http://www.hikvision.com/ver20/XMLSchema\">
  <channelID>1</channelID><dateTime>1970-01-31T13:53:05+01:00</dateTime><activePostCount>1</activePostCount>
  <eventType>{kind}</eventType><eventState>{state}</eventState>{more}</EventNotificationAlert>\r\n"
            )
        };
        let human = "<DetectionRegionList><DetectionRegionEntry><regionID>3</regionID><detectionTarget>human</detectionTarget></DetectionRegionEntry></DetectionRegionList>";
        let answer = [
            event("fielddetection", "active", human),
            event("videoloss", "inactive", ""),
            event("VMD", "active", ""),
            event("tamperdetection", "active", ""),
            event("linedetection", "active", "<targetType>vehicle</targetType>"),
            event("PIR", "active", ""),
            event("<b", "active", ""),
            event("fielddetection", "inactive", ""),
        ];
        let on = |label| (label, true, true);
        assert_eq!(heard("hikvision", 1, &answer.concat()), [on("person"), on("motion"), on("vehicle"), on("motion"), ("motion", false, true)]);
        assert_eq!(heard("hikvision", 2, &answer.concat()), []);
        let recorder = event("VMD", "active", "").replace("channelID", "dynChannelID");
        assert_eq!((heard("hikvision", 1, &recorder), heard("hikvision", 2, &recorder)), (vec![on("motion")], vec![]));
    }

    #[test]
    fn doorbird_events() {
        let answer = ["doorbell:H", "doorbell:L", "motionsensor:H", "motionsensor:L"]
            .map(|e| format!("--ioboundary\r\nContent-Type: text/plain\r\n\r\n{e}\r\n"));
        let expected = [("doorbell", true, false), ("doorbell", false, false), ("motion", true, false), ("motion", false, false)];
        assert_eq!(heard("doorbird", 1, &answer.concat()), expected);
    }
}
