//! Home Assistant WebSocket bridge. The registry links entity ids to physical devices.
use super::{Adapter, mqtt::entities::*};
use crate::{
    hub::Hub,
    model::{Candidate, Device},
    settings,
};
use anyhow::{Context, Result, bail, ensure};
use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use reqwest::Url;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
    time::Duration,
};
use tokio::{
    net::TcpStream,
    sync::{
        RwLock,
        mpsc::{self, Sender},
        oneshot, watch,
    },
    time::{Instant, sleep, timeout},
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async_with_config,
    tungstenite::{Message, protocol::WebSocketConfig},
};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;
const SETTINGS: &str = "Enter the Home Assistant address and token in settings.";
const OFFLINE: &str = "Check the Home Assistant address and token, then try again.";
const DEADLINE: Duration = Duration::from_secs(8);

fn endpoint(config: &settings::HomeAssistant, ws: bool) -> Result<Url> {
    let mut url = Url::parse(&config.url).ok().context(SETTINGS)?;
    ensure!(url.username().is_empty() && url.password().is_none() && !config.token.trim().is_empty() && config.token.len() <= 16384, "{SETTINGS}");
    let tls = match url.scheme() {
        "https" | "wss" => true,
        "http" | "ws" => false,
        _ => bail!(SETTINGS),
    };
    url.set_scheme(match (ws, tls) {
        (true, true) => "wss",
        (true, false) => "ws",
        (false, true) => "https",
        _ => "http",
    })
    .ok()
    .context(SETTINGS)?;
    url.set_query(None);
    url.set_fragment(None);
    url.path_segments_mut().ok().context(SETTINGS)?.pop_if_empty().push("api").push(if ws { "websocket" } else { "camera_proxy" });
    Ok(url)
}

fn reading(domain: &str, role: &str, state: &str, a: &Value, route: &Value) -> Option<Value> {
    let val = match (domain, role) {
        ("camera", _) => return None,
        ("light" | "switch" | "binary_sensor" | "input_boolean" | "humidifier" | "fan", "on") | ("binary_sensor", _) => json!(match state {
            "on" => true,
            "off" => false,
            _ => return None,
        }),
        ("lock", _) => json!(match state {
            "locked" => true,
            "unlocked" => false,
            _ => return None,
        }),
        ("cover", "status") => json!(["open", "closed", "opening", "closing"].into_iter().find(|s| *s == state)?),
        ("cover", "action") => return None,
        ("cover", _) => json!(num(&a["current_position"]).or(match state {
            "open" => Some(100.),
            "closed" => Some(0.),
            _ => None,
        })?),
        ("valve", "on") => json!(match state {
            "open" | "opening" | "closing" => true,
            "closed" => false,
            _ => return None,
        }),
        ("valve", _) => json!(num(&a["current_position"])?),
        ("light", "brightness") => json!((num(&a["brightness"])? * 100. / 255.).round().clamp(0., 100.)),
        ("light", "color_temp") => json!(num(&a["color_temp_kelvin"]).or_else(|| Some((1e6 / num(&a["color_temp"])?).round()))?),
        ("light", "color") => return color("rgb", &a["rgb_color"]).or_else(|| color("hs", &a["hs_color"])).or_else(|| color("xy", &a["xy_color"])),
        ("climate", "temperature") => json!(normalize(route, num(&a["current_temperature"])?)),
        ("climate", "target_temperature") => json!(normalize(route, num(&a["temperature"])?)),
        ("water_heater", "water_temperature") => json!(normalize(route, num(&a["current_temperature"])?)),
        ("water_heater", "target_temperature") => json!(normalize(route, num(&a["temperature"])?)),
        ("climate" | "humidifier", "humidity") => json!(num(&a["current_humidity"])?),
        ("climate", role @ ("fan_mode" | "swing_mode")) => a[role].clone(),
        ("humidifier", "target_humidity") => json!(num(&a["humidity"])?),
        ("humidifier", "mode") => a["mode"].clone(),
        ("fan", "speed") => json!(num(&a["percentage"])?),
        ("fan", "mode") => a["preset_mode"].clone(),
        ("vacuum", "fan_mode") => a["fan_speed"].clone(),
        ("media_player", "on") => json!(!matches!(state, "off" | "standby")),
        ("media_player", "title") => a["media_title"].as_str().unwrap_or_default().into(),
        ("media_player", "source") => a["source"].clone(),
        ("media_player", "volume") => json!((num(&a["volume_level"])? * 100.).round()),
        ("media_player", "mute") => a["is_volume_muted"].clone(),
        // The state of a button is the time it was last pressed.
        ("button" | "input_button", _) => return None,
        ("number" | "sensor", _) if route["numeric"] == true => json!(normalize(route, num(&json!(state))?)),
        _ => json!(state),
    };
    (!val.is_null()).then_some(val)
}

