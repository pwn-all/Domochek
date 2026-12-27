use super::{decode::BTHOME, sensors::*, *};
use crate::{db::Db, hub::Event};

fn frame(hex: &str) -> Frame {
    let heard = Advert { service: [(BTHOME, hex::decode(hex).unwrap())].into(), ..Default::default() };
    Frame { at: Instant::now(), mac: [0x54, 0x48, 0xe6, 0x8f, 0x80, 0xa5], heard }
}

const ENCRYPTED: &str = "41e445f3c9962b332211006c7c4519";
const VICTRON_KEY: &str = "aff4d0995b7d1e176c0c33ecb9e70dcd";
const VICTRON_BATTERY: Parts = &[(VICTRON, "100289a302b040af925d09a4d89aa0128bdef48c6298a9")];
const KEY: &str = "231d39c1d7cc1ab1aee224cd096db932";

#[test]
fn documented_bthome_vectors() {
    let r = frame("4002C40903BF13").read(None, None).unwrap();
    assert_eq!(r.values["temperature"], 25.);
    assert_eq!(r.values["humidity"], 50.55);
    let r = frame("40016104138A0105138A140B021B0012E20421012D0157EA5C02FBFFFF").read(None, None).unwrap();
    for (k, v) in [
        ("battery", 97.),
        ("pressure", 1008.83),
        ("illuminance", 13460.67),
        ("power", 69.14),
        ("co2", 1250.),
        ("temperature", -22.),
        ("power_2", -12.78),
    ] {
        assert_eq!(r.values[k], v);
    }
    assert_eq!(r.values["motion"], true);
    assert_eq!(r.values["contact"], true);
    let r = frame("404B138A144F87562A01").read(None, None).unwrap();
    assert_eq!((r.kind(), &r.values["gas"], &r.values["water"]), ("water_meter", &json!(1346.067), &json!(19.551879)));
    // Shelly BLU speaks BTHome: a door sensor, open, with its light and angle.
    let r = frame("4400a10164051027002d013f2c01").read(None, None).unwrap();
    assert_eq!((r.kind(), json!(r.values)), ("contact", json!({"battery": 100., "illuminance": 100., "contact": true})));
    let f = frame(ENCRYPTED);
    assert!(f.read(None, None).is_none());
    assert!(f.read(Some("00000000000000000000000000000000"), None).is_none());
    let r = f.read(Some(KEY), None).unwrap();
    assert_eq!(r.counter, Some(1122867));
    assert_eq!(r.values["temperature"], 25.06);
    for bad in ["", "20", "4002", "410000", "4002ff", "40530AFF", "400001", "4001ff45"] {
        assert!(frame(bad).candidate().is_none());
    }
}

#[test]
fn both_xiaomi_byte_orders() {
    for (hex, temp, hum) in [("A4C138111213FFCE32640BB801", -5., 50.), ("13121138C1A4C409BF13B80B640100", 25., 50.55)] {
        let r = decode::xiaomi(&hex::decode(hex).unwrap()).unwrap();
        assert_eq!(r.values["temperature"], temp);
        assert_eq!(r.values["humidity"], hum);
        assert_eq!(r.values["voltage"], 3.);
        assert_eq!(r.values["battery"], 100.);
    }
}

