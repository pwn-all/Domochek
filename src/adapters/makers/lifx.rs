//! LIFX lamps, LAN protocol: https://lan.developer.lifx.com/docs/introduction
//! There is no bridge: every lamp is a link of its own. It tells nothing by itself, so it is asked.
use super::*;
use crate::adapters::mqtt::entities::{color, color_command, dimmed, rgb};

const PORT: u16 = 56700;
const ACK: u16 = 45;

pub struct Lifx {
    everybody: SocketAddr,
    /// The maker's list of what each model can do; the lamps do not say it themselves.
    products: String,
}
impl Default for Lifx {
    fn default() -> Self {
        Self { everybody: ([255; 4], PORT).into(), products: "https://raw.githubusercontent.com/LIFX/products/master/products.json".into() }
    }
}

type Serial = [u8; 6];
const ANY: Serial = [0; 6];

fn packet(target: Serial, source: u32, acked: bool, kind: u16, payload: &[u8]) -> Vec<u8> {
    let mut p = ((36 + payload.len()) as u16).to_le_bytes().to_vec();
    p.extend(if target == ANY { 0x3400u16 } else { 0x1400 }.to_le_bytes());
    p.extend(source.to_le_bytes());
    p.extend(target);
    p.extend([0; 8]);
    p.extend([(acked as u8) << 1, 1]);
    p.extend([0; 8]);
    p.extend(kind.to_le_bytes());
    p.extend([0; 2]);
    p.extend(payload);
    p
}

fn unpack(p: &[u8], source: u32) -> Option<(Serial, u16, &[u8])> {
    let ours = p.len() >= 36 && p[4..8] == source.to_le_bytes();
    ours.then(|| ([p[8], p[9], p[10], p[11], p[12], p[13]], u16::from_le_bytes([p[32], p[33]]), &p[36..]))
}

/// Sends a message until it is answered with one of the kind `answer`.
async fn ask(link: &Link, target: Serial, kind: u16, payload: &[u8], answer: u16) -> Result<(Serial, Vec<u8>)> {
    let socket = UdpSocket::bind("0.0.0.0:0").await?;
    // 0 and 1 have a meaning of their own.
    let source = rand::random::<u32>() | 2;
    let question = packet(target, source, answer == ACK, kind, payload);
    let heard = shout(&socket, link.socket(PORT).await?, &question, |_, said| {
        let (from, kind, body) = unpack(said, source)?;
        ((kind == answer || kind == 223) && (from == target || target == ANY)).then(|| (from, kind, body.to_vec()))
    });
    let (from, kind, body) = timeout(Duration::from_secs(2), heard).await.context(SILENT)??;
    ensure!(kind == answer, "This LIFX device is not a lamp.");
    Ok((from, body))
}

fn name(serial: Serial) -> String {
    format!("LIFX {}", hex::encode(serial))
}
fn serial(link: &Link) -> Result<Serial> {
    let mut s = ANY;
    hex::decode_to_slice(link.get("serial"), &mut s).ok().context(GONE)?;
    Ok(s)
}

/// The entry of one model, wherever in the list it is.
fn product(all: &Value, id: u32) -> Option<&Value> {
    match all {
        Value::Array(list) => list.iter().find_map(|v| product(v, id)),
        Value::Object(o) if o.get("pid").is_some_and(|p| *p == id) => Some(all),
        Value::Object(o) => o.values().find_map(|v| product(v, id)),
        _ => None,
    }
}

fn lamp(link: &Link, p: &[u8]) -> Option<Thing> {
    let n = |i: usize| Some(u16::from_le_bytes([*p.get(i)?, *p.get(i + 1)?]) as f64);
    let (hue, saturation, brightness, kelvin, power) = (n(0)?, n(2)?, n(4)?, n(6)?, n(10)?);
    let label = String::from_utf8_lossy(p.get(12..44)?).trim_matches(['\0', ' ']).to_string();
    let mut t = Thing::new(link.get("serial"), if label.is_empty() { "LIFX".into() } else { label }, "light");
    t.model = Some(link.get("model").into());
    t.says(Capability::bool("on").writable(), power > 0.);
    t.says(Capability::number("brightness", "%").writable().range(1., 100.), dimmed(brightness / 655.35));
    if link.keys.get("color") == Some(&json!(true)) {
        t.can(Capability { kind: "text".into(), ..Capability::number("color", "").writable() });
        // Without saturation it shines white, and the warmth says which.
        let hs = json!([hue * 360. / 65536., saturation / 655.35]);
        t.state.insert("color".into(), json!((saturation > 0.).then(|| color("hs", &hs))));
    }
    let limit = |k: &str| link.keys.get(k).and_then(Value::as_f64);
    if let (Some(low), Some(high)) = (limit("low"), limit("high"))
        && low < high
    {
        let cap = Capability::number("color_temp", "K").writable().range(low, high);
        t.can(cap.clone());
        t.says(cap, json!((saturation == 0. || !t.state.contains_key("color")).then_some(kelvin)));
    }
    Some(t)
}

