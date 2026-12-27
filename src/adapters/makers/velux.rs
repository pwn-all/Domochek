//! VELUX KLF 200: "Technical Specification for KLF 200 API", version 3.18 of 10 December 2019 by VELUX. Binary frames over TLS, port 51200.
//! The box allows two connections, so `listen` keeps one and everybody else borrows it.
use super::*;
use crate::adapters::driven;
use rumqttc::tokio_rustls::{TlsConnector, client::TlsStream};
use rustls::pki_types::ServerName;
use std::collections::VecDeque;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::Instant,
};

#[derive(Default)]
pub struct Velux(Held<Line>);

const BUSY: &str = "The box is busy. Try again in a moment.";
/// Positions go from 0, which is open, lit and unlocked, to this.
const END: u16 = 0xC800;
const STOP: u16 = 0xD200;

/// `length | command | data | checksum` in the frames of SLIP (RFC 1055), where C0 and DB are written as two bytes.
fn packed(command: u16, data: &[u8]) -> Vec<u8> {
    let mut raw = vec![0, data.len() as u8 + 3];
    raw.extend(command.to_be_bytes());
    raw.extend(data);
    raw.push(raw.iter().fold(0, |a, b| a ^ b));
    let mut out = vec![0xC0];
    for b in raw {
        match b {
            0xC0 => out.extend([0xDB, 0xDC]),
            0xDB => out.extend([0xDB, 0xDD]),
            b => out.push(b),
        }
    }
    out.push(0xC0);
    out
}
fn unpacked(frame: &[u8]) -> Option<(u16, Vec<u8>)> {
    let (mut raw, mut bytes) = (vec![], frame.iter());
    while let Some(b) = bytes.next() {
        raw.push(match b {
            0xDB => match bytes.next()? {
                0xDC => 0xC0,
                0xDD => 0xDB,
                _ => return None,
            },
            b => *b,
        });
    }
    let whole = raw.len() >= 5 && raw[0] == 0 && raw[1] as usize == raw.len() - 2 && raw.iter().fold(0, |a, b| a ^ b) == 0;
    whole.then(|| (u16::from_be_bytes([raw[2], raw[3]]), raw[4..raw.len() - 1].to_vec()))
}

struct Line {
    tls: TlsStream<TcpStream>,
    buffer: Vec<u8>,
    /// What came while somebody was waiting for an answer.
    heard: VecDeque<(u16, Vec<u8>)>,
    session: u16,
}

impl Line {
    async fn open(link: &Link) -> Result<Self> {
        let to = link.socket(51200).await?;
        let tcp = timeout(Duration::from_secs(3), TcpStream::connect(to)).await.ok().and_then(Result::ok).context(SILENT)?;
        let tls = timeout(
            Duration::from_secs(8),
            TlsConnector::from(Arc::new(believing()?)).connect(ServerName::try_from(link.host()).ok().context(SILENT)?, tcp),
        )
        .await;
        let tls = tls.ok().and_then(Result::ok).context("The box refused the connection. Unplug it for ten seconds and try again.")?;
        let mut line = Self { tls, buffer: vec![], heard: VecDeque::new(), session: rand::random() };
        let mut password = [0; 32];
        // The last byte has to stay zero.
        let typed = link.get("password").as_bytes();
        ensure!(typed.len() < password.len(), "This password is too long.");
        password[..typed.len()].copy_from_slice(typed);
        let said = line.ask(0x3000, &password, 0x3001).await?;
        ensure!(said.first() == Some(&0), "The box does not accept this password. It is the Wi-Fi password on its back.");
        Ok(line)
    }
    async fn send(&mut self, command: u16, data: &[u8]) -> Result<()> {
        self.tls.write_all(&packed(command, data)).await.ok().context(SILENT)?;
        self.tls.flush().await.ok().context(SILENT)
    }
    /// The next frame. Loses nothing when it is given up halfway.
    async fn receive(&mut self) -> Result<(u16, Vec<u8>)> {
        loop {
            while let Some(end) = self.buffer.iter().position(|b| *b == 0xC0) {
                let frame: Vec<u8> = self.buffer.drain(..=end).collect();
                if let Some(said) = unpacked(&frame[..end]) {
                    return Ok(said);
                }
            }
            ensure!(self.buffer.len() < 4096, "The answer is too long.");
            ensure!(self.tls.read_buf(&mut self.buffer).await.ok().context(SILENT)? > 0, SILENT);
        }
    }
    async fn wait(&mut self, wanted: impl Fn(u16, &[u8]) -> bool) -> Result<(u16, Vec<u8>)> {
        let answer = async {
            loop {
                match self.receive().await? {
                    (0, why) if why.first() == Some(&12) => bail!(SIGN_IN),
                    (0, _) => bail!(BUSY),
                    (command, data) if wanted(command, &data) => return Ok((command, data)),
                    other => self.heard.push_back(other),
                }
            }
        };
        timeout(Duration::from_secs(4), answer).await.ok().context(SILENT)?
    }
    async fn ask(&mut self, command: u16, data: &[u8], answer: u16) -> Result<Vec<u8>> {
        self.send(command, data).await?;
        Ok(self.wait(|c, _| c == answer).await?.1)
    }

