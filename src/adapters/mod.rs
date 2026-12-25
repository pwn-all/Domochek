//! Every protocol is one `Adapter`: find → pair → read and control. Plugins implement the same
//! contract out of process (`plugin.rs`), so the rest of the hub cannot tell them apart.

use crate::{
    hub::Hub,
    model::{Candidate, Capability, Device},
};
use async_trait::async_trait;
use serde_json::{Map, Value};
use std::sync::Arc;
use tokio::sync::mpsc::Sender;

#[cfg(feature = "bluetooth")]
pub mod bluetooth;
pub mod camera;
pub mod demo;
pub mod homeassistant;
pub mod makers;
pub mod mqtt;
pub mod pins;
pub mod plugin;
pub mod shelly;

/// What a driven gate or shutter says and can be told, for adapters that know more than its position.
pub fn driven(stop: bool) -> [Capability; 2] {
    let actions: &[&str] = if stop { &["open", "stop", "close"] } else { &["open", "close"] };
    [
        Capability::list("status", "enum", &["open", "closed", "opening", "closing", "stopped"]),
        Capability::list("action", "action", actions).writable(),
    ]
}

#[async_trait]
pub trait Adapter: Send + Sync {
    /// Stable id, stored in `Device::adapter`.
    fn id(&self) -> &str;

    /// Transport the user picks in the "add device" flow: network | internet | bluetooth | mqtt | homeassistant | demo |
    /// plugin:<id>.
    fn transport(&self) -> &str;

    /// Long-running work (connections, scanning). Spawned once at start-up; must reconnect by itself
    /// and must return only when there is nothing left to do. Settings changes arrive via
    /// `hub.settings_changed()`.
    async fn run(self: Arc<Self>, _hub: Arc<Hub>) {}

    /// Report what can be added. Called with a ~12 s deadline and cancelled by dropping the future.
    async fn discover(&self, hub: &Arc<Hub>, kind: Option<&str>, found: Sender<Candidate>) -> anyhow::Result<()>;

    /// Turn a candidate plus the user's answers to `needs` into a working device: verify the
    /// connection and fill in the real `capabilities` and `config`. Errors are shown to the user.
    async fn pair(&self, _hub: &Arc<Hub>, candidate: Candidate, _answers: Map<String, Value>) -> anyhow::Result<Candidate> {
        Ok(candidate)
    }

    /// How long `pair` may take.
    fn patience(&self) -> std::time::Duration {
        std::time::Duration::from_secs(30)
    }

    /// A device exists (start-up or just paired): begin feeding its state through `hub.report`.
    async fn attach(&self, _hub: &Arc<Hub>, _device: &Device) -> anyhow::Result<()> {
        Ok(())
    }

    /// The device was removed: stop all work for it.
    async fn detach(&self, _hub: &Arc<Hub>, _device: &Device) {}

    /// Set a writable capability. The hub has already checked that it exists, is writable and is in
    /// range. The new state must come back through `hub.report`, not be assumed here.
    async fn command(&self, hub: &Arc<Hub>, device: &Device, capability: &str, value: &Value) -> anyhow::Result<()>;

    /// Current JPEG frame, for cameras.
    async fn snapshot(&self, _hub: &Arc<Hub>, _device: &Device) -> anyhow::Result<Vec<u8>> {
        anyhow::bail!("this device has no camera")
    }

    /// An MP4 of what the camera sees from now on, `sec` seconds long.
    async fn clip(&self, _hub: &Arc<Hub>, _device: &Device, _sec: u32) -> anyhow::Result<Vec<u8>> {
        anyhow::bail!("this camera has no video to record")
    }

    /// WebRTC: SDP offer in, SDP answer out, for cameras.
    async fn webrtc(&self, _hub: &Arc<Hub>, _device: &Device, _offer: String) -> anyhow::Result<String> {
        anyhow::bail!("live video is not available for this camera")
    }
}
