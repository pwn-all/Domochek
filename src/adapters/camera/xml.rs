//! The few ONVIF fields we need, from XML sent by devices on the network.
use super::{
    CAMERA,
    sight::{Seen, label},
};
use anyhow::{Context, Result, ensure};
use roxmltree::{Document, Node};

#[derive(Default)]
pub(super) struct Fields {
    pub addresses: Vec<String>,
    pub media: Option<String>,
    pub events: Option<String>,
    /// Where the messages of a subscription are fetched.
    pub subscription: Option<String>,
    /// What is in front of the camera, or no longer is.
    pub seen: Vec<Seen>,
    pub profiles: Vec<(String, u32)>,
    pub uri: Option<String>,
}

pub(super) fn parse(data: &[u8]) -> Result<Fields> {
    ensure!(data.len() <= 1024 * 1024, CAMERA);
    // The parser refuses a DTD by default, so entities cannot expand.
    let doc = Document::parse(std::str::from_utf8(data).context(CAMERA)?).context(CAMERA)?;
    let inside = |n: Node, tag: &str| n.ancestors().skip(1).any(|a| a.tag_name().name() == tag);
    let mut fields = Fields::default();
    for n in doc.descendants().filter(Node::is_element) {
        // No camera nests this deep, and looking around below would take for ever.
        ensure!(n.ancestors().nth(64).is_none(), CAMERA);
        let text = n.text().map(str::trim).filter(|t| !t.is_empty());
        match (n.tag_name().name(), text) {
            ("Fault", _) => anyhow::bail!(CAMERA),
            ("Profiles", _) => {
                let Some(token) = n.attribute("token") else { continue };
                ensure!(!token.is_empty() && token.len() <= 256 && fields.profiles.len() < 128, CAMERA);
                fields.profiles.push((token.to_owned(), 0));
            }
            ("XAddrs", Some(t)) if inside(n, "ProbeMatch") => fields.addresses.extend(t.split_whitespace().take(32).map(str::to_owned)),
            ("XAddr", Some(t)) if n.parent().is_some_and(|p| p.tag_name().name() == "Media") => fields.media = Some(t.to_owned()),
            ("XAddr", Some(t)) if n.parent().is_some_and(|p| p.tag_name().name() == "Events") => fields.events = Some(t.to_owned()),
            ("Address", Some(t)) if inside(n, "SubscriptionReference") => fields.subscription = Some(t.to_owned()),
            ("NotificationMessage", _) if !inside(n, "NotificationMessage") => {
                let topic = n.descendants().find(|x| x.tag_name().name() == "Topic").and_then(|x| x.text()).unwrap_or_default();
                let mut answered = false;
                for item in n.descendants().filter(|x| x.tag_name().name() == "SimpleItem" && inside(*x, "Data")) {
                    let name = item.attribute("Name").unwrap_or_default();
                    let on = match item.attribute("Value").unwrap_or_default() {
                        // A number, even if it is 0 or 1.
                        _ if name.eq_ignore_ascii_case("ObjectId") => continue,
                        "true" | "1" => true,
                        "false" | "0" => false,
                        _ => continue,
                    };
                    answered = true;
                    match label(topic, name) {
                        Some(label) => fields.seen.push(Seen { by: format!("{topic} {name}"), label, on, brief: false }),
                        None => tracing::debug!("a camera event without a meaning here: {topic:?} {name:?}"),
                    }
                }
                // That a line was crossed is no state, so the message itself is the news.
                let old = || n.descendants().any(|x| x.attribute("PropertyOperation") == Some("Initialized"));
                if !answered && ["LineDetector", "LineCross"].iter().any(|w| topic.contains(w)) && !old() {
                    fields.seen.push(Seen { by: topic.into(), label: "motion", on: true, brief: true });
                }
            }
            ("Width", Some(t)) if inside(n, "VideoEncoderConfiguration") => {
                if let Some((_, w)) = fields.profiles.last_mut() {
                    *w = t.parse().unwrap_or_default();
                }
            }
            ("Uri", Some(t)) if inside(n, "MediaUri") => fields.uri = Some(t.to_owned()),
            _ => {}
        }
    }
    Ok(fields)
}

#[cfg(test)]
mod tests {
    #[test]
    fn detectors_of_several_makers() {
        let message = |topic: &str, name: &str, value: &str| {
            format!(
                r#"<w:NotificationMessage><w:Topic>{topic}</w:Topic><w:Message><tt:Message><tt:Source><tt:SimpleItem Name="IsMotion" Value="true"/></tt:Source><tt:Data><tt:SimpleItem Name="{name}" Value="{value}"/></tt:Data></tt:Message></w:Message></w:NotificationMessage>"#
            )
        };
        let all = [
            message("tns1:RuleEngine/CellMotionDetector/Motion", "IsMotion", "true"),
            message("tns1:VideoSource/MotionAlarm", "State", "0"),
            message("tns1:RuleEngine/MyRuleDetector/PeopleDetect", "State", "true"),
            message("tns1:RuleEngine/MyRuleDetector/DogCatDetect", "State", "false"),
            message("tns1:VideoSource/GlobalSceneChange", "State", "true"),
            message("tns1:RuleEngine/CellMotionDetector/Motion", "Score", "87"),
            message("tns1:RuleEngine/LineDetector/Crossed", "ObjectId", "0"),
        ];
        let xml = format!(r#"<a xmlns:w="w" xmlns:tt="t">{}</a>"#, all.concat());
        let seen = super::parse(xml.as_bytes()).unwrap().seen;
        let seen: Vec<_> = seen.iter().map(|s| (s.label, s.on, s.brief)).collect();
        assert_eq!(
            seen,
            [("motion", true, false), ("motion", false, false), ("person", true, false), ("animal", false, false), ("motion", true, true)]
        );
    }

    #[test]
    fn refuses_entities_and_faults() {
        assert!(super::parse(br#"<!DOCTYPE a [<!ENTITY x "y">]><a>&x;</a>"#).is_err());
        assert!(super::parse(b"<Envelope><Body><Fault/></Body></Envelope>").is_err());
        assert!(super::parse(b"<a><b></a>").is_err());
        let nested = "<a>".repeat(100_000) + &"</a>".repeat(100_000);
        assert!(super::parse(nested.as_bytes()).is_err()); // and must not overflow the stack
    }
}
