//! ECHONET Lite, the open standard of homes in Japan: https://echonet.jp/spec_v114_lite_en/ (frames) and
//! https://echonet.jp/spec_object_rr4_en/ (what each kind of appliance can say). Local, without a password.
//! Everyone answers to port 3610 whatever port the question came from, so the hub takes that port only while it asks.
use super::*;
use crate::adapters::driven;
use tokio::net::UdpSocket;

const EVERYBODY: &str = "224.0.23.0:3610";
const HUB: [u8; 3] = [0x05, 0xff, 1];
/// Every address has one object that knows the others.
const NODE: [u8; 3] = [0x0e, 0xf0, 1];
const SET: u8 = 0x61;
const GET: u8 = 0x62;

static PORT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub struct Echonet {
    /// Where answers arrive.
    port: u16,
}
impl Default for Echonet {
    fn default() -> Self {
        Self { port: 3610 }
    }
}

type Properties = Vec<(u8, Vec<u8>)>;

#[derive(Debug, PartialEq)]
struct Frame {
    id: u16,
    from: [u8; 3],
    to: [u8; 3],
    service: u8,
    properties: Properties,
}

impl Frame {
    fn encode(&self) -> Vec<u8> {
        let mut out = vec![0x10, 0x81];
        out.extend(self.id.to_be_bytes());
        out.extend(self.from);
        out.extend(self.to);
        out.extend([self.service, self.properties.len() as u8]);
        for (code, data) in &self.properties {
            out.extend([*code, data.len() as u8]);
            out.extend(data);
        }
        out
    }
    fn decode(data: &[u8]) -> Option<Self> {
        let ([0x10, 0x81, a, b, f1, f2, f3, t1, t2, t3, service, count], mut rest) = data.split_first_chunk::<12>()? else { return None };
        let mut properties = vec![];
        for _ in 0..*count {
            let (&[code, len], tail) = rest.split_first_chunk::<2>()?;
            let (value, tail) = tail.split_at_checked(len as usize)?;
            properties.push((code, value.to_vec()));
            rest = tail;
        }
        Some(Self { id: u16::from_be_bytes([*a, *b]), from: [*f1, *f2, *f3], to: [*t1, *t2, *t3], service: *service, properties })
    }
}

/// Property map: a list of codes, or from 16 on a bit for each.
fn codes(map: &[u8]) -> Vec<u8> {
    match map {
        [n, list @ ..] if *n < 16 => list.to_vec(),
        [_, bits @ ..] => {
            let all = bits.iter().take(16).enumerate().flat_map(|(low, bits)| (0..8u8).filter(move |b| bits >> b & 1 == 1).map(move |b| (low, b)));
            all.map(|(low, high)| 0x80 + (high << 4) + low as u8).collect()
        }
        [] => vec![],
    }
}

/// Kind, name and the properties worth reading, by class.
fn class(of: [u8; 3]) -> Option<(&'static str, &'static str, &'static [u8])> {
    Some(match [of[0], of[1]] {
        [0x01, 0x30] => ("ac", "Air conditioner", &[0x80, 0xb0, 0xb3, 0xa0, 0xa3, 0xbb, 0xba, 0xbe, 0x84, 0x85]),
        [0x02, 0x6b] => ("boiler", "Water heater", &[0xb0, 0xb3, 0xc1, 0xc2, 0xe1, 0xe2, 0x84, 0x85]),
        [0x02, 0x72] => ("boiler", "Water heater", &[0x80, 0xd1, 0x84, 0x85]),
        [0x02, 0x7b] => ("heater", "Floor heating", &[0x80, 0xe0, 0xe2, 0x84, 0x85]),
        [0x02, 0x79] => ("solar", "Solar panels", &[0xe0, 0xe1]),
        [0x02, 0x7d] => ("battery", "Home battery", &[0xd3, 0xd6, 0xd8, 0xe4]),
        [0x02, 0x88] => ("meter", "Electricity meter", &[0xe7, 0xe0, 0xe3, 0xd3, 0xe1]),
        [0x02, 0x90 | 0x91] => ("light", "Light", &[0x80, 0xb0, 0x84, 0x85]),
        [0x02, 0x60] => ("cover", "Blind", &[0xe0, 0xe1, 0xea]),
        [0x02, 0x63] => ("cover", "Shutter", &[0xe0, 0xe1, 0xea]),
        [0x02, 0x6f] => ("lock", "Lock", &[0xe0, 0xe3]),
        [0x00, 0x11] => ("climate_sensor", "Thermometer", &[0xe0]),
        [0x00, 0x12] => ("climate_sensor", "Hygrometer", &[0xe0]),
        [0x00, 0x1b] => ("climate_sensor", "CO₂ sensor", &[0xe0]),
        [0x00, 0x07] => ("motion", "Motion sensor", &[0xb1]),
        _ => return None,
    })
}

