//! KNX through an interface or router, KNXnet/IP tunnelling over UDP 3671. The frames, service codes and data point types are facts
//! from xknx (MIT, https://github.com/XKNX/xknx) and the public list of data point types of the KNX Association.
//! The bus has no list of devices, so the owner types the group addresses. An interface has only a few connections, often one: `listen`
//! keeps it and commands borrow it.
//!
//! shortcut: neither KNX Secure nor tunnelling over TCP, add them once somebody's interface allows nothing else
use super::*;
use crate::adapters::{driven, mqtt::entities::rgb};
use std::collections::VecDeque;
use tokio::time::Instant;

#[derive(Default)]
pub struct Knx(Held<Tunnel>);

const EXAMPLE: &str = "write the address, the type and the name, such as 1/1/1 on Kitchen light.";
const EVERYONE: &str = "224.0.23.12:3671";
const READ: u16 = 0x000;
const ANSWER: u16 = 0x040;
const WRITE: u16 = 0x080;

/// The word for it, its data point type if that alone says what it is, the main type, our capability, and what the number on the bus is
/// multiplied by.
const TYPES: &[(&str, &str, u16, &str, f64)] = &[
    ("on", "1.001", 1, "on", 1.),
    ("brightness", "5.001", 5, "brightness", 100. / 255.),
    ("color", "232.600", 232, "color", 1.),
    ("color_temp", "7.600", 7, "color_temp", 1.),
    ("move", "1.008", 1, "move", 1.),
    // What is sent to stop: 1.007 takes any step for it, 1.010 has a value of its own.
    ("stop", "1.007", 1, "stop", 1.),
    ("", "1.010", 1, "stop", 0.),
    ("position", "", 5, "position", 100. / 255.),
    ("temperature", "9.001", 9, "temperature", 1.),
    ("", "14.068", 14, "temperature", 1.),
    ("target_temperature", "", 9, "target_temperature", 1.),
    ("humidity", "9.007", 9, "humidity", 1.),
    ("illuminance", "9.004", 9, "illuminance", 1.),
    ("", "7.013", 7, "illuminance", 1.),
    ("co2", "9.008", 9, "co2", 1.),
    ("power", "14.056", 14, "power", 1.),
    ("", "9.024", 9, "power", 1000.),
    ("energy", "13.013", 13, "energy", 1.),
    ("", "13.010", 13, "energy", 0.001),
    ("voltage", "14.027", 14, "voltage", 1.),
    ("", "9.020", 9, "voltage", 0.001),
    ("current", "14.019", 14, "current", 1.),
    ("", "7.012", 7, "current", 0.001),
    ("", "9.021", 9, "current", 0.001),
    ("motion", "1.018", 1, "motion", 1.),
    ("contact", "1.019", 1, "contact", 1.),
    ("leak", "", 1, "leak", 1.),
    ("smoke", "", 1, "smoke", 1.),
];

// ── What the owner typed ──────────────────────────────────────────────────────

struct Point {
    /// Where commands go, and where the state is said.
    to: u16,
    from: u16,
    main: u16,
    cap: &'static str,
    scale: f64,
}
struct Group {
    /// Its first address as it was typed.
    id: String,
    name: String,
    points: Vec<Point>,
}

fn address(text: &str) -> Option<u16> {
    let parts: Vec<u16> = text.split('/').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let all = match parts[..] {
        [a @ 0..=31, b @ 0..=7, c @ 0..=255] => a << 11 | b << 8 | c,
        [a @ 0..=31, b @ 0..=2047] => a << 11 | b,
        _ => return None,
    };
    (all != 0).then_some(all)
}