fn service(route: &Value, v: &Value) -> Result<Value> {
    let entity = text(route, "entity");
    let domain = entity.split_once('.').context(OFFLINE)?.0;
    let (action, data) = match (domain, text(route, "role")) {
        ("switch" | "light" | "input_boolean" | "humidifier" | "fan" | "media_player", "on") => {
            (if v == true { "turn_on" } else { "turn_off" }, json!({}))
        }
        ("light", "brightness") => ("turn_on", json!({"brightness_pct":num(v).context("Choose a brightness.")?.round() as u8})),
        ("light", "color_temp") => ("turn_on", json!({"color_temp_kelvin":num(v).context("Choose a color temperature.")?.round() as u32})),
        ("light", "color") => ("turn_on", json!({"rgb_color":rgb(v).context("Use a color such as #ff8000.")?})),
        ("cover", "action") => (
            match v.as_str() {
                Some("open") => "open_cover",
                Some("close") => "close_cover",
                _ => "stop_cover",
            },
            json!({}),
        ),
        ("cover", _) => ("set_cover_position", json!({"position":num(v).context("Choose a position.")?.round() as u8})),
        ("lock", _) => (if v == true { "lock" } else { "unlock" }, json!({})),
        ("valve", "on") => (if v == true { "open_valve" } else { "close_valve" }, json!({})),
        ("valve", _) => ("set_valve_position", json!({"position":num(v).context("Choose a position.")?.round() as u8})),
        ("climate", "mode") => ("set_hvac_mode", json!({"hvac_mode":v})),
        ("climate", "fan_mode") => ("set_fan_mode", json!({"fan_mode":v})),
        ("climate", "swing_mode") => ("set_swing_mode", json!({"swing_mode":v})),
        ("water_heater", "mode") => ("set_operation_mode", json!({"operation_mode":v})),
        ("humidifier", "target_humidity") => ("set_humidity", json!({"humidity":num(v).context("Choose a humidity.")?.round()})),
        ("humidifier", "mode") => ("set_mode", json!({"mode":v})),
        ("fan", "speed") => ("set_percentage", json!({"percentage":num(v).context("Choose a speed.")?.round()})),
        ("fan", "mode") => ("set_preset_mode", json!({"preset_mode":v})),
        ("vacuum", "fan_mode") => ("set_fan_speed", json!({"fan_speed":v})),
        ("lawn_mower", _) => (if v == "start" { "start_mowing" } else { v.as_str().context("Choose an action.")? }, json!({})),
        ("vacuum", _) if v == "dock" => ("return_to_base", json!({})),
        ("vacuum", _) => (v.as_str().context("Choose an action.")?, json!({})),
        ("media_player", "source") => ("select_source", json!({"source":v})),
        ("media_player", "volume") => ("volume_set", json!({"volume_level":num(v).context("Choose a volume.")? / 100.})),
        ("media_player", "mute") => ("volume_mute", json!({"is_volume_muted":v})),
        ("media_player", _) => (
            match v.as_str() {
                Some("play") => "media_play",
                Some("pause") => "media_pause",
                Some("next") => "media_next_track",
                _ => "media_previous_track",
            },
            json!({}),
        ),
        ("button" | "input_button", _) => ("press", json!({})),
        ("climate" | "water_heater", "target_temperature") => {
            ("set_temperature", json!({"temperature":wire(route,num(v).context("Choose a temperature.")?)}))
        }
        ("number", _) => ("set_value", json!({"value":wire(route,num(v).context("Enter a number.")?)})),
        ("select" | "input_select", _) => ("select_option", json!({"option":v})),
        _ => bail!("Choose a controllable Home Assistant entity."),
    };
    Ok(json!({"type":"call_service","domain":domain,"service":action,"target":{"entity_id":entity},"service_data":data}))
}