type Words = [(u8, &'static str)];
const MODES: &Words = &[(0x31, "off"), (0x41, "auto"), (0x42, "cool"), (0x43, "heat"), (0x44, "dry"), (0x45, "fan_only")];
const SWINGS: &Words = &[(0x31, "off"), (0x41, "vertical"), (0x42, "horizontal"), (0x43, "both")];
const FANS: &Words = &[(0x41, "auto"), (0x31, "1"), (0x32, "2"), (0x33, "3"), (0x34, "4"), (0x35, "5"), (0x36, "6"), (0x37, "7"), (0x38, "8")];
const TANKS: &Words = &[(0x43, "off"), (0x41, "auto"), (0x42, "heat")];
const COVERS: &Words = &[(0x41, "open"), (0x42, "closed"), (0x43, "opening"), (0x44, "closing"), (0x45, "stopped")];

/// What an object said, as a device. `set` are the properties it can be told.
fn thing(key: String, object: [u8; 3], said: &HashMap<u8, Vec<u8>>, set: &[u8]) -> Option<Thing> {
    let (kind, label, _) = class(object)?;
    let mut t = Thing::new(key, if object[2] > 1 { format!("{label} {}", object[2]) } else { label.into() }, kind);
    let raw = |code: u8| said.get(&code).map(Vec::as_slice);
    let byte = |code| raw(code).filter(|v| v.len() == 1).map(|v| v[0]);
    // The highest values mean “unknown” or “too much”.
    let uint = |code| match raw(code)? {
        [a] => Some(*a as f64),
        [a, b] => Some(u16::from_be_bytes([*a, *b])).filter(|v| *v < 0xfffe).map(f64::from),
        [a, b, c, d] => Some(u32::from_be_bytes([*a, *b, *c, *d])).filter(|v| *v <= 999_999_999).map(f64::from),
        _ => None,
    };
    let int = |code| match raw(code)? {
        [a] => Some(*a as i8).filter(|v| (-127..=125).contains(v)).map(f64::from),
        [a, b] => Some(i16::from_be_bytes([*a, *b])).filter(|v| (-32767..=32765).contains(v)).map(f64::from),
        [a, b, c, d] => Some(i32::from_be_bytes([*a, *b, *c, *d])).filter(|v| v.unsigned_abs() < 0x7fff_fffe).map(f64::from),
        _ => None,
    };
    let percent = |code| uint(code).filter(|v| *v <= 100.);
    let word = |words: &Words, code| byte(code).and_then(|b| words.iter().find(|w| w.0 == b)).map(|w| w.1);
    let told = |code: u8, cap: Capability| if set.contains(&code) { cap.writable() } else { cap };
    let choice = |id: &str, words: &Words| Capability::list(id, "enum", &words.iter().map(|w| w.1).collect::<Vec<_>>());
    let n = Capability::number;
    let target = |min, max| Capability { step: Some(1.), ..n("target_temperature", "°C").range(min, max) };
    let on = byte(0x80).map(|b| b == 0x30);
    // It has a word of its own for “unknown”.
    let measured = |t: &mut Thing, code, cap, v: Option<f64>| if raw(code).is_some() { t.knows(cap, json!(v)) } else { t.says(cap, json!(v)) };

    match (kind, object[1]) {
        ("ac", _) => {
            let cap = told(0xb0, choice("mode", MODES));
            t.can(cap.clone());
            t.says(cap, json!(if on == Some(false) { Some("off") } else { word(MODES, 0xb0) }));
            // The standard goes from 0 to 50, no air conditioner does.
            t.says(told(0xb3, target(10., 32.)), json!(uint(0xb3).filter(|v| *v <= 50.)));
            t.says(told(0xa0, choice("fan_mode", FANS)), json!(word(FANS, 0xa0)));
            t.says(told(0xa3, choice("swing_mode", SWINGS)), json!(word(SWINGS, 0xa3)));
            let outdoor = Capability { name: Some("Outdoor temperature".into()), ..n("outdoor_temperature", "°C") };
            for (code, cap, v) in [(0xbb, n("temperature", "°C"), int(0xbb)), (0xba, n("humidity", "%"), percent(0xba)), (0xbe, outdoor, int(0xbe))]
            {
                measured(&mut t, code, cap, v);
            }
        }
        ("boiler", 0x6b) => {
            t.says(told(0xb0, choice("mode", TANKS)), json!(word(TANKS, 0xb0)));
            t.says(told(0xb3, target(0., 100.)), json!(percent(0xb3)));
            measured(&mut t, 0xc1, n("water_temperature", "°C"), percent(0xc1));
            t.says(Capability::bool("leak"), json!(raw(0xc2).and_then(|v| v.first()).map(|b| b & 2 != 0)));
            let left = uint(0xe1).zip(uint(0xe2)).filter(|(_, all)| *all > 0.).map(|(left, all)| (left / all * 100.).round().min(100.));
            t.says(n("water_level", "%"), json!(left));
        }
        ("boiler", _) => {
            t.says(told(0x80, Capability::bool("on")), json!(on));
            t.says(told(0xd1, target(0., 100.)), json!(percent(0xd1)));
        }
        ("heater", _) => {
            t.says(told(0x80, Capability::bool("on")), json!(on));
            // 0x41 is not 65 °C but “automatic”.
            let cap = told(0xe0, target(0., 50.));
            if said.contains_key(&0xe0) {
                t.can(cap.clone());
                t.knows(cap, json!(uint(0xe0).filter(|v| *v <= 50.)));
            }
            measured(&mut t, 0xe2, n("temperature", "°C"), int(0xe2));
        }
        ("solar", _) => {
            t.says(n("power", "W"), json!(uint(0xe0)));
            t.says(n("energy", "kWh"), json!(uint(0xe1).map(|v| v / 1000.)));
        }
        ("battery", _) => {
            t.says(n("power", "W"), json!(int(0xd3)));
            t.says(n("energy", "kWh"), json!(uint(0xd8).map(|v| v / 1000.)));
            t.says(n("energy_export", "kWh"), json!(uint(0xd6).map(|v| v / 1000.)));
            measured(&mut t, 0xe4, n("soc", "%"), percent(0xe4));
        }
        ("meter", _) => {
            t.says(n("power", "W"), json!(int(0xe7)));
            let factor = if said.contains_key(&0xd3) { uint(0xd3) } else { Some(1.) };
            let kwh = |code| {
                let v = uint(code)? * factor?;
                match byte(0xe1)? {
                    n @ 0..=4 => Some(v / 10f64.powi(n as i32)),
                    n @ 0x0a..=0x0d => Some(v * 10f64.powi(n as i32 - 9)),
                    _ => None,
                }
            };
            t.says(n("energy", "kWh"), json!(kwh(0xe0)));
            t.says(n("energy_export", "kWh"), json!(kwh(0xe3)));
        }
        ("light", _) => {
            t.says(told(0x80, Capability::bool("on")), json!(on));
            t.says(told(0xb0, n("brightness", "%").range(0., 100.)), json!(percent(0xb0)));
        }
        ("cover", _) => {
            let open = percent(0xe1);
            let [status, action] = driven(true);
            t.says(status, json!(word(COVERS, 0xea).or(open.map(|v| if v == 0. { "closed" } else { "open" }))));
            if set.contains(&0xe0) {
                t.can(action);
            }
            t.says(told(0xe1, n("position", "%").range(0., 100.)), json!(open));
        }
        ("lock", _) => {
            t.says(told(0xe0, Capability::bool("lock")), json!(byte(0xe0).map(|b| b == 0x41)));
            t.says(Capability::bool("contact"), json!(byte(0xe3).map(|b| b == 0x41)));
        }
        ("motion", _) => t.says(Capability::bool("motion"), json!(byte(0xb1).map(|b| b == 0x41))),
        (_, 0x11) => measured(&mut t, 0xe0, n("temperature", "°C"), int(0xe0).map(|v| v / 10.)),
        (_, 0x12) => measured(&mut t, 0xe0, n("humidity", "%"), percent(0xe0)),
        _ => measured(&mut t, 0xe0, n("co2", "ppm"), uint(0xe0)),
    }
    if matches!(kind, "ac" | "boiler" | "heater" | "light") {
        t.says(n("power", "W"), json!(uint(0x84)));
        t.says(n("energy", "kWh"), json!(uint(0x85).map(|v| v / 1000.)));
    }
    Some(t)
}

/// The properties to set for one command.
fn change(object: [u8; 3], cap: &str, value: &Value) -> Result<Properties> {
    let one = |code: u8, v: u8| vec![(code, vec![v])];
    let said = value.as_str().unwrap_or_default();
    let code = |words: &Words| words.iter().find(|w| w.1 == said).map(|w| w.0).context(GONE);
    let number = value.as_f64().unwrap_or(0.).round().clamp(0., 100.) as u8;
    let on = value == true;
    Ok(match (class(object).context(GONE)?.0, cap) {
        ("ac", "mode") if said == "off" => one(0x80, 0x31),
        ("ac", "mode") => vec![(0x80, vec![0x30]), (0xb0, vec![code(MODES)?])],
        ("ac", "target_temperature") => one(0xb3, number),
        ("ac", "fan_mode") => one(0xa0, code(FANS)?),
        ("ac", "swing_mode") => one(0xa3, code(SWINGS)?),
        ("boiler", "mode") => one(0xb0, code(TANKS)?),
        ("boiler", "target_temperature") => one(if object[1] == 0x6b { 0xb3 } else { 0xd1 }, number),
        ("heater", "target_temperature") => one(0xe0, number),
        ("light", "brightness") => vec![(0x80, vec![if number > 0 { 0x30 } else { 0x31 }]), (0xb0, vec![number])],
        ("cover", "position") => one(0xe1, number),
        ("cover", "action") => one(0xe0, code(&[(0x41, "open"), (0x42, "close"), (0x43, "stop")])?),
        ("lock", "lock") => one(0xe0, if on { 0x41 } else { 0x42 }),
        ("boiler" | "heater" | "light", "on") => one(0x80, if on { 0x30 } else { 0x31 }),
        _ => bail!(GONE),
    })
}

fn object(hex: &str) -> Option<[u8; 3]> {
    hex::decode(hex).ok()?.try_into().ok()
}
fn questions(codes: &[u8]) -> Properties {
    codes.iter().map(|c| (*c, vec![])).collect()
}
/// The list of objects of a node: how many, then three bytes each.
fn objects(said: &HashMap<u8, Vec<u8>>) -> Vec<[u8; 3]> {
    let list = said.get(&0xd6).and_then(|v| v.get(1..)).unwrap_or_default();
    list.as_chunks::<3>().0.iter().copied().filter(|o| class(*o).is_some()).take(32).collect()
}

impl Echonet {
    async fn open(&self) -> Result<UdpSocket> {
        UdpSocket::bind(("0.0.0.0", self.port)).await.ok().context("Another program on the hub uses UDP port 3610. Stop it and try again.")
    }

    async fn ask(&self, link: &Link, to: [u8; 3], service: u8, properties: Properties) -> Result<HashMap<u8, Vec<u8>>> {
        let mut hosts = tokio::net::lookup_host(link.at(3610)?).await.ok().context(SILENT)?;
        let target = hosts.find(|a| a.is_ipv4()).context(SILENT)?;
        let question = Frame { id: rand::random(), from: HUB, to, service, properties };
        let _one = PORT.lock().await;
        let socket = self.open().await?;
        let mut data = [0; 2048];
        for _ in 0..2 {
            socket.send_to(&question.encode(), target).await.ok().context(SILENT)?;
            let answer = async {
                loop {
                    let (n, from) = socket.recv_from(&mut data).await.ok().context(SILENT)?;
                    match Frame::decode(&data[..n]) {
                        Some(f) if from.ip() == target.ip() && f.id == question.id && f.from == to => return anyhow::Ok(f),
                        _ => {}
                    }
                }
            };
            if let Ok(answer) = timeout(Duration::from_millis(1500), answer).await {
                let answer = answer?;
                ensure!(answer.service != 0x51, "The appliance refused. Allow control over the home network in its own app or on its remote.");
                // What it cannot say comes back empty.
                return Ok(answer.properties.into_iter().filter(|(_, v)| !v.is_empty()).collect());
            }
        }
        bail!(SILENT)
    }

    /// `get` and `set` are what the object can be asked for and told.
    async fn read_one(&self, link: &Link, object: [u8; 3], get: &[u8], set: &[u8]) -> Result<Option<Thing>> {
        let mut said = HashMap::new();
        // Small appliances have small memories.
        for some in get.chunks(6) {
            said.extend(self.ask(link, object, GET, questions(some)).await?);
        }
        // A coefficient that a meter has but did not tell now is not the same as none.
        if get.contains(&0xd3) {
            said.entry(0xd3).or_default();
        }
        let node = Some(link.get("node")).filter(|n| !n.is_empty()).unwrap_or(&link.id);
        let id = hex::encode(object);
        let Some(mut t) = thing(format!("{node}:{id}"), object, &said, set) else { return Ok(None) };
        t.config.extend([("object".into(), json!(id)), ("get".into(), json!(hex::encode(get))), ("set".into(), json!(hex::encode(set)))]);
        Ok(Some(t))
    }
}

#[async_trait]
impl Maker for Echonet {
    fn about(&self) -> About {
        About { id: "echonet", name: "ECHONET Lite", cloud: false, kind: "ac", needs: vec![host()], mdns: None }
    }
    async fn connect(&self, _: &Client, link: &Link) -> Result<Step> {
        let said = self.ask(link, NODE, GET, questions(&[0x83])).await?;
        let node = said.get(&0x83).map(hex::encode).unwrap_or_default();
        Ok(Step::Done(Map::from_iter([("node".into(), json!(node))])))
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        let mut out = vec![];
        for object in objects(&self.ask(link, NODE, GET, questions(&[0xd6])).await?) {
            let about = self.ask(link, object, GET, questions(&[0x9e, 0x9f, 0x8c])).await?;
            let known = class(object).map(|c| c.2).unwrap_or_default();
            let can = |map: u8| about.get(&map).map(|m| codes(m)).unwrap_or_default().into_iter().filter(|c| known.contains(c)).collect::<Vec<_>>();
            if let Some(mut t) = self.read_one(link, object, &can(0x9f), &can(0x9e)).await? {
                let model = about.get(&0x8c).map(|v| String::from_utf8_lossy(v).trim_matches(|c: char| c == '\0' || c == ' ').to_string());
                t.model = model.filter(|m| !m.is_empty());
                out.push(t);
            }
        }
        Ok(out)
    }
    async fn read(&self, _: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let mut out = vec![];
        for d in devices {
            let text = |k: &str| d.config[k].as_str().unwrap_or_default();
            let codes = |k| hex::decode(text(k)).unwrap_or_default();
            if let Some(object) = object(text("object")) {
                out.extend(self.read_one(link, object, &codes("get"), &codes("set")).await?);
            }
        }
        Ok(out)
    }
    async fn command(&self, _: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let object = d.config["object"].as_str().and_then(object).context(GONE)?;
        self.ask(link, object, SET, change(object, cap, value)?).await.map(drop)
    }
    fn tells(&self) -> Option<&'static str> {
        Some("node")
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(20)
    }
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        let question = Frame { id: rand::random(), from: HUB, to: NODE, service: GET, properties: questions(&[0xd6, 0x83]) };
        let _one = PORT.lock().await;
        let socket = self.open().await?;
        let mut data = [0; 2048];
        for _ in 0..2 {
            socket.send_to(&question.encode(), EVERYBODY).await?;
            let hear = async {
                while let Ok((n, from)) = socket.recv_from(&mut data).await {
                    let Some(f) = Frame::decode(&data[..n]).filter(|f| f.from == NODE && f.id == question.id) else { continue };
                    let said: HashMap<_, _> = f.properties.into_iter().collect();
                    if let Some((_, label, _)) = objects(&said).first().and_then(|o| class(*o)) {
                        let id = said.get(&0x83).map(|v| hex::encode(&v[v.len().saturating_sub(3)..])).unwrap_or_default();
                        let _ = found.send((from.ip().to_string(), format!("{label} {id}").trim().into())).await;
                    }
                }
            };
            let _ = timeout(Duration::from_secs(2), hear).await;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AC: [u8; 3] = [0x01, 0x30, 1];

    fn bytes(s: &str) -> Vec<u8> {
        hex::decode(s.replace(' ', "")).unwrap()
    }
    fn state(object: &str, said: &[(u8, &str)], set: &[u8]) -> (Value, Thing) {
        let said = said.iter().map(|(c, v)| (*c, bytes(v))).collect();
        let t = thing("k".into(), super::object(object).unwrap(), &said, set).unwrap();
        (Value::Object(t.state.clone()), t)
    }

    #[test]
    fn frames_as_in_the_notes() {
        // A real exchange with a smart meter.
        let asked = Frame { id: 0x1a, from: HUB, to: [0x02, 0x88, 1], service: GET, properties: questions(&[0x9e]) };
        assert_eq!(asked.encode(), bytes("1081001A05FF0102880162019E00"));
        let said = Frame::decode(&bytes("1081001A02880105FF0172019E040381E5ED")).unwrap();
        assert_eq!((said.id, said.from, said.service), (0x1a, [0x02, 0x88, 1], 0x72));
        assert_eq!(codes(&said.properties[0].1), [0x81, 0xe5, 0xed]);
        let cool = [change(AC, "mode", &json!("cool")).unwrap(), change(AC, "target_temperature", &json!(26)).unwrap()].concat();
        let told = Frame { id: 3, from: HUB, to: AC, service: SET, properties: cool };
        assert_eq!(told.encode(), bytes("10 81 00 03 05FF01 013001 61 03 80 01 30 B0 01 42 B3 01 1A"));
        for cut in 0..18 {
            assert_eq!(Frame::decode(&bytes("1081001A02880105FF0172019E040381E5ED")[..cut]), None);
        }
        let mut many = codes(&bytes("16 0B 01 01 09 00 00 00 01 01 01 03 03 03 03 03 03"));
        many.sort();
        assert!(many.len() == 22 && many.starts_with(&[0x80, 0x81, 0x82, 0x83, 0x87]) && many.ends_with(&[0x9f, 0xb0, 0xb3]));
        assert_eq!(objects(&HashMap::from([(0xd6, bytes("03 001101 001102 001201"))])), [[0, 0x11, 1], [0, 0x11, 2], [0, 0x12, 1]]);
    }

    #[test]
    fn appliances_become_devices() {
        let all = [(0x80, "30"), (0xb0, "42"), (0xb3, "19"), (0xa0, "33"), (0xa3, "43"), (0xbb, "1b"), (0xba, "fd"), (0xbe, "fe"), (0x84, "0208")];
        let (said, t) = state("013001", &all, &[0x80, 0xb0, 0xb3]);
        let expected = json!({"mode": "cool", "target_temperature": 25.0, "fan_mode": "3", "swing_mode": "both", "temperature": 27.0,
            "humidity": null, "outdoor_temperature": -2.0, "power": 520.0});
        assert_eq!(said, expected);
        assert!(t.caps.iter().all(|c| c.writable == ["mode", "target_temperature"].contains(&c.id.as_str())));
        assert_eq!(state("013001", &[(0x80, "31"), (0xb0, "43")], &[]).0, json!({"mode": "off"}));
        let meter = [(0xe7, "fffffe0c"), (0xe0, "0001e240"), (0xe3, "fffffffe"), (0xe1, "01")];
        assert_eq!(state("028801", &meter, &[]).0, json!({"power": -500.0, "energy": 12345.6}));
        assert_eq!(state("026001", &[(0xe0, "41"), (0xe1, "28"), (0xea, "43")], &[0xe0, 0xe1]).0, json!({"status": "opening", "position": 40.0}));
        let tank = [(0xb0, "43"), (0xb3, "fd"), (0xc1, "41"), (0xc2, "02000000"), (0xe1, "00b9"), (0xe2, "0172")];
        assert_eq!(state("026b01", &tank, &[]).0, json!({"mode": "off", "water_temperature": 65.0, "leak": true, "water_level": 50.0}));
        assert_eq!(state("029002", &[(0x80, "30"), (0xb0, "50")], &[]).1.name, "Light 2");
        assert_eq!(change([0x02, 0x60, 1], "action", &json!("stop")).unwrap(), [(0xe0, vec![0x43])]);
    }

    /// An air conditioner that does not know its humidity and refuses to be told a fan speed.
    #[tokio::test]
    async fn an_appliance_is_read_and_switched_off() {
        let device = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let host = device.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            let (mut data, mut power) = ([0; 512], vec![0x30]);
            while let Ok((n, from)) = device.recv_from(&mut data).await {
                let f = Frame::decode(&data[..n]).unwrap();
                let mut service = f.service + 0x10;
                let mut answer = |(code, v): (u8, Vec<u8>)| {
                    let known = match (f.service, code) {
                        (SET, 0x80) => {
                            power = v;
                            vec![]
                        }
                        (SET, _) => {
                            service = 0x51;
                            v
                        }
                        (_, 0xd6) => bytes("01 013001"),
                        (_, 0x83) => bytes("FE 00000B 01020304050607080910111213"),
                        (_, 0x9e) => bytes("03 80 B0 A0"),
                        (_, 0x9f) => bytes("04 80 B0 A0 BA"),
                        (_, 0x80) => power.clone(),
                        (_, 0xb0) => vec![0x43],
                        (_, 0xa0) => vec![0x41],
                        _ => {
                            service = 0x52;
                            vec![]
                        }
                    };
                    (code, known)
                };
                let properties = f.properties.into_iter().map(&mut answer).collect();
                device.send_to(&Frame { id: f.id, from: f.to, to: f.from, service, properties }.encode(), from).await.unwrap();
            }
        });
        let (maker, http) = (Echonet { port: 0 }, Client::new());
        let mut link = Link { id: "l".into(), answers: Map::from_iter([("host".into(), json!(host))]), ..Default::default() };
        let Step::Done(keys) = maker.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys = keys;
        let t = maker.list(&http, &link).await.unwrap().remove(0);
        assert_eq!(
            (t.key.as_str(), Value::Object(t.state)),
            ("fe00000b01020304050607080910111213:013001", json!({"mode": "heat", "fan_mode": "auto"}))
        );
        let device: Device =
            serde_json::from_value(json!({"id": "d", "name": "", "kind": "ac", "adapter": "echonet", "config": t.config, "capabilities": []}))
                .unwrap();
        maker.command(&http, &link, &device, "mode", &json!("off")).await.unwrap();
        assert_eq!(maker.read(&http, &link, std::slice::from_ref(&device)).await.unwrap()[0].state["mode"], "off");
        let refused = maker.command(&http, &link, &device, "fan_mode", &json!("3")).await.unwrap_err();
        assert!(refused.to_string().starts_with("The appliance refused."));
    }

    /// It counts in tens of kilowatt hours, and once it does not say so.
    #[tokio::test]
    async fn a_meter_that_does_not_tell_its_coefficient_tells_no_sum() {
        let device = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let host = device.local_addr().unwrap().to_string();
        let ten = Arc::new(Mutex::new("0000000A"));
        let factor = ten.clone();
        tokio::spawn(async move {
            let mut data = [0; 512];
            while let Ok((n, from)) = device.recv_from(&mut data).await {
                let f = Frame::decode(&data[..n]).unwrap();
                let says = |code: u8| match code {
                    0xd6 => "01 028801",
                    0x9f => "03 E0 E1 D3",
                    0xe0 => "00002710",
                    0xe1 => "00",
                    0xd3 => *factor.lock().unwrap(),
                    _ => "",
                };
                let properties = f.properties.iter().map(|(code, _)| (*code, bytes(says(*code)))).collect();
                device.send_to(&Frame { id: f.id, from: f.to, to: f.from, service: 0x72, properties }.encode(), from).await.unwrap();
            }
        });
        let (maker, http) = (Echonet { port: 0 }, Client::new());
        let link = Link { answers: Map::from_iter([("host".into(), json!(host))]), ..Default::default() };
        let t = maker.list(&http, &link).await.unwrap().remove(0);
        assert_eq!(t.state["energy"], 100_000.0);
        *ten.lock().unwrap() = "";
        let now = maker.read(&http, &link, &[super::super::tests::added(&t)]).await.unwrap().remove(0);
        assert!(!now.state.contains_key("energy"), "{:?}", now.state);
    }

    #[test]
    fn every_other_appliance_and_its_order() {
        for (object, said, set, name, ours) in [
            (
                "027201",
                &[(0x80, "30"), (0xd1, "28"), (0x84, "0010"), (0x85, "000007d0")][..],
                &[0x80, 0xd1][..],
                "Water heater",
                json!({"on": true, "target_temperature": 40.0, "power": 16.0, "energy": 2.0}),
            ),
            // 0x41 is a temperature that it chooses itself.
            (
                "027b01",
                &[(0x80, "31"), (0xe0, "41"), (0xe2, "15")],
                &[0x80, 0xe0],
                "Floor heating",
                json!({"on": false, "target_temperature": null, "temperature": 21.0}),
            ),
            ("027901", &[(0xe0, "0bb8"), (0xe1, "000186a0")], &[], "Solar panels", json!({"power": 3000.0, "energy": 100.0})),
            ("027901", &[(0xe0, "fffe"), (0xe1, "3b9aca00")], &[], "Solar panels", json!({})),
            (
                "027d01",
                &[(0xd3, "fffffe0c"), (0xd6, "000003e8"), (0xd8, "000007d0"), (0xe4, "55")],
                &[],
                "Home battery",
                json!({"power": -500.0, "energy_export": 1.0, "energy": 2.0, "soc": 85.0}),
            ),
            (
                "028801",
                &[(0xe7, "7ffffffe"), (0xe0, "00000005"), (0xe1, "0b"), (0xd3, "0000000a")],
                &[],
                "Electricity meter",
                json!({"energy": 5000.0}),
            ),
            ("028801", &[(0xe0, "00000005"), (0xe1, "77")], &[], "Electricity meter", json!({})),
            ("026301", &[(0xe1, "00")], &[0xe0, 0xe1], "Shutter", json!({"status": "closed", "position": 0.0})),
            ("026f01", &[(0xe0, "41"), (0xe3, "42")], &[0xe0], "Lock", json!({"lock": true, "contact": false})),
            ("000701", &[(0xb1, "41")], &[], "Motion sensor", json!({"motion": true})),
            ("001102", &[(0xe0, "ff9c")], &[], "Thermometer 2", json!({"temperature": -10.0})),
            ("001101", &[(0xe0, "7fff")], &[], "Thermometer", json!({"temperature": null})),
            ("001101", &[], &[], "Thermometer", json!({})),
            ("001201", &[(0xe0, "37")], &[], "Hygrometer", json!({"humidity": 55.0})),
            ("001b01", &[(0xe0, "02bc")], &[], "CO₂ sensor", json!({"co2": 700.0})),
            ("001b01", &[(0xe0, "02bc00")], &[], "CO₂ sensor", json!({"co2": null})),
        ] {
            let (is, t) = state(object, said, set);
            assert_eq!((t.name.as_str(), is), (name, ours), "{object}");
            assert_eq!(t.caps.iter().any(|c| c.writable), !set.is_empty(), "{object}");
        }
        assert!(thing("k".into(), [0x05, 0xff, 1], &HashMap::new(), &[]).is_none() && codes(&[]).is_empty());
        for (object, cap, value, sent) in [
            ("013001", "swing_mode", json!("both"), vec![(0xa3, vec![0x43])]),
            ("013001", "fan_mode", json!("8"), vec![(0xa0, vec![0x38])]),
            ("026b01", "mode", json!("heat"), vec![(0xb0, vec![0x42])]),
            ("026b01", "target_temperature", json!(60), vec![(0xb3, vec![60])]),
            ("027201", "target_temperature", json!(42.4), vec![(0xd1, vec![42])]),
            ("027201", "on", json!(true), vec![(0x80, vec![0x30])]),
            ("027b01", "target_temperature", json!(30), vec![(0xe0, vec![30])]),
            ("027b01", "on", json!(false), vec![(0x80, vec![0x31])]),
            ("029001", "brightness", json!(40), vec![(0x80, vec![0x30]), (0xb0, vec![40])]),
            ("029001", "brightness", json!(0), vec![(0x80, vec![0x31]), (0xb0, vec![0])]),
            ("026001", "position", json!(70), vec![(0xe1, vec![70])]),
            ("026f01", "lock", json!(true), vec![(0xe0, vec![0x41])]),
            ("026f01", "lock", json!(false), vec![(0xe0, vec![0x42])]),
        ] {
            assert_eq!(change(super::object(object).unwrap(), cap, &value).unwrap(), sent, "{object} {cap}");
        }
        for (object, cap, value) in [("013001", "mode", json!("dance")), ("027901", "power", json!(1)), ("05ff01", "on", json!(true))] {
            assert!(change(super::object(object).unwrap(), cap, &value).is_err(), "{object} {cap}");
        }
    }

    /// Somebody at the right address answers something else, and then nobody does.
    #[tokio::test]
    async fn an_answer_to_another_question_is_none() {
        let device = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let host = device.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            let mut data = [0; 512];
            while let Ok((n, from)) = device.recv_from(&mut data).await {
                let f = Frame::decode(&data[..n]).unwrap();
                let other = Frame { id: f.id.wrapping_add(1), from: f.to, to: f.from, service: 0x72, properties: vec![(0x83, vec![1])] };
                device.send_to(&other.encode(), from).await.unwrap();
                device.send_to(b"?", from).await.unwrap();
            }
        });
        let link = Link { answers: Map::from_iter([("host".into(), json!(host))]), ..Default::default() };
        assert_eq!(Echonet { port: 0 }.connect(&Client::new(), &link).await.err().unwrap().to_string(), SILENT);
    }
}
