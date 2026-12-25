//! MQTT discovery and state for Zigbee2MQTT, ESPHome and other HA publishers.
mod discovery;
pub(super) mod entities;
mod template;

use super::{Adapter, pins::believing};
use crate::{
    hub::{Hub, new_id},
    model::{Candidate, Device},
    settings,
};
use anyhow::{Context, Result, ensure};
use async_trait::async_trait;
use discovery::{Entity, available, parse, rebuild, valid_topic};
use entities::text;
use rumqttc::{AsyncClient, Event, Incoming, MqttOptions, Outgoing, QoS, SubscribeFilter, TlsConfiguration, Transport};
use serde_json::{Map, Value};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::{Mutex, mpsc::Sender, oneshot, watch},
    time::{sleep, timeout},
};

#[derive(Debug, PartialEq)]
struct FrigateEvent {
    camera: String,
    label: &'static str,
    ended: bool,
}

/// None also for what Frigate itself is not sure of yet.
fn parse_frigate_event(bytes: &[u8]) -> Option<FrigateEvent> {
    let event: Value = serde_json::from_slice(bytes).ok()?;
    let after = &event["after"];
    let ended = event["type"] == "end" || after["end_time"].is_number();
    if after["false_positive"] == true && !ended {
        return None;
    }
    let label = match after["label"].as_str()? {
        "person" | "face" => "person",
        "car" | "truck" | "bus" | "motorcycle" | "bicycle" | "license_plate" => "vehicle",
        "dog" | "cat" | "bird" | "horse" | "sheep" | "cow" | "bear" | "deer" | "fox" | "squirrel" | "raccoon" | "rabbit" => "animal",
        "package" => "package",
        _ => "motion",
    };
    Some(FrigateEvent { camera: after["camera"].as_str()?.into(), label, ended })
}

/// Frigate knows a camera by a word of its own. It is the same one when the hub calls it so too, or shows the stream of that name.
fn is_frigate_camera(d: &Device, camera: &str) -> bool {
    let plain = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let stream = |k: &str| {
        d.config[k].as_str().is_some_and(|u| u.split('?').next().unwrap_or_default().trim_end_matches('/').rsplit('/').next() == Some(camera))
    };
    d.kind == "camera" && (plain(&d.name) == plain(camera) || stream("stream") || stream("sub"))
}

struct Node {
    candidate: Candidate,
    entities: Vec<Entity>,
}
impl Node {
    fn topics(&self) -> impl Iterator<Item = &str> {
        self.entities
            .iter()
            .flat_map(|e| e.fields.iter().map(|f| f.state.as_str()).chain(e.availability().map(|v| text(v, "topic"))).chain([e.attributes_topic()]))
            .filter(|t| !t.is_empty())
    }

    fn availability(&self, last: &HashMap<String, Reading>) -> Option<bool> {
        let mut online = None;
        for e in &self.entities {
            let statuses: Vec<_> = e
                .availability()
                .map(|av| {
                    let r = last.get(text(av, "topic"))?;
                    Some((r.seq, available(av, &r.raw, &r.parsed)?))
                })
                .collect();
            if statuses.is_empty() {
                continue;
            }
            let ok = match text(&e.a, "availability_mode") {
                "all" => statuses.iter().all(|s| s.is_some_and(|(_, up)| up)),
                "any" => statuses.iter().any(|s| s.is_some_and(|(_, up)| up)),
                _ => statuses.into_iter().flatten().max().is_some_and(|(_, up)| up),
            };
            online = Some(online.unwrap_or(false) || ok)
        }
        online
    }

