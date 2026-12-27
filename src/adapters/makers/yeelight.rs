//! Yeelight lamps, WiFi Light Inter-Operation Specification: https://www.yeelight.com/download/Yeelight_Inter-Operation_Spec.pdf
//! There is no bridge: every lamp is a link of its own. Its number is only told in answer to a search.
use super::*;
use crate::adapters::mqtt::entities::{color, num, rgb};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
};

const PORT: u16 = 55443;
const SEARCH: &str = "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1982\r\nMAN: \"ssdp:discover\"\r\nST: wifi_bulb\r\n\r\n";
const PROPS: [&str; 7] = ["power", "bright", "ct", "rgb", "hue", "sat", "color_mode"];

pub struct Yeelight {
    everybody: SocketAddr,
}
impl Default for Yeelight {
    fn default() -> Self {
        Self { everybody: ([239, 255, 255, 250], 1982).into() }
    }
}

/// What a lamp says of itself when it is searched for.
fn hello(said: &[u8]) -> Option<Map<String, Value>> {
    let text = std::str::from_utf8(said).ok()?;
    let get = |k: &str| text.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix(':')).map(str::trim).filter(|v| !v.is_empty());
    get("id").filter(|id| id.len() <= 64)?;
    Some(["id", "model", "support", "name"].into_iter().map(|k| (k.into(), json!(get(k)))).collect())
}

fn caps(support: &str) -> Vec<Capability> {
    let n = Capability::number;
    let all = [
        ("set_power", Capability::bool("on")),
        ("set_bright", n("brightness", "%").range(1., 100.)),
        ("set_ct_abx", n("color_temp", "K").range(1700., 6500.)),
        ("set_rgb", Capability { kind: "text".into(), ..n("color", "") }),
    ];
    all.into_iter().filter(|(method, _)| support.split(' ').any(|s| s == *method)).map(|(_, c)| c.writable()).collect()
}

/// Properties, asked for or pushed; all values are text, and what the lamp does not have is empty.
fn state(said: &Value) -> Map<String, Value> {
    let n = |k: &str| num(&said[k]);
    let mut out = Map::new();
    let mut put = |k: &str, v: Value| drop(out.insert(k.into(), v));
    if let Some(power) = said["power"].as_str().filter(|p| !p.is_empty()) {
        put("on", json!(power == "on"));
    }
    if let Some(v) = n("bright") {
        put("brightness", json!(v));
    }
    // 1 RGB, 2 white, 3 hue and saturation. A push may leave it out, but then it only has what has changed.
    let mode = |m: f64| n("color_mode").is_none_or(|now| now == m);
    if let Some(v) = n("ct").filter(|_| mode(2.)) {
        put("color_temp", json!(v));
        put("color", Value::Null);
    }
    if let (Some(hue), Some(sat)) = (n("hue").filter(|_| mode(3.)), n("sat")) {
        put("color", json!(color("hs", &json!([hue, sat]))));
        put("color_temp", Value::Null);
    }
    if let Some(v) = n("rgb").filter(|_| mode(1.)) {
        put("color", json!(format!("#{:06x}", v as u32 & 0xffffff)));
        put("color_temp", Value::Null);
    }
    out
}

/// The lamp takes these only while it is on.
fn requests(on: bool, cap: &str, value: &Value) -> Result<Vec<(&'static str, Value)>> {
    let number = value.as_f64().unwrap_or_default().round() as i64;
    let power = |on: bool| ("set_power", json!([if on { "on" } else { "off" }, "smooth", 300]));
    let one = match cap {
        "on" => return Ok(vec![power(value == true)]),
        "brightness" => ("set_bright", json!([number, "smooth", 300])),
        "color_temp" => ("set_ct_abx", json!([number, "smooth", 300])),
        "color" => {
            let [r, g, b] = rgb(value).context("Use a color such as #ff8000.")?;
            ("set_rgb", json!([u32::from_be_bytes([0, r, g, b]), "smooth", 300]))
        }
        _ => bail!(GONE),
    };
    Ok(if on { vec![one] } else { vec![power(true), one] })
}

async fn line(lamp: &mut BufReader<TcpStream>) -> Result<Value> {
    let mut text = String::new();
    ensure!(lamp.take(65536).read_line(&mut text).await? > 0, SILENT);
    Ok(serde_json::from_str(&text).unwrap_or_default())
}