    async fn nodes(&mut self) -> Result<Vec<Node>> {
        let mut all = vec![];
        // 1: nothing was taught to it yet.
        if self.ask(0x0202, &[], 0x0203).await?.first() == Some(&0) {
            while let (0x0204, data) = self.wait(|c, _| c == 0x0204 || c == 0x0205).await? {
                all.extend(node(&data));
                ensure!(all.len() <= 256, "The answer is too long.");
            }
        }
        Ok(all)
    }
    async fn drive(&mut self, node: u8, to: u16) -> Result<()> {
        self.session = self.session.wrapping_add(1);
        let session = self.session.to_be_bytes();
        // Told by a user, with a user's priority, about the main parameter: one value for one node.
        let mut data = [session.as_slice(), &[1, 3, 0, 0, 0], &to.to_be_bytes()].concat();
        data.resize(41, 0);
        data.extend([1, node]);
        data.resize(66, 0);
        let own = |c: u16, d: &[u8]| (c == 0x0301 || c == 0x0302) && d.starts_with(&session);
        self.send(0x0300, &data).await?;
        ensure!(self.wait(own).await?.1.get(2) == Some(&1), BUSY);
        // Before it moves it says whether it will.
        if let Ok((_, said)) = self.wait(own).await
            && said.get(7) == Some(&1)
        {
            bail!(match said.get(8) {
                Some(2) => "The device does not answer the box. Check its power.",
                Some(4) => "Something is in its way.",
                Some(0xE3) => "The rain sensor does not allow this.",
                Some(0xEB) => "The wind sensor does not allow this.",
                _ => "The device refused. Try again.",
            });
        }
        Ok(())
    }
}

#[derive(Clone)]
struct Node {
    id: u8,
    name: String,
    /// The type of actuator, and its subtype.
    class: (u16, u16),
    serial: String,
    state: u8,
    now: u16,
    target: u16,
}

fn word(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*data.get(at)?, *data.get(at + 1)?]))
}
fn node(data: &[u8]) -> Option<Node> {
    let class = word(data, 69)?;
    Some(Node {
        id: *data.first()?,
        name: String::from_utf8_lossy(data.get(4..68)?).trim_matches(['\0', ' ']).to_string(),
        class: (class >> 6, class & 0x3F),
        serial: data.get(76..84).filter(|s| s.iter().any(|b| *b != 0)).map(hex::encode).unwrap_or_default(),
        state: *data.get(84)?,
        now: word(data, 85)?,
        target: word(data, 87)?,
    })
}

fn thing(link: &str, n: &Node) -> Option<Thing> {
    let (kind, model) = match n.class.0 {
        1 | 17 => ("cover", "Venetian blind"),
        2 | 13 => ("cover", "Roller shutter"),
        3 | 16 => ("cover", "Awning"),
        4 => ("cover", "Window opener"),
        5 | 8 => ("gate", "Garage door"),
        7 => ("gate", "Gate"),
        10 => ("cover", "Blind"),
        18 | 24 => ("cover", "Shutter"),
        19 => ("cover", "Curtain"),
        20 => ("cover", "Ventilation"),
        6 => ("light", "Light"),
        9 => ("lock", "Lock"),
        15 => ("switch", "Switch"),
        _ => return None,
    };
    let key = if n.serial.is_empty() { format!("{link}:{}", n.id) } else { n.serial.clone() };
    let mut t = Thing::new(key, if n.name.is_empty() { model } else { &n.name }, kind);
    t.model = Some(model.into());
    // An awning is open when it is out, which the box counts as closed.
    let out = n.class.0 == 16;
    t.config = Map::from_iter([("node".into(), json!(n.id)), ("out".into(), json!(out))]);
    // Above the end are words such as "unknown".
    let open = |raw: u16| (raw <= END).then(|| (raw as f64 / 512.).round()).map(|closed| if out { closed } else { 100. - closed });
    let (now, target) = (open(n.now), open(n.target));
    let mut both = |cap: Capability, value: Value| {
        t.can(cap.clone());
        t.knows(cap, value);
    };
    let percent = |id: &str| Capability::number(id, "%").writable().range(0., 100.);
    match kind {
        "lock" => both(Capability::bool("lock").writable(), json!(now.map(|p| p == 0.))),
        "light" | "switch" => {
            both(Capability::bool("on").writable(), json!(now.map(|p| p > 0.)));
            // This subtype only knows on and off.
            if kind == "light" && n.class.1 != 0x3A {
                both(percent("brightness"), json!(now));
            }
        }
        _ => {
            let [status, action] = driven(true);
            [action, status.clone(), percent("position")].into_iter().for_each(|cap| t.can(cap));
            let word = match (n.state, now, target) {
                (4, Some(now), Some(to)) if now != to => Some(if to > now { "opening" } else { "closing" }),
                (_, Some(p), _) => Some(if p > 0. { "open" } else { "closed" }),
                _ => None,
            };
            t.knows(status, json!(word));
            t.knows(percent("position"), json!(now));
        }
    }
    Some(t)
}

