//! Intesis gateways for air conditioners (HMS Networks), "WMP Protocol Specification V1.11": lines of text over TCP 3310.
//! https://www.hms-networks.com/docs/default-source/products/intesis/other-files/wmp-protocol-specs-v1-9.pdf
use super::{
    lines::{Lines, Said},
    *,
};

const PORT: u16 = 3310;
const MODES: [(&str, &str); 5] = [("AUTO", "auto"), ("HEAT", "heat"), ("COOL", "cool"), ("DRY", "dry"), ("FAN", "fan_only")];
/// How the speeds are called when there are so many of them; with more they stay numbers.
const FANS: [&[&str]; 6] = [
    &[],
    &["low"],
    &["low", "high"],
    &["low", "medium", "high"],
    &["low", "medium_low", "medium", "high"],
    &["low", "medium_low", "medium", "medium_high", "high"],
];

pub struct Intesis(Lines);
impl Default for Intesis {
    fn default() -> Self {
        Self(Lines::new(split))
    }
}

/// `CHN,1:MODE,COOL`, `LIMITS:MODE,[AUTO,COOL]`, `ID:model,MAC,…`, `ACK` or `ERR`.
fn split(line: &str) -> Option<(&str, &str)> {
    let known = ["ACK", "ERR"].iter().find(|w| line.starts_with(**w)).map(|w| (*w, ""));
    let id = || Some(("ID", line.strip_prefix("ID:")?.trim()));
    let limit = || line.split_once(',').filter(|(about, _)| about.starts_with("LIMITS:"));
    known.or_else(id).or_else(limit).or_else(|| line.strip_prefix("CHN,1:")?.split_once(','))
}

/// What a function may be set to.
fn limits<'a>(said: &'a Said, function: &str) -> Vec<&'a str> {
    let all = said.get(&format!("LIMITS:{function}")).map(|l| l.trim_matches(['[', ']']).split(',').map(str::trim).filter(|v| !v.is_empty()));
    all.into_iter().flatten().take(20).collect()
}
fn degrees(tenths: Option<&str>) -> Option<f64> {
    // Without a sensor or a connection to the air conditioner it says something absurd.
    tenths?.parse::<f64>().ok().map(|v| v / 10.).filter(|v| (-50. ..=80.).contains(v))
}