type Parts = &'static [(u16, &'static str)];
/// Format, kind, name, maker's data, service data, key, readings.
type Example = (u16, &'static str, &'static str, Parts, Parts, Option<&'static str>, Value);

fn heard(name: &str, maker: Parts, service: Parts) -> Frame {
    let parts = |p: Parts| p.iter().map(|(id, hex)| (*id, hex::decode(hex).unwrap())).collect();
    Frame { at: Instant::now(), mac: [1, 2, 3, 4, 5, 6], heard: Advert { name: name.into(), maker: parts(maker), service: parts(service) } }
}

fn official() -> Vec<Example> {
    let ruuvi = |hex: Parts, v| (RUUVI, "climate_sensor", "", hex, &[][..], None, v);
    let bot = |kind, maker: Parts, service: Parts, v| (SWITCHBOT, kind, "", maker, service, None, v);
    vec![
        ruuvi(
            &[(RUUVI, "0512FC5394C37C0004FFFC040CAC364200CDCBB8334C884F")],
            json!({"temperature": 24.3, "humidity": 53.49, "pressure": 1000.44, "voltage": 2.977}),
        ),
        // The largest humidity that the field can hold is not one that exists.
        ruuvi(&[(RUUVI, "057FFFFFFEFFFE7FFF7FFF7FFFFFDEFEFFFECBB8334C884F")], json!({"temperature": 163.835, "pressure": 1155.34, "voltage": 3.646})),
        ruuvi(
            &[(RUUVI, "058001000000008001800180010000000000CBB8334C884F")],
            json!({"temperature": -163.835, "humidity": 0., "pressure": 500., "voltage": 1.6}),
        ),
        ruuvi(
            &[(RUUVI, "06170C5668C79E007000C90501D900CD004C884F")],
            json!({"temperature": 29.5, "humidity": 55.3, "pressure": 1011.02, "pm25": 11.2, "co2": 201., "voc": 10., "nox": 2., "illuminance": 13026.67}),
        ),
        ruuvi(
            &[(RUUVI, "E1170C5668C79E0065007004BD11CA00C90A0213E0AC000000DECDEE010000000000CBB8334C884F")],
            json!({"temperature": 29.5, "humidity": 55.3, "pressure": 1011.02, "pm1": 10.1, "pm25": 11.2, "pm10": 455.4, "co2": 201., "voc": 20., "nox": 4., "illuminance": 13027.}),
        ),
        bot("climate_sensor", &[], &[(0x000d, "5400e4069835")], json!({"temperature": 24.6, "humidity": 53., "battery": 100.})),
        bot(
            "climate_sensor",
            &[(SWITCHBOT, "b0e9fe52dd84066408972c0005")],
            &[(0xfd3d, "340064")],
            json!({"temperature": 23.8, "humidity": 44., "battery": 100.}),
        ),
        // The same below zero.
        bot(
            "climate_sensor",
            &[(SWITCHBOT, "b0e9fe52dd84066408172c0005")],
            &[(0xfd3d, "770064")],
            json!({"temperature": -23.8, "humidity": 44., "battery": 100.}),
        ),
        bot(
            "climate_sensor",
            &[(SWITCHBOT, "b0e9fe543215b7e4079ba4003702d500")],
            &[(0xfd3d, "350064")],
            json!({"temperature": 27.7, "humidity": 36., "co2": 725., "battery": 100.}),
        ),
        bot(
            "climate_sensor",
            &[(SWITCHBOT, "aabbccddeeff00ff66541af182079a3200")],
            &[(0xfd3d, "7600")],
            json!({"temperature": 26.7, "humidity": 50.}),
        ),
        bot("contact", &[], &[(0xfd3d, "6440da020017005144")], json!({"contact": true, "motion": true, "battery": 90.})),
        bot("motion", &[], &[(0xfd3d, "7340e2003801")], json!({"motion": true, "battery": 98.})),
        bot("leak", &[(SWITCHBOT, "c43430374c7a4764f96761c4083c0500000000")], &[(0xfd3d, "2600")], json!({"leak": true, "battery": 100.})),
        // No recorded example of these: made from the published tables.
        bot("lock", &[(SWITCHBOT, "010203040506000400")], &[(0xfd3d, "6f00")], json!({"lock": true, "contact": true})),
        bot("lock", &[(SWITCHBOT, "0102030405060008105a")], &[(0xfd3d, "2400")], json!({"lock": false, "contact": true, "battery": 90.})),
        bot("plug", &[(SWITCHBOT, "0102030405060080000001f4")], &[(0xfd3d, "6700")], json!({"on": true, "power": 50.})),
    ]
}

fn with_a_key() -> Vec<Example> {
    let row = |kind, maker: Parts, key, v| (VICTRON, kind, "", maker, &[][..], Some(key), v);
    vec![
        row("battery", VICTRON_BATTERY, VICTRON_KEY, json!({"soc": 50., "voltage": 12.53, "current": 0., "power": 0.})),
        row(
            "solar",
            &[(VICTRON, "100242a0016207adceb37b605d7e0ee21b24df5c")],
            "adeccb947395801a4dd45a2eaa44bf17",
            json!({"power": 19., "energy": 0.03, "voltage": 13.88, "current": 1.4}),
        ),
        row("other", &[(VICTRON, "1000c0a304121d64ca8d442b90bbdf6a8cba")], "64ba49f1a8562e45197a8e1fe50d7658", json!({"input_voltage": 13.15})),
        row(
            "other",
            &[(VICTRON, "100030a308f926c1b5170a0d2280335bf12d5ed083")],
            "c129cf8f75c3fe5a1655b481e205fb7d",
            json!({"voltage": 13.49, "current": 0.4, "temperature": 21.}),
        ),
        row(
            "other",
            &[(VICTRON, "1080b0a3093523fadedea38b1af8bcbde91ca8b6dbb60e")],
            "fac570d66380b797a5b7543758be00e4",
            json!({"input_voltage": 13.07, "output_voltage": 13.07}),
        ),
        // Encrypted here from the published table: both discharge.
        row(
            "battery",
            &[(VICTRON, "100200a0020100afbefc10f54ae276b16450da10d12603")],
            VICTRON_KEY,
            json!({"soc": 80.5, "voltage": 12.8, "current": -12.5, "temperature": 25., "power": -160.}),
        ),
        row(
            "battery",
            &[(VICTRON, "100200a00c0100afc6fc870fc2f1073a514925b9f2")],
            VICTRON_KEY,
            json!({"soc": 64., "voltage": 50., "current": -10.5, "input_power": -250., "output_power": 1200., "temperature": 25., "power": -525.}),
        ),
    ]
}

fn published() -> Vec<Example> {
    let row = |format, kind, maker: Parts, service: Parts, v| (format, kind, "", maker, service, None, v);
    vec![
        row(EDDYSTONE, "climate_sensor", &[], &[(EDDYSTONE, "20000b1813000000146700002ac4")], json!({"voltage": 2.84, "temperature": 19.})),
        // The maker's temperatures and serial number: first T4 is the core and T5 is around, then T1 in instant read.
        row(
            COMBUSTION,
            "other",
            &[(COMBUSTION, "01785634128900DA00D70D073305D518741A0006000000")],
            &[],
            json!({"temperature": 160.55, "oven_temperature": 225.6}),
        ),
        row(COMBUSTION, "other", &[(COMBUSTION, "01785634128900DA00D70D073305D518741AB906000000")], &[], json!({"temperature": -13.15})),
        row(
            TELTONIKA,
            "climate_sensor",
            &[(TELTONIKA, "01B708B4120CCB0BFFC767")],
            &[],
            json!({"temperature": 22.28, "humidity": 18., "voltage": 3.03}),
        ),
        row(ELA, "climate_sensor", &[], &[(0x2a6e, "6c0a")], json!({"temperature": 26.68})),
        row(
            ELA,
            "climate_sensor",
            &[],
            &[(0x2a6e, "850a"), (0x2a6f, "2d"), (0x2a19, "5a")],
            json!({"temperature": 26.93, "humidity": 45., "battery": 90.}),
        ),
        row(ELA, "climate_sensor", &[(ELA, "212d126c0a")], &[], json!({"temperature": 26.68, "humidity": 45.})),
    ]
}

fn known_from_open_decoders() -> Vec<Example> {
    let aranet = |hex: Parts, v| (ARANET, "climate_sensor", "", hex, &[][..], None, v);
    let row = |format, kind, name, maker: Parts, v| (format, kind, name, maker, &[][..], None, v);
    let warm = |name, maker: Parts, v| row(GOVEE, "climate_sensor", name, maker, v);
    let bird = |name, maker: Parts, v| row(INKBIRD, "climate_sensor", name, maker, v);
    vec![
        aranet(
            &[(ARANET, "210503010005000143049f018b27350c023c00100055")],
            json!({"co2": 1091., "temperature": 20.75, "pressure": 1012.3, "humidity": 53., "battery": 12.}),
        ),
        aranet(&[(ARANET, "01210404010000000000990100000a02003b097800520064")], json!({"temperature": 20.45, "humidity": 52.2, "battery": 59.})),
        // Made from the table: 74 Bq/m³.
        aranet(
            &[(ARANET, "03210404010000004a0099018b270a02003b017800520064")],
            json!({"radon": 74., "temperature": 20.45, "pressure": 1012.3, "humidity": 52.2, "battery": 59.}),
        ),
        warm("GVH5075_2762", &[(GOVEE, "00034db26400")], json!({"temperature": 21.6, "humidity": 49.8, "battery": 100.})),
        warm("GVH5100_1234", &[(1, "010103465464")], json!({"temperature": 21.4, "humidity": 61.2, "battery": 100.})),
        warm("GVH5174_1234", &[(1, "010182f7fd64")], json!({"temperature": -19.4, "humidity": 55.7, "battery": 100.})),
        warm("Govee_H5074_1234", &[(GOVEE, "00e609bc126402")], json!({"temperature": 25.34, "humidity": 47.96, "battery": 100.})),
        warm("Govee_H5052_1234", &[(GOVEE, "00ba0af90f63020101")], json!({"temperature": 27.46, "humidity": 40.89, "battery": 99.})),
        warm("GVH5106_1234", &[(1, "01010ed13298")], json!({"temperature": 24.8, "humidity": 59.1, "pm25": 0.})),
        warm("GVH5140_1234", &[(1, "0101033dee023e00")], json!({"temperature": 21.2, "humidity": 46.2, "co2": 574.})),
        // The last two have no recorded example: made from the table.
        warm("Govee_H5179_1234", &[(0x8801, "00000000e609bc1264")], json!({"temperature": 25.34, "humidity": 47.96, "battery": 100.})),
        warm("GVH5178_1234", &[(1, "010001034654640000")], json!({"temperature_2": 21.4, "humidity_2": 61.2, "battery": 100.})),
        row(
            GOVEE_DOOR,
            "contact",
            "",
            &[(GOVEE_DOOR, "3dec0000de4377d55e55f991496e36bdc67f8b2c27067497")],
            json!({"contact": true, "battery": 100.}),
        ),
        bird("sps", &[(0x07fc, "c71200c83d5606")], json!({"temperature": 20.44, "humidity": 48.07, "battery": 86.})),
        bird("sps", &[(0xf9ab, "1b1e0048e33708")], json!({"temperature": -16.21, "humidity": 77.07, "battery": 55.})),
        bird("tps", &[(0x0848, "000000c66e0d06")], json!({"temperature": 21.2, "battery": 13.})),
        bird("ITH-21-B", &[(INKBIRD, "07110098d80013026401900400000000")], json!({"temperature": 21.6, "humidity": 53.1, "battery": 100.})),
        bird("Ink@IAM-T2", &[(0x3254, "006200a13e29bed4011a0227026791")], json!({"temperature": 28.2, "humidity": 55.1, "co2": 615.})),
        row(THERMOPRO, "climate_sensor", "TP357 (2142)", &[(0xf1c2, "001d022c")], json!({"temperature": 24.1, "humidity": 29., "battery": 100.})),
        row(THERMOPRO, "other", "TP960R (0000)", &[(0x3a00, "0030083800")], json!({"temperature": 28., "oven_temperature": 26.})),
        (
            MOPEKA,
            "other",
            "",
            &[(0x0059, "087043b6c3e0f509fae3")],
            &[(MOPEKA, "")],
            None,
            json!({"level": 341., "temperature": 27., "battery": 100.}),
        ),
    ]
}

fn check(examples: Vec<Example>) {
    for (format, kind, name, maker, service, key, values) in examples {
        let r = heard(name, maker, service).read(key, None).unwrap_or_else(|| panic!("{maker:?} {service:?}"));
        assert_eq!((r.format, r.kind(), json!(r.values)), (format, kind, values), "{maker:?} {service:?}");
    }
}

#[test]
fn official_formats() {
    check(official());
    check(published());
}

#[test]
fn formats_with_a_key() {
    check(with_a_key());
    // Without the key, with a key that begins otherwise, or with half a key there are no readings, but the device is known.
    let f = heard("", VICTRON_BATTERY, &[]);
    for key in [None, Some(KEY), Some("aff4")] {
        assert!(f.read(key, None).is_none());
    }
    let c = f.candidate().unwrap();
    assert_eq!((c.kind.as_str(), c.needs[0].id.as_str()), ("battery", "bindKey"));
}

#[test]
fn community_formats() {
    check(known_from_open_decoders());
}

#[test]
fn airthings_characteristics() {
    for (id, hex, values) in [
        (
            WAVES[0],
            "01380d800b002200bd094cc31d036c0000007d05",
            json!({"humidity": 28., "radon": 11., "radon_long": 34., "temperature": 24.93, "pressure": 999.92, "co2": 797., "voc": 108.}),
        ),
        (
            WAVES[0],
            "01380d800b0022000cfe4cc31d036c0000007d05",
            json!({"humidity": 28., "radon": 11., "radon_long": 34., "temperature": -5., "pressure": 999.92, "co2": 797., "voc": 108.}),
        ),
        (WAVES[1], "013860f009001100a709ffffffffffff0000ffff", json!({"humidity": 28., "radon": 9., "radon_long": 17., "temperature": 24.71})),
        (WAVES[2], "1800327431c168102e000000ff940700ffffffff", json!({"temperature": 24.31, "pressure": 989.14, "humidity": 42., "voc": 46.})),
    ] {
        let d = hex::decode(hex).unwrap();
        assert_eq!(json!(sensors::wave(id, &d).unwrap().values), values);
        assert!((0..d.len()).all(|n| sensors::wave(id, &d[..n]).is_none()));
    }
}

/// A message that was cut short says nothing. SwitchBot's records have a tail that nobody reads: losing that changes nothing.
#[test]
fn truncated_messages() {
    for (format, _, name, maker, service, key, values) in [official(), published(), with_a_key(), known_from_open_decoders()].concat() {
        let whole = heard(name, maker, service);
        let cuts = maker.iter().map(|p| (true, p)).chain(service.iter().map(|p| (false, p)));
        for (of_maker, (id, hex)) in cuts {
            for n in 0..hex.len() / 2 {
                let mut f = whole.clone();
                let part = if of_maker { &mut f.heard.maker } else { &mut f.heard.service };
                part.get_mut(id).unwrap().truncate(n);
                if let Some(r) = f.read(key, None) {
                    assert!(format == SWITCHBOT && json!(r.values) == values, "{hex} cut to {n}: {:?}", r.values);
                }
            }
        }
    }
}

#[test]
fn strangers_are_not_sensors() {
    // Every company id with what other products may send under it, nameless and with the names of phones and headphones.
    let ids = FORMATS.iter().map(|(id, _)| *id).chain([1, 0x004c, 0x0059, 0x8801, 0x3254]);
    for (id, name) in ids.flat_map(|id| ["", "iPhone", "WH-1000XM5", "Galaxy S25"].map(|name| (id, name))) {
        for len in 0..=48 {
            for odd in [vec![0; len], vec![0xff; len], vec![0x5a; len], (0..len as u8).collect()] {
                let heard = Advert { name: name.into(), maker: [(id, odd.clone())].into(), ..Default::default() };
                let c = Frame { at: Instant::now(), mac: [0; 6], heard }.candidate();
                // An Airthings monitor sends nothing but its serial number, under an id of its own.
                assert!(c.is_none() || (id == AIRTHINGS && len == 6), "{id:#x} {name} {}", hex::encode(odd));
            }
        }
    }
    // The right message under another name, or without the service that goes with it.
    for (format, _, _, maker, _, _, _) in known_from_open_decoders() {
        if ![ARANET, GOVEE_DOOR].contains(&format) {
            assert!(heard("Headphones", maker, &[]).candidate().is_none(), "{maker:?}");
        }
    }
    // Two temperatures in the place of the company id: which one is new cannot be told.
    assert!(heard("sps", &[(0x07fc, "c71200c83d5606"), (0x07fd, "c71200c83d5606")], &[]).candidate().is_none());
}

#[tokio::test]
async fn a_key_from_the_owner() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let adapter = Bluetooth::default();
    adapter.receive(&hub, heard("", VICTRON_BATTERY, &[]));
    let c = heard("", VICTRON_BATTERY, &[]).candidate().unwrap();
    let answer = |key: &str| Map::from_iter([("bindKey".into(), key.into())]);
    let wrong = adapter.pair(&hub, c.clone(), answer(KEY)).await.unwrap_err();
    assert!(wrong.to_string().contains("VictronConnect"));
    let paired = adapter.pair(&hub, c, answer(VICTRON_KEY)).await.unwrap();
    assert_eq!((paired.kind.as_str(), &paired.config), ("battery", &json!({"uuid": VICTRON, "bindKey": VICTRON_KEY})));
    assert_eq!(paired.capabilities.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["soc", "voltage", "current", "power"]);
}

