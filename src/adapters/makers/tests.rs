use super::*;
use crate::db::Db;
use crate::hub::Event;
use axum::http::Method;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

/// A device as the hub keeps it once it was added.
pub fn added(t: &Thing) -> Device {
    let d = json!({"id": "1", "name": t.name, "kind": t.kind, "adapter": "", "capabilities": t.caps, "state": t.state});
    Device { config: Value::Object(t.config.clone()), key: t.key.clone(), ..serde_json::from_value(d).unwrap() }
}

/// Where a made-up cloud answers.
pub async fn served(app: axum::Router) -> String {
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", server.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(server, app).await });
    at
}

pub type Asked = Arc<Mutex<Vec<String>>>;
/// A made-up maker that answers `METHOD /path?query body` with what `say` makes of it, and what it was asked. A number is a
/// status, text goes out as it is, and `hex:ffd8` as these bytes.
pub async fn maker(say: impl Fn(&axum::http::HeaderMap, &str) -> Value + Clone + Send + Sync + 'static) -> (String, Asked) {
    let (app, asked) = answering(say);
    (served(app).await, asked)
}
/// The same as a box in the home with a certificate of its own, and only its `host:port`.
pub async fn boxed(say: impl Fn(&axum::http::HeaderMap, &str) -> Value + Clone + Send + Sync + 'static) -> (String, Asked) {
    let (app, asked) = answering(say);
    (secured(app).await, asked)
}
fn answering(say: impl Fn(&axum::http::HeaderMap, &str) -> Value + Clone + Send + Sync + 'static) -> (axum::Router, Asked) {
    let asked = Asked::default();
    let log = asked.clone();
    let app = axum::Router::new().fallback(move |method: Method, uri: axum::http::Uri, headers: axum::http::HeaderMap, body: String| {
        let one = format!("{method} {uri} {body}").trim_end().to_string();
        let answer = say(&headers, &one);
        log.lock().unwrap().push(one);
        std::future::ready(match answer {
            Value::Number(status) => (StatusCode::from_u16(status.as_u64().unwrap() as u16).unwrap(), vec![]),
            Value::String(text) => (StatusCode::OK, text.strip_prefix("hex:").map_or(text.clone().into(), |h| hex::decode(h).unwrap())),
            other => (StatusCode::OK, other.to_string().into()),
        })
    });
    (app, asked)
}
async fn secured(app: axum::Router) -> String {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let own = rcgen::generate_simple_self_signed(vec!["box".into()]).unwrap();
    let tls = axum_server::tls_rustls::RustlsConfig::from_pem(own.cert.pem().into(), own.signing_key.serialize_pem().into()).await.unwrap();
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let host = server.local_addr().unwrap().to_string();
    tokio::spawn(axum_server::from_tcp_rustls(server, tls).unwrap().serve(app.into_make_service()));
    host
}
/// What was asked since the last time.
pub fn since(asked: &Asked) -> Vec<String> {
    std::mem::take(&mut *asked.lock().unwrap())
}
pub fn state(t: &Thing) -> Value {
    Value::Object(t.state.clone())
}

/// A maker with one lamp; a token lives until it is renewed once.
#[derive(Default)]
struct Lamps {
    renewed: Arc<AtomicUsize>,
    on: Arc<Mutex<bool>>,
}

