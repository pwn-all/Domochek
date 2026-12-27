//! Denon and Marantz AV receivers, "AVR control protocol" of Denon: lines of text over telnet, port 23. It switches the
//! main zone and its inputs, which HEOS cannot. A receiver takes one connection of this kind at a time, and `ZMOFF` leaves
//! a second zone alone: facts from https://www.home-assistant.io/integrations/denonavr/ and the library it names.
use super::{
    lines::{Lines, Said},
    *,
};
use tokio::net::TcpStream;

const PORT: u16 = 23;
const QUESTIONS: [&str; 5] = ["PW?", "ZM?", "MV?", "MU?", "SI?"];
// shortcut: every receiver is offered all inputs under the names of the protocol, leave out what it lacks when that confuses
const SOURCES: [&str; 21] = [
    "TV", "SAT/CBL", "BD", "DVD", "GAME", "MPLAY", "AUX1", "AUX2", "AUX3", "AUX4", "AUX5", "AUX6", "AUX7", "CD", "PHONO", "TUNER", "HDRADIO", "NET",
    "BT", "USB/IPOD", "USB",
];

pub struct Denon(Lines);
impl Default for Denon {
    fn default() -> Self {
        Self(Lines::new(split))
    }
}

/// Two letters and what they say. "MVMAX 98" is not the volume but its limit.
fn split(line: &str) -> Option<(&str, &str)> {
    let (about, what) = line.split_at_checked(2)?;
    let sense = match about {
        "PW" | "ZM" | "MU" => matches!(what, "ON" | "OFF" | "STANDBY"),
        "MV" => matches!(what.len(), 2 | 3) && what.bytes().all(|b| b.is_ascii_digit()),
        "SI" => !what.is_empty(),
        _ => false,
    };
    sense.then_some((about, what))
}

fn state(said: &Said) -> Thing {
    let mut t = Thing::new("", "", "media");
    let now = |about: &str| said.get(about).map(String::as_str);
    let on = now("ZM").or(now("PW")).map(|v| v == "ON" && now("PW") != Some("STANDBY"));
    t.says(Capability::bool("on").writable(), json!(on));
    // From 00 to 98; a third digit is half a step. The 99 of older receivers is "---", below everything.
    let volume = now("MV").and_then(|v| Some(v.parse::<f64>().ok()? / if v.len() == 3 { 10. } else { 1. }));
    let volume = volume.map(|v| if v >= 99. { 0. } else { v });
    t.says(Capability::number("volume", "%").writable().range(0., 100.), percent(&json!(volume), &json!([0, 98])));
    t.says(Capability::bool("mute").writable(), json!(now("MU").map(|v| v == "ON")));
    let mut options = SOURCES.to_vec();
    options.extend(now("SI").filter(|s| !SOURCES.contains(s)));
    t.says(Capability::list("source", "enum", &options).writable(), json!(now("SI")));
    t
}

fn order(cap: &str, value: &Value) -> Result<String> {
    let switch = |on: &str, off: &str| if value == true { on.to_string() } else { off.to_string() };
    Ok(match cap {
        "on" => switch("ZMON", "ZMOFF"),
        "volume" => format!("MV{:02}", steps(value, &json!([0, 98]))),
        "mute" => switch("MUON", "MUOFF"),
        "source" => {
            let name = value.as_str().filter(|s| !s.is_empty() && s.len() < 25 && s.bytes().all(|b| b == b' ' || b.is_ascii_graphic()));
            format!("SI{}", name.context("This input is gone. Choose another one.")?)
        }
        _ => bail!(GONE),
    })
}

#[async_trait]
impl Maker for Denon {
    fn about(&self) -> About {
        About { id: "denon", name: "Denon / Marantz receivers", cloud: false, kind: "media", needs: vec![host()], mdns: None }
    }
    /// Over telnet a receiver does not say who it is, but its answer to a search does.
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        let mut who = None;
        // A search gets lost now and then, and without its answer the receiver would be another device.
        for _ in 0..2 {
            if who.is_none() {
                who = upnp::at(http, upnp::RENDERER, link).await.ok().and_then(|all| all.into_iter().find(ours));
            }
        }
        Ok(Step::Done(
            who.map(|d| Map::from_iter([("udn".into(), json!(d.udn)), ("name".into(), json!(d.name)), ("model".into(), json!(d.model))]))
                .unwrap_or_default(),
        ))
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        let said = self.0.to(link, PORT).await?.ask(&QUESTIONS).await?;
        let mut t = state(&said);
        t.key = Some(link.get("udn")).filter(|u| !u.is_empty()).map_or_else(|| format!("denon:{}", link.id), String::from);
        t.name = Some(link.get("name")).filter(|n| !n.is_empty()).unwrap_or("AV receiver").into();
        t.model = Some(link.get("model")).filter(|m| !m.is_empty()).map(String::from);
        Ok(vec![t])
    }
    async fn command(&self, _: &Client, link: &Link, _: &Device, cap: &str, value: &Value) -> Result<()> {
        // It keeps quiet when nothing changes, so the question shows that it listens.
        self.0.to(link, PORT).await?.ask(&[order(cap, value)?.as_str(), "PW?"]).await.map(drop)
    }
    fn silence(&self) -> Option<Map<String, Value>> {
        Some(Map::from_iter([("on".into(), json!(false))]))
    }
    fn tells(&self) -> Option<&'static str> {
        Some("udn")
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(60)
    }
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let key = self.list(http, link).await?.remove(0).key;
        let talk = self.0.to(link, PORT).await?;
        loop {
            match timeout(Duration::from_secs(60), talk.news()).await {
                Ok(said) => tx.send(Change::Says { key: key.clone(), state: state(&said?).state }).await?,
                Err(_) => drop(talk.ask(&["PW?"]).await?),
            }
        }
    }
    /// A speaker with HEOS answers to the search as well, but not on this port.
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        let (tx, mut heard) = tokio::sync::mpsc::channel::<(String, String)>(16);
        let pick = async {
            while let Some((host, name)) = heard.recv().await {
                if timeout(Duration::from_secs(1), TcpStream::connect(format!("{host}:{PORT}"))).await.is_ok_and(|c| c.is_ok()) {
                    let _ = found.send((host, name)).await;
                }
            }
        };
        tokio::join!(upnp::seek(upnp::RENDERER, tx, ours), pick).0
    }
}

