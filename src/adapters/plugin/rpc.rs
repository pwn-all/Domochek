use super::{Info, PluginInfo, package};
use crate::{
    adapters::Adapter,
    hub::{Allowance, Event, Hub, new_id, now_ms},
    model::{Candidate, Device},
};
use anyhow::{Context, Result, bail, ensure};
use async_trait::async_trait;
use serde_json::{Map, Value, json};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader},
    sync::{Notify, mpsc, oneshot},
    task::JoinSet,
    time::{Instant, sleep, timeout},
};

const LIMIT: usize = 1024 * 1024;
const RESTART: &str = "The plugin stopped responding. Check its settings and try again.";
const INVALID: &str = "Check the plugin's API version and response format.";

struct Search {
    found: mpsc::Sender<Candidate>,
    remaining: usize,
}

struct Rpc {
    id: String,
    info: Info,
    outgoing: mpsc::Sender<Vec<u8>>,
    pending: Mutex<HashMap<String, oneshot::Sender<Result<Value>>>>,
    searches: Mutex<HashMap<String, Search>>,
    stalled: Notify,
    secrets: Mutex<HashSet<String>>,
    allowance: Mutex<Allowance>,
}

fn device(d: &Device) -> Value {
    json!({"id":d.id,"key":d.key,"name":d.name,"kind":d.kind,"config":d.config})
}

impl Rpc {
    fn send(&self, msg: Value) -> Result<()> {
        let mut bytes = serde_json::to_vec(&msg)?;
        // What names all devices, the first message and the answer to `devices`, is as long as there are many of them.
        ensure!(bytes.len() <= LIMIT || msg["method"] == "initialize" || msg["result"].is_array(), "Reduce the size of the plugin message.");
        bytes.push(b'\n');
        self.outgoing.try_send(bytes).map_err(|_| anyhow::anyhow!("The plugin is busy. Try again."))
    }

