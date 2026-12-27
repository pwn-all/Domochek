//! Newer versions: asked for at GitHub when an administrator wants to know, or once a day if the owner allows it. The hub has no right to
//! replace itself. It only leaves a word for a service of the system, which takes the latest release the way the first installation did.

use crate::hub::{Hub, now_ms};
use anyhow::{Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc, time::Duration};

// The tests stay at home.
const LATEST: &str = if cfg!(test) { "http://127.0.0.1:9/" } else { "https://api.github.com/repos/pwn-all/Domochek/releases/latest" };
/// Written by domochek-update.service, where the hub can only read.
const RESULT: &str = "/run/domochek-update/result";
const OURS: &str = env!("CARGO_PKG_VERSION");
const KEY: &str = "updates";
const DAY: i64 = 86_400_000;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Found {
    version: String,
    /// When GitHub was last heard.
    at: i64,
    /// The version there was a message about.
    told: String,
}

fn parts(version: &str) -> Option<[u32; 3]> {
    let all: Vec<u32> = version.split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    all.try_into().ok()
}
fn is_newer(version: &str) -> bool {
    parts(version) > parts(OURS)
}

/// The folder systemd makes for the hub. Only the unit of the installer asks for it, and that brings the service that watches it.
fn folder() -> Option<std::ffi::OsString> {
    std::env::var_os("RUNTIME_DIRECTORY")
}

pub fn shown(hub: &Hub) -> Result<Value> {
    shown_from(hub, folder().as_deref().map(Path::new), Path::new(RESULT))
}
fn shown_from(hub: &Hub, folder: Option<&Path>, result: &Path) -> Result<Value> {
    let found: Found = hub.db.get(KEY)?.unwrap_or_default();
    let result = std::fs::read_to_string(result).unwrap_or_default();
    let step = match result.trim() {
        _ if folder.is_some_and(|f| f.join("update").exists()) => "running",
        "" | "success" => "",
        "running" => "running",
        _ => "failed",
    };
    let how = if cfg!(target_os = "android") { "android" } else { folder.map_or("hand", |_| "here") };
    Ok(json!({ "current": OURS, "latest": found.version, "newer": is_newer(&found.version), "at": found.at, "how": how, "step": step }))
}

/// Asks GitHub now. It learns the address of the home and nothing else.
pub async fn look(hub: &Hub) -> Result<()> {
    look_at(hub, LATEST).await
}
async fn look_at(hub: &Hub, address: &str) -> Result<()> {
    // GitHub refuses whoever gives no name.
    let ask = hub.http.get(address).header("user-agent", "Domochek").header("accept", "application/vnd.github+json");
    let fetch = async { anyhow::Ok(ask.send().await?.error_for_status()?.json::<Value>().await?) };
    let release = fetch.await.map_err(|e| {
        tracing::warn!("looking for a newer version: {e:#}");
        anyhow!("GitHub cannot be reached")
    })?;
    let version = release["tag_name"].as_str().unwrap_or_default().trim_start_matches('v');
    ensure!(parts(version).is_some(), "GitHub names no version");
    let before: Found = hub.db.get(KEY)?.unwrap_or_default();
    hub.db.set(KEY, &Found { version: version.into(), at: now_ms(), ..before })
}

pub fn install(hub: &Hub) -> Result<()> {
    install_from(hub, folder().as_deref().map(Path::new))
}
fn install_from(hub: &Hub, folder: Option<&Path>) -> Result<()> {
    let found: Found = hub.db.get(KEY)?.unwrap_or_default();
    ensure!(is_newer(&found.version), "this is the latest version");
    let Some(folder) = folder else { bail!("this hub cannot update itself") };
    Ok(std::fs::write(folder.join("update"), "")?)
}

pub async fn run(hub: Arc<Hub>) {
    let mut tick = tokio::time::interval(Duration::from_secs(3600));
    loop {
        tick.tick().await;
        if let Err(e) = daily(&hub, LATEST).await {
            tracing::warn!("{e:#}");
        }
    }
}
async fn daily(hub: &Hub, address: &str) -> Result<()> {
    if !hub.settings().updates {
        return Ok(());
    }
    let found: Found = hub.db.get(KEY)?.unwrap_or_default();
    // Both ways: the clock may have been wrong when it was asked.
    if (now_ms() - found.at).abs() >= DAY {
        look_at(hub, address).await?;
    }
    let found: Found = hub.db.get(KEY)?.unwrap_or_default();
    if is_newer(&found.version) && found.told != found.version {
        hub.notify("info", &format!("Domochek {} is available", found.version), "Settings → Updates");
        hub.db.set(KEY, &Found { told: found.version.clone(), ..found })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db::Db, hub::new_id, settings::Settings};
    use axum::{Json, Router};
    use std::sync::Mutex;

    #[tokio::test]
    async fn a_newer_version_is_found_told_once_and_asked_for() {
        assert!(is_newer("999.0.0") && is_newer("0.10.0") && !is_newer(OURS) && !is_newer("0.1.1") && !is_newer("") && !is_newer("1.0.0-rc1"));
        let tag = Arc::new(Mutex::new(("v999.0.0", 0)));
        let says = tag.clone();
        let answer = move || async move {
            let mut now = says.lock().unwrap();
            now.1 += 1;
            Json(json!({ "tag_name": now.0 }))
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, Router::new().fallback(answer)).await });
        let dir = std::env::temp_dir().join(format!("domochek-updates-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (hub, result) = (Hub::new(Db::memory(), dir.clone()).unwrap(), dir.join("result"));
        let messages =
            || hub.db.lock().query_row("SELECT count(*) FROM notifications WHERE title LIKE '%999.0.0%'", [], |r| r.get::<_, i64>(0)).unwrap();
        let step = || shown_from(&hub, Some(&dir), &result).unwrap()["step"].clone();

        daily(&hub, &at).await.unwrap();
        assert_eq!(tag.lock().unwrap().1, 0, "nobody has allowed it");
        assert!(install_from(&hub, Some(&dir)).is_err(), "nothing newer is known");
        hub.save_settings(Settings { updates: true, ..Default::default() }).unwrap();
        for _ in 0..2 {
            daily(&hub, &at).await.unwrap();
        }
        assert_eq!((tag.lock().unwrap().1, messages()), (1, 1), "once a day, and one message");
        let shown = shown_from(&hub, None, &result).unwrap();
        assert_eq!((&shown["latest"], &shown["newer"], &shown["how"]), (&json!("999.0.0"), &json!(true), &json!("hand")));
        assert_eq!(install_from(&hub, None).unwrap_err().to_string(), "this hub cannot update itself");

        assert_eq!(step(), "");
        install_from(&hub, Some(&dir)).unwrap();
        assert_eq!(step(), "running", "the service has not seen it yet");
        std::fs::remove_file(dir.join("update")).unwrap();
        for (written, meant) in [("running\n", "running"), ("exit-code\n", "failed"), ("success\n", "")] {
            std::fs::write(&result, written).unwrap();
            assert_eq!(step(), meant);
        }
        tag.lock().unwrap().0 = "../evil";
        assert!(look_at(&hub, &at).await.is_err());
        assert_eq!(look(&hub).await.unwrap_err().to_string(), "GitHub cannot be reached");
        assert_eq!(shown_from(&hub, None, &result).unwrap()["latest"], "999.0.0", "what was found stays");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