#[async_trait]
impl Maker for Lamps {
    fn about(&self) -> About {
        About { id: "lamps", name: "Lamps", cloud: true, kind: "light", needs: vec![ask("host", "Address"), secret("key", "Key")], mdns: None }
    }
    async fn connect(&self, _: &Client, link: &Link) -> Result<Step> {
        ensure!(link.get("key") == "sesame", SIGN_IN);
        Ok(Step::Agree { url: "https://maker.example/agree".into(), code: None, keys: Map::new() })
    }
    async fn finish(&self, _: &Client, link: &Link, code: &str) -> Result<Option<Map<String, Value>>> {
        // The rest of the page's address comes along, but does not replace an answer.
        Ok((code == "c0de" && link.get("region") == "eu" && link.get("host") == "10.0.0.5")
            .then(|| Map::from_iter([("access".into(), json!("old")), ("until".into(), json!(0))])))
    }
    async fn renew(&self, _: &Client, _: &Link) -> Result<Map<String, Value>> {
        self.renewed.fetch_add(1, SeqCst);
        tokens(&json!({"access_token": "new", "expires_in": 3600}))
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        let mut t = Thing::new("lamp-1", "Lamp", "light");
        t.says(Capability::bool("on").writable(), *self.on.lock().unwrap());
        t.says(Capability::number("power", "W"), Value::Null);
        if link.get("access") == "new" {
            t.says(Capability::number("energy", "kWh"), 1.5);
        }
        Ok(vec![t])
    }
    async fn command(&self, _: &Client, link: &Link, _: &Device, _: &str, value: &Value) -> Result<()> {
        ensure!(link.get("access") == "new", SIGN_IN);
        *self.on.lock().unwrap() = value == true;
        Ok(())
    }
}

/// An air conditioner that keeps a temperature for each mode, as many do.
struct Ac(Arc<Mutex<Vec<String>>>);

#[async_trait]
impl Maker for Ac {
    fn about(&self) -> About {
        About { id: "ac", name: "AC", cloud: false, kind: "ac", needs: vec![host()], mdns: None }
    }
    async fn list(&self, _: &Client, _: &Link) -> Result<Vec<Thing>> {
        let mode = self.0.lock().unwrap()[0].clone();
        let mut t = Thing::new("ac-1", "AC", "ac");
        t.says(Capability::list("mode", "enum", &["cool", "heat"]).writable(), &*mode);
        t.says(Capability::number("target_temperature", "°C").writable(), 20.);
        t.config.insert("which".into(), json!(mode));
        Ok(vec![t])
    }
    async fn command(&self, _: &Client, _: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let mut said = self.0.lock().unwrap();
        match value.as_str() {
            Some(mode) => said[0] = mode.into(),
            None => said.push(format!("{cap} {}", d.config["which"].as_str().unwrap())),
        }
        Ok(())
    }
}

#[tokio::test]
async fn a_temperature_goes_to_the_mode_that_was_just_chosen() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let said = Arc::new(Mutex::new(vec!["cool".to_string()]));
    let made = Made::new(&hub, Box::new(Ac(said.clone()))).unwrap();
    hub.add_adapter(made.clone());
    made.connect(&hub, None, given(&[("host", "10.0.0.5")])).await.unwrap();
    let mut events = hub.events.subscribe();
    hub.discover("session-1".into(), "network", None).unwrap();
    let key = loop {
        if let Event::Candidate { candidate, .. } = events.recv().await.unwrap() {
            break candidate.key;
        }
    };
    let d = hub.add_device("session-1", &key, None, None, Map::new()).await.unwrap();
    hub.command(&d.id, "mode", json!("heat")).await.unwrap();
    hub.command(&d.id, "target_temperature", json!(22)).await.unwrap();
    assert_eq!(*said.lock().unwrap(), ["heat", "target_temperature heat"]);
}

fn given(list: &[(&str, &str)]) -> Map<String, Value> {
    list.iter().map(|(k, v)| (k.to_string(), json!(v))).collect()
}