/// `1/1/1 1/4/1 on Kitchen light`: the address, the one that says the state if there is one, the type, the name. What has the same name is
/// one device. An entry starts with its address, so that it does not matter how the owner parts them: by lines, semicolons or nothing.
fn groups(text: &str) -> Result<Vec<Group>> {
    let mut entries: Vec<Vec<&str>> = vec![];
    for word in text.split(|c: char| c.is_whitespace() || c == ';').filter(|w| !w.is_empty()) {
        match entries.last_mut() {
            Some(entry) if address(word).is_none() || entry.len() == 1 => entry.push(word),
            _ => entries.push(vec![word]),
        }
    }
    ensure!(entries.len() <= 500, "These are too many addresses. Keep to 500.");
    let mut out: Vec<Group> = vec![];
    for entry in entries {
        let wrong = || format!("“{}”: {EXAMPLE}", entry.join(" ").chars().take(80).collect::<String>());
        let to = address(entry[0]).with_context(wrong)?;
        let second = entry.get(1).and_then(|w| address(w));
        let rest = &entry[if second.is_some() { 2 } else { 1 }..];
        let kind = rest.first().map(|w| w.to_lowercase()).with_context(wrong)?;
        let (.., main, cap, scale) = *TYPES.iter().find(|(word, dpt, ..)| *word == kind || *dpt == kind).with_context(wrong)?;
        let name = rest[1..].join(" ");
        ensure!(!name.is_empty(), wrong());
        let point = Point { to, from: second.unwrap_or(to), main, cap, scale };
        match out.iter_mut().find(|g| g.name == name) {
            Some(g) => g.points.push(point),
            None => out.push(Group { id: entry[0].into(), name, points: vec![point] }),
        }
    }
    // A percentage beside "up and down" is where the shutter is.
    for g in out.iter_mut().filter(|g| g.points.iter().any(|p| p.cap == "move")) {
        g.points.iter_mut().filter(|p| p.cap == "brightness").for_each(|p| p.cap = "position");
    }
    ensure!(!out.is_empty(), "Group addresses: {EXAMPLE}");
    Ok(out)
}

fn thing(link: &Link, g: &Group) -> Thing {
    let has = |all: &[&str]| g.points.iter().any(|p| all.contains(&p.cap));
    let kind = if has(&["move", "position"]) {
        "cover"
    } else if has(&["brightness", "color", "color_temp"]) {
        "light"
    } else if has(&["target_temperature"]) {
        "thermostat"
    } else if has(&["on"]) {
        if has(&["power", "energy"]) { "plug" } else { "switch" }
    } else if let Some(p) = g.points.iter().find(|p| ["motion", "contact", "leak", "smoke"].contains(&p.cap)) {
        p.cap
    } else if has(&["power", "energy", "voltage", "current"]) {
        "meter"
    } else {
        "climate_sensor"
    };
    let home = Some(link.get("serial")).filter(|s| !s.is_empty()).unwrap_or(&link.id);
    let mut t = Thing::new(format!("{home}:{}", g.id), &g.name, kind);
    let number = Capability::number;
    for p in &g.points {
        t.can(match p.cap {
            "stop" => continue,
            "move" => driven(has(&["stop"]))[1].clone(),
            "on" => Capability::bool("on").writable(),
            "motion" | "contact" | "leak" | "smoke" => Capability::bool(p.cap),
            "brightness" | "position" => number(p.cap, "%").writable().range(0., 100.),
            "color" => Capability { kind: "text".into(), ..number("color", "").writable() },
            "color_temp" => number("color_temp", "K").writable().range(2000., 6500.),
            "target_temperature" => number(p.cap, "°C").writable().range(5., 35.),
            "temperature" => number(p.cap, "°C"),
            "humidity" => number(p.cap, "%"),
            "illuminance" => number(p.cap, "lx"),
            "co2" => number(p.cap, "ppm"),
            "power" => number(p.cap, "W"),
            "energy" => number(p.cap, "kWh"),
            "voltage" => number(p.cap, "V"),
            _ => number(p.cap, "A"),
        });
        if p.cap == "position" {
            t.can(driven(false)[0].clone());
        }
    }
    t
}

// ── Values on the bus ─────────────────────────────────────────────────────────

/// What was said to a group address. A value of up to six bits travels inside the command itself, so `data` is that byte or what follows.
#[derive(Debug, PartialEq)]
struct Telegram {
    to: u16,
    service: u16,
    data: Vec<u8>,
}

fn telegram(cemi: &[u8]) -> Option<Telegram> {
    let rest = cemi.get(2 + *cemi.get(1)? as usize..)?;
    let (length, group) = (*rest.get(6)? as usize, rest[1] & 0x80 != 0);
    let (command, small) = (u16::from_be_bytes([*rest.get(7)?, *rest.get(8)?]), rest[8] & 0x3F);
    let data = if length == 1 { vec![small] } else { rest.get(9..8 + length)?.to_vec() };
    // Something from the bus, or our own words once somebody there has confirmed them.
    let said = cemi[0] == 0x29 || cemi[0] == 0x2E && rest[0] & 1 == 0;
    (said && group).then(|| Telegram { to: u16::from_be_bytes([rest[4], rest[5]]), service: command & 0x3C0, data })
}
fn cemi(to: u16, service: u16, data: &[u8], small: bool) -> Vec<u8> {
    let [a, b] = to.to_be_bytes();
    let mut out = vec![0x11, 0, 0xBC, 0xE0, 0, 0, a, b, 1, 0, service as u8];
    match data {
        [bits] if small => out[10] |= bits & 0x3F,
        data => {
            out[8] += data.len() as u8;
            out.extend(data);
        }
    }
    out
}

