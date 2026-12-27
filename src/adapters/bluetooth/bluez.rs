//! Linux: BlueZ over D-Bus.
use super::{Bluetooth, Frame, decode::Advert, sensors::MOPEKA};
use crate::hub::Hub;
use anyhow::{Context, Result, ensure};
use bluer::{AdapterEvent, DeviceProperty, DiscoveryFilter, DiscoveryTransport, Session, UuidExt};
use futures_util::StreamExt;
use std::time::Duration;
use tokio::time::{Instant, timeout};

pub(super) const RADIO: &str = "Start BlueZ and turn on the hub's Bluetooth adapter.";
const NEAR: &str = "Bring the monitor closer to the hub and try again.";

/// Listens until the radio is gone.
pub(super) async fn scan(bluetooth: &Bluetooth, hub: &Hub) -> Result<()> {
    let open = async {
        let session = Session::new().await?;
        let radio = session.default_adapter().await?;
        ensure!(radio.is_powered().await?, RADIO);
        radio.set_discovery_filter(DiscoveryFilter { transport: DiscoveryTransport::Le, duplicate_data: true, ..Default::default() }).await?;
        let events = radio.discover_devices_with_changes().await?;
        Ok::<_, anyhow::Error>((radio, events))
    };
    let (radio, mut events) = timeout(Duration::from_secs(4), open).await??;
    bluetooth.radio.send_replace(Some(true));
    while let Some(event) = events.next().await {
        let AdapterEvent::DeviceAdded(address) = event else { continue };
        let Ok(device) = radio.device(address) else { continue };
        let Ok(Ok(said)) = timeout(Duration::from_secs(2), device.all_properties()).await else { continue };
        let (mut heard, mut near) = (Advert::default(), false);
        for p in said {
            match p {
                // BlueZ also enumerates cached devices, including devices no longer nearby.
                DeviceProperty::Rssi(_) => near = true,
                DeviceProperty::ManufacturerData(d) => heard.maker = d.into_iter().filter(|(_, d)| d.len() <= 255).collect(),
                DeviceProperty::ServiceData(d) => {
                    heard.service.extend(d.into_iter().filter(|(_, d)| d.len() <= 255).filter_map(|(id, d)| Some((id.as_u16()?, d))))
                }
                // Mopeka only names this service and says nothing in it.
                DeviceProperty::Uuids(ids) if ids.iter().any(|id| id.as_u16() == Some(MOPEKA)) => {
                    heard.service.entry(MOPEKA).or_default();
                }
                DeviceProperty::Name(name) => heard.name = name,
                _ => {}
            }
        }
        if near {
            bluetooth.receive(hub, Frame { at: Instant::now(), mac: address.0, heard });
        }
    }
    Ok(())
}

/// Connects to a device and reads the first of the wanted characteristics that it has.
pub(super) async fn read(address: &str, wanted: &[u128]) -> Result<Option<(u128, Vec<u8>)>> {
    let device = Session::new().await?.default_adapter().await?.device(address.parse()?)?;
    let read = async {
        if !device.is_connected().await? {
            device.connect().await?;
        }
        for service in device.services().await? {
            for c in service.characteristics().await? {
                let id = c.uuid().await?.as_u128();
                if wanted.contains(&id) {
                    return Ok::<_, anyhow::Error>(Some((id, c.read().await?)));
                }
            }
        }
        Ok(None)
    };
    let said = timeout(Duration::from_secs(24), read).await;
    let _ = timeout(Duration::from_secs(3), device.disconnect()).await;
    said.context(NEAR)?.context(NEAR)
}
