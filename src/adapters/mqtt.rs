//! MQTT discovery and state for Zigbee2MQTT, ESPHome, Tasmota and other HA publishers.
mod discovery;
pub(super) mod entities;
mod tasmota;
mod template;

use super::{Adapter, pins::believing};
use crate::{
    hub::{Hub, new_id},
    model::{Candidate, Device},
    settings,
};
use anyhow::{Context, Result, ensure};
use async_trait::async_trait;
use discovery::{Entity, Field, available, names, parse, rebuild, valid_topic};
use entities::{Kept, text};
use rumqttc::{AsyncClient, Event, Incoming, MqttOptions, Outgoing, QoS, SubscribeFilter, TlsConfiguration, Transport};
use serde_json::{Map, Value};
use std::{
    collections::{BTreeSet, HashMap, HashSet, VecDeque},
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::{Mutex, mpsc::Sender, oneshot, watch},
    time::{Instant, sleep, timeout},
};

/// Frigate repeats once a minute what is still there.
const FORGOTTEN: Duration = Duration::from_secs(5 * 60);
const MOST_SEEN: usize = 500;
/// So long the broker has to bring what it keeps, such as whether a device is there.
const ARRIVES: Duration = Duration::from_secs(10);

#[derive(Debug, PartialEq)]
struct FrigateEvent {
    id: String,
    camera: String,
    label: &'static str,
    ended: bool,
}

/// What Frigate takes back is over, as if it had left.
fn parse_frigate_event(bytes: &[u8]) -> Option<FrigateEvent> {
    let event: Value = serde_json::from_slice(bytes).ok()?;
    let after = &event["after"];
    let (id, camera) = (text(after, "id"), after["camera"].as_str()?);
    // Both stay in memory for as long as something is there.
    if id.len() + camera.len() > 512 {
        return None;
    }
    let ended = event["type"] == "end" || after["end_time"].is_number() || after["false_positive"] == true;
    let label = match after["label"].as_str()? {
        "person" | "face" => "person",
        "car" | "truck" | "bus" | "motorcycle" | "bicycle" | "license_plate" => "vehicle",
        "dog" | "cat" | "bird" | "horse" | "sheep" | "cow" | "bear" | "deer" | "fox" | "squirrel" | "raccoon" | "rabbit" => "animal",
        "package" => "package",
        _ => "motion",
    };
    Some(FrigateEvent { id: id.into(), camera: camera.into(), label, ended })
}

/// Frigate knows a camera by a word of its own. It is the same one when the hub calls it so too, or shows the stream of that name.
fn is_frigate_camera(d: &Device, camera: &str) -> bool {
    let plain = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let stream = |k: &str| {
        d.config[k].as_str().is_some_and(|u| u.split('?').next().unwrap_or_default().trim_end_matches('/').rsplit('/').next() == Some(camera))
    };
    d.kind == "camera" && (plain(&d.name) == plain(camera) || stream("stream") || stream("sub"))
}

/// Whether an entity is there: `None` if nobody ever tells, `Some(None)` if nobody has told yet.
fn there(e: &Entity, last: &HashMap<String, Reading>) -> Option<Option<bool>> {
    let one = |av: &Value| {
        let r = last.get(text(av, "topic"))?;
        Some((r.seq, available(av, &r.raw, &r.parsed)?))
    };
    let said: Vec<Option<(u64, bool)>> = e.availability().map(one).collect();
    let is = |s: &Option<(u64, bool)>, up: bool| s.is_some_and(|s| s.1 == up);
    (!said.is_empty()).then(|| match text(&e.a, "availability_mode") {
        "all" if said.iter().any(|s| is(s, false)) => Some(false),
        "all" => said.iter().all(|s| is(s, true)).then_some(true),
        "any" if said.iter().any(|s| is(s, true)) => Some(true),
        "any" => said.iter().all(|s| is(s, false)).then_some(false),
        _ => said.into_iter().flatten().max().map(|(_, up)| up),
    })
}

