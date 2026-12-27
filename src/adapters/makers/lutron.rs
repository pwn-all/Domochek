//! Lutron RadioRA 2, HomeWorks QS and the Caséta Pro bridge: "Lutron Integration Protocol", document 040249 rev. AE, lines of text over
//! telnet. How the sign-in looks and what the list of devices (`DbXmlInfo.xml`) holds comes from pylutron (MIT,
//! https://github.com/thecynic/pylutron).
use super::*;
use crate::adapters::driven;
use std::collections::VecDeque;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::{Instant, sleep_until, timeout_at},
};

#[derive(Default)]
pub struct Lutron(Held<Line>);

struct Line {
    tcp: TcpStream,
    buffer: Vec<u8>,
    /// What came while a command was waiting for its answer.
    heard: VecDeque<String>,
    /// When the next command and the next question are allowed.
    command: Instant,
    question: Instant,
}

impl Line {
    async fn open(link: &Link) -> Result<Self> {
        let tcp = timeout(Duration::from_secs(3), TcpStream::connect(link.at(23)?)).await.ok().and_then(Result::ok).context(SILENT)?;
        let now = Instant::now();
        let mut line = Self { tcp, buffer: vec![], heard: VecDeque::new(), command: now, question: now };
        line.until(&["login:"]).await?;
        line.write(link.get("user")).await?;
        line.until(&["password:"]).await?;
        line.write(link.get("password")).await?;
        // "GNET> " or "QNET> ", depending on the system.
        ensure!(line.until(&["NET>", "login:"]).await? == 0, "The bridge does not accept this user and password.");
        Ok(line)
    }
    async fn more(&mut self) -> Result<()> {
        ensure!(self.buffer.len() < 64 << 10, "The answer is too long.");
        ensure!(self.tcp.read_buf(&mut self.buffer).await.ok().context(SILENT)? > 0, SILENT);
        Ok(())
    }
    /// Reads up to one of these words, which end no line, and says which it was.
    async fn until(&mut self, words: &[&str]) -> Result<usize> {
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            let so_far = String::from_utf8_lossy(&self.buffer).to_lowercase();
            if let Some(i) = words.iter().position(|w| so_far.contains(&w.to_lowercase())) {
                self.buffer.clear();
                return Ok(i);
            }
            timeout_at(end, self.more()).await.ok().context(SILENT)??;
        }
    }
    async fn write(&mut self, text: &str) -> Result<()> {
        self.tcp.write_all(format!("{text}\r\n").as_bytes()).await.ok().context(SILENT)
    }
    /// The next report, without the prompt that may stand before it. Loses nothing when it is given up halfway.
    async fn receive(&mut self) -> Result<String> {
        loop {
            while let Some(end) = self.buffer.iter().position(|b| *b == b'\n') {
                let line = String::from_utf8_lossy(&self.buffer.drain(..=end).collect::<Vec<_>>()).trim().to_string();
                if let Some(start) = line.find('~') {
                    return Ok(line[start..].to_string());
                }
            }
            self.more().await?;
        }
    }
    /// At least 1.5 seconds between questions and 0.1 between commands are asked for.
    async fn ask(&mut self, id: u64) -> Result<()> {
        sleep_until(self.question).await;
        self.question = Instant::now() + Duration::from_millis(1500);
        self.write(&format!("?OUTPUT,{id},1")).await
    }
    async fn tell(&mut self, id: u64, order: &str) -> Result<()> {
        sleep_until(self.command).await;
        self.command = Instant::now() + Duration::from_millis(100);
        self.write(&format!("#OUTPUT,{id},{order}")).await?;
        // Only a refusal is certain to be answered.
        let end = Instant::now() + Duration::from_secs(1);
        while let Ok(said) = timeout_at(end, self.receive()).await {
            let said = said?;
            ensure!(!said.starts_with("~ERROR"), "The bridge refused. Check the number and the kind of this device.");
            let done = said.starts_with(&format!("~OUTPUT,{id},"));
            self.heard.push_back(said);
            if done {
                break;
            }
        }
        Ok(())
    }
}