/// Tells the lamp one thing after the other and returns its last answer.
async fn tell(link: &Link, asks: Vec<(&str, Value)>) -> Result<Value> {
    let talk = async {
        let mut lamp = BufReader::new(TcpStream::connect(link.at(PORT)?).await.ok().context(SILENT)?);
        let mut last = Value::Null;
        for (id, (method, params)) in asks.into_iter().enumerate() {
            lamp.write_all(format!("{}\r\n", json!({"id": id, "method": method, "params": params})).as_bytes()).await?;
            last = loop {
                // Changes come in between.
                let mut v = line(&mut lamp).await?;
                if v["id"] == id {
                    ensure!(v["error"].is_null(), "The lamp refused. Try again in a minute.");
                    break v["result"].take();
                }
            };
        }
        Ok(last)
    };
    timeout(Duration::from_secs(5), talk).await.context(SILENT)?
}

#[async_trait]
impl Maker for Yeelight {
    fn about(&self) -> About {
        About { id: "yeelight", name: "Yeelight", cloud: false, kind: "light", needs: vec![host()], mdns: None }
    }
    async fn connect(&self, _: &Client, link: &Link) -> Result<Step> {
        let (socket, lamp) = (UdpSocket::bind("0.0.0.0:0").await?, link.socket(PORT).await?.ip());
        let heard = shout(&socket, self.everybody, SEARCH.as_bytes(), |ip, said| hello(said).filter(|_| ip == lamp));
        let keys = timeout(Duration::from_secs(5), heard).await.ok();
        Ok(Step::Done(keys.context("The lamp does not answer. Switch on LAN Control for it in the Yeelight app.")??))
    }
    fn tells(&self) -> Option<&'static str> {
        Some("id")
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        let said = tell(link, vec![("get_prop", json!(PROPS))]).await?;
        let (model, name) = (format!("Yeelight {}", link.get("model")), link.get("name"));
        let mut t = Thing::new(link.get("id"), if name.is_empty() { &model } else { name }, "light");
        t.caps = caps(link.get("support"));
        t.state = state(&PROPS.iter().enumerate().map(|(i, k)| (k.to_string(), said[i].clone())).collect());
        t.model = Some(model);
        Ok(vec![t])
    }
    async fn command(&self, _: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        tell(link, requests(d.state.get("on") == Some(&json!(true)), cap, value)?).await.map(drop)
    }
    /// A lamp takes 144 requests a minute, and tells its changes by itself.
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(20)
    }
    async fn listen(&self, _: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let mut lamp = BufReader::new(TcpStream::connect(link.at(PORT)?).await?);
        loop {
            // A lamp without power does not hang up, so a quiet connection is made anew.
            let said = timeout(Duration::from_secs(600), line(&mut lamp)).await??;
            let state = state(&said["params"]);
            if said["method"] == "props" && !state.is_empty() {
                tx.send(Change::Says { key: link.get("id").into(), state }).await?;
            }
        }
    }
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        let (socket, mut tell) = (UdpSocket::bind("0.0.0.0:0").await?, once(found));
        shout(&socket, self.everybody, SEARCH.as_bytes(), |ip, said| {
            tell(ip.to_string(), format!("Yeelight {}", hello(said)?.get("id")?.as_str()?));
            None::<()>
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::lifx::tests::{added, connected},
        *,
    };

    const HELLO: &str = "HTTP/1.1 200 OK\r\nCache-Control: max-age=3600\r\nDate:\r\nExt:\r\nLocation: yeelight://192.168.1.239:55443\r\nServer: POSIX UPnP/1.0 YGLC/1\r\nid: 0x000000000015243f\r\nmodel: color\r\nfw_ver: 18\r\nsupport: get_prop set_default set_power toggle set_bright start_cf stop_cf set_scene cron_add cron_get cron_del set_ct_abx set_rgb\r\npower: on\r\nbright: 100\r\ncolor_mode: 2\r\nct: 4000\r\nrgb: 16711680\r\nhue: 100\r\nsat: 35\r\nname: my_bulb\r\n";

    #[test]
    fn a_lamp_shows_the_light_it_gives() {
        let of = |v| Value::Object(state(&v));
        let all = json!({"power": "on", "bright": "100", "ct": "4000", "rgb": "16711680", "hue": "100", "sat": "35", "color_mode": "2"});
        assert_eq!(of(all), json!({"on": true, "brightness": 100.0, "color_temp": 4000.0, "color": null}));
        assert_eq!(
            of(json!({"power": "on", "ct": "4000", "rgb": "255", "color_mode": "1"})),
            json!({"on": true, "color": "#0000ff", "color_temp": null})
        );
        assert_eq!(of(json!({"hue": "120", "sat": "100"})), json!({"color": "#00ff00", "color_temp": null}));
        assert_eq!(of(json!({"power": "", "bright": "", "nl_br": "0"})), json!({}));
        assert_eq!(caps("get_prop set_power set_bright").iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["on", "brightness"]);
    }

    #[tokio::test]
    async fn a_lamp_is_found_told_and_heard() {
        let (udp, tcp) = (UdpSocket::bind("127.0.0.1:0").await.unwrap(), tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap());
        let (everybody, host) = (udp.local_addr().unwrap(), tcp.local_addr().unwrap());
        tokio::spawn(async move {
            let mut buffer = [0; 512];
            loop {
                let (n, from) = udp.recv_from(&mut buffer).await.unwrap();
                assert_eq!(&buffer[..n], SEARCH.as_bytes());
                udp.send_to(HELLO.as_bytes(), from).await.unwrap();
            }
        });
        let asked = Arc::new(Mutex::new(vec![]));
        let heard = asked.clone();
        tokio::spawn(async move {
            loop {
                let (mut lamp, heard) = (BufReader::new(tcp.accept().await.unwrap().0), heard.clone());
                tokio::spawn(async move {
                    lamp.write_all(b"{\"method\":\"props\",\"params\":{\"power\":\"on\", \"bright\": \"10\"}}\r\n").await.unwrap();
                    while let Ok(v) = line(&mut lamp).await {
                        heard.lock().unwrap().push(format!("{} {}", v["method"].as_str().unwrap(), v["params"]));
                        let result = if v["method"] == "get_prop" { json!(["off", "100", "4000", "", "", "", "2"]) } else { json!(["ok"]) };
                        lamp.write_all(format!("{}\r\n", json!({"id": v["id"], "result": result})).as_bytes()).await.unwrap();
                    }
                });
            }
        });
        let (maker, http) = (Yeelight { everybody }, Client::new());
        let link = connected(&maker, host).await;
        let t = maker.list(&http, &link).await.unwrap().remove(0);
        assert_eq!((t.key.as_str(), t.name.as_str(), &t.state["on"]), ("0x000000000015243f", "my_bulb", &json!(false)));
        maker.command(&http, &link, &added(&t), "color", &json!("#0000ff")).await.unwrap();
        assert_eq!(asked.lock().unwrap()[1..], [r#"set_power ["on","smooth",300]"#, r#"set_rgb [255,"smooth",300]"#]);

        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let _ = timeout(Duration::from_millis(300), maker.listen(&http, &link, tx)).await;
        let Some(Change::Says { key, state }) = rx.recv().await else { panic!() };
        assert_eq!((key, Value::Object(state)), (t.key, json!({"on": true, "brightness": 10.0})));
    }

    #[tokio::test]
    async fn every_order_and_a_lamp_found_by_its_answer() {
        assert_eq!(requests(false, "on", &json!(false)).unwrap(), [("set_power", json!(["off", "smooth", 300]))]);
        assert_eq!(requests(true, "brightness", &json!(40)).unwrap(), [("set_bright", json!([40, "smooth", 300]))]);
        assert_eq!(requests(true, "color_temp", &json!(2700)).unwrap(), [("set_ct_abx", json!([2700, "smooth", 300]))]);
        assert!(requests(true, "dance", &json!(1)).is_err() && requests(true, "color", &json!("red")).is_err());
        let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let maker = Yeelight { everybody: udp.local_addr().unwrap() };
        tokio::spawn(async move {
            loop {
                let (_, from) = udp.recv_from(&mut [0; 512]).await.unwrap();
                udp.send_to(b"garbage", from).await.unwrap();
                udp.send_to(HELLO.as_bytes(), from).await.unwrap();
            }
        });
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        tokio::select! {
            _ = maker.find(tx) => panic!("it searches until it is dropped"),
            one = rx.recv() => assert_eq!(one.unwrap(), ("127.0.0.1".into(), "Yeelight 0x000000000015243f".into())),
        }
    }
}
