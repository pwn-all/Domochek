//! Ecowitt weather stations and gateways, the local interface on TCP 45000: "TCP API Interface Communication Protocol V1.7.0",
//! https://oss.ecowitt.net/uploads/20260112/TCP%20API%20Interface%20Communication%20Protocol%20V1.7.0.pdf
//! From that file come the lengths of all items, the request for the address of the device (0x26) and its answer to a search.
use super::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpStream, UdpSocket},
};

pub struct Ecowitt;

const SEARCH: u8 = 0x12;
const MAC: u8 = 0x26;
const LIVE: u8 = 0x27;

fn request(command: u8) -> [u8; 5] {
    [0xff, 0xff, command, 3, command.wrapping_add(3)]
}

/// The data of an answer, once it is complete. The length counts from the command to the checksum.
fn answer(command: u8, all: &[u8]) -> Option<&[u8]> {
    let wide = matches!(command, SEARCH | LIVE);
    let head = if wide { 5 } else { 4 };
    let size = if wide { u16::from_be_bytes([*all.get(3)?, *all.get(4)?]) as usize } else { *all.get(3)? as usize };
    let frame = all.get(..size + 2).filter(|f| f.len() > head && f.starts_with(&[0xff, 0xff, command]))?;
    let (sum, body) = frame.split_last()?;
    (body[2..].iter().fold(0u8, |a, b| a.wrapping_add(*b)) == *sum).then_some(&body[head..])
}

async fn ask(link: &Link, command: u8) -> Result<Vec<u8>> {
    let host = link.at(45000)?;
    let talk = async {
        let mut socket = TcpStream::connect(host).await.ok()?;
        socket.write_all(&request(command)).await.ok()?;
        let mut all = vec![];
        while all.len() < 4096 && socket.read_buf(&mut all).await.ok()? > 0 {
            if let Some(data) = answer(command, &all) {
                return Some(data.to_vec());
            }
        }
        None
    };
    timeout(Duration::from_secs(5), talk).await.ok().flatten().context(SILENT)
}

/// How many bytes follow the code of an item.
fn length(item: u8, rest: &[u8]) -> Option<usize> {
    Some(match item {
        0x06 | 0x07 | 0x17 | 0x22..=0x29 | 0x58..=0x5b | 0x60 | 0x72..=0x7b => 1,
        0x2b..=0x4a => {
            if item % 2 == 1 {
                2
            } else {
                1
            }
        }
        0x01..=0x11 | 0x16 | 0x19..=0x21 | 0x2a | 0x4d..=0x53 | 0x80..=0x82 => 2,
        0x63..=0x6a | 0x88 => 3,
        0x12..=0x15 | 0x61 | 0x62 | 0x6c | 0x83..=0x86 => 4,
        0x18 => 6,
        0x4c | 0x70 => 16,
        0x87 => 20,
        0x6b => 24,
        0x71 => 1 + *rest.first()? as usize,
        _ => return None,
    })
}