fn order(d: &Device, cap: &str, value: &Value) -> Result<u16> {
    let open = match (cap, value.as_str()) {
        ("action", Some("stop")) => return Ok(STOP),
        ("action", Some("open")) => 100.,
        ("action", Some("close")) => 0.,
        ("on", _) => {
            if value == true {
                100.
            } else {
                0.
            }
        }
        ("lock", _) => {
            if value == true {
                0.
            } else {
                100.
            }
        }
        ("position" | "brightness", _) => value.as_f64().context(GONE)?.clamp(0., 100.),
        _ => bail!(GONE),
    };
    Ok(((if d.config["out"] == true { open } else { 100. - open }) * 512.).round() as u16)
}

#[async_trait]
impl Maker for Velux {
    fn about(&self) -> About {
        let needs = vec![host(), secret("password", "Password")];
        About { id: "velux", name: "VELUX KLF 200", cloud: false, kind: "cover", needs, mdns: None }
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        let nodes = match self.0.borrow(link) {
            Some(line) => line.lock().await.nodes().await?,
            None => Line::open(link).await?.nodes().await?,
        };
        Ok(nodes.iter().filter_map(|n| thing(&link.id, n)).collect())
    }
    async fn command(&self, _: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let (node, to) = (d.config["node"].as_u64().context(GONE)? as u8, order(d, cap, value)?);
        match self.0.borrow(link) {
            Some(line) => line.lock().await.drive(node, to).await,
            None => Line::open(link).await?.drive(node, to).await,
        }
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(300)
    }
    async fn listen(&self, _: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let mut line = Line::open(link).await?;
        // From now on the box tells every movement.
        line.ask(0x0240, &[], 0x0241).await?;
        let mut nodes = line.nodes().await?;
        let line = self.0.keep(link, line);
        let mut quiet = Instant::now();
        loop {
            let said = {
                let mut line = line.lock().await;
                // It hangs up after a quarter of an hour of silence.
                if quiet.elapsed() > Duration::from_secs(300) {
                    line.ask(0x000C, &[], 0x000D).await?;
                    quiet = Instant::now();
                }
                match line.heard.pop_front() {
                    Some(said) => said,
                    None => match timeout(Duration::from_millis(250), line.receive()).await {
                        Ok(said) => said?,
                        Err(_) => continue,
                    },
                }
            };
            let (0x0211, data) = said else { continue };
            let Some(n) = nodes.iter_mut().find(|n| data.first() == Some(&n.id)) else {
                // It was taught to the box just now.
                nodes = line.lock().await.nodes().await?;
                tx.send(Change::Look).await?;
                continue;
            };
            let was = thing(&link.id, n);
            if let (Some(state), Some(now), Some(target)) = (data.get(1), word(&data, 2), word(&data, 4)) {
                (n.state, n.now, n.target) = (*state, now, target);
            }
            for change in was.zip(thing(&link.id, n)).map(|(was, now)| news(&was, &now)).unwrap_or_default() {
                tx.send(change).await?;
            }
        }
    }
    /// It announces itself among all web pages of the network, and is known by its name.
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<(String, String)>(16);
        let ours = async {
            while let Some((host, name)) = rx.recv().await {
                if ["klf-200_", "velux_klf"].iter().any(|n| name.to_lowercase().starts_with(n)) {
                    found.send((host, name)).await?;
                }
            }
            Ok(())
        };
        tokio::try_join!(browse("_http._tcp.local.", tx), ours).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::{super::lifx::tests::added, *};
    use rumqttc::tokio_rustls::TlsAcceptor;