struct Group {
    candidate: Candidate,
    online: HashSet<String>,
    values: Map<String, Value>,
}
impl Group {
    fn update(&mut self, entity: &str, s: &Value) -> Map<String, Value> {
        let mut delta = Map::new();
        let state = text(s, "state");
        if s.is_null() || state == "unavailable" {
            self.online.remove(entity);
            return delta;
        }
        self.online.insert(entity.into());
        if state == "unknown" || state.len() > 16384 {
            return delta;
        }
        let domain = entity.split('.').next().unwrap_or_default();
        for cap in &self.candidate.capabilities {
            let route = &self.candidate.config[&cap.id];
            if route["entity"] == entity
                && let Some(v) = reading(domain, text(route, "role"), state, &s["attributes"], route)
            {
                delta.insert(cap.id.clone(), v);
            }
        }
        self.values.extend(delta.clone());
        delta
    }

    fn attach(&self, hub: &Hub, d: &Device) {
        if d.config != self.candidate.config || d.capabilities != self.candidate.capabilities {
            let _ = hub.describe(&d.id, &self.candidate);
        }
        if !self.values.is_empty() {
            hub.report(&d.id, self.values.clone())
        }
        hub.set_online(&d.id, !self.online.is_empty())
    }
}

struct Call {
    body: Value,
    reply: oneshot::Sender<bool>,
}
struct Bridge {
    groups: HashMap<String, Group>,
    keys: HashMap<String, String>,
    calls: Sender<Call>,
}
impl Bridge {
    fn load(devices: &Value, entities: &Value, states: &Value, temperature: &str, calls: Sender<Call>) -> Result<Self> {
        let mut groups = HashMap::new();
        let mut natures: HashMap<String, Vec<String>> = HashMap::new();
        let mut keys = HashMap::new();
        let devices: HashMap<_, _> = devices.as_array().context(OFFLINE)?.iter().map(|d| (text(d, "id"), d)).collect();
        let registry: HashMap<_, _> = entities.as_array().context(OFFLINE)?.iter().map(|e| (text(e, "entity_id"), e)).collect();
        let states: BTreeMap<_, _> = states.as_array().context(OFFLINE)?.iter().map(|s| (text(s, "entity_id"), s)).collect();
        for (entity, s) in states.into_iter().take(16384) {
            let Some((domain, object)) = entity.split_once('.') else { continue };
            if entity.len() > 255 || !object.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                continue;
            }
            let id = registry.get(entity).map(|e| text(e, "device_id")).filter(|s| !s.is_empty() && s.len() <= 256).unwrap_or(entity);
            let d = devices.get(id).copied().unwrap_or(&Value::Null);
            let key = format!("homeassistant:{id}");
            let mut a = s["attributes"].clone();
            if !a.is_object() {
                a = json!({})
            }
            if matches!(domain, "climate" | "water_heater") && unit(&a).is_empty() {
                a["temperature_unit"] = json!(temperature)
            }
            let name = a["friendly_name"].as_str().unwrap_or(object).chars().take(160).collect::<String>();
            let caps = fields(domain, &a, &name);
            if caps.is_empty() {
                continue;
            }
            let group = groups.entry(key.clone()).or_insert_with(|| Group {
                candidate: Candidate {
                    key: key.clone(),
                    adapter: "homeassistant".into(),
                    name: d["name_by_user"].as_str().or_else(|| d["name"].as_str()).unwrap_or(&name).chars().take(160).collect(),
                    model: d["model"].as_str().map(|m| m.chars().take(160).collect()),
                    kind: String::new(),
                    detail: None,
                    capabilities: vec![],
                    needs: vec![],
                    device_id: None,
                    config: json!({}),
                },
                values: Map::new(),
                online: HashSet::new(),
            });
            natures.entry(key.clone()).or_default().push(nature(domain, &a).into());
            let c = &mut group.candidate;
            if c.capabilities.len() + caps.len() > 256 {
                continue;
            }
            for mut cap in caps {
                if domain == "sensor" && cap.kind == "text" && num(&s["state"]).is_some() {
                    cap.kind = "number".into()
                }
                // “Restart” and “Identify” are diagnostic buttons, not what a device is for.
                cap.setting = cap.writable
                    && registry
                        .get(entity)
                        .is_some_and(|e| e["entity_category"] == "config" || domain == "button" && e["entity_category"] == "diagnostic");
                let role = cap.id.clone();
                let numeric = cap.kind == "number";
                let k = add(&mut c.capabilities, cap, &name);
                c.config[k] = json!({"entity":entity,"role":role,"numeric":numeric,"unit_of_measurement":unit(&a)});
            }
            group.update(entity, s);
            keys.insert(entity.to_owned(), key);
        }
        for (key, g) in &mut groups {
            let c = &mut g.candidate;
            let domains: Vec<_> = natures[key].iter().map(String::as_str).collect();
            c.kind = kind(&c.capabilities, &format!("{} {}", c.name, c.model.as_deref().unwrap_or_default()), &domains);
            if c.kind == "valve" {
                for cap in &mut c.capabilities {
                    let route = &mut c.config[&cap.id];
                    if litres(cap, &mut route["unit_of_measurement"])
                        && let Some(v) = g.values.get_mut(&cap.id)
                    {
                        *v = json!(num(v).map(|v| normalize(route, v)));
                    }
                }
            }
        }
        Ok(Self { groups, keys, calls })
    }
    fn event(&mut self, hub: &Hub, event: &Value) {
        if event["event_type"] != "state_changed" {
            return;
        }
        let data = &event["data"];
        let entity = text(data, "entity_id");
        let Some(key) = self.keys.get(entity) else { return };
        let Some(g) = self.groups.get_mut(key) else { return };
        let delta = g.update(entity, &data["new_state"]);
        if let Some(d) = hub.device_by_key("homeassistant", key) {
            if !delta.is_empty() {
                hub.report(&d.id, delta)
            }
            hub.set_online(&d.id, !g.online.is_empty())
        }
    }
}