#[tokio::test]
async fn shared_scanner_pair_dedupe_and_expiry() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let adapter = Arc::new(Bluetooth::default());
    adapter.radio.send_replace(Some(true));
    let mut events = hub.events.subscribe();
    // Avoid a real radio by registering a test adapter which forwards discovery and attach.
    struct Fake(Arc<Bluetooth>);
    #[async_trait]
    impl Adapter for Fake {
        fn id(&self) -> &str {
            "bluetooth"
        }
        fn transport(&self) -> &str {
            "bluetooth"
        }
        async fn discover(&self, h: &Arc<Hub>, k: Option<&str>, s: Sender<Candidate>) -> Result<()> {
            self.0.discover(h, k, s).await
        }
        async fn pair(&self, h: &Arc<Hub>, c: Candidate, a: Map<String, Value>) -> Result<Candidate> {
            self.0.pair(h, c, a).await
        }
        async fn attach(&self, h: &Arc<Hub>, d: &Device) -> Result<()> {
            self.0.attach(h, d).await
        }
        async fn detach(&self, h: &Arc<Hub>, d: &Device) {
            self.0.detach(h, d).await
        }
        async fn command(&self, h: &Arc<Hub>, d: &Device, k: &str, v: &Value) -> Result<()> {
            self.0.command(h, d, k, v).await
        }
    }
    hub.add_adapter(Arc::new(Fake(adapter.clone())));
    let session = crate::hub::new_id();
    hub.discover(session.clone(), "bluetooth", None).unwrap();
    adapter.receive(&hub, frame("40000102C40903BF13"));
    let Event::Candidate { candidate, .. } = timeout(Duration::from_secs(1), events.recv()).await.unwrap().unwrap() else { panic!() };
    let d = hub.add_device(&session, &candidate.key, None, None, Map::new()).await.unwrap();
    assert_eq!(d.state["temperature"], 25.);
    adapter.receive(&hub, frame("40000102CA09"));
    assert_eq!(hub.device(&d.id).unwrap().state["temperature"], 25.);
    adapter.receive(&hub, frame("40000202CA09"));
    assert_eq!(hub.device(&d.id).unwrap().state["temperature"], 25.06);
    // One that speaks only when a window moves has nothing to say while it stands open.
    adapter.receive(&hub, frame("44000302CA09"));
    adapter.expire(&hub, now_ms() + 3600000);
    assert!(hub.device(&d.id).unwrap().online);
    adapter.quiet.lock().unwrap().clear();
    adapter.expire(&hub, now_ms() + 3600000);
    assert!(!hub.device(&d.id).unwrap().online);
    // It never came back, so another one of its kind takes its place.
    let other = |hex: &str| Frame { mac: [1, 2, 3, 4, 5, 6], ..frame(hex) };
    adapter.receive(&hub, other("40000102C40903BF13"));
    let key = loop {
        if let Event::Candidate { candidate, .. } = timeout(Duration::from_secs(1), events.recv()).await.unwrap().unwrap() {
            break candidate.key;
        }
    };
    // The old one spoke only when it had something to say, the new one falls silent only when it is gone.
    adapter.quiet.lock().unwrap().insert(d.id.clone());
    let new = hub.replace_device(&d.id, &session, &key, Map::new()).await.unwrap();
    assert_eq!((&new.id, &new.name, new.online, &new.state["temperature"]), (&d.id, &d.name, true, &json!(25.)));
    adapter.receive(&hub, frame("40000302C409"));
    adapter.receive(&hub, other("40000202CA09"));
    assert_eq!(hub.device(&d.id).unwrap().state["temperature"], 25.06, "only the new one is heard");
    adapter.expire(&hub, now_ms() + 3600000);
    assert!(!hub.device(&d.id).unwrap().online);
    hub.remove_device(&d.id).await.unwrap();
    let encrypted = frame(ENCRYPTED);
    let c = encrypted.candidate().unwrap();
    adapter.receive(&hub, encrypted);
    assert!(adapter.pair(&hub, c.clone(), Map::new()).await.is_err());
    let paired = adapter.pair(&hub, c, Map::from_iter([("bindKey".into(), KEY.into())])).await.unwrap();
    assert_eq!(paired.kind, "climate_sensor");
    assert!(!json!(paired).to_string().contains(KEY));
}

