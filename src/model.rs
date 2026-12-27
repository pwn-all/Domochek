//! Wire types. `web/src/lib/types.ts` is the other half of this contract: change both together.

use crate::recorder::channel;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Capability {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// number | bool | enum | text | stream | action. An action is a row of buttons: `options` are what it can be told
    /// to do, and it has no state.
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default)]
    pub writable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// Belongs to the device's own settings (sensitivity, child lock), not to everyday use.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub setting: bool,
}

impl Capability {
    pub fn number(id: &str, unit: &str) -> Self {
        Self {
            id: id.into(),
            name: None,
            kind: "number".into(),
            unit: (!unit.is_empty()).then(|| unit.into()),
            writable: false,
            min: None,
            max: None,
            step: None,
            options: vec![],
            setting: false,
        }
    }
    pub fn bool(id: &str) -> Self {
        Self { kind: "bool".into(), ..Self::number(id, "") }
    }
    /// `kind` is enum or action.
    pub fn list(id: &str, kind: &str, options: &[&str]) -> Self {
        Self { kind: kind.into(), options: options.iter().map(|s| s.to_string()).collect(), ..Self::number(id, "") }
    }
    pub fn writable(mut self) -> Self {
        self.writable = true;
        self
    }
    pub fn range(mut self, min: f64, max: f64) -> Self {
        (self.min, self.max) = (Some(min), Some(max));
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub adapter: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The adapter's stable identity of the physical device (unique per adapter).
    #[serde(skip_serializing, default)]
    pub key: String,
    /// Adapter-private settings: addresses, topics, passwords. Never sent to the browser.
    #[serde(skip_serializing, default)]
    pub config: Value,
    pub capabilities: Vec<Capability>,
    /// What a cubic metre costs, for a water or gas meter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<f64>,
    #[serde(default)]
    pub online: bool,
    /// Unix ms.
    #[serde(default)]
    pub last_seen: Option<i64>,
    #[serde(default)]
    pub state: Map<String, Value>,
}

impl Device {
    /// What every channel of this reading says: a second probe of the same device is called `leak_2`. The child lock of a thermostat is a
    /// switch too, but does not tell whether it heats.
    pub fn each(&self, cap: &str) -> impl Iterator<Item = &Value> {
        self.state.iter().filter(move |(k, _)| channel(k).0 == cap && !self.capabilities.iter().any(|c| c.id == **k && c.setting)).map(|(_, v)| v)
    }
    pub fn has(&self, cap: &str, value: bool) -> bool {
        self.each(cap).any(|v| *v == value)
    }
    /// What switches it as a whole: a switch for two lamps has `on` and `on_2`.
    pub fn switches(&self) -> impl Iterator<Item = &Capability> {
        self.capabilities.iter().filter(|c| c.writable && !c.setting && channel(&c.id).0 == "on")
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Need {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub secret: bool,
    #[serde(default)]
    pub optional: bool,
    /// A list, one entry in a line.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lines: bool,
    /// What the form starts with. A stored secret is only ever sent as `settings::MASK`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

/// Something discovery found and the user may add.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub key: String,
    pub adapter: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub capabilities: Vec<Capability>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<Need>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    /// Becomes `Device::config`; stays on the server.
    #[serde(skip_serializing, default)]
    pub config: Value,
}
