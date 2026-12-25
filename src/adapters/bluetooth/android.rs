//! Android gives Bluetooth to apps only: Radio.java listens and writes into the hub's standard input whether it can ("on",
//! "off") and what it hears: "54:48:E6:8F:80:A5 0201060E16D2FC…".
use super::{Frame, decode::Advert, sensors::MOPEKA};
#[cfg(target_os = "android")]
pub(super) use app::*;
use tokio::time::Instant;

#[cfg(target_os = "android")]
mod app {
    use super::super::Bluetooth;
    use crate::hub::Hub;
    use anyhow::{Result, bail};
    use tokio::sync::mpsc;

    pub const RADIO: &str = "Open the Domochek app on the hub: sensors need Android 12 or newer, Bluetooth switched on and your permission.";

    pub async fn scan(bluetooth: &Bluetooth, hub: &Hub) -> Result<()> {
        let (tx, mut rx) = mpsc::channel(64);
        // A thread of its own: tokio would wait for one more line before it lets the program end.
        std::thread::spawn(move || std::io::stdin().lines().map_while(Result::ok).all(|line| tx.blocking_send(line).is_ok()));
        while let Some(line) = rx.recv().await {
            match line.as_str() {
                "on" | "off" => _ = bluetooth.radio.send_replace(Some(line == "on")),
                _ => _ = super::frame(&line).map(|f| bluetooth.receive(hub, f)),
            }
        }
        Ok(())
    }

    // shortcut: the app only listens, let it connect when somebody needs an Airthings monitor without the internet.
    pub async fn read(_: &str, _: &[u128]) -> Result<Option<(u128, Vec<u8>)>> {
        bail!("A hub on Android cannot connect to an Airthings monitor. Add it through the internet.")
    }
}

pub(super) fn frame(line: &str) -> Option<Frame> {
    let (address, said) = line.split_once(' ')?;
    let mac = hex::decode(address.replace(':', "")).ok()?.try_into().ok()?;
    Some(Frame { at: Instant::now(), mac, heard: advert(&hex::decode(said).ok()?) })
}

/// As it comes through the air: length, type, content, and again; zeros fill the rest.
fn advert(mut d: &[u8]) -> Advert {
    let mut heard = Advert::default();
    while let Some((part, rest)) = d.split_first().and_then(|(len, rest)| rest.split_at_checked(*len as usize)) {
        d = rest;
        match part {
            [2 | 3, ids @ ..] if ids.as_chunks().0.contains(&MOPEKA.to_le_bytes()) => _ = heard.service.entry(MOPEKA).or_default(),
            [8 | 9, name @ ..] => heard.name = String::from_utf8_lossy(name).into(),
            [0x16, a, b, said @ ..] => _ = heard.service.insert(u16::from_le_bytes([*a, *b]), said.into()),
            [0xff, a, b, said @ ..] => _ = heard.maker.insert(u16::from_le_bytes([*a, *b]), said.into()),
            [] => break,
            _ => {}
        }
    }
    heard
}