#[tokio::test]
async fn unavailable_radio() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let b = Arc::new(Bluetooth::default());
    if !std::path::Path::new("/sys/class/bluetooth").exists() {
        tokio::spawn(b.clone().run(hub.clone()));
    } else {
        b.radio.send_replace(Some(false));
    }
    assert_eq!(b.discover(&hub, None, tokio::sync::mpsc::channel(1).0).await.unwrap_err().to_string(), RADIO);
}

#[test]
fn what_the_android_app_hears() {
    // Flags, a BTHome sensor, its name, and the zeros Android adds.
    let line = "54:48:E6:8F:80:A5 0201060A16D2FC4002C40903BF13050944495930000000";
    let f = android::frame(line).unwrap();
    assert_eq!((f.heard.name.as_str(), f.candidate().unwrap().key.as_str()), ("DIY0", "54:48:E6:8F:80:A5"));
    assert_eq!(json!(f.read(None, None).unwrap().values), json!({"temperature": 25., "humidity": 50.55}));
    // Mopeka: a service that is only named, and the maker's data.
    let f = android::frame("01:02:03:04:05:06 0303E5FE0DFF590003600A00000000000000").unwrap();
    assert!(f.heard.service.contains_key(&MOPEKA) && f.heard.maker[&0x59].len() == 10);
    // Anybody may send anything.
    for n in 0..line.len() {
        let _ = android::frame(&line[..n]).map(|f| f.candidate());
    }
    for odd in ["", " ", "on", "54:48:E6:8F:80 0201", "54:48:E6:8F:80:A5 ff", "54:48:E6:8F:80:A5 01ff", "54:48:E6:8F:80:A5 02ff01", "é 00"] {
        assert!(android::frame(odd).is_none_or(|f| f.candidate().is_none()));
    }
}

