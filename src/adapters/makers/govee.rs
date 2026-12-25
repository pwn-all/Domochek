//! Govee lamps, LAN API: https://app-h5.govee.com/user-manual/wlan-guide
//! There is no bridge: every lamp is a link of its own. It always answers to one port of the hub, never to a command.
use super::*;
use crate::adapters::mqtt::entities::{color, color_command, rgb};

const PORT: u16 = 4003;

pub struct Govee {
    everybody: SocketAddr,
    /// The port the lamps answer to.
    answers: u16,
}
impl Default for Govee {
    fn default() -> Self {
        Self { everybody: ([239, 255, 255, 250], 4001).into(), answers: 4002 }
    }
}

fn message(cmd: &str, data: Value) -> Vec<u8> {
    json!({"msg": {"cmd": cmd, "data": data}}).to_string().into_bytes()
}

impl Govee {
    /// Asks until `heard` makes something of an answer, for two seconds at most.
    async fn ask<T>(&self, to: SocketAddr, cmd: &str, data: Value, mut heard: impl FnMut(IpAddr, &Value) -> Option<T>) -> Result<T> {
        static ASKING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let _one = ASKING.lock().await;
        let socket = UdpSocket::bind(("0.0.0.0", self.answers)).await;
        let socket = socket.ok().context("Another program on this computer already listens to the Govee lamps (UDP port 4002). Stop it first.")?;
        let question = message(cmd, data);
        let answer = shout(&socket, to, &question, |ip, said| {
            let v: Value = serde_json::from_slice(said).ok()?;
            if v["msg"]["cmd"] == cmd { heard(ip, &v["msg"]["data"]) } else { None }
        });
        timeout(Duration::from_secs(2), answer).await.context(SILENT)?
    }
}

fn lamp(link: &Link, said: &Value) -> Thing {
    let (sku, n) = (link.get("sku"), Capability::number);
    let mut t = Thing::new(link.get("device"), format!("Govee {sku}"), "light");
    t.model = Some(t.name.clone());
    t.says(Capability::bool("on").writable(), json!(said["onOff"].as_i64().map(|v| v == 1)));
    t.says(n("brightness", "%").writable().range(1., 100.), said["brightness"].clone());
    // shortcut: a lamp does not say that it has no colours or only one white, ask the maker's cloud if people mind
    let kelvin = said["colorTemInKelvin"].as_f64().filter(|k| *k > 0.);
    let warmth = n("color_temp", "K").writable().range(2000., 9000.);
    t.can(warmth.clone());
    t.says(warmth, json!(kelvin));
    t.can(Capability { kind: "text".into(), ..n("color", "").writable() });
    t.state.insert("color".into(), json!(if kelvin.is_none() { color("rgb", &said["color"]) } else { None }));
    t
}

fn requests(on: bool, cap: &str, value: &Value) -> Result<Vec<Vec<u8>>> {
    let number = value.as_f64().unwrap_or_default().round() as i64;
    let turn = |on: bool| message("turn", json!({"value": on as u8}));
    let light = |color: Value, kelvin: i64| message("colorwc", json!({"color": color, "colorTemInKelvin": kelvin}));
    Ok(match cap {
        "on" => vec![turn(value == true)],
        "brightness" if on => vec![message("brightness", json!({"value": number}))],
        "brightness" => vec![turn(true), message("brightness", json!({"value": number}))],
        "color_temp" => vec![light(json!({"r": 0, "g": 0, "b": 0}), number)],
        "color" => vec![light(color_command("rgb", rgb(value).context("Use a color such as #ff8000.")?), 0)],
        _ => bail!(GONE),
    })
}