fn decode(main: u16, data: &[u8]) -> Option<f64> {
    Some(match (main, data) {
        (1, [b]) => (b & 1) as f64,
        (5, [b]) => *b as f64,
        (7, [a, b]) => u16::from_be_bytes([*a, *b]) as f64,
        (9, [a, b]) if [*a, *b] != [0x7F, 0xFF] => {
            let raw = u16::from_be_bytes([*a, *b]);
            let mantissa = (raw & 0x7FF) as i32 - if raw & 0x8000 != 0 { 2048 } else { 0 };
            0.01 * mantissa as f64 * f64::from(1u32 << (raw >> 11 & 0xF))
        }
        (13, [a, b, c, d]) => i32::from_be_bytes([*a, *b, *c, *d]) as f64,
        (14, [a, b, c, d]) => Some(f32::from_be_bytes([*a, *b, *c, *d]) as f64).filter(|v| v.is_finite())?,
        _ => return None,
    })
}
/// And back, for the types that can be set.
fn encode(main: u16, value: f64) -> Vec<u8> {
    match main {
        1 | 5 => vec![value.round() as u8],
        9 => {
            let (mut mantissa, mut exponent) = (value * 100., 0u16);
            while !(-2048. ..2047.5).contains(&mantissa) && exponent < 15 {
                mantissa /= 2.;
                exponent += 1;
            }
            let raw = mantissa.round() as i32 as u16;
            ((raw & 0x8000) | exponent << 11 | raw & 0x7FF).to_be_bytes().to_vec()
        }
        _ => (value.round() as u16).to_be_bytes().to_vec(),
    }
}

fn state(p: &Point, data: &[u8]) -> Option<Value> {
    if let ("color", [r, g, b]) = (p.cap, data) {
        return Some(json!({"color": format!("#{}", hex::encode([r, g, b].map(|b| *b)))}));
    }
    let raw = decode(p.main, data)?;
    let value = (raw * p.scale * 100.).round() / 100.;
    Some(match p.cap {
        "move" | "stop" | "color" => return None,
        "on" | "motion" | "contact" | "leak" | "smoke" => json!({p.cap: raw != 0.}),
        "brightness" => json!({"brightness": value.round()}),
        // The bus counts how far a shutter is closed.
        "position" => json!({"position": 100. - value.round(), "status": if value.round() < 100. { "open" } else { "closed" }}),
        _ => json!({p.cap: value}),
    })
}

fn order(g: &Group, cap: &str, value: &Value) -> Result<Vec<u8>> {
    let find = |cap: &str| g.points.iter().find(|p| p.cap == cap).context(GONE);
    let number = value.as_f64().unwrap_or_default();
    let (p, raw) = match (cap, value.as_str()) {
        ("action", Some("stop")) => (find("stop")?, find("stop")?.scale),
        ("action", Some("open")) => (find("move")?, 0.),
        ("action", Some("close")) => (find("move")?, 1.),
        ("on", _) => (find("on")?, if value == true { 1. } else { 0. }),
        ("position", _) => (find(cap)?, (100. - number) * 2.55),
        ("brightness", _) => (find(cap)?, number * 2.55),
        ("target_temperature" | "color_temp", _) => (find(cap)?, number),
        ("color", _) => return Ok(cemi(find(cap)?.to, WRITE, &rgb(value).context(GONE)?, false)),
        _ => bail!(GONE),
    };
    Ok(cemi(p.to, WRITE, &encode(p.main, raw), p.main == 1))
}

// ── The interface ─────────────────────────────────────────────────────────────