#[tokio::test(start_paused = true)]
async fn an_account_is_connected_its_lamp_added_and_switched() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let lamps = Lamps::default();
    let (renewed, on) = (lamps.renewed.clone(), lamps.on.clone());
    let made = Made::new(&hub, Box::new(lamps)).unwrap();
    hub.add_adapter(made.clone());

    let answers = given(&[("host", "10.0.0.5"), ("key", "wrong")]);
    assert_eq!(made.connect(&hub, None, answers).await.unwrap_err().to_string(), SIGN_IN);
    let asked = made.connect(&hub, None, given(&[("host", "10.0.0.5"), ("key", "sesame")])).await.unwrap();
    let id = asked["id"].as_str().unwrap();
    assert_eq!(asked["url"], "https://maker.example/agree");
    assert_eq!(made.finish(&hub, id, "").await.unwrap()["waiting"], true);
    for foreign in ["https://domochek.local/agreed?region=eu&code=c0de", "https://domochek.local/agreed?region=eu&code=c0de&state=other"] {
        assert!(made.finish(&hub, id, foreign).await.is_err(), "a code that nobody here has asked for");
    }
    assert_eq!(made.finish(&hub, id, &format!("https://domochek.local/agreed?region=eu&host=evil&code=c0de&state={id}")).await.unwrap()["found"], 1);

    // What the browser sees holds no secret, and a changed address does not get the stored one.
    let shown = made.describe()["links"][0].clone();
    assert_eq!((&shown["answers"]["key"], &shown["answers"]["host"]), (&json!(MASK), &json!("10.0.0.5")));
    let moved = made.connect(&hub, Some(id.into()), given(&[("host", "203.0.113.9"), ("key", MASK)])).await;
    assert_eq!(moved.unwrap_err().to_string(), "enter “Key” again");

    let mut events = hub.events.subscribe();
    hub.discover("session-1".into(), "internet", None).unwrap();
    while !matches!(events.recv().await.unwrap(), crate::hub::Event::DiscoveryDone { .. }) {}
    let d = hub.add_device("session-1", "lamp-1", None, None, Map::new()).await.unwrap();
    assert_eq!(d.capabilities.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["on", "energy"], "what has no value is not there");
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(hub.device(&d.id).unwrap().state["on"], false);
    hub.command(&d.id, "on", json!(true)).await.unwrap();
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(*on.lock().unwrap() && hub.device(&d.id).unwrap().state["on"] == true);
    assert_eq!(renewed.load(SeqCst), 1, "the token is renewed once, not at every request");

    // It is all there after a restart.
    let again = Made::new(&hub, Box::new(Lamps::default())).unwrap();
    assert_eq!(again.describe()["links"][0]["name"], "10.0.0.5");
    made.disconnect(&hub, id).unwrap();
    assert!(!hub.device(&d.id).unwrap().online && hub.command(&d.id, "on", json!(false)).await.is_err());
}

#[test]
fn a_token_is_renewed_before_it_runs_out() {
    let keys = tokens(&json!({"access_token": "a", "refresh_token": "r", "expires_in": "86400"})).unwrap();
    let left = keys["until"].as_i64().unwrap() - now_ms();
    assert!((86_200_000..86_400_000).contains(&left), "{left}");
    assert_eq!(tokens(&json!({"error": "invalid_grant"})).unwrap_err().to_string(), SIGN_IN);
}

#[test]
fn messages_of_a_stream_are_put_together() {
    let mut buffer = String::from(": hi\n\nevent: STATUS\nid: abc\ndata: {\"a\":\ndata: 1}\n\nevent: KEEP-ALIVE\nda");
    let list = said(&mut buffer);
    assert_eq!(list.len(), 2);
    assert_eq!(list[1], Said { event: "STATUS".into(), id: "abc".into(), data: "{\"a\":\n1}".into() });
    assert_eq!(buffer, "event: KEEP-ALIVE\nda");
}