#[async_trait]
impl Maker for Govee {
    fn about(&self) -> About {
        About { id: "govee", name: "Govee", cloud: false, kind: "light", needs: vec![host()], mdns: None }
    }
    async fn connect(&self, _: &Client, link: &Link) -> Result<Step> {
        let lamp = link.socket(PORT).await?.ip();
        let heard = self.ask(self.everybody, "scan", json!({"account_topic": "reserve"}), |ip, said| {
            (ip == lamp && said["device"].is_string()).then(|| ["device", "sku"].into_iter().map(|k| (k.into(), said[k].clone())).collect())
        });
        Ok(Step::Done(heard.await.map_err(|e| match e.to_string().as_str() {
            SILENT => anyhow::anyhow!("The lamp does not answer. Switch on LAN Control for it in the Govee Home app."),
            _ => e,
        })?))
    }
    // shortcut: two lamps that swap their addresses are taken for each other, search for the number if a router does that
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        let to = link.socket(PORT).await?;
        Ok(vec![self.ask(to, "devStatus", json!({}), |ip, said| (ip == to.ip()).then(|| lamp(link, said))).await?])
    }
    async fn command(&self, _: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let (socket, to) = (UdpSocket::bind("0.0.0.0:0").await?, link.socket(PORT).await?);
        for message in requests(d.state.get("on") == Some(&json!(true)), cap, value)? {
            socket.send_to(&message, to).await.ok().context(SILENT)?;
        }
        Ok(())
    }
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        let mut tell = once(found);
        loop {
            // In short turns, so that the lamps that are connected can be asked in between.
            let heard = self.ask(self.everybody, "scan", json!({"account_topic": "reserve"}), |ip, said| {
                tell(ip.to_string(), format!("Govee {} {}", said["sku"].as_str().unwrap_or_default(), said["device"].as_str()?));
                None::<()>
            });
            let _ = heard.await;
            sleep(Duration::from_millis(100)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::lifx::tests::{added, connected},
        *,
    };

    #[test]
    fn commands_as_documented() {
        let of = |cap, v| String::from_utf8(requests(true, cap, &v).unwrap().remove(0)).unwrap();
        assert_eq!(of("on", json!(false)), r#"{"msg":{"cmd":"turn","data":{"value":0}}}"#);
        assert_eq!(of("brightness", json!(20.0)), r#"{"msg":{"cmd":"brightness","data":{"value":20}}}"#);
        assert_eq!(of("color", json!("#000c08")), r#"{"msg":{"cmd":"colorwc","data":{"color":{"b":8,"g":12,"r":0},"colorTemInKelvin":0}}}"#);
        assert_eq!(requests(false, "brightness", &json!(20)).unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_lamp_is_found_and_read() {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let host = server.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut buffer, mut kelvin) = ([0; 512], 0);
            loop {
                let (n, from) = server.recv_from(&mut buffer).await.unwrap();
                let v: Value = serde_json::from_slice(&buffer[..n]).unwrap();
                let data = match v["msg"]["cmd"].as_str().unwrap() {
                    "scan" => json!({"ip": "192.168.1.23", "device": "1F:80:C5:32:32:36:72:4E", "sku": "H6072", "bleVersionHard": "3.01.01"}),
                    "devStatus" => json!({"onOff": 1, "brightness": 100, "color": {"r": 255, "g": 0, "b": 0}, "colorTemInKelvin": kelvin}),
                    _ => {
                        kelvin = v["msg"]["data"]["colorTemInKelvin"].as_i64().unwrap();
                        continue;
                    }
                };
                server.send_to(&message(v["msg"]["cmd"].as_str().unwrap(), data), from).await.unwrap();
            }
        });
        let (maker, http) = (Govee { everybody: host, answers: 0 }, Client::new());
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let _ = timeout(Duration::from_millis(500), maker.find(tx)).await;
        assert_eq!(rx.recv().await, Some(("127.0.0.1".into(), "Govee H6072 1F:80:C5:32:32:36:72:4E".into())));

        let link = connected(&maker, host).await;
        let t = maker.list(&http, &link).await.unwrap().remove(0);
        assert_eq!((t.key.as_str(), &t.state["color"], &t.state["brightness"]), ("1F:80:C5:32:32:36:72:4E", &json!("#ff0000"), &json!(100)));
        maker.command(&http, &link, &added(&t), "color_temp", &json!(7200)).await.unwrap();
        let t = maker.list(&http, &link).await.unwrap().remove(0);
        assert_eq!((&t.state["color"], &t.state["color_temp"]), (&Value::Null, &json!(7200.0)));
    }
}