/// The payload of SetColor: everything as it is `now`, but for one thing.
fn shine(now: &[u8], cap: &str, value: &Value) -> Result<Vec<u8>> {
    let mut hsbk = now.get(..8).context(SILENT)?.to_vec();
    let mut set = |i: usize, v: f64| hsbk[i * 2..i * 2 + 2].copy_from_slice(&(v.round() as u16).to_le_bytes());
    let number = |v: &Value| v.as_f64().unwrap_or_default();
    match cap {
        "brightness" => set(2, number(value) * 655.35),
        "color_temp" => {
            set(1, 0.);
            set(3, number(value));
        }
        "color" => {
            let hs = color_command("hs", rgb(value).context("Use a color such as #ff8000.")?);
            set(0, (number(&hs["h"]) * 65536. / 360.).round() % 65536.);
            set(1, number(&hs["s"]) * 655.35);
        }
        _ => bail!(GONE),
    }
    Ok([&[0], &hsbk[..], &[0; 4]].concat())
}

fn power(on: bool) -> [u8; 6] {
    let level = if on { 255 } else { 0 };
    [level, level, 0, 0, 0, 0]
}

#[async_trait]
impl Maker for Lifx {
    fn about(&self) -> About {
        About { id: "lifx", name: "LIFX", cloud: false, kind: "light", needs: vec![host()], mdns: None }
    }
    async fn connect(&self, _: &Client, link: &Link) -> Result<Step> {
        let (serial, version) = ask(link, ANY, 32, &[], 33).await?;
        let id = version.get(4..8).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        // Not with the client for devices at home, which believes their certificates.
        let internet = crate::net::client().timeout(Duration::from_secs(5)).build()?;
        let all = json(internet.get(&self.products)).await.unwrap_or_default();
        let known = product(&all, id);
        // shortcut: without internet or in an old list every lamp is taken for a coloured one, connect it again then
        let usual = json!({"name": "", "features": {"color": true, "temperature_range": [2500, 9000]}});
        let p = known.unwrap_or(&usual);
        let range = &p["features"]["temperature_range"];
        let model = format!("LIFX {}", p["name"].as_str().unwrap_or_default());
        Ok(Step::Done(Map::from_iter([
            ("serial".into(), json!(hex::encode(serial))),
            ("model".into(), json!(model.trim())),
            ("color".into(), p["features"]["color"].clone()),
            ("low".into(), range[0].clone()),
            ("high".into(), range[1].clone()),
        ])))
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        let (_, state) = ask(link, serial(link)?, 101, &[], 107).await?;
        Ok(lamp(link, &state).into_iter().collect())
    }
    async fn command(&self, _: &Client, link: &Link, _: &Device, cap: &str, value: &Value) -> Result<()> {
        let serial = serial(link)?;
        if cap == "on" {
            return ask(link, serial, 117, &power(value == true), ACK).await.map(drop);
        }
        let (_, now) = ask(link, serial, 101, &[], 107).await?;
        ask(link, serial, 102, &shine(&now, cap, value)?, ACK).await?;
        if cap == "brightness" && now.get(10..12) == Some(&[0, 0]) {
            ask(link, serial, 117, &power(true), ACK).await?;
        }
        Ok(())
    }
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        let (socket, mut tell) = (UdpSocket::bind("0.0.0.0:0").await?, once(found));
        let source = rand::random::<u32>() | 2;
        shout(&socket, self.everybody, &packet(ANY, source, false, 2, &[]), |ip, said| {
            let (serial, 3, p) = unpack(said, source)? else { return None };
            let port = u32::from_le_bytes([*p.get(1)?, *p.get(2)?, *p.get(3)?, *p.get(4)?]);
            tell(if port == PORT as u32 { ip.to_string() } else { format!("{ip}:{port}") }, name(serial));
            None::<()>
        })
        .await
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub fn link(host: impl ToString, keys: &[(&str, &str)]) -> Link {
        let keys = keys.iter().map(|(k, v)| (k.to_string(), json!(v))).collect();
        Link { answers: Map::from_iter([("host".into(), json!(host.to_string()))]), keys, ..Default::default() }
    }
    /// A thing as it is once it was added.
    pub fn added(t: &Thing) -> Device {
        let d =
            json!({"id": "", "name": "", "kind": t.kind, "adapter": "", "capabilities": t.caps, "key": t.key, "config": t.config, "state": t.state});
        serde_json::from_value(d).unwrap()
    }
    pub async fn connected(maker: &dyn Maker, host: impl ToString) -> Link {
        let mut link = link(host, &[]);
        let Step::Done(keys) = maker.connect(&Client::new(), &link).await.unwrap() else { panic!() };
        link.keys = keys;
        link
    }