/// A TV that answers once and then goes to sleep; found again at another address.
struct Tv(AtomicUsize, &'static str);

#[async_trait]
impl Maker for Tv {
    fn about(&self) -> About {
        About { id: "tv", name: "TV", cloud: false, kind: "tv", needs: vec![host()], mdns: None }
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        let asked = self.0.fetch_add(1, SeqCst);
        let key = match link.get("host") == "10.0.0.6" {
            false if asked < 3 => "tv-1",
            // For a while this one has its address.
            false if asked < 6 && self.1 == "tv-3" => self.1,
            false => bail!(SILENT),
            true => self.1,
        };
        let mut t = Thing::new(key, "TV", "tv");
        t.says(Capability::bool("on"), true);
        Ok(vec![t])
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        Ok(())
    }
    fn silence(&self) -> Option<Map<String, Value>> {
        Some(Map::from_iter([("on".into(), json!(false))]))
    }
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        if self.0.load(SeqCst) > 30 {
            found.send(("10.0.0.6".into(), "TV (3fa2)".into())).await?;
        }
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn a_silent_tv_is_off_and_is_followed_when_it_comes_back_elsewhere() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let made = Made::new(&hub, Box::new(Tv(AtomicUsize::new(0), "tv-1"))).unwrap();
    hub.add_adapter(made.clone());
    made.connect(&hub, None, given(&[("host", "10.0.0.4"), ("name", "TV (3fa2)")])).await.unwrap();
    pins::met("10.0.0.4");
    let mut events = hub.events.subscribe();
    hub.discover("session-1".into(), "network", None).unwrap();
    while !matches!(events.recv().await.unwrap(), crate::hub::Event::DiscoveryDone { .. }) {}
    let d = hub.add_device("session-1", "tv-1", None, None, Map::new()).await.unwrap();
    tokio::time::sleep(Duration::from_secs(60)).await;
    let now = hub.device(&d.id).unwrap();
    assert!(now.online && now.state["on"] == false && made.describe()["links"][0]["error"].is_null());
    tokio::time::sleep(Duration::from_secs(400)).await;
    assert_eq!((&hub.device(&d.id).unwrap().state["on"], &made.describe()["links"][0]["answers"]["host"]), (&json!(true), &json!("10.0.0.6")));
    assert!(!pins::knows("10.0.0.4"), "whoever gets its old address is somebody else");
}

#[tokio::test(start_paused = true)]
async fn a_tv_whose_address_has_changed_is_not_called_switched_off() {
    for (other, off) in [("tv-2", true), ("tv-3", false)] {
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let made = Made::new(&hub, Box::new(Tv(AtomicUsize::new(0), other))).unwrap();
        hub.add_adapter(made.clone());
        made.connect(&hub, None, given(&[("host", "10.0.0.5"), ("name", "TV (3fa2)")])).await.unwrap();
        let id = super::link_tests::add(&hub, "tv", "tv-1").await.id;
        tokio::time::sleep(Duration::from_secs(200)).await;
        assert_eq!(hub.device(&id).unwrap().online, off, "{other}: whoever had its address is another one");
        // Its name turns up at another address, but not the device.
        let elsewhere = || made.describe()["links"][0]["error"].as_str().is_some_and(|e| e.contains("10.0.0.6"));
        while !elsewhere() {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        assert!(!hub.device(&id).unwrap().online, "{other}");
    }
}

#[test]
fn answers_to_a_search() {
    let answer = "HTTP/1.1 200 OK\r\nCache-Control: max-age=3600\r\nST: roku:ecp\r\nLocation: http://192.168.1.134:8060/\r\nUSN: uuid:roku:ecp:P0A070000007\r\n\r\n";
    let one = heard(answer, "roku:ecp", "192.168.1.134".parse().unwrap()).unwrap();
    assert_eq!((one.location.as_str(), one.usn.as_str()), ("http://192.168.1.134:8060/", "uuid:roku:ecp:P0A070000007"));
    assert_eq!(heard(answer, "roku:ecp", "192.168.1.13".parse().unwrap()), None, "it points at somebody else");
    assert_eq!(heard(answer, "ssdp:all", "192.168.1.134".parse().unwrap()), None);
}

#[test]
fn volume_in_the_steps_of_the_device() {
    let range = json!([10, 60]);
    assert_eq!((percent(&json!(35), &range), steps(&json!(50), &range)), (json!(50.0), 35));
    assert_eq!(
        (percent(&Value::Null, &range), percent(&json!(30), &Value::Null), steps(&json!(130), &json!([5, 5]))),
        (Value::Null, json!(30.0), 100)
    );
}

#[tokio::test]
async fn a_device_with_its_own_certificate_is_reached() {
    let app = axum::Router::new().route("/", axum::routing::get(|up: axum::extract::WebSocketUpgrade| async { up.on_upgrade(|_| async {}) }));
    home_socket(&format!("wss://{}/", secured(app).await)).await.unwrap();
}

/// Test cases 2 and 6 of RFC 4231: a short key and one that is longer than a block.
#[test]
fn hmac_as_published() {
    let is = |key: &[u8], data: &str, hash: &str| assert_eq!(hex::encode(hmac_sha256(key, data.as_bytes())), hash);
    is(b"Jefe", "what do ya want for nothing?", "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
    let long = "Test Using Larger Than Block-Size Key - Hash Key First";
    is(&[0xaa; 131], long, "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54");
}

#[test]
fn a_cloud_names_only_its_own_servers() {
    let of = |url: &str| theirs(url, "https://api.tibber.com", &["tibber.com"]).is_ok();
    assert!(of("wss://websocket-api.tibber.com/v1-beta") && of("https://tibber.com/x"));
    for other in [
        "ws://websocket-api.tibber.com/",
        "wss://nottibber.com/",
        "wss://tibber.com.example/",
        "https://192.168.1.20/",
        "wss://tibber.com@example.com/",
        "",
    ] {
        assert!(!of(other), "{other}");
    }
    assert!(theirs("wss://somewhere.example/", "https://x", &[]).is_ok() && theirs("ws://192.168.1.20/relay/0", "https://x", &[]).is_err());
}

/// A garage door that goes silent, while somebody uses its name at another address.
struct Garage;
#[async_trait]
impl Maker for Garage {
    fn about(&self) -> About {
        About { id: "garage", name: "Garage", cloud: false, kind: "gate", needs: vec![host()], mdns: None }
    }
    async fn list(&self, _: &Client, _: &Link) -> Result<Vec<Thing>> {
        Ok(vec![Thing::new("door", "Door", "gate")])
    }
    async fn read(&self, _: &Client, link: &Link, _: &[Device]) -> Result<Vec<Thing>> {
        ensure!(link.get("host") != "10.0.0.5", SILENT);
        let mut t = Thing::new("door", "Door", "gate");
        t.says(Capability::list("status", "enum", &["open", "closed"]), "closed");
        Ok(vec![t])
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        Ok(())
    }
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        Ok(found.send(("10.0.0.66".into(), "10.0.0.5".into())).await?)
    }
}

#[tokio::test(start_paused = true)]
async fn a_garage_door_does_not_move_to_whoever_uses_its_name() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let made = Made::new(&hub, Box::new(Garage)).unwrap();
    hub.add_adapter(made.clone());
    made.connect(&hub, None, given(&[("host", "10.0.0.5")])).await.unwrap();
    let mut events = hub.events.subscribe();
    hub.discover("session-1".into(), "network", None).unwrap();
    while !matches!(events.recv().await.unwrap(), crate::hub::Event::DiscoveryDone { .. }) {}
    let d = hub.add_device("session-1", "door", None, None, Map::new()).await.unwrap();
    tokio::time::sleep(Duration::from_secs(60)).await;
    let link = &made.describe()["links"][0];
    assert_eq!((&link["answers"]["host"], hub.device(&d.id).unwrap().online), (&json!("10.0.0.5"), false));
    assert!(link["error"].as_str().unwrap().contains("10.0.0.66"), "the owner is told: {link}");
}

/// A maker that waters for as long as it is told each time, and remembers nothing.
#[derive(Default)]
struct Hose(Arc<Mutex<Vec<u64>>>);

#[async_trait]
impl Maker for Hose {
    fn about(&self) -> About {
        About { id: "hose", name: "Hose", cloud: true, kind: "sprinkler", needs: vec![], mdns: None }
    }
    async fn list(&self, _: &Client, _: &Link) -> Result<Vec<Thing>> {
        Ok(vec![sprinkler("zone-1", "Lawn", Some(true), Some(61.), 180.)])
    }
    async fn command(&self, _: &Client, _: &Link, d: &Device, _: &str, _: &Value) -> Result<()> {
        self.0.lock().unwrap().push(lasting(d));
        Ok(())
    }
    fn keeps(&self) -> Option<&'static str> {
        Some("duration")
    }
}