fn ours(d: &upnp::Described) -> bool {
    ["Denon", "Marantz"].iter().any(|m| d.maker.to_lowercase().contains(&m.to_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };

    #[tokio::test]
    async fn a_receiver_is_asked_told_and_heard() {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let link = Link {
            answers: Map::from_iter([("host".into(), json!(server.local_addr().unwrap().to_string()))]),
            keys: Map::from_iter([("udn".into(), json!("uuid:1")), ("name".into(), json!("Cinema"))]),
            ..Default::default()
        };
        tokio::spawn(async move {
            // The second connection is never accepted.
            let mut line = BufReader::new(server.accept().await.unwrap().0);
            let (mut said, mut zone, mut volume) = (vec![], "ZMON\r", "MV495\rMVMAX 80\r");
            while line.read_until(b'\r', &mut said).await.unwrap_or(0) > 0 {
                let command = String::from_utf8(std::mem::take(&mut said)).unwrap();
                let answer = match command.trim() {
                    "PW?" => "PWON\r",
                    "ZM?" => zone,
                    "MV?" => volume,
                    "MU?" => "MUOFF\r",
                    "SI?" => "SISAT/CBL\rSVOFF\r",
                    "MV25" => {
                        volume = "MV25\r";
                        volume
                    }
                    _ => "",
                };
                line.write_all(answer.as_bytes()).await.unwrap();
                if command.trim() == "MV25" {
                    sleep(Duration::from_millis(900)).await;
                    zone = "ZMOFF\r";
                    line.write_all(zone.as_bytes()).await.unwrap();
                }
            }
        });
        let (maker, http) = (Denon::default(), at_home().unwrap());
        let t = maker.list(&http, &link).await.unwrap().remove(0);
        assert_eq!((t.key.as_str(), t.name.as_str()), ("uuid:1", "Cinema"));
        assert_eq!(Value::Object(t.state.clone()), json!({"on": true, "volume": 51.0, "mute": false, "source": "SAT/CBL"}));
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let work = async {
            maker.command(&http, &link, &super::super::tests::added(&t), "volume", &json!(26)).await.unwrap();
            while let Some(Change::Says { key, state }) = rx.recv().await {
                if state["on"] == false {
                    return assert_eq!((key.as_str(), &state["volume"]), ("uuid:1", &json!(26.0)));
                }
            }
        };
        tokio::select! {
            r = maker.listen(&http, &link, tx) => panic!("the connection was lost: {r:?}"),
            _ = work => {}
        }
    }

    #[test]
    fn orders() {
        assert_eq!(order("volume", &json!(5)).unwrap(), "MV05");
        for (said, volume) in [("98", 100.), ("99", 0.), ("00", 0.)] {
            assert_eq!(state(&Said::from_iter([("MV".into(), said.into())])).state["volume"], volume, "{said}");
        }
        assert_eq!(order("on", &json!(false)).unwrap(), "ZMOFF");
        assert!(order("source", &json!("BD\rPWSTANDBY")).is_err());
    }

    #[test]
    fn a_receiver_that_sleeps_and_an_input_of_its_own() {
        let said = |all: &[(&str, &str)]| Value::Object(state(&all.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()).state);
        assert_eq!(said(&[("PW", "STANDBY"), ("ZM", "ON"), ("SI", "8K")]), json!({"on": false, "source": "8K"}));
        assert_eq!((said(&[("PW", "ON")]), said(&[])), (json!({"on": true}), json!({})));
        assert_eq!((order("mute", &json!(true)).unwrap(), order("mute", &json!(false)).unwrap()), ("MUON".into(), "MUOFF".into()));
        assert!(order("dance", &json!(1)).is_err() && Denon::default().silence().unwrap()["on"] == false);
        let of = |maker: &str| {
            let mut d = upnp::Described::default();
            d.maker = maker.into();
            ours(&d)
        };
        assert!(of("DENON") && of("Marantz Europe") && !of("Sony"));
    }
}