    fn information(id: u8, name: &str, class: u16, state: u8, now: u16, target: u16) -> Vec<u8> {
        let mut data = vec![0; 124];
        data[0] = id;
        data[4..4 + name.len()].copy_from_slice(name.as_bytes());
        data[69..71].copy_from_slice(&class.to_be_bytes());
        data[83] = if name.is_empty() { 0 } else { id };
        data[84] = state;
        data[85..87].copy_from_slice(&now.to_be_bytes());
        data[87..89].copy_from_slice(&target.to_be_bytes());
        data
    }

    #[test]
    fn frames_are_packed_and_unpacked() {
        assert_eq!(hex::encode(packed(0x000C, &[])), "c00003000c0fc0");
        let sent = packed(0x0211, &[0xC0, 0xDB, 7]);
        assert_eq!(unpacked(&sent[1..sent.len() - 1]), Some((0x0211, vec![0xC0, 0xDB, 7])));
        for broken in [&[][..], &[0, 3, 0, 12, 14], &[0, 9, 0, 12, 5], &[0xDB], &[0xDB, 1]] {
            assert_eq!(unpacked(broken), None);
        }
    }

    #[test]
    fn nodes_become_devices() {
        let of = |class: u16, state, now, target| thing("box", &node(&information(3, "Attic", class, state, now, target)).unwrap()).unwrap();
        let window = of(4 << 6 | 1, 4, 0xC800, 0x6400);
        assert_eq!((window.key.as_str(), window.kind.as_str()), ("0000000000000003", "cover"));
        assert_eq!(Value::Object(window.state.clone()), json!({"status": "opening", "position": 0.0}));
        let awning = of(16 << 6, 5, 0x3200, 0x3200);
        assert_eq!(Value::Object(awning.state.clone()), json!({"status": "open", "position": 25.0}));
        assert_eq!(
            (order(&added(&window), "position", &json!(25)).unwrap(), order(&added(&awning), "position", &json!(25)).unwrap()),
            (0x9600, 0x3200)
        );
        assert_eq!(order(&added(&window), "action", &json!("stop")).unwrap(), STOP);
        let lamp = of(6 << 6 | 0x3A, 5, 0, 0);
        assert_eq!(Value::Object(lamp.state.clone()), json!({"on": true}));
        assert_eq!(order(&added(&lamp), "on", &json!(false)).unwrap(), END);
        let unsure = of(6 << 6, 255, 0xF7FF, 0xF7FF);
        assert_eq!(Value::Object(unsure.state), json!({"on": null, "brightness": null}), "nor does it stay as it was");
        let lost = thing("box", &node(&information(9, "", 9 << 6, 255, 0xF7FF, 0xF7FF)).unwrap()).unwrap();
        assert_eq!((lost.key.as_str(), lost.name.as_str(), &lost.state["lock"], lost.caps.len()), ("box:9", "Lock", &Value::Null, 1));
        assert!(node(&[1, 2, 3]).is_none());
    }