struct Output {
    id: u64,
    kind: String,
    name: String,
}

/// `5 = Kitchen; 7 = shade Bedroom`: the number, a word for what it is unless it is a dimmer, the name. The form has one line only, so
/// a device starts where a number stands before `=`.
fn typed(text: &str) -> Vec<Output> {
    let parts: Vec<&str> = text.split('=').map(str::trim).collect();
    let number = |part: &str| part.rfind(|c: char| !c.is_ascii_digit()).map_or(0, |i| i + part[i..].chars().next().map_or(1, char::len_utf8));
    let mut out = vec![];
    for (i, pair) in parts.windows(2).take(1000).enumerate() {
        let Ok(id) = pair[0][number(pair[0])..].parse() else { continue };
        let last = i + 2 == parts.len();
        let name = if last { pair[1] } else { &pair[1][..number(pair[1])] };
        let name = name.trim_matches(|c: char| c.is_whitespace() || c == ';' || c == ',');
        let (kind, rest) = name.split_once(' ').map(|(k, rest)| (k.to_lowercase(), rest.trim())).unwrap_or_default();
        let known = ["light", "switch", "shade", "motor", "fan"].contains(&kind.as_str());
        let (kind, name) = if known { (kind, rest) } else { ("light".into(), name) };
        if !name.is_empty() {
            out.push(Output { id, kind, name: name.into() });
        }
    }
    out
}

/// The list a RadioRA 2 or HomeWorks QS keeps of itself, and what tells this home from others.
fn listed(xml: &str) -> Option<(String, Vec<Output>)> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let home = doc.descendants().find(|n| n.has_tag_name("GUID"))?.text()?.trim().to_string();
    let one = |n: roxmltree::Node| {
        let kind = match n.attribute("OutputType")? {
            "SYSTEM_SHADE" | "SIVOIA_QED" => "shade",
            "MOTOR" => "motor",
            "CEILING_FAN_TYPE" => "fan",
            "NON_DIM" | "NON_DIM_INC" | "NON_DIM_ELV" | "EXHAUST_FAN_TYPE" | "RELAY_LIGHTING" | "SWITCHED_MOTOR" => "switch",
            other if other.starts_with("CCO_") => "switch",
            _ => "light",
        };
        let area = n.ancestors().find(|a| a.has_tag_name("Area")).and_then(|a| a.attribute("Name")).unwrap_or_default();
        let name = format!("{area} {}", n.attribute("Name").unwrap_or_default()).trim().to_string();
        Some(Output { id: n.attribute("IntegrationID")?.parse().ok()?, kind: kind.into(), name })
    };
    let all: Vec<Output> = doc.descendants().filter(|n| n.has_tag_name("Output")).take(1000).filter_map(one).collect();
    (plain(&home) && !all.is_empty()).then_some((home, all))
}

fn outputs(link: &Link) -> Vec<Output> {
    let kept = link.keys.get("outputs").and_then(Value::as_array).into_iter().flatten();
    let kept = kept.filter_map(|o| Some(Output { id: o[0].as_u64()?, kind: o[1].as_str()?.into(), name: o[2].as_str()?.into() }));
    if link.get("devices").is_empty() { kept.collect() } else { typed(link.get("devices")) }
}

fn thing(link: &Link, o: &Output) -> Thing {
    let home = Some(link.get("home")).filter(|h| !h.is_empty()).unwrap_or(&link.id);
    let kind = match o.kind.as_str() {
        "shade" | "motor" => "cover",
        "fan" => "freshener",
        other => other,
    };
    let mut t = Thing::new(format!("{home}:{}", o.id), &o.name, kind);
    t.config = Map::from_iter([("id".into(), json!(o.id)), ("kind".into(), json!(o.kind))]);
    let percent = |id: &str| Capability::number(id, "%").writable().range(0., 100.);
    let [status, action] = driven(true);
    match o.kind.as_str() {
        "shade" => [status, action, percent("position")].into_iter().for_each(|c| t.can(c)),
        // It is only told where to go and never says where it is.
        "motor" => t.can(action),
        "fan" => [Capability::bool("on").writable(), percent("speed")].into_iter().for_each(|c| t.can(c)),
        "switch" => t.can(Capability::bool("on").writable()),
        _ => [Capability::bool("on").writable(), percent("brightness")].into_iter().for_each(|c| t.can(c)),
    }
    t
}