/// With its screen off Android hears only what the app asked for, so the app has to know every sensor the hub does.
#[test]
fn the_android_app_looks_for_the_same_sensors() {
    let app = include_str!("../../../packaging/android/src/com/pwn_all/domochek/Radio.java");
    let list = |name: &str| app.split_once(&format!("{name} = {{")).unwrap().1.split_once('}').unwrap().0;
    let ids = |name| -> HashSet<u16> { list(name).split(',').map(|n| u16::from_str_radix(n.trim().trim_start_matches("0x"), 16).unwrap()).collect() };
    let (makers, services, names) = (ids("MAKERS"), ids("SERVICES"), list("NAMES"));
    for (format, _, name, maker, service, _, _) in [official(), published(), with_a_key(), known_from_open_decoders()].concat() {
        // Eddystone is kept from apps that may not know where they are; ThermoPro has no mark that stays the same.
        if [EDDYSTONE, THERMOPRO].contains(&format) {
            continue;
        }
        let known = maker.iter().any(|(id, _)| makers.contains(id)) || service.iter().any(|(id, _)| services.contains(id));
        assert!(known || (!name.is_empty() && names.contains(&format!("\"{name}\""))), "{format:#x} {name}");
    }
    assert!(services.contains(&BTHOME) && !makers.contains(&AIRTHINGS));
}