fn frame(service: u16, body: &[&[u8]]) -> Vec<u8> {
    let body = body.concat();
    let mut out = vec![6, 0x10];
    out.extend(service.to_be_bytes());
    out.extend((body.len() as u16 + 6).to_be_bytes());
    out.extend(body);
    out
}
fn opened(data: &[u8]) -> Option<(u16, &[u8])> {
    let whole = data.len() >= 6 && data[..2] == [6, 0x10] && u16::from_be_bytes([data[4], data[5]]) as usize == data.len();
    whole.then(|| (u16::from_be_bytes([data[2], data[3]]), &data[6..]))
}
/// Where answers go: an address and a port in the form of the protocol.
fn door(at: SocketAddr) -> [u8; 8] {
    let [a, b, c, d] = if let IpAddr::V4(ip) = at.ip() { ip.octets() } else { [0; 4] };
    let [high, low] = at.port().to_be_bytes();
    [8, 1, a, b, c, d, high, low]
}

/// The serial number and the name of an interface out of its description, if it offers tunnelling.
fn described(mut blocks: &[u8]) -> Option<(String, String)> {
    let (mut own, mut tunnels) = (None, false);
    while let Some(length) = blocks.first().map(|l| *l as usize).filter(|l| (2..=blocks.len()).contains(l)) {
        let block = &blocks[..length];
        match block[1] {
            1 if length >= 54 => {
                let name: String = block[24..54].iter().take_while(|b| **b != 0).map(|b| *b as char).collect();
                own = Some((hex::encode(&block[8..14]), name));
            }
            2 => tunnels = block[2..].chunks(2).any(|family| family[0] == 4),
            _ => {}
        }
        blocks = &blocks[length..];
    }
    own.filter(|_| tunnels)
}
async fn describe(link: &Link) -> Result<(String, String)> {
    let to = link.socket(3671).await?;
    let socket = UdpSocket::bind("0.0.0.0:0").await?;
    socket.connect(to).await.ok().context(SILENT)?;
    let question = frame(0x0203, &[&door(socket.local_addr()?)]);
    let answer = async {
        for _ in 0..3 {
            socket.send(&question).await.ok().context(SILENT)?;
            let mut buffer = [0; 1024];
            if let Ok(Ok(n)) = timeout(Duration::from_secs(1), socket.recv(&mut buffer)).await
                && let Some((0x0204, body)) = opened(&buffer[..n])
            {
                return described(body).context("This device offers no KNX tunnelling. Enter the address of a KNX/IP interface.");
            }
        }
        bail!(SILENT)
    };
    answer.await
}

enum Heard {
    Said(Vec<u8>),
    Taken(u8),
    Alive(u8),
}

struct Tunnel {
    socket: UdpSocket,
    door: [u8; 8],
    channel: u8,
    /// The numbers of the next telegram there and back.
    there: u8,
    back: u8,
    /// What came while somebody was waiting for an answer.
    heard: VecDeque<Vec<u8>>,
}

/// The interface would keep the place for two more minutes.
impl Drop for Tunnel {
    fn drop(&mut self) {
        let _ = self.socket.try_send(&frame(0x0209, &[&[self.channel, 0], &self.door]));
    }
}

impl Tunnel {
    // shortcut: telegrams go to the same port as everything else, follow the second address of the answer once an interface wants another
    async fn open(link: &Link) -> Result<Self> {
        let to = link.socket(3671).await?;
        let socket = UdpSocket::bind("0.0.0.0:0").await?;
        socket.connect(to).await.ok().context(SILENT)?;
        let door = door(socket.local_addr()?);
        socket.send(&frame(0x0205, &[&door, &door, &[4, 4, 2, 0]])).await.ok().context(SILENT)?;
        let mut buffer = [0; 1024];
        let answer = async {
            loop {
                let n = socket.recv(&mut buffer).await.ok().context(SILENT)?;
                if let Some((0x0206, [channel, status, ..])) = opened(&buffer[..n]) {
                    ensure!(*status != 0x24, "All connections of the KNX interface are taken. Close ETS or whatever else uses it.");
                    ensure!(*status == 0, "The KNX interface refused the connection.");
                    return Ok(*channel);
                }
            }
        };
        let channel = timeout(Duration::from_secs(5), answer).await.ok().context(SILENT)??;
        Ok(Self { socket, door, channel, there: 0, back: 0, heard: VecDeque::new() })
    }