async fn send(ws: &mut Socket, v: Value) -> Result<()> {
    timeout(DEADLINE, ws.send(Message::Text(v.to_string().into()))).await??;
    Ok(())
}
async fn receive(ws: &mut Socket) -> Result<Value> {
    loop {
        match ws.next().await.context(OFFLINE)?? {
            Message::Text(s) => return Ok(serde_json::from_str(&s)?),
            Message::Close(_) => bail!(OFFLINE),
            _ => {}
        }
    }
}

async fn connect(cfg: &settings::HomeAssistant, calls: Sender<Call>) -> Result<(Socket, Bridge)> {
    let url = endpoint(cfg, true)?;
    let limit = Some(16 * 1024 * 1024);
    let options = WebSocketConfig::default().max_message_size(limit).max_frame_size(limit);
    let (mut ws, _) = connect_async_with_config(url.as_str(), Some(options), false).await?;
    ensure!(receive(&mut ws).await?["type"] == "auth_required", "{OFFLINE}");
    send(&mut ws, json!({"type":"auth","access_token":cfg.token})).await?;
    ensure!(receive(&mut ws).await?["type"] == "auth_ok", "{OFFLINE}");
    let mut replies = HashMap::new();
    for (id, method) in [(1, "config/device_registry/list"), (2, "config/entity_registry/list"), (3, "subscribe_events"), (4, "get_states")] {
        let mut request = json!({"id":id,"type":method});
        if id == 3 {
            request["event_type"] = json!("state_changed")
        }
        send(&mut ws, request).await?;
        loop {
            let mut reply = receive(&mut ws).await?;
            // Changes before get_states completes are already in its snapshot.
            if reply["type"] != "result" || reply["id"] != id {
                continue;
            }
            ensure!(reply["success"] == true, "{OFFLINE}");
            replies.insert(id, reply["result"].take());
            break;
        }
    }
    let mut pending = vec![];
    let mut temperature = "°C".to_string();
    if replies[&4].as_array().is_some_and(|states| {
        states.iter().any(|s| ["climate.", "water_heater."].iter().any(|d| text(s, "entity_id").starts_with(d)) && unit(&s["attributes"]).is_empty())
    }) {
        send(&mut ws, json!({"type":"get_config","id":5})).await?;
        loop {
            let reply = receive(&mut ws).await?;
            if reply["type"] == "event" {
                ensure!(pending.len() < 128 && reply.to_string().len() < 65536, "{OFFLINE}");
                pending.push(reply);
                continue;
            }
            ensure!(reply["id"] == 5, "{OFFLINE}");
            if let Some(t) = reply["result"]["unit_system"]["temperature"].as_str().filter(|s| s.len() <= 8) {
                temperature = t.to_owned();
            }
            break;
        }
    }
    let mut bridge = Bridge::load(&replies[&1], &replies[&2], &replies[&4], &temperature, calls)?;
    for event in pending {
        let data = &event["event"]["data"];
        let entity = text(data, "entity_id");
        if let Some(g) = bridge.keys.get(entity).and_then(|k| bridge.groups.get_mut(k)) {
            g.update(entity, &data["new_state"]);
        }
    }
    Ok((ws, bridge))
}