/// The station, the room it stands in, and every sensor with a channel of its own.
fn things(mac: &str, data: &[u8]) -> Vec<Thing> {
    let mut said = HashMap::new();
    let mut rest = data;
    while let Some((&item, tail)) = rest.split_first() {
        // An item of a later firmware: where the next one starts is anybody's guess.
        let Some((value, tail)) = length(item, tail).and_then(|n| tail.split_at_checked(n)) else { break };
        said.insert(item, value);
        rest = tail;
    }
    let raw = |item: u8, at: usize| Some(i16::from_be_bytes([*said.get(&item)?.get(at)?, *said.get(&item)?.get(at + 1)?]));
    let tenth = |item, at| raw(item, at).map(|v| v as f64 / 10.);
    let warmth = |item, at| tenth(item, at).filter(|v| (-60. ..=80.).contains(v));
    let positive = |item, at| raw(item, at).map(|v| v as u16).filter(|v| *v < 0xffff).map(|v| v as f64 / 10.);
    let percent = |item: u8, at: usize| said.get(&item).and_then(|v| v.get(at)).copied().filter(|v| *v <= 100);
    let long = |item: u8| said.get(&item).and_then(|v| <[u8; 4]>::try_from(*v).ok()).map(u32::from_be_bytes).filter(|v| *v < u32::MAX);
    let n = Capability::number;

    let mut out = vec![];
    let mut add = |key: String, name: String, kind: &str, list: Vec<(Capability, Value)>| {
        let mut t = Thing::new(format!("{mac}{key}"), name, kind);
        // The station tells everything at once: what it does not hear any more is not known any more.
        list.into_iter().for_each(|(cap, value)| t.knows(cap, value));
        if !t.silent() {
            out.push(t);
        }
    };
    add(
        "".into(),
        "Weather station".into(),
        "weather",
        vec![
            (n("temperature", "°C"), json!(warmth(0x02, 0))),
            (n("humidity", "%"), json!(percent(0x07, 0))),
            (n("pressure", "hPa"), json!(positive(0x09, 0))),
            (n("wind_speed", "m/s"), json!(positive(0x0b, 0))),
            (n("wind_gust", "m/s"), json!(positive(0x0c, 0))),
            (n("wind_direction", "°"), json!(raw(0x0a, 0).filter(|v| (0..=360).contains(v)))),
            // Of the gauge with a bucket, or of the one without moving parts.
            (n("rain", "mm"), json!(positive(0x10, 0).or(long(0x83).map(|v| v as f64 / 10.)))),
            (n("rain_rate", "mm/h"), json!(positive(0x0e, 0).or(positive(0x80, 0)))),
            (n("uv_index", ""), json!(percent(0x17, 0))),
        ],
    );
    add(
        ":in".into(),
        "Weather station, indoors".into(),
        "climate_sensor",
        vec![(n("temperature", "°C"), json!(warmth(0x01, 0))), (n("humidity", "%"), json!(percent(0x06, 0)))],
    );
    for i in 0..8u8 {
        let c = i + 1;
        add(
            format!(":ch{c}"),
            format!("Sensor {c}"),
            "climate_sensor",
            vec![(n("temperature", "°C"), json!(warmth(0x1a + i, 0))), (n("humidity", "%"), json!(percent(0x22 + i, 0)))],
        );
        add(format!(":probe{c}"), format!("Probe {c}"), "climate_sensor", vec![(n("temperature", "°C"), json!(warmth(0x63 + i, 0)))]);
    }
    for i in 0..16u8 {
        let moisture = n("soil_moisture", "%");
        add(format!(":soil{}", i + 1), format!("Soil sensor {}", i + 1), "planter", vec![(moisture, json!(percent(0x2c + 2 * i, 0)))]);
    }
    for (i, item) in [(1, 0x2a), (2, 0x51), (3, 0x52), (4, 0x53)] {
        add(format!(":pm{i}"), format!("Air quality sensor {i}"), "climate_sensor", vec![(n("pm25", "µg/m³"), json!(positive(item, 0)))]);
        // 2: the sensor is not heard.
        let leak = said.get(&(0x57 + i)).filter(|v| v[0] < 2).map(|v| v[0] == 1);
        add(format!(":leak{i}"), format!("Leak sensor {i}"), "leak", vec![(Capability::bool("leak"), json!(leak))]);
    }
    let co2 = if said.contains_key(&0x6b) { 0x6b } else { 0x70 };
    add(
        ":co2".into(),
        "Air quality monitor".into(),
        "climate_sensor",
        vec![
            (n("temperature", "°C"), json!(warmth(co2, 0))),
            (n("humidity", "%"), json!(percent(co2, 2))),
            (Capability { name: Some("PM10".into()), ..n("pm10", "µg/m³") }, json!(positive(co2, 3))),
            (n("pm25", "µg/m³"), json!(positive(co2, 7))),
            (n("co2", "ppm"), json!(raw(co2, 11).map(|v| v as u16).filter(|v| *v < 0xffff))),
        ],
    );
    out
}