fn thing(said: &Said) -> Option<Thing> {
    let id: Vec<&str> = said.get("ID")?.split(',').map(str::trim).collect();
    let mac = id.get(1).filter(|m| m.len() == 12 && m.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let mut t = Thing::new(mac.to_uppercase(), id.get(6).filter(|n| !n.is_empty()).copied().unwrap_or("Air conditioner"), "ac");
    t.model = Some(format!("Intesis {}", id[0]));
    let now = |function: &str| said.get(function).map(String::as_str);

    let can = limits(said, "MODE");
    let modes: Vec<&str> = MODES.iter().filter(|(theirs, _)| can.is_empty() || can.contains(theirs)).map(|m| m.1).collect();
    let mode = MODES.iter().find(|(theirs, _)| now("MODE") == Some(theirs)).map(|m| m.1);
    let mode = if now("ONOFF") == Some("OFF") { Some("off") } else { mode.filter(|_| now("ONOFF") == Some("ON")) };
    let options: Vec<&str> = std::iter::once("off").chain(modes).collect();
    t.says(Capability::list("mode", "enum", &options).writable(), json!(mode));

    let ends: Vec<f64> = limits(said, "SETPTEMP").iter().filter_map(|v| degrees(Some(v))).collect();
    let (min, max) = if let [min, max] = ends[..] { (min, max) } else { (16., 30.) };
    let target = Capability { step: Some(1.), ..Capability::number("target_temperature", "°C").writable().range(min, max) };
    t.says(target, json!(degrees(now("SETPTEMP"))));
    if now("AMBTEMP").is_some() {
        t.knows(Capability::number("temperature", "°C"), json!(degrees(now("AMBTEMP"))));
    }

    let can = limits(said, "FANSP");
    let numbers: Vec<&str> = can.iter().copied().filter(|v| *v != "AUTO").collect();
    let words = FANS.get(numbers.len()).map_or(&numbers[..], |w| w);
    let mut fans: Vec<(&str, &str)> = can.iter().filter(|v| **v == "AUTO").map(|v| ("auto", *v)).collect();
    fans.extend(words.iter().copied().zip(numbers.iter().copied()));
    if fans.len() > 1 {
        let options: Vec<&str> = fans.iter().map(|f| f.0).collect();
        let word = fans.iter().find(|(_, theirs)| now("FANSP") == Some(theirs)).map(|f| f.0);
        t.says(Capability::list("fan_mode", "enum", &options).writable(), json!(word));
        t.config.insert("fans".into(), Value::Object(fans.iter().map(|(ours, theirs)| (ours.to_string(), json!(theirs))).collect()));
    }
    let vane = limits(said, "VANEUD");
    if let Some(rest) = vane.iter().find(|v| **v != "SWING").filter(|_| vane.contains(&"SWING")) {
        t.says(
            Capability::list("swing_mode", "enum", &["off", "on"]).writable(),
            json!(now("VANEUD").map(|v| if v == "SWING" { "on" } else { "off" })),
        );
        t.config.insert("vane".into(), json!(rest));
    }
    Some(t)
}

fn order(config: &Value, cap: &str, value: &Value) -> Result<Vec<String>> {
    let set = |function: &str, value: &str| format!("SET,1:{function},{value}");
    Ok(match (cap, value.as_str()) {
        ("mode", Some("off")) => vec![set("ONOFF", "OFF")],
        ("mode", Some(mode)) => vec![set("ONOFF", "ON"), set("MODE", MODES.iter().find(|m| m.1 == mode).context(GONE)?.0)],
        ("target_temperature", _) => vec![set("SETPTEMP", &format!("{:.0}", value.as_f64().context(GONE)? * 10.))],
        ("fan_mode", Some(speed)) => vec![set("FANSP", config["fans"][speed].as_str().context(GONE)?)],
        ("swing_mode", Some("on")) => vec![set("VANEUD", "SWING")],
        ("swing_mode", Some("off")) => vec![set("VANEUD", config["vane"].as_str().context(GONE)?)],
        _ => bail!(GONE),
    })
}

#[async_trait]
impl Maker for Intesis {
    fn about(&self) -> About {
        About { id: "intesis", name: "Intesis (HMS)", cloud: false, kind: "ac", needs: vec![host()], mdns: None }
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        let questions = ["LIMITS:MODE", "LIMITS:FANSP", "LIMITS:VANEUD", "LIMITS:SETPTEMP", "GET,1:*", "ID"];
        let said = self.0.to(link, PORT).await?.ask(&questions).await?;
        ensure!(
            said.contains_key("ONOFF"),
            "The gateway does not let the hub in. Switch off the security of its WMP protocol, the hub cannot use a PIN."
        );
        Ok(vec![thing(&said).context("The answer makes no sense. Is this the right address?")?])
    }
    async fn command(&self, _: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let said = self.0.to(link, PORT).await?.ask(&order(&d.config, cap, value)?).await?;
        ensure!(!said.contains_key("ERR"), "The air conditioner refused.");
        Ok(())
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(60)
    }
    async fn listen(&self, _: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let talk = self.0.to(link, PORT).await?;
        // What it says later is of no use without its number.
        talk.ask(&["ID"]).await?;
        loop {
            match timeout(Duration::from_secs(40), talk.news()).await {
                Ok(said) => {
                    if let Some(t) = thing(&said?) {
                        tx.send(Change::Says { key: t.key, state: t.state }).await?;
                    }
                }
                // After a minute without a word it hangs up.
                Err(_) => drop(talk.ask(&["ID"]).await?),
            }
        }
    }
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        let socket = UdpSocket::bind("0.0.0.0:0").await?;
        let mut pass = once(found);
        // Nobody is the last one, so this runs until the hub stops waiting.
        shout::<()>(&socket, ([255, 255, 255, 255], PORT).into(), b"DISCOVER\r\n", |ip, said| {
            let said = String::from_utf8_lossy(said);
            let mut fields = said.trim().trim_start_matches("DISCOVER:").split(',').map(str::trim);
            let (model, mac) = (fields.next()?, fields.next()?);
            let is_mac = mac.len() == 12 && mac.bytes().all(|b| b.is_ascii_hexdigit());
            if is_mac && model.len() < 40 {
                pass(ip.to_string(), format!("Intesis {}", mac[8..].to_uppercase()));
            }
            None
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::added, *};
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };

    /// One gateway that serves one connection: everything the hub wants has to go through it.
    #[tokio::test]
    async fn one_connection_for_questions_orders_and_news() {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let link = Link { answers: Map::from_iter([("host".into(), json!(server.local_addr().unwrap().to_string()))]), ..Default::default() };
        let told = Arc::new(Mutex::new(vec![]));
        let log = told.clone();
        tokio::spawn(async move {
            let mut line = BufReader::new(server.accept().await.unwrap().0);
            let mut said = vec![];
            while line.read_until(b'\r', &mut said).await.unwrap_or(0) > 0 {
                let command = String::from_utf8(std::mem::take(&mut said)).unwrap().trim().to_string();
                let answer = match command.as_str() {
                    "LIMITS:MODE" => "LIMITS:MODE,[AUTO,COOL,FAN]\r\n",
                    "LIMITS:FANSP" => "LIMITS:FANSP,[AUTO,1,2,3]\r\n",
                    "LIMITS:VANEUD" => "LIMITS:VANEUD,[AUTO,1,2,SWING]\r\n",
                    "LIMITS:SETPTEMP" => "LIMITS:SETPTEMP,[180,280]\r\n",
                    "GET,1:*" => {
                        "CHN,1:ONOFF,OFF\r\nCHN,1:MODE,COOL\r\nCHN,1:SETPTEMP,240\r\nCHN,1:FANSP,2\r\nCHN,1:VANEUD,1\r\nCHN,1:AMBTEMP,275\r\nCHN,1:ERRSTATUS,OK\r\n"
                    }
                    "ID" => "ID:IN1,001DC9000001,10.0.0.9,ASCII,v1.0,-44,Bedroom,N,1\r\n",
                    "SET,1:ONOFF,ON" => "ACK\r\nCHN,1:ONOFF,ON\r\n",
                    "SET,1:SETPTEMP,185" => "ERR\r\n",
                    _ => "ACK\r\n",
                };
                if command.starts_with("SET") {
                    log.lock().unwrap().push(command);
                }
                line.write_all(answer.as_bytes()).await.unwrap();
                if answer == "ERR\r\n" {
                    sleep(Duration::from_millis(700)).await;
                    line.write_all(b"CHN,1:ONOFF,ON\r\n").await.unwrap();
                }
            }
        });
        let (maker, http) = (Intesis::default(), at_home().unwrap());
        let t = maker.list(&http, &link).await.unwrap().remove(0);
        assert_eq!((t.key.as_str(), t.name.as_str()), ("001DC9000001", "Bedroom"));
        let state = json!({"mode": "off", "target_temperature": 24.0, "temperature": 27.5, "fan_mode": "medium", "swing_mode": "off"});
        assert_eq!(Value::Object(t.state.clone()), state);
        let target = t.caps.iter().find(|c| c.id == "target_temperature").unwrap();
        assert_eq!((target.min, target.max), (Some(18.), Some(28.)));

        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let d = added(&t);
        let work = async {
            sleep(Duration::from_millis(50)).await;
            let refused = maker.command(&http, &link, &d, "target_temperature", &json!(18.5)).await.unwrap_err();
            assert_eq!(refused.to_string(), "The air conditioner refused.");
            // Then somebody switches it on with the remote control: nobody asked for this line.
            while let Some(Change::Says { key, state }) = rx.recv().await {
                assert_eq!(key, "001DC9000001");
                if state["mode"] == "cool" {
                    break;
                }
            }
            maker.command(&http, &link, &d, "mode", &json!("fan_only")).await.unwrap();
            maker.command(&http, &link, &d, "fan_mode", &json!("high")).await.unwrap();
        };
        tokio::select! {
            r = maker.listen(&http, &link, tx) => panic!("the connection was lost: {r:?}"),
            _ = work => {}
        }
        assert_eq!(*told.lock().unwrap(), ["SET,1:SETPTEMP,185", "SET,1:ONOFF,ON", "SET,1:MODE,FAN", "SET,1:FANSP,3"]);
    }

    #[test]
    fn a_line_says_what_it_is_about() {
        assert_eq!(split("CHN,1:AMBTEMP,32768"), Some(("AMBTEMP", "32768")));
        assert_eq!(split("ERR"), Some(("ERR", "")));
        assert_eq!(split("CHN,2:MODE,COOL"), None);
        assert_eq!(degrees(Some("32768")), None);
    }

    #[test]
    fn every_order_and_a_gateway_that_says_little() {
        let config = json!({"vane": "AUTO", "fans": {"auto": "AUTO"}});
        let sent = |cap: &str, v: &str| order(&config, cap, &json!(v)).unwrap().join(";");
        assert_eq!(
            [sent("mode", "off"), sent("swing_mode", "on"), sent("swing_mode", "off"), sent("fan_mode", "auto")],
            ["SET,1:ONOFF,OFF", "SET,1:VANEUD,SWING", "SET,1:VANEUD,AUTO", "SET,1:FANSP,AUTO"]
        );
        for (cap, v) in [("mode", json!("dance")), ("fan_mode", json!("high")), ("dance", json!(1))] {
            assert!(order(&config, cap, &v).is_err(), "{cap} {v}");
        }
        let said = |all: &[(&str, &str)]| thing(&all.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect());
        let t = said(&[
            ("ID", "IN1,001dc9000001"),
            ("ONOFF", "ON"),
            ("MODE", "HEAT"),
            ("AMBTEMP", "32768"),
            ("LIMITS:FANSP", "[1,2,3,4,5,6]"),
            ("FANSP", "6"),
        ])
        .unwrap();
        assert_eq!(
            (t.name.as_str(), Value::Object(t.state)),
            ("Air conditioner", json!({"mode": "heat", "fan_mode": "6", "temperature": null})),
            "without a sensor there is no temperature, nor the last one"
        );
        assert!(said(&[("ID", "IN1,somebody")]).is_none() && said(&[]).is_none());
    }
}