#[tokio::test(start_paused = true)]
async fn the_hub_keeps_what_the_maker_forgets() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let hose = Hose::default();
    let watered = hose.0.clone();
    let made = Made::new(&hub, Box::new(hose)).unwrap();
    hub.add_adapter(made.clone());
    made.connect(&hub, None, Map::new()).await.unwrap();
    let mut events = hub.events.subscribe();
    hub.discover("session-1".into(), "internet", None).unwrap();
    while !matches!(events.recv().await.unwrap(), crate::hub::Event::DiscoveryDone { .. }) {}
    let id = hub.add_device("session-1", "zone-1", None, None, Map::new()).await.unwrap().id;
    let state = || Value::Object(hub.device(&id).unwrap().state);
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(state(), json!({"on": true, "remaining": 2., "duration": 10.}));
    hub.command(&id, "duration", json!(25)).await.unwrap();
    tokio::time::sleep(Duration::from_secs(200)).await;
    assert_eq!(state()["duration"], 25.);
    hub.command(&id, "on", json!(true)).await.unwrap();
    assert_eq!(*watered.lock().unwrap(), [1500]);
}

#[test]
fn every_maker_introduces_itself_and_is_asked_as_often_as_it_allows() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let (list, mut ids) = (all(&hub).unwrap(), HashSet::new());
    for made in &list {
        let about = made.maker.about();
        let id = about.id;
        assert!(
            ids.insert(id) && !id.is_empty() && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()),
            "{id}: a name of its own that fits into an address"
        );
        assert!(!about.name.is_empty() && !about.kind.is_empty(), "{id}");
        let needs: HashSet<_> = about.needs.iter().map(|n| &n.id).collect();
        assert!(needs.len() == about.needs.len() && about.needs.iter().all(|n| !n.label.is_empty()), "{id}: every question once and in words");
        // What announces itself at home is asked for its address, a cloud never is.
        assert!(about.mdns.is_none_or(|s| s.starts_with('_') && s.ends_with(".local.") && !about.cloud), "{id}");
        let pause = |devices| made.maker.every(devices).as_secs();
        assert!(pause(1) >= 5 && pause(1) <= pause(40) && pause(40) <= 21_600, "{id}: neither without a break nor forgotten");
    }
    // `{maker, devices, questions a round, questions a day that the maker allows}`
    for (id, devices, asks, allowed) in [
        ("atomberg", 1, 1, 100),
        ("daikin", 1, 1, 200),
        ("tado", 1, 1, 100),
        ("switchbot", 9, 1, 10_000),
        ("foxcloud", 1, 2, 1440),
        ("electrolux", 50, 50, 5000),
        ("viessmann", 1, 1, 1450),
        ("netatmo", 9, 1, 12_000),
        ("watercryst", 1, 1, 19_200),
        ("tuya", 90, 1, 866),
        ("smartthings", 9, 1, 3300),
        ("liebherr", 1, 1, 1440),
    ] {
        let made = list.iter().find(|m| m.id == id).unwrap();
        assert!(86_400 / made.maker.every(devices).as_secs() * asks <= allowed, "{id} would lock the owner out");
    }
}

