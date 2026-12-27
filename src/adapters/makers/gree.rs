//! Gree air conditioners and the many brands built by Gree, in the home network over UDP 7000.
//! REVERSE: Gree publishes nothing. The protocol, the two common keys and the constants of the newer encryption are facts
//! from https://github.com/tomikaa87/gree-remote (README and PythonCLI/gree.py); no code was taken from there.
use super::*;
use aes::{
    Aes128,
    cipher::{BlockCipherDecrypt, BlockCipherEncrypt, KeyInit},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use tokio::net::UdpSocket;

/// Which units, by their address, add 40 to the temperature of the room.
#[derive(Default)]
pub struct Gree(std::sync::Mutex<HashMap<String, Option<bool>>>);

/// Known to every unit, for the first contact; afterwards each has its own.
const COMMON: &str = "a3K8Bx%2r8Y7#xDh";
/// The same for newer firmware, which encrypts with AES-GCM.
const COMMON_NEW: &str = "{yxAHAY_Lm6pbC/<";
const NONCE: [u8; 12] = *b"\x54\x40\x78\x44\x49\x67\x5a\x51\x6c\x5e\x63\x13";
const EXTRA: &[u8] = b"qualcomm-test";
const STRANGE: &str = "The answer makes no sense. Is this the right address?";

const ASKED: [&str; 9] = ["Pow", "Mod", "SetTem", "WdSpd", "SwUpDn", "Quiet", "Tur", "TemUn", "TemSen"];
const MODES: [&str; 5] = ["auto", "cool", "dry", "fan_only", "heat"];
const FANS: [&str; 6] = ["auto", "low", "medium_low", "medium", "medium_high", "high"];

#[derive(Clone, Copy, PartialEq)]
enum Cipher {
    Ecb,
    Gcm,
}

fn aes(key: &str) -> Result<Aes128> {
    Aes128::new_from_slice(key.as_bytes()).ok().context(STRANGE)
}

/// Multiplication in GF(2¹²⁸) as GCM defines it (NIST SP 800-38D, 6.3).
fn times(x: u128, y: u128) -> u128 {
    let (mut product, mut v) = (0, y);
    for bit in (0..128).rev() {
        if x >> bit & 1 == 1 {
            product ^= v;
        }
        v = if v & 1 == 1 { v >> 1 ^ 0xe1 << 120 } else { v >> 1 };
    }
    product
}

/// AES-GCM without a crate for it: what goes in comes out the other way round, `sealed` tells which side is the
/// encrypted one. Returns the other side and the tag.
fn gcm(aes: &Aes128, nonce: &[u8; 12], extra: &[u8], data: &[u8], sealed: bool) -> (Vec<u8>, [u8; 16]) {
    let block = |b: [u8; 16]| {
        let mut b = b.into();
        aes.encrypt_block(&mut b);
        <[u8; 16]>::from(b)
    };
    let counter = |n: u32| {
        let mut b = [0; 16];
        b[..12].copy_from_slice(nonce);
        b[12..].copy_from_slice(&n.to_be_bytes());
        block(b)
    };
    let out: Vec<u8> =
        data.chunks(16).zip(2u32..).flat_map(|(part, n)| part.iter().zip(counter(n)).map(|(a, b)| a ^ b).collect::<Vec<_>>()).collect();
    let h = u128::from_be_bytes(block([0; 16]));
    let mut hash = 0;
    for part in extra.chunks(16).chain(if sealed { data } else { &out }.chunks(16)) {
        let mut b = [0; 16];
        b[..part.len()].copy_from_slice(part);
        hash = times(hash ^ u128::from_be_bytes(b), h);
    }
    let lengths = ((extra.len() as u128 * 8) << 64) | (data.len() as u128 * 8);
    hash = times(hash ^ lengths, h) ^ u128::from_be_bytes(counter(1));
    (out, hash.to_be_bytes())
}

fn seal(cipher: Cipher, key: &str, pack: &Value) -> Result<Map<String, Value>> {
    let (aes, mut data) = (aes(key)?, pack.to_string().into_bytes());
    let mut out = Map::new();
    if cipher == Cipher::Gcm {
        let (sealed, tag) = gcm(&aes, &NONCE, EXTRA, &data, false);
        data = sealed;
        out.insert("tag".into(), json!(BASE64_STANDARD.encode(tag)));
    } else {
        let more = 16 - data.len() % 16;
        data.resize(data.len() + more, more as u8);
        data.as_chunks_mut::<16>().0.iter_mut().for_each(|b| aes.encrypt_block(b.into()));
    }
    out.insert("pack".into(), json!(BASE64_STANDARD.encode(data)));
    Ok(out)
}

/// The JSON inside a message, encrypted the way its `tag` tells.
fn unseal(key: &str, message: &Value) -> Result<Value> {
    let base64 = |v: &Value| BASE64_STANDARD.decode(v.as_str()?).ok();
    let (aes, mut data) = (aes(key)?, base64(&message["pack"]).context(STRANGE)?);
    if message["tag"].is_string() {
        let (plain, tag) = gcm(&aes, &NONCE, EXTRA, &data, true);
        ensure!(base64(&message["tag"]).is_some_and(|t| t == tag), STRANGE);
        data = plain;
    } else {
        ensure!(!data.is_empty() && data.len() % 16 == 0, STRANGE);
        data.as_chunks_mut::<16>().0.iter_mut().for_each(|b| aes.decrypt_block(b.into()));
        let more = data.last().copied().unwrap_or(0) as usize;
        ensure!((1..=16).contains(&more), STRANGE);
        data.truncate(data.len() - more);
    }
    first(&data).context(STRANGE)
}

/// Some units send rubbish after the JSON.
fn first(data: &[u8]) -> Option<Value> {
    serde_json::Deserializer::from_slice(data).into_iter().next()?.ok()
}

async fn exchange(link: &Link, message: &Value) -> Result<Value> {
    let socket = UdpSocket::bind("0.0.0.0:0").await?;
    socket.connect(link.at(7000)?).await.ok().context(SILENT)?;
    let mut data = [0; 4096];
    for _ in 0..3 {
        socket.send(message.to_string().as_bytes()).await.ok().context(SILENT)?;
        if let Ok(Ok(n)) = timeout(Duration::from_millis(1500), socket.recv(&mut data)).await {
            return first(&data[..n]).context(STRANGE);
        }
    }
    bail!(SILENT)
}

async fn ask(link: &Link, cipher: Cipher, key: &str, mac: &str, pack: &Value) -> Result<Value> {
    let binding = pack["t"] == "bind";
    let mut message = json!({"cid": "app", "i": u8::from(binding), "t": "pack", "tcid": mac, "uid": 0});
    message.as_object_mut().unwrap().extend(seal(cipher, key, pack)?);
    unseal(key, &exchange(link, &message).await?)
}

/// The same with what the first contact brought.
async fn talk(link: &Link, pack: Value) -> Result<Value> {
    let cipher = if link.get("cipher") == "gcm" { Cipher::Gcm } else { Cipher::Ecb };
    let said = ask(link, cipher, link.get("key"), link.get("mac"), &pack).await?;
    ensure!(said["r"] == 200, "The air conditioner refused.");
    Ok(said)
}

/// Name and address of the unit that answered a scan.
fn seen(message: &Value) -> Option<(String, String)> {
    let common = if message["tag"].is_string() { COMMON_NEW } else { COMMON };
    let pack = unseal(common, message).ok()?;
    let mac = [&pack["cid"], &message["cid"], &pack["mac"]].into_iter().filter_map(Value::as_str).find(|m| !m.is_empty())?;
    let name = pack["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Gree");
    let tail = mac.get(mac.len().saturating_sub(4)..).unwrap_or_default();
    Some((format!("{name} {tail}"), mac.into()))
}

fn thing(link: &Link, said: &Value, adds: &mut Option<bool>) -> Thing {
    let list = |k: &str| said[k].as_array().cloned().unwrap_or_default();
    let now: HashMap<String, f64> = list("cols").iter().zip(list("dat")).filter_map(|(k, v)| Some((k.as_str()?.into(), v.as_f64()?))).collect();
    let at = |k: &str| now.get(k).copied();
    let word = |words: &[&'static str], k: &str| at(k).and_then(|v| words.get(v as usize)).copied();
    let mut t = Thing::new(link.get("mac"), link.get("unit"), "ac");
    let modes = Capability::list("mode", "enum", &["off", "auto", "cool", "heat", "dry", "fan_only"]).writable();
    t.can(modes.clone());
    t.says(modes, json!(if at("Pow") == Some(0.) { Some("off") } else { word(&MODES, "Mod") }));
    // The notes disagree on whether a unit that shows °F also sends it; no unit cools to 45 °C.
    let theirs = at("SetTem").is_some_and(|v| v > 45.);
    let target = at("SetTem").and_then(|v| celsius(&json!(v), if theirs { "F" } else { "C" }));
    let cap =
        Capability { step: Some(if theirs { ONE_F } else { 1. }), ..Capability::number("target_temperature", "°C").writable().range(16., 30.) };
    t.says(cap, json!(target));
    t.config.insert("fahrenheit".into(), json!(theirs));
    let fans: Vec<&str> = FANS.into_iter().chain(["quiet", "turbo"]).collect();
    let fan = match (at("Tur"), at("Quiet")) {
        (Some(1.), _) => Some("turbo"),
        (_, Some(q)) if q > 0. => Some("quiet"),
        _ => word(&FANS, "WdSpd"),
    };
    t.says(Capability::list("fan_mode", "enum", &fans).writable(), json!(fan));
    // 2–6 are fixed positions, 7–11 swing in a part of the range.
    let swing = at("SwUpDn").map(|v| if v == 1. || v >= 7. { "on" } else { "off" });
    t.says(Capability::list("swing_mode", "enum", &["off", "on"]).writable(), json!(swing));
    // A unit without a sensor says 0.
    if let Some(v) = at("TemSen") {
        t.knows(Capability::number("temperature", "°C"), json!((v > 0.).then(|| room(v, adds))));
    }
    t
}

/// The temperature of the room. Most units add 40 to it, some do not, and none says so. No room is colder than −20 °C or warmer than
/// 50 °C, so a reading outside of what is in between is enough to know it; until then it is what is likely.
fn room(raw: f64, adds: &mut Option<bool>) -> f64 {
    if raw < 20. || raw > 50. {
        *adds = Some(raw > 50.);
    }
    if adds.unwrap_or(raw >= 40.) { raw - 40. } else { raw }
}

fn change(cap: &str, value: &Value) -> Result<Value> {
    let word = value.as_str().unwrap_or_default();
    let place = |words: &[&str]| words.iter().position(|w| *w == word).context(GONE);
    let (names, values) = match cap {
        "mode" if word == "off" => (json!(["Pow"]), json!([0])),
        "mode" => (json!(["Pow", "Mod"]), json!([1, place(&MODES)?])),
        "target_temperature" => (json!(["SetTem"]), json!([value.as_f64().context(GONE)?.round() as i64])),
        "fan_mode" if word == "quiet" => (json!(["Quiet", "Tur"]), json!([1, 0])),
        "fan_mode" if word == "turbo" => (json!(["Quiet", "Tur"]), json!([0, 1])),
        "fan_mode" => (json!(["WdSpd", "Quiet", "Tur"]), json!([place(&FANS)?, 0, 0])),
        "swing_mode" => (json!(["SwUpDn"]), json!([u8::from(word == "on")])),
        _ => bail!(GONE),
    };
    Ok(json!({"opt": names, "p": values, "t": "cmd"}))
}

#[async_trait]
impl Maker for Gree {
    fn about(&self) -> About {
        About { id: "gree", name: "Gree", cloud: false, kind: "ac", needs: vec![host()], mdns: None }
    }
    async fn connect(&self, _: &Client, link: &Link) -> Result<Step> {
        let scan = exchange(link, &json!({"t": "scan"})).await?;
        let (name, mac) = seen(&scan).context(STRANGE)?;
        let bind = json!({"mac": mac, "t": "bind", "uid": 0});
        let (mut cipher, mut said) = (Cipher::Gcm, Err(anyhow::anyhow!(SILENT)));
        if !scan["tag"].is_string() {
            (cipher, said) = (Cipher::Ecb, ask(link, Cipher::Ecb, COMMON, &mac, &bind).await);
        }
        // Some newer ones still answer a scan the old way, but do not react to anything else.
        if said.is_err() {
            (cipher, said) = (Cipher::Gcm, ask(link, Cipher::Gcm, COMMON_NEW, &mac, &bind).await);
        }
        let said = said?;
        let key = said["key"].as_str().filter(|k| k.len() == 16).context("The air conditioner refused.")?;
        let cipher = if cipher == Cipher::Gcm { "gcm" } else { "ecb" };
        Ok(Step::Done(Map::from_iter(
            [("mac", json!(mac)), ("key", json!(key)), ("cipher", json!(cipher)), ("unit", json!(name))].map(|(k, v)| (k.into(), v)),
        )))
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        let said = talk(link, json!({"cols": ASKED, "mac": link.get("mac"), "t": "status"})).await?;
        let mut all = self.0.lock().unwrap();
        Ok(vec![thing(link, &said, all.entry(link.get("mac").into()).or_default())])
    }
    async fn command(&self, _: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let theirs = if cap == "target_temperature" && d.config["fahrenheit"] == true { &json!(fahrenheit(value)) } else { value };
        talk(link, change(cap, theirs)?).await.map(drop)
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(15)
    }
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        let socket = UdpSocket::bind("0.0.0.0:0").await?;
        socket.set_broadcast(true)?;
        let mut data = [0; 4096];
        for _ in 0..2 {
            socket.send_to(br#"{"t":"scan"}"#, "255.255.255.255:7000").await?;
            let hear = async {
                while let Ok((n, from)) = socket.recv_from(&mut data).await {
                    if let Some((name, _)) = first(&data[..n]).as_ref().and_then(seen) {
                        let _ = found.send((from.ip().to_string(), name)).await;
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

    /// Test case 4 of “The Galois/Counter Mode of Operation” (McGrew, Viega), which NIST SP 800-38D refers to.
    #[test]
    fn gcm_as_published() {
        let bytes = |s: &str| hex::decode(s).unwrap();
        let aes = Aes128::new_from_slice(&bytes("feffe9928665731c6d6a8f9467308308")).unwrap();
        let nonce = bytes("cafebabefacedbaddecaf888").try_into().unwrap();
        let extra = bytes("feedfacedeadbeeffeedfacedeadbeefabaddad2");
        let plain = bytes("d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39");
        let sealed =
            bytes("42831ec2217774244b7221b784d0d49ce3aa212f2c02a4e035c17e2329aca12e21d514b25466931c7d8f6a5aac84aa051ba30b396a0aac973d58e091");
        let tag: [u8; 16] = bytes("5bc94fbc3221a5db94fae95ae7121a47").try_into().unwrap();
        assert_eq!(gcm(&aes, &nonce, &extra, &plain, false), (sealed.clone(), tag));
        assert_eq!(gcm(&aes, &nonce, &extra, &sealed, true), (plain, tag));
    }

    #[test]
    fn a_status_becomes_a_device() {
        let link = Link::default();
        let of = |dat: Value| Value::Object(thing(&link, &json!({"t": "dat", "r": 200, "cols": ASKED, "dat": dat}), &mut None).state);
        let cooling = json!({"mode": "cool", "target_temperature": 25.0, "fan_mode": "low", "swing_mode": "off", "temperature": 25.0});
        assert_eq!(of(json!([1, 1, 25, 1, 4, 0, 0, 0, 65])), cooling);
        let off = json!({"mode": "off", "target_temperature": 25.0, "fan_mode": "turbo", "swing_mode": "on", "temperature": null});
        assert_eq!(of(json!([0, 4, 77, 9, 1, 0, 1, 1, 0])), off);
        assert_eq!(of(json!("?")), json!({}));
        let hear = |all: &[f64]| all.iter().scan(None, |adds, raw| Some(room(*raw, adds))).collect::<Vec<_>>();
        assert_eq!(hear(&[24., 41., 65., 38.]), [24., 1., 25., -2.], "once it was warm, there is no doubt about the cold any more");
        assert_eq!(hear(&[24., 19., 41.]), [24., 19., 41.]);
        assert_eq!(change("mode", &json!("heat")).unwrap(), json!({"opt": ["Pow", "Mod"], "p": [1, 4], "t": "cmd"}));
        assert_eq!(change("fan_mode", &json!("high")).unwrap()["p"], json!([5, 0, 0]));
    }

    /// Two units: one of the old kind, and one that shows its new encryption only by not answering the old one.
    #[tokio::test]
    async fn from_the_scan_to_a_command() {
        for new in [false, true] {
            let unit = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let host = unit.local_addr().unwrap().to_string();
            let heard = Arc::new(Mutex::new(Value::Null));
            let last = heard.clone();
            tokio::spawn(async move {
                let mut data = [0; 4096];
                while let Ok((n, from)) = unit.recv_from(&mut data).await {
                    let m = first(&data[..n]).unwrap();
                    let (common, cipher) = if new { (COMMON_NEW, Cipher::Gcm) } else { (COMMON, Cipher::Ecb) };
                    let own = "0123456789abcdef";
                    let (cipher, key, pack) = if m["t"] == "scan" {
                        (Cipher::Ecb, COMMON, json!({"t": "dev", "cid": "", "mac": "f4911e1a2b3c", "name": "Bedroom"}))
                    } else {
                        if m["tag"].is_string() != new {
                            continue;
                        }
                        let key = if m["i"] == 1 { common } else { own };
                        let asked = unseal(key, &m).unwrap();
                        let pack = match asked["t"].as_str().unwrap() {
                            "bind" => json!({"t": "bindok", "mac": "f4911e1a2b3c", "key": own, "r": 200}),
                            "status" => json!({"t": "dat", "r": 200, "cols": asked["cols"], "dat": [1, 4, 21, 0, 0, 0, 0, 0, 59]}),
                            _ => {
                                *last.lock().unwrap() = asked;
                                json!({"t": "res", "r": 200})
                            }
                        };
                        (cipher, key, pack)
                    };
                    let mut answer = json!({"t": "pack", "i": 1, "uid": 0, "cid": "f4911e1a2b3c", "tcid": ""});
                    answer.as_object_mut().unwrap().extend(seal(cipher, key, &pack).unwrap());
                    unit.send_to(format!("{answer}\0\0").as_bytes(), from).await.unwrap();
                }
            });
            let mut link = Link { answers: Map::from_iter([("host".into(), json!(host))]), ..Default::default() };
            let (http, gree) = (Client::new(), Gree::default());
            let Step::Done(keys) = gree.connect(&http, &link).await.unwrap() else { panic!() };
            link.keys = keys;
            assert_eq!((link.get("cipher"), link.get("mac")), (if new { "gcm" } else { "ecb" }, "f4911e1a2b3c"));
            let t = gree.list(&http, &link).await.unwrap().remove(0);
            assert_eq!((t.name.as_str(), &t.state["mode"], &t.state["temperature"]), ("Bedroom 2b3c", &json!("heat"), &json!(19.0)));
            let device: Device = serde_json::from_value(json!({"id": "d", "name": "", "kind": "ac", "adapter": "gree", "capabilities": []})).unwrap();
            gree.command(&http, &link, &device, "mode", &json!("off")).await.unwrap();
            assert_eq!(*heard.lock().unwrap(), json!({"opt": ["Pow"], "p": [0], "t": "cmd"}));
        }
    }

    #[test]
    fn every_order_of_an_air_conditioner() {
        let of = |cap: &str, v: Value| change(cap, &v).map(|m| (m["opt"].clone(), m["p"].clone())).ok();
        assert_eq!(of("target_temperature", json!(22.6)), Some((json!(["SetTem"]), json!([23]))));
        // Every whole degree of a unit that counts in °F is one that can be chosen.
        let said = json!({"cols": ["SetTem"], "dat": [71]});
        let t = thing(&Link::default(), &said, &mut None);
        assert_eq!((&t.state["target_temperature"], t.caps.iter().find(|c| c.id == "target_temperature").unwrap().step), (&json!(21.7), Some(ONE_F)));
        assert_eq!(fahrenheit(&json!(21.7)), 71);
        let probe = |v: i32| thing(&Link::default(), &json!({"cols": ["TemSen"], "dat": [v]}), &mut None).state["temperature"].clone();
        assert_eq!([probe(67), probe(0)], [json!(27.0), Value::Null], "its probe is gone");
        assert_eq!(of("fan_mode", json!("quiet")), Some((json!(["Quiet", "Tur"]), json!([1, 0]))));
        assert_eq!(of("fan_mode", json!("turbo")), Some((json!(["Quiet", "Tur"]), json!([0, 1]))));
        assert_eq!(
            (of("swing_mode", json!("on")), of("swing_mode", json!("off"))),
            (Some((json!(["SwUpDn"]), json!([1]))), Some((json!(["SwUpDn"]), json!([0]))))
        );
        for (cap, v) in [("mode", json!("dance")), ("fan_mode", json!("storm")), ("target_temperature", json!("warm")), ("light", json!(true))] {
            assert_eq!(of(cap, v), None, "{cap}");
        }
    }
}