    fn report(&self, hub: &Hub, id: &str, last: &HashMap<String, Reading>, changed: Option<&str>) {
        let online = self.availability(last);
        if online == Some(false) {
            hub.set_online(id, false);
            return;
        }
        // State can be retained and delivered before the availability message.
        let refresh = online == Some(true) && hub.device(id).is_some_and(|d| !d.online);
        let mut state = Map::new();
        for e in &self.entities {
            for f in &e.fields {
                if !refresh && changed.is_some_and(|t| t != f.state) {
                    continue;
                }
                if let Some(msg) = last.get(&f.state)
                    && let Some(v) = e.read(f, &msg.raw, &msg.parsed)
                {
                    state.insert(f.id.clone(), v);
                }
            }
        }
        if !state.is_empty() {
            hub.report(id, state)
        } else if online == Some(true) {
            hub.set_online(id, true)
        }
    }
}

struct Reading {
    seq: u64,
    raw: String,
    parsed: Value,
}

#[derive(Default)]
struct Broker {
    nodes: HashMap<String, Node>,
    routes: HashMap<String, HashSet<String>>,
    last: HashMap<String, Reading>,
    seq: u64,
    bytes: usize,
    cached: usize,
    client: Option<AsyncClient>,
    // rumqttc emits one Outgoing::Publish after flushing each queued publish.
    pending: VecDeque<Option<oneshot::Sender<()>>>,
}

impl Broker {
    fn index(&mut self, key: &str) -> Vec<String> {
        let mut new = vec![];
        for topic in self.nodes[key].topics() {
            let keys = self.routes.entry(topic.to_owned()).or_default();
            if keys.is_empty() {
                new.push(topic.to_owned())
            }
            keys.insert(key.to_owned());
        }
        new
    }
    fn restore(&mut self, hub: &Hub) {
        for d in hub.devices().into_iter().filter(|d| d.adapter == "mqtt") {
            if let Ok(entities) = serde_json::from_value::<Vec<Entity>>(d.config.clone()) {
                let c = Candidate {
                    key: d.key.clone(),
                    adapter: d.adapter,
                    name: d.name,
                    model: d.model,
                    kind: d.kind,
                    detail: None,
                    capabilities: d.capabilities,
                    needs: vec![],
                    device_id: Some(d.id),
                    config: d.config,
                };
                self.bytes += c.config.to_string().len();
                self.nodes.insert(d.key.clone(), Node { candidate: c, entities });
                self.index(&d.key);
            }
        }
    }

    fn config(&mut self, hub: &Hub, prefix: &str, topic: &str, payload: &[u8]) -> Result<bool> {
        let parsed = parse(prefix, topic, payload);
        let (mut c, added) = if let Some(pair) = parsed {
            pair
        } else if payload.is_empty() {
            let Some(n) = self.nodes.values().find(|n| n.entities.iter().any(|e| e.source == topic)) else { return Ok(false) };
            (n.candidate.clone(), vec![])
        } else {
            return Ok(false);
        };
        let key = c.key.clone();
        if let Some(previous) = self.nodes.values().find(|n| n.candidate.key != key && n.entities.iter().any(|e| e.source == topic)) {
            let kept = previous.entities.iter().filter(|e| e.source != topic).cloned().collect();
            self.replace(hub, previous.candidate.clone(), kept)?;
        }
        let old = self.nodes.get(&key);
        if old.is_none() && self.nodes.len() >= 2048 {
            return Ok(false);
        }
        let mut entities = old.map(|n| n.entities.clone()).unwrap_or_default();
        let offset = entities.iter().position(|e| e.source == topic).unwrap_or(entities.len());
        entities.retain(|e| e.source != topic);
        entities.splice(offset..offset, added);
        if entities.len() > 256 {
            return Ok(false);
        }
        if let Some(n) = old {
            if c.model.is_none() {
                c.model = n.candidate.model.clone()
            }
            if c.name == entities.get(offset).map(|e| text(&e.a, "name")).unwrap_or_default() || topic.ends_with(&format!("/{}/config", c.name)) {
                c.name = n.candidate.name.clone()
            }
        }
        self.replace(hub, c, entities)
    }