/// `~OUTPUT,5,1,75.00`
fn level(said: &str) -> Option<(u64, f64)> {
    let mut fields = said.strip_prefix("~OUTPUT,")?.split(',');
    let id = fields.next()?.parse().ok()?;
    let level = fields.next().filter(|action| *action == "1").and(fields.next())?.parse::<f64>().ok()?;
    level.is_finite().then_some((id, level.clamp(0., 100.)))
}
fn state(kind: &str, level: f64) -> Value {
    match kind {
        "shade" => json!({"position": level, "status": if level > 0. { "open" } else { "closed" }}),
        "motor" => json!({}),
        "fan" => json!({"on": level > 0., "speed": level}),
        "switch" => json!({"on": level > 0.}),
        _ => json!({"on": level > 0., "brightness": level}),
    }
}

/// The number of the action and its level.
fn order(d: &Device, cap: &str, value: &Value) -> Result<String> {
    Ok(match (cap, value.as_str()) {
        ("on", _) => format!("1,{}", if value == true { 100 } else { 0 }),
        ("brightness" | "position" | "speed", _) => format!("1,{:.2}", value.as_f64().context(GONE)?.clamp(0., 100.)),
        ("action", Some("stop")) => "4".into(),
        ("action", Some("open")) => if d.config["kind"] == "motor" { "2" } else { "1,100" }.into(),
        ("action", Some("close")) => if d.config["kind"] == "motor" { "3" } else { "1,0" }.into(),
        _ => bail!(GONE),
    })
}