    const GREEN: &str = "3100001402000000d073d5001337000000000000000002010000000000000000660000000055
                         55ffffffffac0d00000000";

    #[test]
    fn a_colour_is_sent_byte_for_byte_as_documented() {
        let now = hex::decode("aaaa1111ffffac0d").unwrap();
        let sent = packet([0xd0, 0x73, 0xd5, 0, 0x13, 0x37], 2, true, 102, &shine(&now, "color", &json!("#00ff00")).unwrap());
        assert_eq!(hex::encode(sent), GREEN.split_whitespace().collect::<String>());
        assert_eq!(hex::encode(shine(&now, "color_temp", &json!(2700)).unwrap()), "00aaaa0000ffff8c0a00000000");
        assert_eq!(hex::encode(&packet(ANY, 2, false, 2, &[])[..8]), "2400003402000000");
    }

    #[test]
    fn an_address_has_the_makers_port_unless_another_was_typed() {
        let at = |host: &str| link(host, &[]).at(8080).map_err(|_| ());
        assert_eq!(
            (at("10.0.0.5"), at("10.0.0.5:80"), at("http://nuki.local:81/")),
            (Ok("10.0.0.5:8080".into()), Ok("10.0.0.5:80".into()), Ok("nuki.local:81".into()))
        );
        assert!(at("10.0.0.5/x").is_err() && at("a@b").is_err());
    }

    #[test]
    fn the_list_of_models_says_what_a_lamp_can_do() {
        let all = json!([{"vid": 1, "products": [{"pid": 10, "name": "White"}, {"pid": 1, "name": "Original", "features": {"color": true}}]}]);
        assert_eq!((product(&all, 1).unwrap()["name"].as_str(), product(&all, 99)), (Some("Original"), None));
    }

    #[tokio::test]
    async fn a_lamp_is_found_read_and_switched() {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let host = server.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut state, mut buffer) = (hex::decode("0000000000800a0a0000").unwrap(), [0; 512]);
            state.extend([0, 0]);
            state.extend(b"Desk".iter().chain(&[0; 36]));
            loop {
                let (n, from) = server.recv_from(&mut buffer).await.unwrap();
                let (_, kind, body) = unpack(&buffer[..n], u32::from_le_bytes(buffer[4..8].try_into().unwrap())).unwrap();
                let (kind, body) = match kind {
                    2 => (3, [&[1][..], &(host.port() as u32).to_le_bytes()].concat()),
                    32 => (33, vec![0; 12]),
                    101 => (107, state.clone()),
                    102 => (state[..8].copy_from_slice(&body[1..9]), (ACK, vec![])).1,
                    _ => (state[10..12].copy_from_slice(&body[..2]), (ACK, vec![])).1,
                };
                let source = u32::from_le_bytes(buffer[4..8].try_into().unwrap());
                server.send_to(&packet([0xd0, 0x73, 0xd5, 0, 0x13, 0x37], source, false, kind, &body), from).await.unwrap();
            }
        });
        let maker = Lifx { everybody: host, products: "http://127.0.0.1:1/".into() };
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let _ = timeout(Duration::from_millis(1000), maker.find(tx)).await;
        assert_eq!((rx.recv().await, rx.recv().await), (Some((host.to_string(), "LIFX d073d5001337".into())), None));

        let (http, link) = (Client::new(), connected(&maker, host).await);
        let t = maker.list(&http, &link).await.unwrap().remove(0);
        assert_eq!((t.key.as_str(), t.name.as_str()), ("d073d5001337", "Desk"));
        assert_eq!(Value::Object(t.state.clone()), json!({"on": false, "brightness": 50.0, "color": null, "color_temp": 2570.0}));
        maker.command(&http, &link, &added(&t), "color", &json!("#ff0000")).await.unwrap();
        assert_eq!(maker.list(&http, &link).await.unwrap()[0].state["on"], false);
        maker.command(&http, &link, &added(&t), "brightness", &json!(80)).await.unwrap();
        let t = maker.list(&http, &link).await.unwrap().remove(0);
        assert_eq!((&t.state["on"], &t.state["brightness"], &t.state["color"]), (&json!(true), &json!(80.0), &json!("#ff0000")));
        assert!(!t.state.contains_key("color_temp") || t.state["color_temp"].is_null(), "red is no white");
    }
}