#[derive(Default)]
pub struct HomeAssistant {
    live: RwLock<Option<Bridge>>,
    ready: watch::Sender<bool>,
}

impl HomeAssistant {
    async fn session(&self, hub: &Hub, cfg: &settings::HomeAssistant, backoff: &mut u64) -> Result<()> {
        let (tx, mut calls) = mpsc::channel(32);
        let (mut ws, bridge) = timeout(DEADLINE, connect(cfg, tx)).await??;
        for d in hub.devices().iter().filter(|d| d.adapter == "homeassistant") {
            if let Some(g) = bridge.groups.get(&d.key) {
                g.attach(hub, d)
            }
        }
        *self.live.write().await = Some(bridge);
        self.ready.send_replace(true);
        *backoff = 1;
        let mut id = 5u64;
        let mut tick = tokio::time::interval_at(Instant::now() + Duration::from_secs(30), Duration::from_secs(30));
        let mut ping = None;
        let mut pending = HashMap::new();
        loop {
            tokio::select! {
                _ = tick.tick() => {
                    ensure!(ping.is_none(), "{OFFLINE}");
                    id += 1;
                    ping = Some(id);
                    send(&mut ws, json!({"type":"ping","id":id})).await?;
                }
                Some(mut call) = calls.recv() => {
                    if call.reply.is_closed() { continue }
                    ensure!(pending.len() < 64, "{OFFLINE}");
                    id += 1;
                    call.body["id"] = json!(id);
                    send(&mut ws,call.body).await?;
                    pending.insert(id,call.reply);
                }
                msg = receive(&mut ws) => {
                    let msg = msg?;
                    match text(&msg,"type") {
                        "event" => if let Some(b) = self.live.write().await.as_mut() { b.event(hub,&msg["event"]) },
                        "pong" if ping == msg["id"].as_u64() => ping = None,
                        "result" => if let Some(reply) = msg["id"].as_u64().and_then(|i|pending.remove(&i)) {
                            let _ = reply.send(msg["success"] == true);
                        },
                        _ => {}
                    }
                }
            }
        }
    }
    async fn clear(&self, hub: &Hub) {
        *self.live.write().await = None;
        self.ready.send_replace(false);
        for d in hub.devices().iter().filter(|d| d.adapter == "homeassistant") {
            hub.set_online(&d.id, false)
        }
    }
}