    async fn call(&self, method: &str, params: Value) -> Result<Value> {
        let id = new_id();
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self.pending.lock().unwrap();
            pending.retain(|_, tx| !tx.is_closed());
            ensure!(pending.len() < 32, "The plugin is busy. Try again.");
            pending.insert(id.clone(), tx);
        }
        self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))?;
        let result = timeout(Duration::from_secs(if method == "pair" { 20 } else { 8 }), rx).await;
        self.pending.lock().unwrap().remove(&id);
        if result.is_err() {
            self.stalled.notify_one();
        }
        result.context(RESTART)?.context(RESTART)?
    }

    fn candidate(&self, mut value: Value) -> Result<Candidate> {
        let obj = value.as_object_mut().context(INVALID)?;
        obj.insert("adapter".into(), self.id.clone().into());
        let mut c: Candidate = serde_json::from_value(value).map_err(|_| anyhow::anyhow!(INVALID))?;
        c.device_id = None;
        ensure!(!c.key.is_empty() && c.key.len() <= 512 && c.capabilities.len() <= 256 && c.needs.len() <= 64, INVALID);
        Ok(c)
    }

    fn protect(&self, value: &Value) {
        match value {
            Value::String(v) if !v.is_empty() => {
                let mut secrets = self.secrets.lock().unwrap();
                // When the redaction set fills, redact all subsequent log lines.
                if secrets.len() >= 512 || v.len() > 8192 {
                    secrets.insert(String::new());
                } else {
                    secrets.insert(v.clone());
                }
            }
            Value::Object(obj) => {
                for v in obj.values() {
                    self.protect(v);
                }
            }
            Value::Array(items) => {
                for v in items {
                    self.protect(v);
                }
            }
            _ => {}
        }
    }

    /// Without a limit a plugin could push the events of the house, and the hub's own lines in the log, aside.
    fn may(&self, what: &str, most: u32) -> bool {
        self.allowance.lock().unwrap().take(what, now_ms(), most)
    }

    fn log(&self, hub: &Hub, line: &str) {
        if !self.may("log", 600) {
            return;
        }
        let mut i = self.info.lock().unwrap();
        let safe: String = if line.len() > 8192 || self.secrets.lock().unwrap().iter().any(|v| line.contains(v)) {
            "[redacted]".into()
        } else {
            line.chars().filter(|c| !c.is_control()).take(512).collect()
        };
        tracing::info!(plugin=%self.id,"{safe}");
        if i.logs.len() == 50 {
            i.logs.remove(0);
        }
        i.logs.push(safe);
        hub.emit(Event::Plugins);
    }

    fn receive(&self, hub: &Arc<Hub>, msg: Value, jobs: &mut JoinSet<()>) -> Result<()> {
        ensure!(msg["jsonrpc"] == "2.0", INVALID);
        let id = msg.get("id");
        let Some(method) = msg["method"].as_str() else {
            if let Some(id) = id.and_then(Value::as_str)
                && let Some(tx) = self.pending.lock().unwrap().remove(id)
            {
                let _ = tx.send(msg.get("result").cloned().context("The plugin could not complete the request. Check the device and settings."));
            }
            return Ok(());
        };
        let p = &msg["params"];
        let target = p["deviceId"].as_str().unwrap_or_default();
        let own = hub.device(target).is_some_and(|d| d.adapter == self.id);
        let allowed = |s| self.info.lock().unwrap().allowed(s);
        if let Some(id) = id {
            ensure!(id.is_string() || id.is_number(), INVALID);
            let result = match method {
                "devices" => {
                    let all = allowed("control") || allowed("events");
                    Some(json!(hub.devices().into_iter().filter(|d| all || d.adapter == self.id).collect::<Vec<_>>()))
                }
                "notify" if allowed("notify") => {
                    let level = p["level"].as_str().unwrap_or("info");
                    if let (Some(title), Some(body)) = (p["title"].as_str(), p["body"].as_str())
                        && matches!(level, "info" | "warning" | "alarm")
                        && title.len() <= 256
                        && body.len() <= 4096
                        && self.may("notify", 20)
                    {
                        // Nobody shall take the words of a plugin for those of the hub.
                        let name: String = self.info.lock().unwrap().manifest.name.chars().take(40).collect();
                        hub.notify(level, &format!("{name}: {title}"), body);
                        Some(Value::Null)
                    } else {
                        None
                    }
                }
                "control" if (own || allowed("control")) && jobs.len() < 8 => {
                    let (hub, out, id, p, me) = (hub.clone(), self.outgoing.clone(), id.clone(), p.clone(), self.id.clone());
                    // The command can be routed back to this same process.
                    jobs.spawn(async move {
                        let text = |k: &str| p[k].as_str().unwrap_or_default();
                        let ok = hub.command_for(&me, "", "plugin", text("deviceId"), text("capability"), p["value"].clone()).await.is_ok();
                        if let Ok(mut bytes) = serde_json::to_vec(&reply(id, ok.then_some(Value::Null))) {
                            bytes.push(b'\n');
                            let _ = out.try_send(bytes);
                        }
                    });
                    return Ok(());
                }
                _ => None,
            };
            // Whoever asks without reading what comes gets no answer, but that is no crash.
            let _ = self.send(reply(id.clone(), result));
            return Ok(());
        }
        // More than any device has to say, and less than would keep the hub from everything else.
        if ["state", "online", "capabilities"].contains(&method) && !self.may(method, if method == "state" { 1200 } else { 60 }) {
            return Ok(());
        }
        match method {
            "candidate" => {
                let session = p["session"].as_str().unwrap_or_default();
                if let Some(search) = self.searches.lock().unwrap().get_mut(session)
                    && search.remaining > 0
                {
                    search.remaining -= 1;
                    let _ = search.found.try_send(self.candidate(p["candidate"].clone())?);
                }
            }
            "state" if own => {
                if let Some(values) = p["values"].as_object() {
                    hub.report(target, values.iter().filter(|(_, v)| !v.is_array() && !v.is_object()).map(|(k, v)| (k.clone(), v.clone())).collect());
                }
            }
            "online" if own => {
                if let Some(online) = p["online"].as_bool() {
                    hub.set_online(target, online);
                }
            }
            "capabilities" if own => {
                if p["capabilities"].as_array().is_some_and(|a| a.len() <= 256)
                    && let Ok(caps) = serde_json::from_value(p["capabilities"].clone())
                {
                    hub.redefine(target, Some(caps), None)?;
                }
            }
            "log" => {
                if let Some(line) = p["message"].as_str() {
                    let level = match p["level"].as_str() {
                        Some("warn" | "warning") => "warning",
                        Some("error") => "error",
                        Some("debug") => "debug",
                        _ => "info",
                    };
                    self.log(hub, &format!("[{level}] {line}"));
                }
            }
            _ => {}
        }
        Ok(())
    }

    async fn read(&self, hub: &Arc<Hub>, input: impl AsyncRead + Unpin, stderr: bool) -> Result<()> {
        let mut input = BufReader::new(input);
        let mut jobs = JoinSet::new();
        loop {
            let mut buf = Vec::new();
            let n = (&mut input).take((LIMIT + 2) as u64).read_until(b'\n', &mut buf).await?;
            if n == 0 {
                if stderr {
                    std::future::pending::<()>().await;
                }
                bail!(RESTART)
            }
            ensure!(n <= LIMIT + 1, INVALID);
            if stderr {
                self.log(hub, &String::from_utf8_lossy(&buf));
            } else {
                while jobs.try_join_next().is_some() {}
                self.receive(hub, serde_json::from_slice(&buf)?, &mut jobs)?;
            }
        }
    }
}

