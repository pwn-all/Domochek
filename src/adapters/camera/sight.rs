//! What cameras see, whatever their makers call it, and for how long.
use crate::{footage::SEEN, hub::Hub, model::Device};
use serde_json::json;
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::time::{Instant, sleep};

/// A detector that says “yes” and then nothing more has been forgotten by its camera.
const FORGOTTEN: Duration = Duration::from_secs(5 * 60);
/// A press of the bell or a crossed line is over as soon as it has happened.
const MOMENT: Duration = Duration::from_secs(10);

/// Makers name their detectors as they like; these words are in all the names seen so far.
const WORDS: [(&str, &[&str]); 6] = [
    ("person", &["people", "person", "human", "face"]),
    ("vehicle", &["vehicle", "iscar", "licenseplate"]),
    ("animal", &["dogcat", "dog_cat", "animal", "ispet", "petdetect"]),
    ("package", &["package"]),
    ("doorbell", &["visitor", "doorbell", "ringdetector"]),
    (
        "motion",
        &[
            "motion",
            "vmd",
            "objectsinside",
            "objectdetect",
            "objectanalytics",
            "movedetect",
            "wanderdetect",
            "linedetect",
            "linecross",
            "crossline",
            "crossregion",
            "fielddetect",
            "intrusion",
            "regionentrance",
            "regionexiting",
        ],
    ),
];

/// `name` is the more exact of the two: the data of an ONVIF topic, the target of a rule.
pub fn label(topic: &str, name: &str) -> Option<&'static str> {
    let text = format!("{topic} {name}").to_lowercase();
    if text.contains("tamper") {
        return None;
    }
    let find = |text: &str| WORDS.iter().find(|(_, w)| w.iter().any(|w| text.contains(w))).map(|(label, _)| *label);
    find(&name.to_lowercase()).filter(|l| *l != "motion").or_else(|| find(&text))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    /// The detector or the event. Several may see the same thing, and its “no” ends all that it has said.
    pub by: String,
    /// One of `SEEN`.
    pub label: &'static str,
    pub on: bool,
    /// Nobody will say when it is over.
    pub brief: bool,
}

struct Held {
    device: String,
    by: String,
    label: &'static str,
    until: Instant,
}

/// Everything that is in front of some cameras right now.
pub struct Sight {
    hub: Arc<Hub>,
    held: Mutex<Vec<Held>>,
}

impl Sight {
    pub fn new(hub: &Arc<Hub>, devices: &[Device]) -> Self {
        // What was there before a restart may have left unseen.
        let left = |d: &Device, label: &str| d.kind == "camera" && d.state.get(label) == Some(&json!(true));
        let until = Instant::now() + MOMENT;
        let held = devices.iter().flat_map(|d| {
            SEEN.into_iter().filter(move |l| left(d, l)).map(move |label| Held { device: d.id.clone(), by: "before".into(), label, until })
        });
        Self { hub: hub.clone(), held: Mutex::new(held.collect()) }
    }

    pub fn says(&self, device: &str, seen: Seen) {
        let mut labels = vec![seen.label];
        {
            let mut held = self.held.lock().unwrap();
            held.retain(|h| {
                let over = h.device == device && h.by == seen.by && (!seen.on || h.label == seen.label);
                if over && h.label != seen.label {
                    labels.push(h.label);
                }
                !over
            });
            if seen.on && held.len() < 500 && seen.by.len() < 1000 {
                let until = Instant::now() + if seen.brief || seen.label == "doorbell" { MOMENT } else { FORGOTTEN };
                held.push(Held { device: device.into(), by: seen.by, label: seen.label, until });
            }
        }
        labels.into_iter().for_each(|l| self.tell(device, l));
    }

    fn tell(&self, device: &str, label: &'static str) {
        let on = self.held.lock().unwrap().iter().any(|h| h.device == device && h.label == label);
        self.hub.noticed(device, "camera", label, on);
    }

    /// Those who told about these have fallen silent. What nobody else sees now is over in a moment.
    pub fn silent(&self, labels: &HashSet<&'static str>) {
        let soon = Instant::now() + MOMENT;
        self.held.lock().unwrap().iter_mut().filter(|h| labels.contains(h.label)).for_each(|h| h.until = h.until.min(soon));
    }