    /// A box with one window, which reports a movement by itself and stays closed because it rains.
    #[tokio::test]
    async fn sign_in_listen_and_command() {
        let own = rcgen::generate_simple_self_signed(vec!["klf".into()]).unwrap();
        let key = rustls::pki_types::PrivatePkcs8KeyDer::from(own.signing_key.serialize_der());
        #[allow(deprecated)]
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()));
        let config = config.with_safe_default_protocol_versions().unwrap().with_no_client_auth();
        let acceptor = TlsAcceptor::from(Arc::new(config.with_single_cert(vec![own.cert.der().clone()], key.into()).unwrap()));
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = server.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            loop {
                let mut tls = acceptor.accept(server.accept().await.unwrap().0).await.unwrap();
                tokio::spawn(async move {
                    let mut buffer = vec![];
                    while tls.read_buf(&mut buffer).await.unwrap_or(0) > 0 {
                        while let Some(end) = buffer.iter().skip(1).position(|b| *b == 0xC0) {
                            let frame: Vec<u8> = buffer.drain(..end + 2).collect();
                            let (command, data) = unpacked(&frame[1..=end]).unwrap();
                            let window = information(3, "Attic", 4 << 6, 5, 0xC800, 0xC800);
                            let answers = match command {
                                0x3000 => vec![(0x3001, vec![u8::from(!data.starts_with(b"right\0"))])],
                                0x0202 => vec![(0x0203, vec![0, 1]), (0x0204, window), (0x0205, vec![])],
                                0x0240 => vec![(0x0241, vec![]), (0x0211, [&[3, 4, 0xC8, 0, 0, 0], [0; 14].as_slice()].concat())],
                                0x0300 => {
                                    assert_eq!((data.len(), &data[2..7], &data[41..43]), (66, &[1, 3, 0, 0, 0][..], &[1, 3][..]));
                                    // What comes of it, by how far it should go.
                                    let (run, why) = match data[7] {
                                        0 => (1, 0xE3),
                                        0x32 => (1, 2),
                                        0x64 => (1, 4),
                                        0x96 => (1, 0xEB),
                                        0xC8 => (2, 1),
                                        _ => (1, 0),
                                    };
                                    vec![(0x0301, vec![data[0], data[1], 1]), (0x0302, vec![data[0], data[1], 2, 3, 0, 0xC8, 0, run, why])]
                                }
                                _ => vec![(0, vec![1])],
                            };
                            for (command, data) in answers {
                                tls.write_all(&packed(command, &data)).await.unwrap();
                            }
                        }
                    }
                });
            }
        });
        let link = |password: &str| super::super::lifx::tests::link(&host, &[("password", password)]);
        let (maker, http) = (Velux::default(), Client::new());
        assert!(maker.list(&http, &link("wrong")).await.unwrap_err().to_string().starts_with("The box does not accept this password"));
        let link = link("right");
        let window = added(&maker.list(&http, &link).await.unwrap()[0]);
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let owner = async {
            let said = rx.recv().await;
            assert!(matches!(said, Some(Change::Says { state, .. }) if state["status"] == "opening"));
            assert!(maker.0.borrow(&link).is_some());
            let refused = maker.command(&http, &link, &window, "action", &json!("open")).await.unwrap_err();
            assert_eq!(refused.to_string(), "The rain sensor does not allow this.");
            for (cap, v, says) in [
                ("position", json!(75), "The device does not answer the box. Check its power."),
                ("position", json!(50), "Something is in its way."),
                ("position", json!(25), "The wind sensor does not allow this."),
                ("action", json!("stop"), "The device refused. Try again."),
            ] {
                assert_eq!(maker.command(&http, &link, &window, cap, &v).await.unwrap_err().to_string(), says);
            }
            maker.command(&http, &link, &window, "action", &json!("close")).await.unwrap();
        };
        tokio::select! {
            r = maker.listen(&http, &link, tx) => panic!("{r:?}"),
            _ = owner => {}
        }
    }

    #[test]
    fn every_actuator_and_its_order() {
        // `{its class, kind, name, what it says when it is a quarter open}`
        let driven = json!({"status": "open", "position": 25.0});
        for (class, kind, name, says) in [
            (1, "cover", "Venetian blind", driven.clone()),
            (2, "cover", "Roller shutter", driven.clone()),
            (5, "gate", "Garage door", driven.clone()),
            (7, "gate", "Gate", driven.clone()),
            (10, "cover", "Blind", driven.clone()),
            (24, "cover", "Shutter", driven.clone()),
            (19, "cover", "Curtain", driven.clone()),
            (20, "cover", "Ventilation", driven),
            (6, "light", "Light", json!({"on": true, "brightness": 25.0})),
            (15, "switch", "Switch", json!({"on": true})),
            (9, "lock", "Lock", json!({"lock": false})),
        ] {
            let t = thing("box", &node(&information(3, "", class << 6, 5, 0x9600, 0x9600)).unwrap()).unwrap();
            assert_eq!((t.kind.as_str(), t.name.as_str(), Value::Object(t.state)), (kind, name, says), "{class}");
        }
        assert!(thing("box", &node(&information(3, "Beacon", 14 << 6, 5, 0, 0)).unwrap()).is_none());
        let lost = thing("box", &node(&information(3, "", 4 << 6, 5, 0xF7FF, 0xF7FF)).unwrap()).unwrap();
        assert_eq!(Value::Object(lost.state.clone()), json!({"status": null, "position": null}), "nobody knows where it is");
        let any = added(&lost);
        for (cap, v, to) in [
            ("action", json!("open"), 0),
            ("action", json!("close"), END),
            ("on", json!(true), 0),
            ("lock", json!(true), END),
            ("lock", json!(false), 0),
            ("brightness", json!(50), 0x6400),
        ] {
            assert_eq!(order(&any, cap, &v).unwrap(), to, "{cap} {v}");
        }
        assert!(order(&any, "dance", &json!(1)).is_err());
    }
}