fn reply(id: Value, result: Option<Value>) -> Value {
    match result {
        Some(value) => json!({"jsonrpc":"2.0","id":id,"result":value}),
        None => json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":"Check permissions and request parameters."}}),
    }
}

#[async_trait]
impl Adapter for Rpc {
    fn id(&self) -> &str {
        &self.id
    }
    fn transport(&self) -> &str {
        &self.id
    }

    async fn discover(&self, _: &Arc<Hub>, kind: Option<&str>, found: mpsc::Sender<Candidate>) -> Result<()> {
        let session = new_id();
        {
            let mut searches = self.searches.lock().unwrap();
            searches.retain(|_, s| !s.found.is_closed());
            ensure!(searches.len() < 16, "Try searching again in a moment.");
            searches.insert(session.clone(), Search { found, remaining: 128 });
        }
        let result = self.call("discover", json!({"kind":kind,"session":session})).await;
        self.searches.lock().unwrap().remove(&session);
        result.map(drop)
    }

    async fn pair(&self, _: &Arc<Hub>, c: Candidate, answers: Map<String, Value>) -> Result<Candidate> {
        for n in c.needs.iter().filter(|n| n.secret) {
            if let Some(value) = answers.get(&n.id) {
                self.protect(value);
            }
        }
        let mut candidate = json!(c);
        candidate["config"] = c.config;
        self.candidate(self.call("pair", json!({"candidate":candidate,"answers":answers})).await?)
    }

    async fn attach(&self, _: &Arc<Hub>, d: &Device) -> Result<()> {
        ensure!(d.adapter == self.id, INVALID);
        self.protect(&d.config);
        self.call("attach", json!({"device":device(d)})).await.map(drop)
    }

    async fn detach(&self, _: &Arc<Hub>, d: &Device) {
        if d.adapter == self.id {
            let _ = self.call("detach", json!({"device":device(d)})).await;
        }
    }

    async fn command(&self, _: &Arc<Hub>, d: &Device, cap: &str, value: &Value) -> Result<()> {
        ensure!(d.adapter == self.id, INVALID);
        self.call("command", json!({"device":device(d),"capability":cap,"value":value})).await.map(drop)
    }
}

fn status(hub: &Hub, info: &Info, state: &'static str, error: Option<&str>) {
    let mut i = info.lock().unwrap();
    i.status = state;
    i.error = error.map(str::to_string);
    hub.emit(Event::Plugins);
}

type Ready = oneshot::Sender<Result<()>>;

pub(super) async fn supervise(hub: Arc<Hub>, info: Info, sandbox: bool, mut stop: oneshot::Receiver<()>, ready: Ready) {
    let i = info.lock().unwrap().clone();
    let mut ready = Some(ready);
    if let Err(e) = i.validate() {
        status(&hub, &info, "failed", Some(&e.to_string()));
        if let Some(tx) = ready.take() {
            let _ = tx.send(Err(e));
        }
        return;
    }
    if sandbox {
        let mut probe = i.manifest.clone();
        probe.command = vec!["/usr/bin/true".into()];
        let ok = async {
            let (mut cmd, _) = package::command(&hub.data_dir, &probe, true)?;
            let ok = cmd.stderr(Stdio::null()).status().await?.success();
            Ok::<_, anyhow::Error>(ok)
        };
        if !matches!(timeout(Duration::from_secs(3), ok).await, Ok(Ok(true))) {
            status(&hub, &info, "failed", Some(package::SANDBOX_ERROR));
            if let Some(tx) = ready.take() {
                let _ = tx.send(Err(anyhow::anyhow!(package::SANDBOX_ERROR)));
            }
            return;
        }
    }
    let mut crashes = VecDeque::new();
    loop {
        let stopped = run(&hub, &info, &i, sandbox, &mut stop, &mut ready).await.unwrap_or(false);
        hub.remove_adapter(&format!("plugin:{}", i.manifest.id));
        if stopped {
            break;
        }
        status(&hub, &info, "failed", Some(RESTART));
        if let Some(tx) = ready.take() {
            let _ = tx.send(Err(anyhow::anyhow!(RESTART)));
        }
        let now = Instant::now();
        crashes.retain(|t| now.duration_since(*t) < Duration::from_secs(600));
        crashes.push_back(now);
        if crashes.len() >= 5 {
            hub.notify("warning", &format!("Plugin {} stopped", i.manifest.id), "Five crashes in ten minutes. Check the plugin and enable it again.");
            return;
        }
        let delay = if cfg!(test) { Duration::from_millis(10) } else { Duration::from_secs(1) };
        tokio::select! {
            _ = &mut stop => break,
            _ = sleep(delay * (1 << (crashes.len()-1))) => {}
        }
    }
    status(&hub, &info, "stopped", None);
}