    fn replace(&mut self, hub: &Hub, mut c: Candidate, mut entities: Vec<Entity>) -> Result<bool> {
        let key = c.key.clone();
        let old = self.nodes.get(&key);
        rebuild(&mut c, &mut entities);
        if old.is_some_and(|n| n.candidate.config == c.config) {
            return Ok(false);
        }
        let size = c.config.to_string().len();
        let bytes = self.bytes + size - old.map_or(0, |n| n.candidate.config.to_string().len());
        if size > 512 * 1024 || bytes > 8 * 1024 * 1024 {
            return Ok(false);
        }

        let old_topics: HashSet<_> = old.into_iter().flat_map(Node::topics).map(String::from).collect();
        let device = hub.device_by_key("mqtt", &key);
        if let Some(d) = &device {
            hub.describe(&d.id, &c)?;
        }
        self.bytes = bytes;
        self.nodes.insert(key.clone(), Node { candidate: c, entities });
        let new = self.index(&key);
        let node = &self.nodes[&key];
        let current: HashSet<_> = node.topics().collect();
        for t in old_topics.into_iter().filter(|t| !current.contains(t.as_str())) {
            if let Some(keys) = self.routes.get_mut(&t) {
                keys.remove(&key);
                if keys.is_empty() {
                    self.routes.remove(&t);
                    if let Some(old) = self.last.remove(&t) {
                        self.cached -= old.raw.len();
                    }
                    if let Some(client) = &self.client {
                        client.try_unsubscribe(t)?
                    }
                }
            }
        }
        if let Some(d) = device {
            if node.entities.is_empty() { hub.set_online(&d.id, false) } else { node.report(hub, &d.id, &self.last, None) }
        }
        if let Some(client) = &self.client {
            subscribe(client, new)?
        }
        Ok(true)
    }

    fn message(&mut self, hub: &Hub, topic: &str, bytes: &[u8]) -> Result<()> {
        let Some(keys) = self.routes.get(topic).cloned() else { return Ok(()) };
        if bytes.len() > 32768 || self.last.len() >= 4096 && !self.last.contains_key(topic) {
            return Ok(());
        }
        let Ok(raw) = std::str::from_utf8(bytes) else { return Ok(()) };
        let cached = self.cached + raw.len() - self.last.get(topic).map_or(0, |r| r.raw.len());
        if cached > 8 * 1024 * 1024 {
            return Ok(());
        }
        self.cached = cached;
        self.seq += 1;
        self.last
            .insert(topic.to_string(), Reading { raw: raw.to_owned(), seq: self.seq, parsed: serde_json::from_slice(bytes).unwrap_or_default() });
        for key in keys {
            let n = &self.nodes[&key];
            let extra = discovery::extras(&n.entities, topic, raw, &self.last[topic].parsed);
            if !extra.is_empty() {
                let mut entities = n.entities.clone();
                entities.extend(extra);
                if self.replace(hub, n.candidate.clone(), entities)? {
                    continue;
                }
            }
            if let Some(d) = hub.device_by_key("mqtt", &key) {
                self.nodes[&key].report(hub, &d.id, &self.last, Some(topic))
            }
        }
        Ok(())
    }
}

fn subscribe(client: &AsyncClient, topics: Vec<String>) -> Result<()> {
    for batch in topics.chunks(64) {
        client.try_subscribe_many(batch.iter().map(|t| SubscribeFilter::new(t.clone(), QoS::ExactlyOnce)))?;
    }
    Ok(())
}

#[derive(Default)]
pub struct Mqtt {
    broker: Mutex<Broker>,
    changes: watch::Sender<()>,
}