/// Values from the examples at https://bthome.io/format/.
#[test]
fn every_bthome_reading_has_its_name_and_unit() {
    for (hex, cap, unit, value) in [
        ("0A138A14", "energy", "kWh", 1346.067),
        ("0C020C", "voltage", "V", 3.074),
        ("0D120C", "pm25", "µg/m³", 3090.),
        ("0E021C", "pm10", "µg/m³", 7170.),
        ("12E204", "co2", "ppm", 1250.),
        ("133301", "voc", "µg/m³", 307.),
        ("14020C", "soil_moisture", "%", 30.74),
        ("2E23", "humidity", "%", 35.),
        ("2F23", "soil_moisture", "%", 35.),
        ("434E34", "current", "A", 13.39),
        ("444E34", "wind_speed", "m/s", 133.9),
        ("451101", "temperature", "°C", 27.3),
        ("4632", "uv_index", "", 5.),
        ("49DC87", "flow", "m³/h", 34.78),
        ("4A020C", "voltage", "V", 307.4),
        ("58EA", "temperature", "°C", -7.7),
        ("5D02EA", "current", "A", -5.63),
        ("5E9F8C", "wind_direction", "°", 359.99),
        ("5F8300", "rain", "mm", 13.1),
    ] {
        let r = frame(&format!("40{hex}")).read(None, None).unwrap();
        let (got, had) = (r.values[cap].as_f64().unwrap(), r.caps[0].unit.as_deref().unwrap_or_default());
        assert!((got - value).abs() < 1e-9 && had == unit, "{hex}: {got} {had}");
    }
    for (hex, cap, kind) in [
        ("0F01", "on", "switch"),
        ("1A01", "contact", "contact"),
        ("1C01", "gas_leak", "gas_leak"),
        // Here 0 is locked.
        ("1F00", "lock", "lock"),
        ("2001", "leak", "leak"),
        ("2301", "occupancy", "motion"),
        ("2901", "smoke", "smoke"),
    ] {
        let r = frame(&format!("40{hex}")).read(None, None).unwrap();
        assert_eq!((r.kind(), &r.values[cap]), (kind, &json!(true)), "{hex}");
    }
    // A text in between is passed over, and three probes in one case stay three.
    let r = frame("405303414243450A00451400451E00").read(None, None).unwrap();
    assert_eq!(json!(r.values), json!({"temperature": 1., "temperature_2": 2., "temperature_3": 3.}));
}