#[async_trait]
impl Maker for Ecowitt {
    fn about(&self) -> About {
        About { id: "ecowitt", name: "Ecowitt", cloud: false, kind: "weather", needs: vec![host()], mdns: None }
    }
    async fn connect(&self, _: &Client, link: &Link) -> Result<Step> {
        let mac = ask(link, MAC).await?;
        ensure!(mac.len() == 6, "The answer makes no sense. Is this the right address?");
        Ok(Step::Done(Map::from_iter([("mac".into(), json!(hex::encode(mac)))])))
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        Ok(things(link.get("mac"), &ask(link, LIVE).await?))
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!(GONE)
    }
    fn tells(&self) -> Option<&'static str> {
        Some("mac")
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(30)
    }
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        let socket = UdpSocket::bind("0.0.0.0:0").await?;
        socket.set_broadcast(true)?;
        let mut data = [0; 1024];
        for _ in 0..2 {
            socket.send_to(&request(SEARCH), "255.255.255.255:46000").await?;
            let hear = async {
                while let Ok((n, from)) = socket.recv_from(&mut data).await {
                    // Its address in six bytes, then where it is; the rest is the name of its own Wi-Fi.
                    if let Some(mac) = answer(SEARCH, &data[..n]).and_then(|d| d.get(..6)) {
                        let _ = found.send((from.ip().to_string(), format!("Ecowitt {}", hex::encode(&mac[4..])))).await;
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

    fn frame(command: u8, data: &[u8]) -> Vec<u8> {
        let mut out = vec![0xff, 0xff, command];
        match command {
            SEARCH | LIVE => out.extend((data.len() as u16 + 4).to_be_bytes()),
            _ => out.push(data.len() as u8 + 3),
        }
        out.extend(data);
        out.push(out[2..].iter().fold(0u8, |a, b| a.wrapping_add(*b)));
        out
    }

    fn live() -> Vec<u8> {
        // Indoors 21.4 °C 45 %, outdoors −3.2 °C 88 %, pressure, wind, no UV sensor value, soil, a probe, then something new.
        hex::decode("0100d6062d02ffe0075809276d0a010e0b00230c0051100024150001e24017012bffff2c1f1b00c8231e58016300460aee1234").unwrap()
    }

    #[test]
    fn items_become_sensors() {
        assert_eq!(request(LIVE), [0xff, 0xff, 0x27, 0x03, 0x2a]);
        let list = things("aa", &live());
        let of = |key: &str| Value::Object(list.iter().find(|t| t.key == key).unwrap().state.clone());
        let outdoors = json!({"temperature": -3.2, "humidity": 88, "pressure": 1009.3, "wind_direction": 270, "wind_speed": 3.5,
            "wind_gust": 8.1, "rain": 3.6, "rain_rate": null, "uv_index": 1});
        assert_eq!(of("aa"), outdoors);
        assert_eq!(of("aa:in"), json!({"temperature": 21.4, "humidity": 45}));
        assert_eq!((of("aa:ch2"), of("aa:soil1")), (json!({"temperature": 20.0, "humidity": 30}), json!({"soil_moisture": 31})));
        assert_eq!((of("aa:leak1"), of("aa:probe1")), (json!({"leak": true}), json!({"temperature": 7.0})));
        assert_eq!(list.len(), 6);
        assert!(things("aa", &[0x02, 0x00]).is_empty());
        let dry = things("aa", &[0x02, 0xff, 0xe0, 0x0e, 0xff, 0xff]);
        assert_eq!((&dry[0].state["temperature"], &dry[0].state["rain_rate"]), (&json!(-3.2), &Value::Null), "a lost gauge measures no rain");
    }

    #[test]
    fn a_broken_answer_is_not_believed() {
        let mut all = frame(LIVE, &live());
        assert_eq!(answer(LIVE, &all), Some(live().as_slice()));
        assert_eq!(answer(LIVE, &all[..20]), None);
        all[9] ^= 1;
        assert_eq!(answer(LIVE, &all), None);
        assert_eq!(answer(MAC, &[0xff, 0xff, MAC, 0]), None);
    }

    #[tokio::test]
    async fn a_station_is_read() {
        let station = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut link = Link { answers: Map::from_iter([("host".into(), json!(station.local_addr().unwrap().to_string()))]), ..Default::default() };
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = station.accept().await {
                let mut asked = [0; 5];
                socket.read_exact(&mut asked).await.unwrap();
                let all = if asked[2] == MAC { frame(MAC, &[1, 2, 3, 4, 5, 6]) } else { frame(LIVE, &live()) };
                // In two pieces, as networks do.
                socket.write_all(&all[..4]).await.unwrap();
                sleep(Duration::from_millis(20)).await;
                socket.write_all(&all[4..]).await.unwrap();
            }
        });
        let http = Client::new();
        let Step::Done(keys) = Ecowitt.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys = keys;
        assert_eq!(Ecowitt.list(&http, &link).await.unwrap()[0].key, "010203040506");
    }

    #[test]
    fn items_nobody_shows_are_stepped_over() {
        // After each of them stands the humidity of the room.
        for (item, bytes) in [(0x18, 6), (0x4c, 16), (0x70, 16), (0x87, 20), (0x6b, 24), (0x14, 4), (0x68, 3), (0x2b, 2), (0x60, 1)] {
            let data = [&[item][..], &vec![0xff; bytes], &[0x06, 45]].concat();
            assert_eq!(things("aa", &data).iter().find(|t| t.key == "aa:in").map(|t| t.state["humidity"].clone()), Some(json!(45)), "{item:x}");
        }
        assert_eq!(things("aa", &[0x71, 3, 1, 2, 3, 0x06, 45])[0].state["humidity"], 45);
        // The monitor with a screen: 21.5 °C, 40 %, PM10 12.3, its mean, PM2.5 8.1, its mean, 700 ppm.
        let air = hex::decode("7000d728007b00640051003202bc02580101").unwrap();
        let t = things("aa", &air).remove(0);
        assert_eq!(Value::Object(t.state), json!({"temperature": 21.5, "humidity": 40, "pm10": 12.3, "pm25": 8.1, "co2": 700}));
    }

    #[tokio::test]
    async fn somebody_else_at_the_address_says_nothing() {
        use super::super::tests::{added, maker};
        let (at, _) = maker(|_, _| json!("hello")).await;
        let link = super::super::lifx::tests::link(at.trim_start_matches("http://"), &[]);
        assert_eq!(Ecowitt.list(&Client::new(), &link).await.unwrap_err().to_string(), SILENT);
        let d = added(&things("aa", &live())[0]);
        assert!(Ecowitt.command(&Client::new(), &link, &d, "temperature", &json!(1)).await.is_err());
    }
}