/// Every name in the world is this address, so nothing here leaves the machine.
struct Here(SocketAddr);
impl reqwest::dns::Resolve for Here {
    fn resolve(&self, _: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let at = self.0;
        Box::pin(async move { Ok(Box::new(std::iter::once(at)) as reqwest::dns::Addrs) })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nonsense_neither_stops_a_maker_nor_becomes_a_device() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let odd = [
        json!("[]"),
        json!("[[7]]"),
        json!("{}"),
        json!("null"),
        json!("\"no\""),
        json!("7"),
        json!("true"),
        json!("<html>"),
        json!(""),
        json!(204),
        json!({"data": 7, "result": [7], "results": 7, "devices": {"a": 7}, "items": [null], "status": [], "error": 0, "success": true, "code": 0, "payload": "x"}),
        json!({"data": [[]], "result": {"a": null}, "devices": [7, {}], "items": {}, "status": 0, "error": null, "code": "200", "payload": [{}]}),
    ];
    let mut tries = vec![];
    for (i, answer) in odd.into_iter().enumerate() {
        let said = answer.to_string();
        let (plain, secure) = (answer.clone(), answer);
        let ((plain, _), (secure, _)) = (maker(move |_, _| plain.clone()).await, boxed(move |_, _| secure.clone()).await);
        let everywhere = Client::builder().dns_resolver(Here(secure.parse().unwrap())).timeout(Duration::from_secs(5)).no_proxy();
        let everywhere = everywhere.redirect(reqwest::redirect::Policy::none()).tls_backend_preconfigured(believing().unwrap()).build().unwrap();
        // Anova opens a socket of its own, past this client, and a charger with OCPP calls the hub instead of being called.
        for made in all(&hub).unwrap().into_iter().filter(|m| !["anova", "ocpp"].contains(&m.id)) {
            let about = made.maker.about();
            for host in if about.cloud { vec!["7"] } else { vec![plain.trim_start_matches("http://"), &secure] } {
                let answers = about.needs.iter().map(|n| (n.id.to_string(), n.value.clone().map_or(json!("7"), |v| json!(v))));
                let mut link = Link { id: format!("{i}{host}"), answers: answers.collect(), ..Default::default() };
                link.answers.insert("host".into(), json!(host));
                for key in ["access", "refresh", "id", "account", "session", "model", "token", "home", "user"] {
                    link.keys.insert(key.into(), json!("7"));
                }
                let (made, http, said) = (made.clone(), if about.cloud { everywhere.clone() } else { made.http.clone() }, said.clone());
                let one = tokio::spawn(async move {
                    let d = added(&Thing::new("7", "", "other"));
                    let (m, on, one) = (&made.maker, json!(true), std::slice::from_ref(&d));
                    let all = async {
                        let (_, _, _, list, read) = tokio::join!(
                            m.connect(&http, &link),
                            m.renew(&http, &link),
                            m.command(&http, &link, &d, "on", &on),
                            m.list(&http, &link),
                            m.read(&http, &link, one)
                        );
                        [list.unwrap_or_default(), read.unwrap_or_default()].concat()
                    };
                    // Some speak over other ports, and nobody answers there.
                    timeout(Duration::from_secs(10), all).await.unwrap_or_default()
                });
                tries.push((format!("{} {said}", about.id), one));
            }
        }
    }
    let mut wrong = vec![];
    for (which, one) in tries {
        match one.await {
            Err(e) => wrong.push(format!("{which}: {e}")),
            Ok(all) => wrong.extend(all.iter().filter(|t| !t.silent()).map(|t| format!("{which}: {:?}", t.state))),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[tokio::test]
async fn makers_that_search_for_the_same_do_not_end_each_other() {
    let look = || async {
        let (tx, _rx) = tokio::sync::mpsc::channel(8);
        browse("_http._tcp.local.", tx).await
    };
    tokio::select! {
        r = look() => panic!("{r:?}"),
        r = look() => panic!("{r:?}"),
        _ = sleep(Duration::from_millis(300)) => {}
    }
}