/// What the hub stores of a device. 0.1.0 stored the entities alone.
struct Node {
    candidate: Candidate,
    entities: Vec<Entity>,
    /// Every name its abilities were ever given: what has gone may come back, and until then nothing else may answer to its name.
    names: Kept,
}
impl Node {
    fn topics(&self) -> impl Iterator<Item = &str> {
        self.entities
            .iter()
            .flat_map(|e| {
                e.fields
                    .iter()
                    .map(|f| f.state.as_str())
                    .chain(e.availability().map(|v| text(v, "topic")))
                    .chain([e.attributes_topic(), e.mode_topic()])
                    .chain(e.parts())
            })
            .filter(|t| !t.is_empty())
    }

    /// One entity is enough to be there. `None` if it depends on one that never tells: what it says shows that it is.
    fn availability(&self, last: &HashMap<String, Reading>) -> Option<bool> {
        let said: Vec<_> = self.entities.iter().map(|e| there(e, last)).collect();
        if said.contains(&Some(Some(true))) {
            Some(true)
        } else if said.is_empty() || said.contains(&None) {
            None
        } else {
            Some(false)
        }
    }

    fn report(&self, hub: &Hub, id: &str, b: &Broker, changed: Option<&str>) {
        let (last, online) = (&b.last, self.availability(&b.last));
        if online == Some(false) {
            hub.set_online(id, false);
            return;
        }
        let Some(d) = hub.device(id) else { return };
        // State can be retained and delivered before the availability message.
        let refresh = online == Some(true) && !d.online;
        // That one has gone does not show that the others are there.
        let mut here = online == Some(true) || d.online;
        let mut state = Map::new();
        for e in &self.entities {
            // What the broker has kept of a leak may be from before its sensor went.
            let Some(gone) = b.gone(e) else { continue };
            let told = changed.filter(|t| *t == e.mode_topic() || e.availability().any(|av| text(av, "topic") == *t)).and_then(|t| last.get(t));
            for f in &e.fields {
                let shown = d.state.contains_key(&f.id);
                if gone {
                    // The others of this device are still there, and a plug would go on using what it used last.
                    if shown {
                        state.insert(f.id.clone(), Value::Null);
                    }
                    continue;
                }
                if e.outshone(f, last) || e.expires().zip(last.get(&f.state)).is_some_and(|(t, msg)| msg.at.elapsed() >= t) {
                    if shown {
                        state.insert(f.id.clone(), Value::Null);
                    }
                    continue;
                }
                if !refresh && changed.is_some_and(|t| t != f.state) && told.is_none_or(|r| shown && !r.awaited) {
                    continue;
                }
                if let Some(msg) = last.get(&f.state)
                    && let Some(v) = e.read(f, &msg.raw, &msg.parsed)
                {
                    let over = v == !e.quiet() && e.off_delay().is_some_and(|t| msg.at.elapsed() >= t);
                    state.insert(f.id.clone(), if over { Value::Bool(e.quiet()) } else { v });
                    here = true;
                }
            }
        }
        if here && !state.is_empty() {
            hub.report(id, state)
        } else if online == Some(true) {
            hub.set_online(id, true)
        }
    }
}