    /// The next frame that is meant for us. Loses nothing when it is given up halfway.
    async fn receive(&mut self) -> Result<Heard> {
        let mut buffer = [0; 1024];
        loop {
            let n = self.socket.recv(&mut buffer).await.ok().context(SILENT)?;
            match opened(&buffer[..n]) {
                Some((0x0420, [_, channel, number, _, said @ ..])) if *channel == self.channel => {
                    // It repeats what was not confirmed in time.
                    let again = number.wrapping_add(1) == self.back;
                    if *number == self.back || again {
                        let _ = self.socket.try_send(&frame(0x0421, &[&[4, self.channel, *number, 0]]));
                    }
                    if *number == self.back {
                        self.back = self.back.wrapping_add(1);
                        return Ok(Heard::Said(said.to_vec()));
                    }
                }
                Some((0x0421, [_, channel, number, 0])) if *channel == self.channel => return Ok(Heard::Taken(*number)),
                Some((0x0208, [channel, status])) if *channel == self.channel => return Ok(Heard::Alive(*status)),
                Some((0x0209, [channel, ..])) if *channel == self.channel => {
                    let _ = self.socket.try_send(&frame(0x020A, &[&[self.channel, 0]]));
                    bail!(SILENT);
                }
                _ => {}
            }
        }
    }
    /// Sends it again and again until the answer is there.
    async fn until(&mut self, frame: &[u8], tries: u32, mut done: impl FnMut(&Heard) -> bool) -> Result<()> {
        for _ in 0..tries {
            self.socket.send(frame).await.ok().context(SILENT)?;
            let end = Instant::now() + Duration::from_secs(1);
            while let Ok(heard) = tokio::time::timeout_at(end, self.receive()).await {
                match heard? {
                    one if done(&one) => return Ok(()),
                    Heard::Said(said) => self.heard.push_back(said),
                    _ => {}
                }
            }
        }
        bail!(SILENT)
    }
    async fn say(&mut self, cemi: &[u8]) -> Result<()> {
        let number = self.there;
        self.until(&frame(0x0420, &[&[4, self.channel, number, 0], cemi]), 2, |h| matches!(h, Heard::Taken(n) if *n == number)).await?;
        self.there = number.wrapping_add(1);
        Ok(())
    }
    async fn alive(&mut self) -> Result<()> {
        self.until(&frame(0x0207, &[&[self.channel, 0], &self.door]), 3, |h| matches!(h, Heard::Alive(0))).await
    }
}

fn asked(g: &Group) -> impl Iterator<Item = u16> {
    g.points.iter().filter(|p| !["move", "stop"].contains(&p.cap)).map(|p| p.from)
}