#[tokio::test]
async fn a_recorded_message_changes_nothing_when_it_is_sent_again() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let adapter = Bluetooth::default();
    let d = json!({"id": "s", "name": "Cellar", "key": "54:48:E6:8F:80:A5", "kind": "climate_sensor", "adapter": "bluetooth", "state": {},
        "capabilities": [crate::model::Capability::number("temperature", "°C")], "config": {"uuid": BTHOME, "bindKey": KEY}});
    let d: Device = serde_json::from_value(d).unwrap();
    hub.insert_for_test(d.clone());
    let temperature = || hub.device("s").unwrap().state["temperature"].clone();
    adapter.receive(&hub, frame(ENCRYPTED));
    assert_eq!(temperature(), 25.06);
    hub.report("s", Map::from_iter([("temperature".into(), json!(1))]));
    adapter.receive(&hub, frame(ENCRYPTED));
    assert_eq!(temperature(), 1., "somebody has recorded it");
    // Taken out and added again, for example with a new battery, it counts from the beginning.
    adapter.detach(&hub, &d).await;
    adapter.receive(&hub, frame(ENCRYPTED));
    assert_eq!(temperature(), 25.06);
    let refused = adapter.command(&hub, &d, "temperature", &json!(20)).await.unwrap_err();
    assert_eq!(refused.to_string(), "Bluetooth sensors only report readings.");
    // Whoever makes up sensors fills neither the memory nor the list: the newest is always there.
    for n in 0..300u16 {
        let [a, b] = n.to_be_bytes();
        adapter.receive(&hub, Frame { mac: [2, 0, 0, 0, a, b], ..frame("4002C409") });
    }
    let recent = adapter.recent.lock().unwrap();
    assert!(recent.len() == 256 && recent.contains_key("02:00:00:00:01:2B"));
}
