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
    /// What is in front of the camera, or no longer is, each with the lens that has seen it, as in `Profile::lens`.
    pub seen: Vec<(String, Seen)>,
    pub profiles: Vec<Profile>,
    pub uri: Option<String>,
}

#[derive(Default)]
pub(super) struct Profile {
    pub token: String,
    pub width: u32,
    /// The lens: a recorder or a camera with several of them lists the profiles of all.
    pub source: String,
    /// The settings of that lens, which have a name of their own.
    pub settings: String,
}
impl Profile {
    /// What events may call its lens. Both names are often the same number, so each keeps its kind.
    pub fn lens(&self) -> [String; 2] {
        [format!("source {}", self.source), format!("settings {}", self.settings)]
    }
}

pub(super) fn parse(data: &[u8]) -> Result<Fields> {
    ensure!(data.len() <= 1024 * 1024, CAMERA);
    // The parser refuses a DTD by default, so entities cannot expand.
    let doc = Document::parse(std::str::from_utf8(data).context(CAMERA)?).context(CAMERA)?;
    // No camera nests this deep, and looking around below would take for ever.
    ensure!(doc.descendants().all(|n| n.ancestors().nth(64).is_none()), CAMERA);
    let inside = |n: Node, tag: &str| n.ancestors().skip(1).any(|a| a.tag_name().name() == tag);
    let mut fields = Fields::default();
    for n in doc.descendants().filter(Node::is_element) {
        let text = n.text().map(str::trim).filter(|t| !t.is_empty());
        match (n.tag_name().name(), text) {
            ("Fault", _) => anyhow::bail!(CAMERA),
            ("Profiles", _) => {
                let Some(token) = n.attribute("token") else { continue };
                ensure!(!token.is_empty() && token.len() <= 256 && fields.profiles.len() < 128, CAMERA);
                fields.profiles.push(Profile { token: token.to_owned(), ..Default::default() });
            }
            ("XAddrs", Some(t)) if inside(n, "ProbeMatch") => fields.addresses.extend(t.split_whitespace().take(32).map(str::to_owned)),
            ("XAddr", Some(t)) if n.parent().is_some_and(|p| p.tag_name().name() == "Media") => fields.media = Some(t.to_owned()),
            ("XAddr", Some(t)) if n.parent().is_some_and(|p| p.tag_name().name() == "Events") => fields.events = Some(t.to_owned()),
            ("Address", Some(t)) if inside(n, "SubscriptionReference") => fields.subscription = Some(t.to_owned()),
            ("NotificationMessage", _) if !inside(n, "NotificationMessage") => {
                let topic = n.descendants().find(|x| x.tag_name().name() == "Topic").and_then(|x| x.text()).unwrap_or_default();
                let from = || n.descendants().filter(|x| x.tag_name().name() == "SimpleItem" && inside(*x, "Source"));
                let lens = from().find_map(|x| {
                    let kind = match x.attribute("Name")? {
                        "VideoSourceToken" | "Source" => "source",
                        "VideoSourceConfigurationToken" => "settings",
                        _ => return None,
                    };
                    Some(format!("{kind} {}", x.attribute("Value")?))
                });
                let lens = lens.unwrap_or_default();
                // Each region of the picture has a rule of its own, and one that is empty says nothing about the others.
                let rule = from().find(|x| x.attribute("Name") == Some("Rule")).and_then(|x| x.attribute("Value")).unwrap_or_default();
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
                        Some(label) => {
                            fields.seen.push((lens.clone(), Seen { by: format!("{topic} {name} {lens} {rule}"), label, on, brief: false }))
                        }
                        None => tracing::debug!("a camera event without a meaning here: {topic:?} {name:?}"),
                    }
                }
                // That a line was crossed is no state, so the message itself is the news.
                let old = || n.descendants().any(|x| x.attribute("PropertyOperation") == Some("Initialized"));
                if !answered && ["LineDetector", "LineCross"].iter().any(|w| topic.contains(w)) && !old() {
                    fields.seen.push((lens, Seen { by: topic.into(), label: "motion", on: true, brief: true }));
                }
            }
            ("Width", Some(t)) if inside(n, "VideoEncoderConfiguration") => {
                if let Some(p) = fields.profiles.last_mut() {
                    p.width = t.parse().unwrap_or_default();
                }
            }
            ("VideoSourceConfiguration", _) => {
                if let Some(p) = fields.profiles.last_mut() {
                    p.settings = n.attribute("token").unwrap_or_default().to_owned();
                }
            }
            ("SourceToken", Some(t)) if inside(n, "VideoSourceConfiguration") => {
                if let Some(p) = fields.profiles.last_mut() {
                    p.source = t.to_owned();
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
        let seen: Vec<_> = seen.iter().map(|(_, s)| (s.label, s.on, s.brief)).collect();
        assert_eq!(
            seen,
            [("motion", true, false), ("motion", false, false), ("person", true, false), ("animal", false, false), ("motion", true, true)]
        );
    }

    #[test]
    fn two_regions_of_one_picture_end_by_themselves() {
        let region = |rule: &str, on: bool| {
            format!(
                r#"<w:NotificationMessage><w:Topic>tns1:RuleEngine/FieldDetector/ObjectsInside</w:Topic><w:Message><tt:Message><tt:Source><tt:SimpleItem Name="VideoSourceConfigurationToken" Value="1"/><tt:SimpleItem Name="Rule" Value="{rule}"/></tt:Source><tt:Data><tt:SimpleItem Name="IsInside" Value="{on}"/></tt:Data></tt:Message></w:Message></w:NotificationMessage>"#
            )
        };
        let xml = format!(r#"<a xmlns:w="w" xmlns:tt="t">{}</a>"#, [region("Gate", true), region("Garden", false), region("Gate", false)].concat());
        let seen = super::parse(xml.as_bytes()).unwrap().seen;
        assert_eq!((seen.len(), seen[0].1.by == seen[2].1.by, seen[0].1.by == seen[1].1.by), (3, true, false));
    }

    #[test]
    fn refuses_entities_and_faults() {
        assert!(super::parse(br#"<!DOCTYPE a [<!ENTITY x "y">]><a>&x;</a>"#).is_err());
        assert!(super::parse(b"<Envelope><Body><Fault/></Body></Envelope>").is_err());
        assert!(super::parse(b"<a><b></a>").is_err());
        let nested = "<a>".repeat(100_000) + &"</a>".repeat(100_000);
        assert!(super::parse(nested.as_bytes()).is_err()); // and must not overflow the stack
        let items = r#"<SimpleItem Name="a">"#.repeat(20_000) + &"</SimpleItem>".repeat(20_000);
        let began = std::time::Instant::now();
        assert!(super::parse(format!("<NotificationMessage><Source>{items}</Source></NotificationMessage>").as_bytes()).is_err());
        assert!(began.elapsed().as_secs() < 2, "nor keep the hub busy");
    }
}