#[async_trait]
impl Maker for Knx {
    fn about(&self) -> About {
        let addresses = "Group addresses, one in a line, such as: 1/1/1 on Kitchen light";
        About {
            id: "knx",
            name: "KNX",
            cloud: false,
            kind: "other",
            needs: vec![host(), Need { lines: true, ..ask("addresses", addresses) }],
            mdns: None,
        }
    }
    async fn connect(&self, _: &Client, link: &Link) -> Result<Step> {
        groups(link.get("addresses"))?;
        Ok(Step::Done(Map::from_iter([("serial".into(), json!(describe(link).await?.0))])))
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        Ok(groups(link.get("addresses"))?.iter().map(|g| thing(link, g)).collect())
    }
    /// Only whether the interface is there; what the bus says comes through `listen`.
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        match self.0.borrow(link) {
            None => drop(describe(link).await?),
            Some(tunnel) => {
                let all = groups(link.get("addresses"))?;
                let new = all.iter().filter(|g| devices.iter().any(|d| d.key == thing(link, g).key && d.state.is_empty()));
                for address in new.flat_map(asked).take(50) {
                    tunnel.lock().await.say(&cemi(address, READ, &[0], true)).await?;
                    sleep(Duration::from_millis(150)).await;
                }
            }
        }
        self.list(http, link).await
    }
    async fn command(&self, _: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let all = groups(link.get("addresses"))?;
        let group = all.iter().find(|g| thing(link, g).key == d.key).context("This device is no longer among the group addresses.")?;
        let order = order(group, cap, value)?;
        match self.0.borrow(link) {
            Some(tunnel) => tunnel.lock().await.say(&order).await,
            None => Tunnel::open(link).await?.say(&order).await,
        }
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(300)
    }
    async fn listen(&self, _: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let all: Vec<(String, Group)> = groups(link.get("addresses"))?.into_iter().map(|g| (thing(link, &g).key, g)).collect();
        let tunnel = self.0.keep(link, Tunnel::open(link).await?);
        let mut questions: VecDeque<u16> = all.iter().flat_map(|(_, g)| asked(g)).collect();
        let mut checked = Instant::now();
        loop {
            let said = {
                let mut tunnel = tunnel.lock().await;
                if checked.elapsed() > Duration::from_secs(60) {
                    tunnel.alive().await?;
                    checked = Instant::now();
                }
                // The bus is slow and belongs to the switches on the wall first.
                if let Some(address) = questions.pop_front() {
                    tunnel.say(&cemi(address, READ, &[0], true)).await?;
                }
                match tunnel.heard.pop_front() {
                    Some(said) => said,
                    None => match timeout(Duration::from_millis(150), tunnel.receive()).await {
                        Ok(Ok(Heard::Said(said))) => said,
                        Ok(Err(e)) => return Err(e),
                        _ => continue,
                    },
                }
            };
            let Some(t) = telegram(&said).filter(|t| [ANSWER, WRITE].contains(&t.service)) else { continue };
            for (key, g) in &all {
                for p in g.points.iter().filter(|p| p.from == t.to) {
                    if let Some(Value::Object(state)) = state(p, &t.data) {
                        tx.send(Change::Says { key: key.clone(), state }).await?;
                    }
                }
            }
        }
    }
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        let everyone: SocketAddr = EVERYONE.parse()?;
        // The question has to say where the answer goes, so the address the hub has in this network is needed.
        let probe = UdpSocket::bind("0.0.0.0:0").await?;
        probe.connect(everyone).await?;
        let socket = UdpSocket::bind("0.0.0.0:0").await?;
        let door = door(SocketAddr::new(probe.local_addr()?.ip(), socket.local_addr()?.port()));
        let mut pass = once(found);
        shout(&socket, everyone, &frame(0x0201, &[&door]), |ip, data| {
            if let Some((_, name)) = opened(data).filter(|(service, body)| *service == 0x0202 && body.len() > 8).and_then(|(_, b)| described(&b[8..]))
            {
                pass(ip.to_string(), name);
            }
            None
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::{super::lifx::tests::added, *};

    const HOME: &str = "1/1/1 1/4/1 on Kitchen light 1/1/2 5.001 Kitchen light; 2/1/1 1.008 Shutter 2/1/2 stop Shutter 2/1/3 5.001 Shutter
        3/1 9.001 Hall 3/2 9.007 Hall; 4/0/1 color Strip; 4/0/2 9.024 Oven";

    fn of(name: &str) -> Group {
        groups(HOME).unwrap().into_iter().find(|g| g.name == name).unwrap()
    }

    #[test]
    fn addresses_become_devices() {
        let link = Link { id: "home".into(), ..Default::default() };
        let all: Vec<Thing> = groups(HOME).unwrap().iter().map(|g| thing(&link, g)).collect();
        let shown: Vec<_> = all.iter().map(|t| (t.key.as_str(), t.name.as_str(), t.kind.as_str(), t.caps.len())).collect();
        let expected = [
            ("home:1/1/1", "Kitchen light", "light", 2),
            ("home:2/1/1", "Shutter", "cover", 3),
            ("home:3/1", "Hall", "climate_sensor", 2),
            ("home:4/0/1", "Strip", "light", 1),
            ("home:4/0/2", "Oven", "meter", 1),
        ];
        assert_eq!(shown, expected);
        assert_eq!(all[1].caps[0].options, ["open", "stop", "close"]);
        assert_eq!((of("Kitchen light").points[0].to, of("Kitchen light").points[0].from), (0x0901, 0x0C01));
        for wrong in ["", "Kitchen", "1/1/1 on", "1/1/1 what Lamp", "1/9/1 on Lamp", "0/0/0 on Lamp", "1/1/1 1/1/2 1/1/3 on Lamp"] {
            assert!(groups(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn values_on_the_bus() {
        let says = |name: &str, i: usize, data: &[u8]| state(&of(name).points[i], data);
        assert_eq!(says("Kitchen light", 0, &[1]), Some(json!({"on": true})));
        assert_eq!(says("Kitchen light", 1, &[128]), Some(json!({"brightness": 50.0})));
        assert_eq!(says("Shutter", 2, &[255]), Some(json!({"position": 0.0, "status": "closed"})));
        assert_eq!(says("Hall", 0, &[0x0C, 0x1A]), Some(json!({"temperature": 21.0})));
        assert_eq!(says("Hall", 0, &[0x8A, 0x24]), Some(json!({"temperature": -30.0})));
        assert_eq!((says("Hall", 0, &[0x7F, 0xFF]), says("Hall", 0, &[1]), says("Shutter", 0, &[1])), (None, None, None));
        assert_eq!(says("Strip", 0, &[255, 0, 16]), Some(json!({"color": "#ff0010"})));
        assert_eq!(says("Oven", 0, &encode(9, 2.5)), Some(json!({"power": 2500.0})));
        for v in [-30., 0., 21.5, 100000.] {
            assert!((decode(9, &encode(9, v)).unwrap() - v).abs() <= v.abs() / 1000. + 0.005, "{v}");
        }
        let sent = |name: &str, cap, v| hex::encode(order(&of(name), cap, &v).unwrap());
        assert_eq!(sent("Kitchen light", "on", json!(true)), "1100bce000000901010081");
        assert_eq!(sent("Kitchen light", "brightness", json!(100)), "1100bce000000902020080ff");
        assert_eq!(sent("Shutter", "action", json!("close")), "1100bce000001101010081");
        assert!(order(&of("Oven"), "power", &json!(1)).is_err());
        assert!(telegram(&[]).is_none() && telegram(&[0x29, 200, 1]).is_none());
        let own = |control: u8| telegram(&[&[0x2E, 0, control], &order(&of("Shutter"), "action", &json!("close")).unwrap()[3..]].concat());
        assert_eq!(own(0xBC), Some(Telegram { to: 0x1101, service: WRITE, data: vec![1] }));
        assert_eq!(own(0xBD), None);
    }

    /// An interface with one lamp behind it: the address for commands has no state, the other one answers.
    #[tokio::test]
    async fn describe_listen_and_command() {
        let interface = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let host = interface.local_addr().unwrap().to_string();
        let served = tokio::spawn(async move {
            let (mut buffer, mut number, mut on) = ([0; 1024], 0, 0);
            loop {
                let (n, from) = interface.recv_from(&mut buffer).await.unwrap();
                let (service, body) = opened(&buffer[..n]).unwrap();
                let mut say = |cemi: Vec<u8>| {
                    number += 1;
                    frame(0x0420, &[&[4, 7, number - 1, 0], &cemi])
                };
                let answers = match service {
                    0x0203 => {
                        let mut own = [0; 54];
                        (own[0], own[1], own[13], own[24]) = (54, 1, 9, b'K');
                        vec![frame(0x0204, &[&own, &[4, 2, 4, 1]])]
                    }
                    0x0205 => vec![frame(0x0206, &[&[7, 0], &body[..8], &[4, 4, 0x11, 1]])],
                    0x0420 => {
                        let mut told = body[4..].to_vec();
                        told[0] = 0x29;
                        let told = telegram(&told).unwrap();
                        let taken = frame(0x0421, &[&[4, 7, body[2], 0]]);
                        match (told.to, told.service) {
                            (0x0C01, READ) => vec![taken, say([&[0x29], &cemi(0x0C01, ANSWER, &[on], true)[1..]].concat())],
                            (0x0901, WRITE) => {
                                on = told.data[0];
                                vec![say([&[0x29], &cemi(0x0C01, WRITE, &[on], true)[1..]].concat()), taken]
                            }
                            _ => vec![taken],
                        }
                    }
                    0x0209 => return body[0],
                    _ => vec![],
                };
                for one in answers {
                    interface.send_to(&one, from).await.unwrap();
                }
            }
        });
        let mut link = super::super::lifx::tests::link(host, &[("addresses", "1/1/1 1/4/1 on Lamp")]);
        let (maker, http) = (Knx::default(), Client::new());
        let Step::Done(keys) = maker.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys.extend(keys);
        let lamp = added(&maker.read(&http, &link, &[]).await.unwrap()[0]);
        assert_eq!(lamp.key, "000000000009:1/1/1");
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let owner = async {
            let mut on = async || matches!(rx.recv().await, Some(Change::Says { state, .. }) if state["on"] == true);
            assert!(!on().await);
            maker.command(&http, &link, &lamp, "on", &json!(true)).await.unwrap();
            assert!(on().await);
        };
        tokio::select! {
            r = maker.listen(&http, &link, tx) => panic!("{r:?}"),
            _ = owner => {}
        }
        // Whoever goes gives the place back.
        assert_eq!(timeout(Duration::from_secs(2), served).await.unwrap().unwrap(), 7);
    }
}