#[async_trait]
impl Adapter for HomeAssistant {
    fn id(&self) -> &str {
        "homeassistant"
    }
    fn transport(&self) -> &str {
        "homeassistant"
    }
    async fn run(self: Arc<Self>, hub: Arc<Hub>) {
        let mut settings = hub.settings_changed();
        loop {
            let config = settings.borrow_and_update().homeassistant.clone();
            let work = async {
                if let Some(cfg) = &config
                    && endpoint(cfg, true).is_ok()
                {
                    let mut backoff = 1;
                    loop {
                        let _ = self.session(&hub, cfg, &mut backoff).await;
                        self.clear(&hub).await;
                        sleep(Duration::from_secs(backoff)).await;
                        backoff = (backoff * 2).min(60);
                    }
                }
                std::future::pending::<()>().await
            };
            tokio::select! {_=settings.wait_for(|s|s.homeassistant!=config)=>{},_=work=>{}}
            self.clear(&hub).await
        }
    }
    async fn discover(&self, hub: &Arc<Hub>, kind: Option<&str>, found: Sender<Candidate>) -> Result<()> {
        endpoint(hub.settings().homeassistant.as_ref().context(SETTINGS)?, true)?;
        let mut ready = self.ready.subscribe();
        timeout(DEADLINE, ready.wait_for(|up| *up)).await.ok().and_then(Result::ok).context(OFFLINE)?;
        let list = self
            .live
            .read()
            .await
            .as_ref()
            .context(OFFLINE)?
            .groups
            .values()
            .filter(|g| kind.is_none_or(|k| g.candidate.kind == k))
            .map(|g| g.candidate.clone())
            .collect::<Vec<_>>();
        for c in list {
            found.send(c).await?
        }
        Ok(())
    }
    async fn pair(&self, _: &Arc<Hub>, c: Candidate, _: Map<String, Value>) -> Result<Candidate> {
        Ok(self
            .live
            .read()
            .await
            .as_ref()
            .context(OFFLINE)?
            .groups
            .get(&c.key)
            .context("Search for the Home Assistant device again.")?
            .candidate
            .clone())
    }
    async fn attach(&self, hub: &Arc<Hub>, d: &Device) -> Result<()> {
        if let Some(g) = self.live.read().await.as_ref().and_then(|b| b.groups.get(&d.key)) {
            g.attach(hub, d)
        }
        Ok(())
    }
    async fn command(&self, _: &Arc<Hub>, d: &Device, cap: &str, v: &Value) -> Result<()> {
        let (reply, rx) = oneshot::channel();
        {
            let live = self.live.read().await;
            let bridge = live.as_ref().context(OFFLINE)?;
            let group = bridge.groups.get(&d.key).context("Search for the Home Assistant device again.")?;
            ensure!(group.candidate.config[cap] == d.config[cap], "Refresh the device and try again.");
            bridge.calls.try_send(Call { body: service(&d.config[cap], v)?, reply }).ok().context(OFFLINE)?;
        }
        ensure!(
            timeout(DEADLINE, rx).await.ok().and_then(Result::ok).context(OFFLINE)?,
            "Check the device and service permissions in Home Assistant."
        );
        Ok(())
    }
    async fn snapshot(&self, hub: &Arc<Hub>, d: &Device) -> Result<Vec<u8>> {
        let settings = hub.settings();
        let cfg = settings.homeassistant.as_ref().context(SETTINGS)?;
        let mut url = endpoint(cfg, false)?;
        let entity = text(&d.config["stream"], "entity");
        ensure!(entity.starts_with("camera."), "Choose a Home Assistant camera.");
        url.path_segments_mut().ok().context(SETTINGS)?.push(entity);
        let error = "Check the camera and token in Home Assistant.";
        let http = crate::net::client().timeout(DEADLINE).redirect(reqwest::redirect::Policy::none()).build().ok().context(error)?;
        let mut response = http.get(url).bearer_auth(&cfg.token).send().await.ok().context(error)?;
        ensure!(response.status().is_success(), "{error}");
        let mut bytes = vec![];
        while let Some(chunk) = response.chunk().await.ok().context(error)? {
            ensure!(bytes.len() + chunk.len() <= 8 * 1024 * 1024, "Reduce the camera resolution.");
            bytes.extend_from_slice(&chunk)
        }
        ensure!(bytes.starts_with(&[0xff, 0xd8]), "Choose a camera with JPEG snapshots.");
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests;
