//! Installed packages, permission grants and process lifetime.
mod package;
mod rpc;
#[cfg(test)]
mod tests;

use crate::{
    hub::{Event, Hub},
    settings::MASK,
};
use anyhow::{Context, Result, ensure};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio::{
    sync::{Mutex as AsyncMutex, oneshot},
    task::JoinHandle,
};

#[derive(Clone, Deserialize, Serialize)]
pub struct Setting {
    id: String,
    label: String,
    #[serde(default)]
    secret: bool,
    #[serde(default)]
    optional: bool,
    #[serde(default)]
    default: Option<Value>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Manifest {
    pub id: String,
    name: String,
    version: String,
    api: u32,
    description: String,
    author: String,
    homepage: String,
    license: String,
    command: Vec<String>,
    permissions: Vec<String>,
    kinds: Vec<String>,
    #[serde(default)]
    settings: Vec<Setting>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginInfo {
    #[serde(flatten)]
    pub manifest: Manifest,
    pub enabled: bool,
    pub granted: Vec<String>,
    pub values: Map<String, Value>,
    pub status: &'static str,
    pub error: Option<String>,
    pub logs: Vec<String>,
}

impl PluginInfo {
    fn new(manifest: Manifest, enabled: bool, granted: Vec<String>, mut values: Map<String, Value>) -> Self {
        values.retain(|k, _| manifest.settings.iter().any(|s| &s.id == k));
        for s in &manifest.settings {
            if let Some(v) = &s.default {
                values.entry(&s.id).or_insert_with(|| v.clone());
            }
        }
        Self { manifest, enabled, granted, values, status: "stopped", error: None, logs: vec![] }
    }

    fn masked(&self) -> Self {
        let mut info = self.clone();
        for s in info.manifest.settings.iter_mut().filter(|s| s.secret) {
            s.default = None;
            if let Some(v) = info.values.get_mut(&s.id)
                && !v.is_null()
                && v != ""
            {
                *v = MASK.into();
            }
        }
        info
    }

    fn allowed(&self, p: &str) -> bool {
        self.granted.iter().any(|v| v == p)
    }

    fn validate(&self) -> Result<()> {
        ensure!(self.manifest.permissions == self.granted, "Review and approve the plugin permissions.");
        for s in &self.manifest.settings {
            let v = self.values.get(&s.id);
            ensure!(
                s.optional || v.is_some_and(|v| !v.is_null() && v.as_str().is_none_or(|s| !s.trim().is_empty())),
                "Fill in the required plugin settings."
            );
        }
        Ok(())
    }
}

type Info = Arc<Mutex<PluginInfo>>;
struct Worker {
    stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

pub struct Plugins {
    hub: Arc<Hub>,
    installed: Mutex<BTreeMap<String, Info>>,
    workers: AsyncMutex<BTreeMap<String, Worker>>,
    sandbox: bool,
}

impl Plugins {
    pub fn new(hub: Arc<Hub>) -> Arc<Self> {
        let mut installed = BTreeMap::new();
        let load = || -> Result<BTreeMap<String, Info>> {
            let db = hub.db.lock();
            let mut query = db.prepare("SELECT id,enabled,permissions,config FROM plugins")?;
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                let id: String = row.get(0)?;
                if !package::valid_id(&id) {
                    continue;
                }
                let Ok(m) = package::manifest(&hub.data_dir.join("plugins").join(&id)) else { continue };
                if m.id != id {
                    continue;
                }
                let g = serde_json::from_str(&row.get::<_, String>(2)?).unwrap_or_default();
                let values = serde_json::from_str(&row.get::<_, String>(3)?).unwrap_or_default();
                let enabled = row.get::<_, bool>(1)? && m.permissions == g;
                installed.insert(id, Arc::new(Mutex::new(PluginInfo::new(m, enabled, g, values))));
            }
            Ok(installed)
        };
        let installed = load().unwrap_or_else(|_| {
            tracing::error!("Could not load installed plugins.");
            BTreeMap::new()
        });
        Arc::new(Self {
            hub,
            installed: Mutex::new(installed),
            workers: AsyncMutex::default(),
            sandbox: std::env::var("DOMOCHEK_PLUGIN_SANDBOX").as_deref() != Ok("off"),
        })
    }

    fn get(&self, id: &str) -> Result<Info> {
        self.installed.lock().unwrap().get(id).cloned().context("Install the plugin first.")
    }

    pub fn list(&self) -> Vec<PluginInfo> {
        self.installed.lock().unwrap().values().map(|i| i.lock().unwrap().masked()).collect()
    }

    fn save(&self, i: PluginInfo) -> Result<Info> {
        self.hub.db.lock().execute(
            "INSERT OR REPLACE INTO plugins(id,enabled,permissions,config) VALUES(?,?,?,?)",
            params![i.manifest.id, i.enabled, serde_json::to_string(&i.granted)?, serde_json::to_string(&i.values)?],
        )?;
        let id = i.manifest.id.clone();
        let info = Arc::new(Mutex::new(i));
        self.installed.lock().unwrap().insert(id, info.clone());
        self.hub.emit(Event::Plugins);
        Ok(info)
    }

    async fn stop(workers: &mut BTreeMap<String, Worker>, id: &str) {
        if let Some(w) = workers.remove(id) {
            let _ = w.stop.send(());
            let _ = w.task.await;
        }
    }

    async fn start(&self, workers: &mut BTreeMap<String, Worker>, info: Info) -> Result<()> {
        let id = info.lock().unwrap().manifest.id.clone();
        let (stop, rx) = oneshot::channel();
        let (ready, wait) = oneshot::channel();
        let task = tokio::spawn(rpc::supervise(self.hub.clone(), info, self.sandbox, rx, ready));
        workers.insert(id, Worker { stop, task });
        wait.await.context("Restart the plugin.")?
    }

    pub async fn start_enabled(&self) {
        let mut workers = self.workers.lock().await;
        for i in self.list().into_iter().filter(|i| i.enabled) {
            let id = &i.manifest.id;
            if !workers.contains_key(id)
                && let Ok(info) = self.get(id)
            {
                let _ = self.start(&mut workers, info).await;
            }
        }
    }

    pub async fn install(&self, zip_bytes: impl AsRef<[u8]>) -> Result<PluginInfo> {
        let root = self.hub.data_dir.join("plugins");
        let bytes = zip_bytes.as_ref();
        ensure!(bytes.len() <= 52 * 1024 * 1024, "Upload a smaller plugin zip.");
        let bytes = bytes.to_vec();
        let stage = tokio::task::spawn_blocking(move || package::unpack(&root, bytes)).await.context("Retry installing the plugin.")??;
        let mut workers = self.workers.lock().await;
        let id = &stage.manifest.id;
        let old = self.get(id).ok().map(|i| i.lock().unwrap().clone());
        let mut next = PluginInfo::new(stage.manifest.clone(), false, vec![], Map::new());
        // Its secrets and permissions were given to somebody: a package of the same name from elsewhere starts from nothing.
        let known = |m: &Manifest| m.author == next.manifest.author && m.homepage == next.manifest.homepage;
        if old.as_ref().is_some_and(|o| !known(&o.manifest)) {
            next.error = Some("This version comes from another author. Look through it before you switch it on.".into());
        } else if let Some(old) = old {
            for s in &next.manifest.settings {
                if old.manifest.settings.iter().any(|o| o.id == s.id && o.secret == s.secret)
                    && let Some(v) = old.values.get(&s.id)
                {
                    next.values.insert(s.id.clone(), v.clone());
                }
            }
            if next.manifest.permissions.iter().all(|p| old.allowed(p)) {
                next.granted = next.manifest.permissions.clone();
                next.enabled = old.enabled && next.validate().is_ok();
            }
            if package::older(&next.manifest.version, &old.manifest.version) {
                next.enabled = false;
                next.error = Some(format!("This version is older than {}. Switch it on if that is what you want.", old.manifest.version));
            }
        }
        Self::stop(&mut workers, id).await;
        let target = self.hub.data_dir.join("plugins").join(id);
        let enabled = next.enabled;
        let put = stage.replace(&target).and_then(|()| self.save(next).or_else(|e| stage.rollback(&target).and(Err(e))));
        let info = match put {
            Ok(i) => i,
            Err(e) => {
                // The version that is there goes on running.
                if let Some(old) = self.get(id).ok().filter(|i| i.lock().unwrap().enabled) {
                    let _ = self.start(&mut workers, old).await;
                }
                return Err(e);
            }
        };
        if enabled {
            let _ = self.start(&mut workers, info.clone()).await;
        }
        Ok(info.lock().unwrap().masked())
    }

    pub async fn enable(&self, id: &str, approved_permissions: impl AsRef<[String]>) -> Result<()> {
        let mut workers = self.workers.lock().await;
        let mut i = self.get(id)?.lock().unwrap().clone();
        i.granted = approved_permissions.as_ref().to_vec();
        i.granted.sort();
        i.validate()?;
        Self::stop(&mut workers, id).await;
        i.enabled = true;
        i.error = None;
        let info = self.save(i)?;
        self.start(&mut workers, info).await
    }

    pub async fn disable(&self, id: &str) -> Result<()> {
        let mut workers = self.workers.lock().await;
        Self::stop(&mut workers, id).await;
        let mut i = self.get(id)?.lock().unwrap().clone();
        i.enabled = false;
        i.status = "stopped";
        i.error = None;
        self.save(i)?;
        Ok(())
    }

    pub async fn configure(&self, id: &str, values: Map<String, Value>) -> Result<()> {
        let mut workers = self.workers.lock().await;
        let mut i = self.get(id)?.lock().unwrap().clone();
        let secret = |k: &String| i.manifest.settings.iter().any(|s| s.id == *k && s.secret);
        // As everywhere: a secret goes only where it was given for, and another address, which is a text, may be somebody else's.
        if values.iter().any(|(k, v)| v.is_string() && !secret(k) && i.values.get(k) != Some(v)) {
            let kept = |(k, v): (&String, &Value)| secret(k) && *v != "" && !v.is_null() && values.get(k).is_none_or(|new| *new == MASK);
            ensure!(!i.values.iter().any(kept), "the settings have changed, enter the password again");
        }
        for (k, v) in values {
            let s = i.manifest.settings.iter().find(|s| s.id == k).context("Check the setting names.")?;
            ensure!(!v.is_array() && !v.is_object() && v.to_string().len() <= 8192, "Use a short setting value.");
            if !s.secret || v != MASK {
                i.values.insert(k, v);
            }
        }
        if i.enabled {
            i.validate()?;
        }
        Self::stop(&mut workers, id).await;
        let enabled = i.enabled;
        i.logs.clear();
        i.status = "stopped";
        i.error = None;
        let info = self.save(i)?;
        if enabled {
            self.start(&mut workers, info).await?;
        }
        Ok(())
    }

    pub async fn uninstall(&self, id: &str) -> Result<()> {
        let mut workers = self.workers.lock().await;
        self.get(id)?;
        Self::stop(&mut workers, id).await;
        // First of all it must not start again, whatever happens to the rest.
        self.hub.db.delete("plugins", id)?;
        self.installed.lock().unwrap().remove(id);
        self.hub.emit(Event::Plugins);
        for d in self.hub.devices().iter().filter(|d| d.adapter == format!("plugin:{id}")) {
            self.hub.remove_device(&d.id).await?;
        }
        for folder in ["plugins-data", "plugins"] {
            let path: PathBuf = self.hub.data_dir.join(folder).join(id);
            if let Err(e) = package::clear(&path) {
                tracing::warn!("{} is still there: {e}", path.display());
            }
        }
        Ok(())
    }

    pub async fn shutdown_all(&self) {
        let mut workers = self.workers.lock().await;
        let mut tasks = vec![];
        for (_, w) in std::mem::take(&mut *workers) {
            let _ = w.stop.send(());
            tasks.push(w.task);
        }
        for task in tasks {
            let _ = task.await;
        }
    }
}