    /// Ends what nobody says the end of. Never returns.
    pub async fn fade(&self) {
        loop {
            sleep(Duration::from_secs(1)).await;
            let now = Instant::now();
            let over: Vec<Held> = self.held.lock().unwrap().extract_if(.., |h| h.until <= now).collect();
            over.iter().for_each(|h| self.tell(&h.device, h.label));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    #[tokio::test(start_paused = true)]
    async fn a_bell_rings_once_and_motion_outlives_the_person() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let d = json!({"id": "cam", "name": "Cam", "key": "cam", "kind": "camera", "adapter": "camera", "capabilities": [], "state": {}});
        hub.insert_for_test(serde_json::from_value(d).unwrap());
        let is = |label: &str| hub.device("cam").unwrap().state[label] == true;
        let sight = Sight::new(&hub, &hub.devices());
        let says = |by: &str, label, on| sight.says("cam", Seen { by: by.into(), label, on, brief: false });
        let test = async {
            says("visitor", "doorbell", true);
            let sees = || hub.device("cam").unwrap().capabilities.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
            assert_eq!(sees(), ["doorbell"], "a bell notices nobody");
            says("md", "motion", true);
            says("people", "person", true);
            says("face", "person", false);
            assert!(is("doorbell") && is("motion") && is("person"), "one detector does not deny what another one sees");
            says("people", "person", false);
            assert!(!is("person") && is("motion"));
            sleep(Duration::from_secs(12)).await;
            assert!(!is("doorbell") && is("motion"), "a press is over by itself");
            says("event", "person", true);
            says("event", "vehicle", true);
            says("md", "motion", false);
            assert!(is("motion") && is("person") && is("vehicle"));
            says("event", "person", false);
            assert!(!is("motion") && !is("person") && !is("vehicle"));
            says("md", "motion", true);
            sleep(Duration::from_secs(302)).await;
            assert!(!is("motion"));
            says("md", "motion", true);
            says("topic", "person", true);
            sight.silent(&HashSet::from(["person"]));
            sleep(Duration::from_secs(12)).await;
            assert!(!is("person") && is("motion"), "the one who saw the person has gone");
        };
        tokio::select! { _ = sight.fade() => {}, _ = test => {} }
        // After a restart nobody remembers who said it.
        let sight = Sight::new(&hub, &hub.devices());
        tokio::select! { _ = sight.fade() => {}, _ = sleep(Duration::from_secs(12)) => {} }
        assert!(!is("motion"));
    }

    #[tokio::test(start_paused = true)]
    async fn who_has_left_does_not_bring_back_a_camera_that_is_away() {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let caps = json!([{"id": "person", "type": "bool"}, {"id": "motion", "type": "bool"}]);
        let state = json!({"person": true, "motion": true});
        let d = json!({"id": "cam", "name": "Cam", "key": "cam", "kind": "camera", "adapter": "camera", "capabilities": caps, "state": state, "lastSeen": 5});
        hub.insert_for_test(serde_json::from_value(d).unwrap());
        let sight = Sight::new(&hub, &hub.devices());
        tokio::select! { _ = sight.fade() => {}, _ = sleep(Duration::from_secs(12)) => {} }
        let d = hub.device("cam").unwrap();
        assert_eq!((d.state["person"].clone(), d.state["motion"].clone()), (json!(false), json!(false)));
        assert_eq!((d.online, d.last_seen), (false, Some(5)));
        sight.says("cam", Seen { by: "people".into(), label: "person", on: true, brief: false });
        assert!(hub.device("cam").unwrap().online, "now it has spoken itself");
    }

    #[test]
    fn names_of_many_makers() {
        for (topic, name, expected) in [
            ("tns1:RuleEngine/MyRuleDetector/Visitor", "State", Some("doorbell")),
            ("tns1:RuleEngine/MyRuleDetector/VehicleDetect", "State", Some("vehicle")),
            ("tns1:RuleEngine/MyRuleDetector/FaceDetect", "State", Some("person")),
            ("tns1:RuleEngine/MyRuleDetector/Package", "State", Some("package")),
            ("tns1:RuleEngine/CellMotionDetector/People", "IsPeople", Some("person")),
            ("tns1:RuleEngine/TPSmartEventDetector/TPSmartEvent", "IsPet", Some("animal")),
            ("tns1:RuleEngine/TPSmartEventDetector/TPSmartEvent", "IsVehicle", Some("vehicle")),
            ("tns1:RuleEngine/TPSmartEventDetector/TPSmartEvent", "IsPackageDeliver", Some("package")),
            ("tns1:RuleEngine/TPSmartEventDetector/TPSmartEvent", "IsLineCross", Some("motion")),
            ("tns1:RuleEngine/TPSmartEventDetector/TPSmartEvent", "IsIntrusion", Some("motion")),
            ("tns1:RuleEngine/CellMotionDetector/Tamper", "IsTamper", None),
            ("tns1:RuleEngine/tnsajax:RingDetector/Detection", "State", Some("doorbell")),
            ("tns1:RuleEngine/tnsajax:LineDetector/Crossing", "State", Some("motion")),
            ("tns1:RuleEngine/tnsajax:ObjectDetector/Detection", "State", Some("motion")),
            ("tns1:RuleEngine/ObjectDetection/Object", "State", Some("motion")),
            ("tns1:UserAlarm/IVA/HumanShapeDetect", "State", Some("person")),
            ("tnsaxis:CameraApplicationPlatform/VMD/Camera1Profile1", "active", Some("motion")),
            ("tnsaxis:CameraApplicationPlatform/ObjectAnalytics/Device1Scenario1", "active", Some("motion")),
            ("tns1:VideoSource/ImageTooDark/ImagingService", "State", None),
            ("tns1:Device/Trigger/DigitalInput", "LogicalState", None),
        ] {
            assert_eq!(label(topic, name), expected, "{topic} {name}");
        }
    }
}