#[async_trait]
impl Maker for Lutron {
    fn about(&self) -> About {
        let devices = Need { optional: true, lines: true, ..ask("devices", "Devices, one in a line, such as: 7 = shade Bedroom") };
        let needs = vec![host(), ask("user", "User"), secret("password", "Password"), devices];
        About { id: "lutron", name: "Lutron", cloud: false, kind: "light", needs, mdns: Some("_lutron._tcp.local.") }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        Line::open(link).await?;
        if !link.get("devices").is_empty() {
            ensure!(
                !typed(link.get("devices")).is_empty(),
                "Write the number, = and the name of every device, such as 5 = Kitchen; 7 = shade Bedroom."
            );
            return Ok(Step::Done(Map::new()));
        }
        // The repeater puts the list together while it sends it.
        let list = http.get(format!("http://{}/DbXmlInfo.xml", link.ip().await?)).header("connection", "close").timeout(Duration::from_secs(15));
        let list = bytes(list).await.unwrap_or_default();
        let (home, all) =
            listed(&String::from_utf8_lossy(&list)).context("This bridge does not list its devices. Type them in the field Devices.")?;
        let all: Vec<Value> = all.iter().map(|o| json!([o.id, o.kind, o.name])).collect();
        Ok(Step::Done(Map::from_iter([("home".into(), json!(home)), ("outputs".into(), json!(all))])))
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        Ok(outputs(link).iter().map(|o| thing(link, o)).collect())
    }
    /// Only whether it is there: the levels come through `listen`.
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        match self.0.borrow(link) {
            None => drop(Line::open(link).await?),
            Some(line) => {
                let new = devices.iter().filter(|d| d.state.is_empty() && d.config["kind"] != "motor");
                for id in new.filter_map(|d| d.config["id"].as_u64()).take(12) {
                    line.lock().await.ask(id).await?;
                }
            }
        }
        self.list(http, link).await
    }
    async fn command(&self, _: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let (id, order) = (d.config["id"].as_u64().context(GONE)?, order(d, cap, value)?);
        match self.0.borrow(link) {
            Some(line) => line.lock().await.tell(id, &order).await,
            None => Line::open(link).await?.tell(id, &order).await,
        }
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(300)
    }
    async fn listen(&self, _: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let all = outputs(link);
        ensure!(!all.is_empty(), GONE);
        let mut line = Line::open(link).await?;
        // 5: the levels of the outputs.
        line.write("#MONITORING,5,1").await?;
        let line = self.0.keep(link, line);
        tx.send(Change::Look).await?;
        let (mut asked, mut next, mut heard) = (0, Instant::now(), Instant::now());
        loop {
            let said = {
                let mut line = line.lock().await;
                // Everything once as fast as is allowed; then one now and then, which also shows that the line still lives.
                if Instant::now() >= next {
                    line.ask(all[asked % all.len()].id).await?;
                    asked += 1;
                    next = Instant::now() + Duration::from_millis(if asked < all.len() { 1600 } else { 30_000 });
                }
                match line.heard.pop_front() {
                    Some(said) => Ok(Ok(said)),
                    None => timeout(Duration::from_millis(250), line.receive()).await,
                }
            };
            let Ok(said) = said else {
                ensure!(heard.elapsed() < Duration::from_secs(90), SILENT);
                continue;
            };
            heard = Instant::now();
            if let Some((o, level)) = level(&said?).and_then(|(id, level)| Some((all.iter().find(|o| o.id == id)?, level)))
                && let Value::Object(state) = state(&o.kind, level)
            {
                tx.send(Change::Says { key: thing(link, o).key, state }).await?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::lifx::tests::added, *};
    use tokio::io::{AsyncBufReadExt, BufReader};

    fn show(all: &[Output]) -> Vec<(u64, &str, &str)> {
        all.iter().map(|o| (o.id, o.kind.as_str(), o.name.as_str())).collect()
    }

    #[test]
    fn devices_are_typed_or_listed() {
        let one_line = typed("5 = Kitchen lamp 2 7=shade Bedroom; 9 = Switch Küche, 12 = Fan");
        let expected = [(5, "light", "Kitchen lamp 2"), (7, "shade", "Bedroom"), (9, "switch", "Küche"), (12, "light", "Fan")];
        assert_eq!(show(&one_line), expected);
        assert!(typed("Kitchen").is_empty() && typed("= x").is_empty() && typed("5 =").is_empty());
        let xml = r#"<Project><GUID>ab-1</GUID><Areas><Area Name="Home" IntegrationID="0"><Areas><Area Name="Den" IntegrationID="2"><Outputs>
            <Output Name="Ceiling" IntegrationID="21" OutputType="INC"/><Output Name="Blind" IntegrationID="22" OutputType="SYSTEM_SHADE"/>
            <Output Name="Odd" OutputType="INC"/></Outputs></Area></Areas></Area></Areas></Project>"#;
        let (home, all) = listed(xml).unwrap();
        assert_eq!((home.as_str(), show(&all)), ("ab-1", vec![(21, "light", "Den Ceiling"), (22, "shade", "Den Blind")]));
        assert!(listed("<html>").is_none() && listed("<a><GUID>x</GUID></a>").is_none());
    }

    #[test]
    fn levels_mean_what_the_device_is() {
        assert_eq!(level("~OUTPUT,7,1,40.00"), Some((7, 40.)));
        assert!(["~OUTPUT,7,29,1", "~OUTPUT,7,1", "~DEVICE,7,1,3", "~OUTPUT,7,1,NaN"].iter().all(|s| level(s).is_none()));
        assert_eq!(state("shade", 0.), json!({"position": 0.0, "status": "closed"}));
        let d = |kind: &str| added(&thing(&Link::default(), &Output { id: 7, kind: kind.into(), name: "x".into() }));
        assert_eq!(order(&d("light"), "brightness", &json!(33.3)).unwrap(), "1,33.30");
        assert_eq!(
            (order(&d("shade"), "action", &json!("open")).unwrap(), order(&d("motor"), "action", &json!("open")).unwrap()),
            ("1,100".into(), "2".into())
        );
    }

    /// A bridge that asks who is there, puts its prompt before its answers, and knows only one lamp.
    #[tokio::test]
    async fn sign_in_listen_and_command() {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = server.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            loop {
                let mut line = BufReader::new(server.accept().await.unwrap().0);
                tokio::spawn(async move {
                    let mut said = String::new();
                    line.write_all(b"login: ").await?;
                    line.read_line(&mut said).await?;
                    line.write_all(b"password: ").await?;
                    line.read_line(&mut said).await?;
                    line.write_all(if said == "me\r\nright\r\n" { b"\r\nGNET> " } else { b"\r\nlogin: " }).await?;
                    loop {
                        said.clear();
                        line.read_line(&mut said).await?;
                        let answer = match said.trim() {
                            "?OUTPUT,5,1" => "GNET> ~OUTPUT,5,1,75.00\r\nGNET> ",
                            "#OUTPUT,5,1,0" => "~OUTPUT,5,1,0.00\r\n",
                            "" => return std::io::Result::Ok(()),
                            command if command.starts_with("#MON") => "~MONITORING,5,1\r\n",
                            _ => "~ERROR,2\r\n",
                        };
                        line.write_all(answer.as_bytes()).await?;
                    }
                });
            }
        });
        let link = |password: &str| {
            let answers = json!({"host": host, "user": "me", "password": password, "devices": "5 = Lamp; 6 = Ghost"});
            Link { id: "home".into(), answers: answers.as_object().unwrap().clone(), ..Default::default() }
        };
        let (maker, http) = (Lutron::default(), Client::new());
        let refused = maker.connect(&http, &link("wrong")).await.err().unwrap().to_string();
        assert_eq!(refused, "The bridge does not accept this user and password.");
        let link = link("right");
        maker.connect(&http, &link).await.unwrap();
        let all = maker.list(&http, &link).await.unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let mut says = async || loop {
            if let Some(Change::Says { key, state }) = rx.recv().await {
                return (key, Value::Object(state));
            }
        };
        let owner = async {
            assert_eq!(says().await, ("home:5".into(), json!({"on": true, "brightness": 75.0})));
            assert!(maker.0.borrow(&link).is_some());
            maker.command(&http, &link, &added(&all[0]), "on", &json!(false)).await.unwrap();
            assert_eq!(says().await, ("home:5".into(), json!({"on": false, "brightness": 0.0})));
            assert!(maker.command(&http, &link, &added(&all[1]), "on", &json!(true)).await.is_err());
        };
        tokio::select! {
            r = maker.listen(&http, &link, tx) => panic!("{r:?}"),
            _ = owner => {}
        }
        assert!(maker.0.borrow(&link).is_none());
    }

    #[test]
    fn every_output_and_its_order() {
        let of = |kind: &str| {
            let xml = format!(r#"<P><GUID>a</GUID><Output Name="It" IntegrationID="7" OutputType="{kind}"/></P>"#);
            let (_, all) = listed(&xml).unwrap();
            (thing(&Link::default(), &all[0]).kind, state(&all[0].kind, 40.))
        };
        for (theirs, kind, says) in [
            ("SIVOIA_QED", "cover", json!({"position": 40.0, "status": "open"})),
            ("MOTOR", "cover", json!({})),
            ("CEILING_FAN_TYPE", "freshener", json!({"on": true, "speed": 40.0})),
            ("NON_DIM", "switch", json!({"on": true})),
            ("CCO_MAINTAINED", "switch", json!({"on": true})),
            ("INC", "light", json!({"on": true, "brightness": 40.0})),
        ] {
            assert_eq!(of(theirs), (kind.into(), says), "{theirs}");
        }
        let d = |kind: &str| added(&thing(&Link::default(), &Output { id: 7, kind: kind.into(), name: "x".into() }));
        let sent = |kind: &str, cap, v| order(&d(kind), cap, &v).unwrap();
        assert_eq!(
            [
                sent("shade", "action", json!("close")),
                sent("motor", "action", json!("close")),
                sent("motor", "action", json!("stop")),
                sent("fan", "speed", json!(50))
            ],
            ["1,0", "3", "4", "1,50.00"]
        );
        assert!(order(&d("light"), "dance", &json!(1)).is_err());
    }
}
