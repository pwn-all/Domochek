use super::*;
use crate::db::Db;
use crate::hub::Event;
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
struct Tv(AtomicUsize);

#[async_trait]
impl Maker for Tv {
    fn about(&self) -> About {
        About { id: "tv", name: "TV", cloud: false, kind: "tv", needs: vec![host()], mdns: None }
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        ensure!(self.0.fetch_add(1, SeqCst) < 3 || link.get("host") == "10.0.0.6", SILENT);
        let mut t = Thing::new("tv-1", "TV", "tv");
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
    let made = Made::new(&hub, Box::new(Tv(AtomicUsize::new(0)))).unwrap();
    hub.add_adapter(made.clone());
    made.connect(&hub, None, given(&[("host", "10.0.0.5"), ("name", "TV (3fa2)")])).await.unwrap();
    let mut events = hub.events.subscribe();
    hub.discover("session-1".into(), "network", None).unwrap();
    while !matches!(events.recv().await.unwrap(), crate::hub::Event::DiscoveryDone { .. }) {}
    let d = hub.add_device("session-1", "tv-1", None, None, Map::new()).await.unwrap();
    tokio::time::sleep(Duration::from_secs(60)).await;
    let now = hub.device(&d.id).unwrap();
    assert!(now.online && now.state["on"] == false && made.describe()["links"][0]["error"].is_null());
    tokio::time::sleep(Duration::from_secs(400)).await;
    assert_eq!((&hub.device(&d.id).unwrap().state["on"], &made.describe()["links"][0]["answers"]["host"]), (&json!(true), &json!("10.0.0.6")));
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
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let own = rcgen::generate_simple_self_signed(vec!["tv".into()]).unwrap();
    let tls = axum_server::tls_rustls::RustlsConfig::from_pem(own.cert.pem().into(), own.signing_key.serialize_pem().into()).await.unwrap();
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let url = format!("wss://{}/", server.local_addr().unwrap());
    let app = axum::Router::new().route("/", axum::routing::get(|up: axum::extract::WebSocketUpgrade| async { up.on_upgrade(|_| async {}) }));
    tokio::spawn(axum_server::from_tcp_rustls(server, tls).unwrap().serve(app.into_make_service()));
    home_socket(&url).await.unwrap();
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