impl Mqtt {
    async fn session(&self, hub: &Hub, cfg: &settings::Mqtt, backoff: &mut u64) -> Result<()> {
        let prefix = cfg.prefix.trim_end_matches('/');
        ensure!(valid_topic(prefix) && !cfg.host.is_empty() && cfg.username.len() < 65536 && cfg.password.len() < 65536, "Check the MQTT settings.");
        let mut opts = MqttOptions::new(format!("domochek-{}", new_id()), &cfg.host, cfg.port);
        opts.set_keep_alive(Duration::from_secs(20)).set_max_packet_size(256 * 1024, 256 * 1024);
        if cfg.tls {
            opts.set_transport(Transport::tls_with_config(TlsConfiguration::Rustls(Arc::new(believing()?))));
        }
        if !cfg.username.is_empty() {
            opts.set_credentials(&cfg.username, &cfg.password);
        }
        let (client, mut events) = AsyncClient::new(opts, 512);
        events.network_options.set_connection_timeout(6);
        loop {
            match timeout(Duration::from_secs(50), events.poll()).await?? {
                Event::Incoming(Incoming::ConnAck(_)) => {
                    *backoff = 1;
                    let mut b = self.broker.lock().await;
                    subscribe(&client, vec![format!("{prefix}/+/+/config"), format!("{prefix}/+/+/+/config"), "frigate/events".into()])?;
                    subscribe(&client, b.routes.keys().cloned().collect())?;
                    client.try_publish(format!("{prefix}/status"), QoS::AtMostOnce, false, b"online")?;
                    b.pending.push_back(None);
                    b.client = Some(client.clone());
                    self.changes.send_replace(());
                }
                Event::Outgoing(Outgoing::Publish(_)) => {
                    if let Some(Some(sent)) = self.broker.lock().await.pending.pop_front() {
                        let _ = sent.send(());
                    }
                }
                Event::Incoming(Incoming::Publish(p)) => {
                    if p.topic == "frigate/events" {
                        if let Some(e) = parse_frigate_event(&p.payload) {
                            for d in hub.devices().iter().filter(|d| is_frigate_camera(d, &e.camera)) {
                                hub.noticed(&d.id, e.label, !e.ended);
                            }
                        }
                        continue;
                    }
                    let mut b = self.broker.lock().await;
                    if p.topic.ends_with("/config") && p.topic.starts_with(prefix) && b.config(hub, prefix, &p.topic, &p.payload)? {
                        self.changes.send_replace(());
                    }
                    b.message(hub, &p.topic, &p.payload)?
                }
                _ => {}
            }
        }
    }
}