struct Reading {
    seq: u64,
    at: Instant,
    /// Something could only now be known to be there or not.
    awaited: bool,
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
    /// When it was last asked for something new, until that has had its time to arrive.
    asked: Option<Instant>,
    /// Sensors that only say when they notice something, and values that count for a time (`true`): the node, its topic, and when that is over.
    ends: Vec<(String, String, Instant, bool)>,
    // rumqttc emits one Outgoing::Publish after flushing each queued publish.
    pending: VecDeque<Option<oneshot::Sender<()>>>,
    /// What each Tasmota says of itself and of its sensors.
    tasmotas: HashMap<String, [Value; 2]>,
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
    /// Whoever says when it is there and has not done so is not there, as in Home Assistant. `None` while that may still arrive.
    fn gone(&self, e: &Entity) -> Option<bool> {
        match there(e, &self.last) {
            Some(None) => self.asked.is_none().then_some(true),
            said => Some(said == Some(Some(false))),
        }
    }
    /// Takes back what is shown of those that have not said in time that they are there.
    fn settle(&mut self, hub: &Hub) {
        let (over, ends) = std::mem::take(&mut self.ends).into_iter().partition(|(.., at, _)| *at <= Instant::now());
        self.ends = ends;
        for (key, topic, _, value) in over {
            if let Some((n, d)) = self.nodes.get(&key).zip(hub.device_by_key("mqtt", &key)) {
                if value {
                    // After a restart nothing may have come at all.
                    let old = |e: &&Entity| e.expires().is_some_and(|t| self.last.get(&topic).is_none_or(|l| l.at.elapsed() >= t));
                    let fields = n.entities.iter().filter(old).flat_map(|e| &e.fields).filter(|f| f.state == topic);
                    hub.learn(&d.id, fields.map(|f| (f.id.clone(), Value::Null)).collect(), false);
                    continue;
                }
                n.report(hub, &d.id, self, Some(&topic));
                // The last message may have been about something else, and no longer says that somebody moved.
                // Or there is none any more, because the broker was away.
                let (Some(d), last) = (hub.device(&d.id), self.last.get(&topic)) else { continue };
                let ended = |e: &&Entity, f: &Field| {
                    f.state == topic
                        && last.is_none_or(|l| e.read(f, &l.raw, &l.parsed).is_none())
                        && d.state.get(&f.id) == Some(&Value::Bool(!e.quiet()))
                };
                let brief = n.entities.iter().filter(|e| e.off_delay().is_some());
                let still: Map<_, _> =
                    brief.flat_map(|e| e.fields.iter().filter(move |f| ended(&e, f)).map(|f| (f.id.clone(), Value::Bool(e.quiet())))).collect();
                if !still.is_empty() {
                    hub.learn(&d.id, still, d.online)
                }
            }
        }
        if self.asked.take_if(|at| at.elapsed() >= ARRIVES).is_some() {
            for (key, n) in &self.nodes {
                if let Some(d) = hub.device_by_key("mqtt", key) {
                    // No topic has news, so everything else stays as it is.
                    n.report(hub, &d.id, self, Some(""))
                }
            }
        }
    }
    fn restore(&mut self, hub: &Hub) {
        for d in hub.devices().into_iter().filter(|d| d.adapter == "mqtt") {
            let all = d.config.get("entities").unwrap_or(&d.config);
            if let Ok(entities) = serde_json::from_value::<Vec<Entity>>(all.clone()) {
                let mut kept: Kept = serde_json::from_value(d.config["names"].clone()).unwrap_or_default();
                kept.extend(names(&entities));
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
                // What was noticed just before a restart comes to its end, too.
                for (e, after) in entities.iter().filter_map(|e| Some((e, e.off_delay()?))) {
                    let on = e.fields.iter().filter(|f| d.state.get(&f.id) == Some(&Value::Bool(!e.quiet())));
                    self.ends.extend(on.map(|f| (d.key.clone(), f.state.clone(), Instant::now() + after, false)));
                }
                for (e, after) in entities.iter().filter_map(|e| Some((e, e.expires()?))) {
                    self.ends.extend(e.fields.iter().map(|f| (d.key.clone(), f.state.clone(), Instant::now() + after, true)));
                }
                self.nodes.insert(d.key.clone(), Node { candidate: c, entities, names: kept });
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
        // What was found in the messages of its sensors has no description of its own: `rebuild` knows what is still carried.
        entities.retain(|e| e.source != topic || e.extra.is_some());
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

    /// It says what it is in two messages, and neither of them is enough.
    fn tasmota(&mut self, hub: &Hub, topic: &str, payload: &[u8]) -> Result<bool> {
        let Some((id, what)) = topic.strip_prefix(tasmota::PLACE).and_then(|t| t.split_once('/')) else { return Ok(false) };
        let source = format!("tasmota/device/{id}/config");
        if payload.is_empty() {
            self.tasmotas.remove(id);
            return self.config(hub, "tasmota", &source, b"");
        }
        if payload.len() > 16384 || !self.tasmotas.contains_key(id) && self.tasmotas.len() >= 2048 {
            return Ok(false);
        }
        let Ok(said) = serde_json::from_slice::<Value>(payload) else { return Ok(false) };
        let both = self.tasmotas.entry(id.into()).or_default();
        both[usize::from(what == "sensors")] = said;
        let [Value::Object(_), Value::Object(_)] = both else { return Ok(false) };
        let Some(d) = tasmota::described(&both[0], &both[1]["sn"]) else { return Ok(false) };
        self.config(hub, "tasmota", &source, d.to_string().as_bytes())
    }

    fn replace(&mut self, hub: &Hub, mut c: Candidate, mut entities: Vec<Entity>) -> Result<bool> {
        let key = c.key.clone();
        let old = self.nodes.get(&key);
        // Until somebody has added it, the names may still change with everything that is announced.
        let added = hub.device_by_key("mqtt", &key).is_some();
        let mut names = old.filter(|_| added).map(|n| n.names.clone()).unwrap_or_default();
        rebuild(&mut c, &mut entities, &mut names);
        if old.is_some_and(|n| n.candidate.config == c.config) {
            return Ok(false);
        }
        let size = c.config.to_string().len();
        let bytes = self.bytes + size - old.map_or(0, |n| n.candidate.config.to_string().len());
        if size > 512 * 1024 || bytes > 8 * 1024 * 1024 {
            return Ok(false);
        }

        let old_topics: HashSet<_> = old.into_iter().flat_map(Node::topics).map(String::from).collect();
        // What was said in the old unit says nothing in the new one: 12000 Wh are not 12000 kWh. Unless the message names its unit itself.
        let bare = |e: &&Entity| e.extra.is_none();
        let other = |e: &&Entity| entities.iter().any(|x| x.origin() == e.origin() && x.a["unit_of_measurement"] != e.a["unit_of_measurement"]);
        for t in old.into_iter().flat_map(|n| &n.entities).filter(bare).filter(other).flat_map(|e| e.fields.iter().map(|f| &f.state)) {
            if let Some(gone) = self.last.remove(t) {
                self.cached -= gone.raw.len();
            }
        }
        let device = hub.device_by_key("mqtt", &key);
        if let Some(d) = &device {
            hub.describe(&d.id, &c)?;
        }
        self.bytes = bytes;
        self.nodes.insert(key.clone(), Node { candidate: c, entities, names });
        let new = self.index(&key);
        if self.client.is_some() && !new.is_empty() {
            self.asked = Some(Instant::now());
        }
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
            if node.entities.is_empty() { hub.set_online(&d.id, false) } else { node.report(hub, &d.id, self, None) }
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
        // Tasmota tells of itself in several places, and nowhere everything: here it is one message, with what is read of it.
        let entities = || keys.iter().flat_map(|k| &self.nodes[k].entities);
        let main = entities().find(|e| e.parts().any(|t| t == topic)).and_then(|e| e.parts().next()).map(String::from);
        let mut whole = None;
        if let Some(main) = &main {
            let Ok(Value::Object(mut said)) = serde_json::from_str(raw) else { return Ok(()) };
            said.retain(|k, _| entities().any(|e| e.tells(main, k) || e.names_mode(k)));
            if said.is_empty() {
                return Ok(());
            }
            let mut all = self.last.get(main).and_then(|l| l.parsed.as_object().cloned()).unwrap_or_default();
            all.extend(said);
            whole = Some(Value::Object(all).to_string());
        }
        if let Some(client) = &self.client
            && let Some(ask) = entities().filter(|e| e.availability().any(|av| text(av, "topic") == topic)).find_map(|e| e.a["ask_topic"].as_str())
        {
            client.try_publish(ask, QoS::AtMostOnce, false, "")?;
            self.pending.push_back(None);
        }
        let (topic, raw) = (main.as_deref().unwrap_or(topic), whole.as_deref().unwrap_or(raw));
        let cached = self.cached + raw.len() - self.last.get(topic).map_or(0, |r| r.raw.len());
        if cached > 8 * 1024 * 1024 {
            return Ok(());
        }
        self.cached = cached;
        self.seq += 1;
        let waits = |e: &Entity| e.availability().any(|av| text(av, "topic") == topic) && there(e, &self.last) == Some(None);
        let awaited = keys.iter().any(|k| self.nodes[k].entities.iter().any(waits));
        let parsed = serde_json::from_str(raw).unwrap_or_default();
        self.last.insert(topic.to_string(), Reading { raw: raw.to_owned(), seq: self.seq, at: Instant::now(), awaited, parsed });
        for key in keys.clone() {
            let (n, Some(said)) = (&self.nodes[&key], self.last.get(topic)) else { break };
            let mut extra = if whole.is_some() { vec![] } else { discovery::extras(&n.entities, topic, raw, &said.parsed) };
            // Several devices may share a topic, and what one of them describes as its own is no reading of the others.
            let theirs = |e: &Entity| {
                let read = e.extra.as_deref();
                let all = keys.iter().filter(|k| **k != key).flat_map(|k| &self.nodes[k].entities);
                read.is_some_and(|read| all.into_iter().any(|o| o.extra.is_none() && o.takes(topic, read, &said.parsed)))
            };
            extra.retain(|e| !theirs(e));
            let stays = |e: &Entity| {
                let key = e.extra.as_deref().filter(|key| e.tells(topic, key));
                key.is_none_or(|key| !theirs(e) && !extra.iter().any(|new| new.extra.as_deref() == Some(key)))
            };
            let mut entities: Vec<Entity> = n.entities.iter().filter(|e| stays(e)).cloned().collect();
            let mut told = false;
            if !extra.is_empty() || entities.len() < n.entities.len() {
                entities.extend(extra);
                told = self.replace(hub, n.candidate.clone(), entities)?;
            }
            if let Some(d) = hub.device_by_key("mqtt", &key).filter(|_| !told) {
                self.nodes[&key].report(hub, &d.id, self, Some(topic))
            }
            let Some(said) = self.last.get(topic) else { break };
            let tells = |e: &&Entity| e.fields.iter().any(|f| f.state == topic && e.read(f, raw, &said.parsed).is_some());
            let own = self.nodes[&key].entities.iter().filter(tells);
            if let Some(after) = own.filter_map(Entity::off_delay).max() {
                self.ends.retain(|(k, t, _, value)| *value || (k, t.as_str()) != (&key, topic));
                self.ends.push((key.clone(), topic.into(), Instant::now() + after, false));
            }
            let own = self.nodes[&key].entities.iter().filter(|e| e.fields.iter().any(|f| f.state == topic));
            let times: BTreeSet<Duration> = own.filter_map(Entity::expires).collect();
            self.ends.retain(|(k, t, _, value)| !value || (k, t.as_str()) != (&key, topic));
            self.ends.extend(times.into_iter().map(|t| (key.clone(), topic.into(), Instant::now() + t, true)));
        }
        // Zigbee2MQTT tells that a button was pressed, but since its version 2 not that it was let go: a second press would be no news.
        let pressed = |k: &&String| self.nodes[*k].entities.iter().any(|e| e.extra.as_deref() == Some("action") && e.tells(topic, "action"));
        let keys: Vec<_> = keys.iter().filter(pressed).collect();
        if let Some(action) = self.last.get_mut(topic).and_then(|said| said.parsed.get_mut("action")).filter(|a| !keys.is_empty() && a.is_string()) {
            *action = "".into();
            for key in keys {
                if let Some(d) = hub.device_by_key("mqtt", key) {
                    self.nodes[key].report(hub, &d.id, self, Some(topic))
                }
            }
        }
        Ok(())
    }
}

/// What the broker has kept is no button that somebody presses now.
fn kept(payload: &[u8]) -> Option<Vec<u8>> {
    let mut said: Value = serde_json::from_slice(payload).ok()?;
    said.as_object_mut()?.remove("action").filter(Value::is_string)?;
    serde_json::to_vec(&said).ok()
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
    /// What Frigate sees right now: the camera and the label of each event, and when it was last heard of.
    seen: std::sync::Mutex<HashMap<String, (String, &'static str, Instant)>>,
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
        let (client, mut events) = AsyncClient::new(opts, 8192); // Hundreds of devices may be announced at once.
        events.network_options.set_connection_timeout(6);
        loop {
            // The broker is asked every 20 seconds whether it is there, so this goes on when nobody says anything.
            let said = timeout(Duration::from_secs(50), events.poll()).await??;
            self.forget(hub, FORGOTTEN);
            self.broker.lock().await.settle(hub);
            match said {
                Event::Incoming(Incoming::ConnAck(_)) => {
                    *backoff = 1;
                    let mut b = self.broker.lock().await;
                    subscribe(
                        &client,
                        [&format!("{prefix}/+/+/config"), &format!("{prefix}/+/+/+/config"), "frigate/events", "frigate/available"]
                            .into_iter()
                            .map(String::from)
                            .chain(["config", "sensors"].map(|what| format!("{}+/{what}", tasmota::PLACE)))
                            .collect(),
                    )?;
                    subscribe(&client, b.routes.keys().cloned().collect())?;
                    client.try_publish(format!("{prefix}/status"), QoS::AtMostOnce, false, b"online")?;
                    b.pending.push_back(None);
                    b.client = Some(client.clone());
                    b.asked = Some(Instant::now());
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
                            self.noticed(hub, e);
                        }
                        continue;
                    }
                    if p.topic == "frigate/available" {
                        if p.payload[..] == *b"offline" {
                            self.forget(hub, Duration::ZERO);
                        }
                        continue;
                    }
                    let mut b = self.broker.lock().await;
                    if p.topic.starts_with(tasmota::PLACE) {
                        if b.tasmota(hub, &p.topic, &p.payload)? {
                            self.changes.send_replace(());
                        }
                        continue;
                    }
                    if p.topic.ends_with("/config") && p.topic.starts_with(prefix) && b.config(hub, prefix, &p.topic, &p.payload)? {
                        self.changes.send_replace(());
                    }
                    let old = p.retain.then(|| kept(&p.payload)).flatten();
                    b.message(hub, &p.topic, old.as_deref().unwrap_or(&p.payload))?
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
            // On a quiet broker nothing else wakes it when the time of a value is over.
            let over = async {
                loop {
                    sleep(Duration::from_secs(1)).await;
                    self.broker.lock().await.settle(&hub);
                }
            };
            tokio::select! {_=restart=>{},_=work=>{},_=over=>{}}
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
            node.report(hub, &d.id, &b, None)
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
        // What says itself how it is now is not guessed.
        let silent = |f: &Field| f.state.is_empty() || e.a["optimistic"] == true;
        let mut now = Map::from_iter(silent(f).then(|| (cap.to_owned(), v.clone())));
        let (f, told) = e.order(f, v);
        now.extend(silent(f).then(|| (f.id.clone(), told.clone())));
        let over = discovery::opposite(&f.role).filter(|_| e.domain == "light");
        now.extend(over.and_then(|other| e.fields.iter().find(|f| f.role == other && silent(f))).map(|f| (f.id.clone(), Value::Null)));
        let body = e.encode(f, &told).context("Check the value and MQTT command template.")?;
        ensure!(body.len() <= 65536, "Choose a shorter MQTT value.");
        let qos = match e.a["qos"].as_u64() {
            Some(1) => QoS::AtLeastOnce,
            Some(2) => QoS::ExactlyOnce,
            _ => QoS::AtMostOnce,
        };
        ensure!(valid_topic(&f.command), "Check the MQTT command topic.");
        let mut messages = vec![(f.command.clone(), body)];
        if e.domain == "light" && f.role != "on" {
            let on = text(&e.a, "command_topic");
            let order = text(&e.a, "on_command_type");
            if e.a["schema"] != "json" && !on.is_empty() && order != "brightness" {
                let its = e.fields.iter().find(|f| f.role == "on");
                let payload = its.and_then(|f| e.encode(f, &Value::Bool(true))).context("Check the value and MQTT command template.")?;
                messages.insert(usize::from(order != "first"), (on.to_owned(), payload));
            }
            // Whatever it is told switches it on as well, only not a colour where the brightness does that.
            if order != "brightness" || f.role == "brightness" {
                let its = e.fields.iter().find(|f| f.role == "on" && silent(f));
                now.extend(its.map(|f| (f.id.clone(), Value::from(told.as_f64() != Some(0.)))));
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
        if !now.is_empty() {
            let b = self.broker.lock().await;
            let its = |e: &&Entity| e.fields.iter().any(|f| f.id == cap);
            let there = |n: &Node| n.availability(&b.last) != Some(false) && n.entities.iter().find(its).is_some_and(|e| b.gone(e) != Some(true));
            if b.client.is_some() && b.nodes.get(&d.key).is_some_and(there) {
                hub.report(&d.id, now);
            }
        }
        Ok(())
    }
}
impl Mqtt {
    fn noticed(&self, hub: &Hub, e: FrigateEvent) {
        let mut seen = self.seen.lock().unwrap();
        let was = seen.remove(&e.id);
        let mut changed = vec![(e.camera.clone(), e.label)];
        if !e.ended {
            if seen.len() >= MOST_SEEN {
                let oldest = seen.iter().min_by_key(|(_, (_, _, at))| *at).map(|(id, _)| id.clone());
                changed.extend(oldest.and_then(|id| seen.remove(&id)).map(|(camera, label, _)| (camera, label)));
            }
            seen.insert(e.id, (e.camera, e.label, Instant::now()));
        }
        // It may turn out to be something else than it seemed.
        changed.extend(was.map(|(camera, label, _)| (camera, label)));
        drop(seen);
        self.tell(hub, changed);
    }
    /// One of two people has gone: there is still a person.
    fn tell(&self, hub: &Hub, changed: Vec<(String, &'static str)>) {
        for (camera, label) in changed {
            let on = self.seen.lock().unwrap().values().any(|(c, l, _)| *c == camera && *l == label);
            let news = |d: &&Device| is_frigate_camera(d, &camera) && (on || d.state.get(label).is_some_and(|v| v == true));
            for d in hub.devices().iter().filter(news) {
                hub.noticed(&d.id, "frigate", label, on);
            }
        }
    }
    /// Ends what Frigate has said nothing about for so long: its last word may have been lost.
    fn forget(&self, hub: &Hub, after: Duration) {
        let old: Vec<_> = self.seen.lock().unwrap().extract_if(|_, (_, _, at)| at.elapsed() >= after).collect();
        self.tell(hub, old.into_iter().map(|(_, (camera, label, _))| (camera, label)).collect());
    }
    async fn disconnected(&self, hub: &Hub) {
        self.forget(hub, Duration::ZERO);
        let mut b = self.broker.lock().await;
        (b.client, b.asked) = (None, None);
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