async fn run(
    hub: &Arc<Hub>,
    info: &Info,
    i: &PluginInfo,
    sandbox: bool,
    stop: &mut oneshot::Receiver<()>,
    ready: &mut Option<Ready>,
) -> Result<bool> {
    let (mut cmd, data) = package::command(&hub.data_dir, &i.manifest, sandbox)?;
    let mut child = cmd.spawn()?;
    let pid = child.id().context(RESTART)? as i32;
    let mut stdin = child.stdin.take().context(RESTART)?;
    let stdout = child.stdout.take().context(RESTART)?;
    let stderr = child.stderr.take().context(RESTART)?;
    let (outgoing, mut rx) = mpsc::channel::<Vec<u8>>(32);
    let rpc = Arc::new(Rpc {
        id: format!("plugin:{}", i.manifest.id),
        info: info.clone(),
        outgoing,
        pending: Mutex::default(),
        searches: Mutex::default(),
        stalled: Notify::new(),
        secrets: Mutex::default(),
        allowance: Mutex::default(),
    });
    let writer = async {
        while let Some(bytes) = rx.recv().await {
            stdin.write_all(&bytes).await?;
        }
        Ok::<_, std::io::Error>(())
    };
    let mut events = hub.events.subscribe();
    let lifecycle = async {
        for setting in i.manifest.settings.iter().filter(|s| s.secret) {
            if let Some(v) = i.values.get(&setting.id) {
                rpc.protect(v);
            }
        }
        let devices: Vec<_> = hub
            .devices()
            .iter()
            .filter(|d| d.adapter == rpc.id)
            .map(|d| {
                rpc.protect(&d.config);
                device(d)
            })
            .collect();
        rpc.call("initialize", json!({"api":1,"lang":hub.settings().lang,"settings":i.values,"dataDir":data,"devices":devices})).await?;
        hub.add_adapter(rpc.clone());
        status(hub, info, "running", None);
        if let Some(tx) = ready.take() {
            let _ = tx.send(Ok(()));
        }
        if !i.allowed("events") {
            std::future::pending::<()>().await;
        }
        loop {
            match events.recv().await {
                Ok(e @ Event::State { .. }) => {
                    // The last places are for answers: one that has fallen behind asks for all devices anew.
                    if rpc.outgoing.capacity() > 8 {
                        let _ = rpc.send(json!({"jsonrpc":"2.0","method":"event","params":e}));
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                _ => {}
            }
        }
        Ok::<_, anyhow::Error>(())
    };
    let mut stopping = false;
    let shutdown = async {
        let _ = stop.await;
        stopping = true;
        let _ = timeout(Duration::from_secs(1), rpc.call("shutdown", json!({}))).await;
    };
    tokio::select! {
        _ = lifecycle => {},
        _ = writer => {},
        _ = rpc.read(hub, stdout, false) => {},
        _ = rpc.read(hub, stderr, true) => {},
        _ = rpc.stalled.notified() => {},
        _ = shutdown => {},
        _ = child.wait() => {}
    }
    // bwrap also tears down the private PID namespace when its supervisor dies.
    unsafe {
        libc::kill(-pid, libc::SIGKILL);
    }
    let _ = child.kill().await;
    let _ = child.wait().await;
    rpc.pending.lock().unwrap().clear();
    Ok(stopping)
}