#[async_trait]
impl Adapter for Mqtt {
    fn id(&self) -> &str {
        "mqtt"
    }
    fn transport(&self) -> &str {
        "mqtt"
    }
    async fn run(self: Arc<Self>, hub: Arc<Hub>) {
        let mut settings = hub.settings_changed();
        let mut backoff = 1;
        loop {
            let cfg = settings.borrow_and_update().mqtt.clone();
            {
                let mut b = self.broker.lock().await;
                *b = Broker::default();
                b.restore(&hub);
            }
            let restart = settings.wait_for(|s| s.mqtt != cfg);
            let work = async {
                if let Some(cfg) = &cfg {
                    loop {
                        let _ = self.session(&hub, cfg, &mut backoff).await;
                        self.disconnected(&hub).await;
                        sleep(Duration::from_secs(backoff)).await;
                        backoff = (backoff * 2).min(60);
                    }
                }
                std::future::pending::<()>().await
            };
            tokio::select! {_=restart=>{},_=work=>{}}
            self.disconnected(&hub).await;
            backoff = 1;
        }
    }
    async fn discover(&self, hub: &Arc<Hub>, kind: Option<&str>, found: Sender<Candidate>) -> Result<()> {
        ensure!(hub.settings().mqtt.is_some(), "Enter your MQTT broker in settings.");
        let mut changes = self.changes.subscribe();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
        loop {
            let ready = {
                let b = self.broker.lock().await;
                b.client.is_some() && b.nodes.values().any(|n| !n.entities.is_empty() && kind.is_none_or(|k| k == n.candidate.kind))
            };
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            let wait = if ready { remaining.min(Duration::from_millis(120)) } else { remaining };
            if remaining.is_zero() || timeout(wait, changes.changed()).await.is_err() {
                break;
            }
        }
        let list = {
            let b = self.broker.lock().await;
            ensure!(b.client.is_some(), "Check the MQTT address and credentials in settings.");
            b.nodes
                .values()
                .filter(|n| !n.entities.is_empty() && kind.is_none_or(|k| k == n.candidate.kind))
                .map(|n| n.candidate.clone())
                .collect::<Vec<_>>()
        };
        for c in list {
            found.send(c).await?
        }
        Ok(())
    }
    async fn pair(&self, _: &Arc<Hub>, c: Candidate, _: Map<String, Value>) -> Result<Candidate> {
        let b = self.broker.lock().await;
        ensure!(b.client.is_some(), "Reconnect the MQTT broker and search again.");
        Ok(b.nodes.get(&c.key).filter(|n| !n.entities.is_empty()).context("Search for the MQTT device again.")?.candidate.clone())
    }
    async fn attach(&self, hub: &Arc<Hub>, d: &Device) -> Result<()> {
        let b = self.broker.lock().await;
        if let Some(node) = b.nodes.get(&d.key) {
            node.report(hub, &d.id, &b.last, None)
        }
        Ok(())
    }
    async fn command(&self, hub: &Arc<Hub>, d: &Device, cap: &str, v: &Value) -> Result<()> {
        let mut b = self.broker.lock().await;
        let client = b.client.as_ref().context("Reconnect the MQTT broker.")?;
        let (e, f) = b
            .nodes
            .get(&d.key)
            .and_then(|n| n.entities.iter().find_map(|e| e.fields.iter().find(|f| f.id == cap).map(|f| (e, f))))
            .context("Search for the MQTT device again.")?;
        let body = e.encode(f, v).context("Check the value and MQTT command template.")?;
        ensure!(body.len() <= 65536, "Choose a shorter MQTT value.");
        let qos = match e.a["qos"].as_u64() {
            Some(1) => QoS::AtLeastOnce,
            Some(2) => QoS::ExactlyOnce,
            _ => QoS::AtMostOnce,
        };
        let optimistic = f.state.is_empty() || e.a["optimistic"] == true;
        let topic = if e.domain == "light" && f.role == "on" && v == true && e.a["on_command_type"] == "brightness" {
            text(&e.a, "brightness_command_topic")
        } else {
            &f.command
        };
        ensure!(valid_topic(topic), "Check the MQTT command topic.");
        let mut messages = vec![(topic.to_owned(), body)];
        if e.domain == "light" && e.a["schema"] != "json" && f.role != "on" {
            let on = text(&e.a, "command_topic");
            let order = text(&e.a, "on_command_type");
            if !on.is_empty() && order != "brightness" {
                let payload = e.a["payload_on"].as_str().unwrap_or("ON").to_owned();
                messages.insert(usize::from(order != "first"), (on.to_owned(), payload));
            }
        }
        let retain = e.a["retain"] == true;
        let client = client.clone();
        let mut replies = vec![];
        const RETRY: &str = "Check the MQTT connection and try again.";
        for (topic, body) in messages {
            let (sent, reply) = oneshot::channel();
            client.try_publish(topic, qos, retain, body).ok().context(RETRY)?;
            b.pending.push_back(Some(sent));
            replies.push(reply);
        }
        drop(b);
        for reply in replies {
            timeout(Duration::from_secs(8), reply).await.ok().and_then(Result::ok).context(RETRY)?;
        }
        if optimistic {
            let b = self.broker.lock().await;
            if b.client.is_some() && b.nodes.get(&d.key).is_some_and(|n| n.availability(&b.last) != Some(false)) {
                hub.report(&d.id, Map::from_iter([(cap.to_owned(), v.clone())]));
            }
        }
        Ok(())
    }
}
impl Mqtt {
    async fn disconnected(&self, hub: &Hub) {
        let mut b = self.broker.lock().await;
        b.client = None;
        b.pending.clear();
        b.last.clear();
        b.cached = 0;
        for d in hub.devices().iter().filter(|d| d.adapter == "mqtt") {
            hub.set_online(&d.id, false)
        }
    }
}
#[cfg(test)]
mod tests;
