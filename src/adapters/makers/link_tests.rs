//! What all connectors share: links, tokens, questions and orders. The makers here are made up.
use super::{tests::served, *};
use crate::{db::Db, hub::Event};
use std::collections::BTreeMap;

pub fn given(list: &[(&str, &str)]) -> Map<String, Value> {
    list.iter().map(|(k, v)| (k.to_string(), json!(v))).collect()
}

/// Searches with one adapter and adds what it finds under this key.
pub async fn add(hub: &Arc<Hub>, adapter: &str, key: &str) -> Device {
    let mut events = hub.events.subscribe();
    let session = new_id();
    hub.discover(session.clone(), adapter, None).unwrap();
    while !matches!(events.recv().await.unwrap(), Event::DiscoveryDone { .. }) {}
    hub.add_device(&session, key, None, None, Map::new()).await.unwrap()
}
/// Waits for what the hub should soon know about a device.
pub async fn until(hub: &Hub, id: &str, what: impl Fn(&Device) -> bool) -> Device {
    for _ in 0..200 {
        let d = hub.device(id).unwrap();
        if what(&d) {
            return d;
        }
        sleep(Duration::from_millis(50)).await;
    }
    panic!("{:?}", hub.device(id));
}

/// An air conditioner that keeps a temperature and a fan speed for each mode, as many do.
#[derive(Default)]
struct Ac {
    /// Its mode, and then what it was told.
    said: Arc<Mutex<Vec<String>>>,
    /// In which mode it was believed to be when another one was chosen, and which one it is still going over to; for the other
    /// settings, how warm it was believed to be.
    from: Arc<Mutex<Vec<Value>>>,
    /// What the next answers still say, as a cloud does that is slow to learn.
    late: Arc<Mutex<Vec<String>>>,
    /// It keeps in mind by itself what it was told.
    knows: bool,
    /// Whoever holds it lets the answers wait.
    slow: Arc<tokio::sync::Mutex<()>>,
    news: tokio::sync::Mutex<Option<tokio::sync::mpsc::Receiver<Change>>>,
}
fn ac(mode: &str) -> Thing {
    let mut t = Thing::new("ac-1", "AC", "ac");
    t.says(Capability::list("mode", "enum", &["cool", "heat"]).writable(), mode);
    let most = if mode == "heat" { 30. } else { 26. };
    t.says(Capability::number("target_temperature", "°C").writable().range(16., most), 20.);
    t.says(Capability::number("speed", "%").writable(), 50.);
    t.config.insert("which".into(), json!(mode));
    t
}

#[async_trait]
impl Maker for Ac {
    fn about(&self) -> About {
        About { id: "ac", name: "AC", cloud: false, kind: "ac", needs: vec![host()], mdns: None }
    }
    async fn list(&self, _: &Client, _: &Link) -> Result<Vec<Thing>> {
        let late = self.late.lock().unwrap().pop();
        let mode = late.unwrap_or_else(|| self.said.lock().unwrap()[0].clone());
        drop(self.slow.lock().await);
        Ok(vec![ac(&mode)])
    }
    async fn command(&self, _: &Client, _: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let mut said = self.said.lock().unwrap();
        match value.as_str().filter(|_| cap == "mode") {
            Some(mode) => {
                self.from.lock().unwrap().push(json!([d.state["mode"], d.config["changing"]]));
                said[0] = mode.into();
            }
            None => {
                self.from.lock().unwrap().push(d.state["target_temperature"].clone());
                said.push(format!("{cap} {}", d.config["which"].as_str().unwrap()))
            }
        }
        Ok(())
    }
    fn remembers(&self) -> bool {
        self.knows
    }
    fn becomes(&self, _: &Device, mode: &Value) -> Option<Thing> {
        self.knows.then(|| ac(mode.as_str().unwrap()))
    }
    async fn listen(&self, _: &Client, _: &Link, tx: Sender<Change>) -> Result<()> {
        let Some(mut news) = self.news.lock().await.take() else { return std::future::pending().await };
        while let Some(change) = news.recv().await {
            tx.send(change).await?;
        }
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn a_mode_chosen_right_after_another_knows_of_it() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let ac = Ac { said: Arc::new(Mutex::new(vec!["cool".into()])), ..Default::default() };
    let (from, late) = (ac.from.clone(), ac.late.clone());
    let made = Made::new(&hub, Box::new(ac)).unwrap();
    hub.add_adapter(made.clone());
    made.connect(&hub, None, given(&[("host", "10.0.0.5")])).await.unwrap();
    let id = add(&hub, "ac", "ac-1").await.id;
    sleep(Duration::from_secs(1)).await;
    *late.lock().unwrap() = vec!["cool".into(); 100];
    for mode in ["heat", "cool"] {
        hub.command(&id, "mode", json!(mode)).await.unwrap();
        sleep(Duration::from_secs(1)).await;
    }
    assert_eq!(*from.lock().unwrap(), [json!(["cool", null]), json!(["heat", "heat"])]);
}

#[tokio::test(start_paused = true)]
async fn a_slow_maker_is_waited_for_and_a_silent_one_is_named() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let ac = Ac { said: Arc::new(Mutex::new(vec!["cool".into()])), ..Default::default() };
    let slow = ac.slow.clone();
    let made = Made::new(&hub, Box::new(ac)).unwrap();
    hub.add_adapter(made.clone());
    made.connect(&hub, None, given(&[("host", "10.0.0.5")])).await.unwrap();
    let waits = slow.clone().lock_owned().await;
    tokio::spawn(async move {
        sleep(Duration::from_secs(15)).await;
        drop(waits);
    });
    add(&hub, "ac", "ac-1").await;
    let _waits = slow.lock().await;
    let mut events = hub.events.subscribe();
    hub.discover("session-2".into(), "ac", None).unwrap();
    let errors = loop {
        if let Event::DiscoveryDone { errors, .. } = events.recv().await.unwrap() {
            break errors;
        }
    };
    assert_eq!(errors, [format!("AC: {SILENT}")]);
}

#[test]
fn whoever_goes_or_comes_back_is_asked_about() {
    let (here, gone) = (ac("cool"), Thing { online: false, ..ac("heat") });
    for (was, now) in [(&here, &gone), (&gone, &here)] {
        assert!(matches!(news(was, now)[..], [Change::Look]));
    }
    assert!(news(&gone, &Thing { online: false, ..ac("cool") }).is_empty(), "a reading would say that it is there");
}

#[tokio::test(start_paused = true)]
async fn a_temperature_waits_until_the_new_mode_is_known() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let ac = Ac { said: Arc::new(Mutex::new(vec!["cool".into()])), ..Default::default() };
    let (said, slow) = (ac.said.clone(), ac.slow.clone());
    let made = Made::new(&hub, Box::new(ac)).unwrap();
    hub.add_adapter(made.clone());
    made.connect(&hub, None, given(&[("host", "10.0.0.5")])).await.unwrap();
    let id = add(&hub, "ac", "ac-1").await.id;
    sleep(Duration::from_secs(1)).await;
    hub.command(&id, "mode", json!("heat")).await.unwrap();
    // The hub has begun to ask what has changed, and the answer takes its time.
    let waits = slow.lock().await;
    sleep(Duration::from_secs(1)).await;
    assert_eq!(hub.command(&id, "target_temperature", json!(22)).await.unwrap_err().to_string(), SILENT);
    assert_eq!(*said.lock().unwrap(), ["heat"], "nothing goes to the temperature for cooling");
    drop(waits);
    // More than it may be for cooling.
    hub.command(&id, "target_temperature", json!(28)).await.unwrap();
    assert_eq!(*said.lock().unwrap(), ["heat", "target_temperature heat"]);
}

#[tokio::test(start_paused = true)]
async fn whoever_keeps_the_new_mode_in_mind_has_its_limits_at_once() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let ac = Ac { said: Arc::new(Mutex::new(vec!["cool".into()])), knows: true, ..Default::default() };
    let slow = ac.slow.clone();
    let made = Made::new(&hub, Box::new(ac)).unwrap();
    hub.add_adapter(made.clone());
    made.connect(&hub, None, given(&[("host", "10.0.0.5")])).await.unwrap();
    let id = add(&hub, "ac", "ac-1").await.id;
    sleep(Duration::from_secs(1)).await;
    let (waits, started) = (slow.lock().await, Instant::now());
    hub.command(&id, "mode", json!("heat")).await.unwrap();
    hub.command(&id, "target_temperature", json!(22)).await.unwrap();
    hub.command(&id, "target_temperature", json!(28)).await.unwrap();
    assert!(hub.command(&id, "target_temperature", json!(31)).await.is_err());
    assert!(started.elapsed() < Duration::from_secs(1), "nothing to wait for");
    drop(waits);
}

#[tokio::test(start_paused = true)]
async fn what_was_just_told_holds_until_something_else_is_heard() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let ac = Ac { said: Arc::new(Mutex::new(vec!["cool".into()])), ..Default::default() };
    let (from, slow) = (ac.from.clone(), ac.slow.clone());
    let made = Made::new(&hub, Box::new(ac)).unwrap();
    hub.add_adapter(made.clone());
    made.connect(&hub, None, given(&[("host", "10.0.0.5")])).await.unwrap();
    let id = add(&hub, "ac", "ac-1").await.id;
    sleep(Duration::from_secs(1)).await;
    let waits = slow.lock().await;
    let speed = async |n: i64| hub.command(&id, "speed", json!(n)).await.unwrap();
    hub.command(&id, "target_temperature", json!(22)).await.unwrap();
    speed(80).await;
    // Somebody has turned it by hand.
    hub.report(&id, Map::from_iter([("target_temperature".into(), json!(25))]));
    speed(70).await;
    drop(waits);
    sleep(LAG + Duration::from_secs(1)).await;
    speed(60).await;
    assert_eq!(*from.lock().unwrap(), [json!(20.), json!(22), json!(25.), json!(20.)], "in the end it says that it has not taken it");

    // Two lamps in one device change between white and colour together.
    let waits = slow.lock().await;
    let mut caps = hub.device(&id).unwrap().capabilities;
    caps.extend([Capability::list("color_2", "color", &[]).writable(), Capability::number("color_temp_2", "K").writable().range(2000., 6500.)]);
    hub.redefine(&id, Some(caps), None).unwrap();
    let dark =
        |cap: &str| made.of(&hub.device(&id).unwrap()).unwrap().told.lock().unwrap().get(&(id.clone(), cap.into())).is_some_and(|t| t.2.is_null());
    hub.command(&id, "color_temp_2", json!(3000)).await.unwrap();
    assert_eq!([dark("color"), dark("color_temp")], [true, false]);
    hub.command(&id, "color_2", json!("#00ff00")).await.unwrap();
    assert_eq!([dark("color"), dark("color_temp")], [false, true]);
    drop(waits);
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_still_tells_the_old_mode_does_not_say_where_a_temperature_goes() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let ac = Ac { said: Arc::new(Mutex::new(vec!["cool".into()])), ..Default::default() };
    let (said, late, slow) = (ac.said.clone(), ac.late.clone(), ac.slow.clone());
    let made = Made::new(&hub, Box::new(ac)).unwrap();
    hub.add_adapter(made.clone());
    made.connect(&hub, None, given(&[("host", "10.0.0.5")])).await.unwrap();
    let id = add(&hub, "ac", "ac-1").await.id;
    sleep(Duration::from_secs(1)).await;
    *late.lock().unwrap() = vec!["cool".into(); 2];
    hub.command(&id, "mode", json!("heat")).await.unwrap();
    sleep(Duration::from_secs(1)).await;
    assert_eq!(late.lock().unwrap().len(), 1, "one old answer has come already");
    hub.command(&id, "target_temperature", json!(22)).await.unwrap();
    assert_eq!(*said.lock().unwrap(), ["heat", "target_temperature heat"]);

    // One that never takes the new mode is believed after a while.
    *late.lock().unwrap() = vec!["heat".into(); 100];
    hub.command(&id, "mode", json!("cool")).await.unwrap();
    assert_eq!(hub.command(&id, "target_temperature", json!(23)).await.unwrap_err().to_string(), SILENT);
    sleep(LAG + Duration::from_secs(6)).await;
    hub.command(&id, "target_temperature", json!(23)).await.unwrap();
    assert_eq!(said.lock().unwrap().last().unwrap(), "target_temperature heat");
    late.lock().unwrap().clear();

    // The second zone has a mode of its own, and only its temperature waits for that.
    let zone = |c: &Capability| Capability { id: format!("{}_2", c.id), ..c.clone() };
    let caps = hub.device(&id).unwrap().capabilities;
    hub.redefine(&id, Some(caps.iter().cloned().chain(caps.iter().map(zone)).collect()), None).unwrap();
    hub.command(&id, "mode_2", json!("cool")).await.unwrap();
    let waits = slow.lock().await;
    sleep(Duration::from_secs(1)).await;
    assert_eq!(hub.command(&id, "target_temperature_2", json!(22)).await.unwrap_err().to_string(), SILENT);
    hub.command(&id, "target_temperature", json!(22)).await.unwrap();
    drop(waits);
    hub.command(&id, "target_temperature_2", json!(22)).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_was_under_way_does_not_undo_what_was_heard_meanwhile() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let (tell, news) = tokio::sync::mpsc::channel(1);
    let maker = Ac { said: Arc::new(Mutex::new(vec!["cool".into()])), news: tokio::sync::Mutex::new(Some(news)), ..Default::default() };
    let slow = maker.slow.clone();
    let made = Made::new(&hub, Box::new(maker)).unwrap();
    hub.add_adapter(made.clone());
    made.connect(&hub, None, given(&[("host", "10.0.0.5")])).await.unwrap();
    let id = add(&hub, "ac", "ac-1").await.id;
    sleep(Duration::from_secs(3)).await;
    let waits = slow.lock().await;
    sleep(Duration::from_secs(5)).await;
    tell.send(Change::Is(ac("heat"))).await.unwrap();
    until(&hub, &id, |d| d.config["which"] == "heat").await;
    drop(waits);
    sleep(Duration::from_millis(10)).await;
    let now = hub.device(&id).unwrap();
    let most = now.capabilities.iter().find(|c| c.id == "target_temperature").unwrap().max;
    assert_eq!((&now.state["mode"], &now.config["which"], most), (&json!("heat"), &json!("heat"), Some(30.)));
}

#[test]
fn accounts_that_renew_at_once_keep_all_their_tokens() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let links = ["a", "b", "c"].map(|id| Link { id: id.into(), ..Default::default() });
    hub.db.set("links:bridges", &links.to_vec()).unwrap();
    let made = Made::new(&hub, Box::new(Bridges)).unwrap();
    for round in 0..300 {
        std::thread::scope(|all| {
            for live in made.all() {
                let (made, hub) = (&made, &hub);
                all.spawn(move || {
                    live.link.lock().unwrap().keys.insert("refresh".into(), json!(round));
                    made.save(hub).unwrap();
                });
            }
        });
        let stored: Vec<Link> = hub.db.get("links:bridges").unwrap().unwrap();
        assert!(stored.iter().all(|l| l.keys["refresh"] == round), "{round}: {stored:?}");
    }
}

/// A maker that lets nobody in with an old token, and gives keys of its own that have to be kept.
struct Strict {
    /// The token that counts now.
    token: Arc<Mutex<String>>,
    news: tokio::sync::Mutex<Option<tokio::sync::mpsc::Receiver<Change>>>,
}
#[async_trait]
impl Maker for Strict {
    fn about(&self) -> About {
        About { id: "strict", name: "Strict", cloud: true, kind: "lock", needs: vec![], mdns: None }
    }
    async fn connect(&self, _: &Client, _: &Link) -> Result<Step> {
        Ok(Step::Done(given(&[("access", "one"), ("refresh", "r")])))
    }
    async fn renew(&self, _: &Client, _: &Link) -> Result<Map<String, Value>> {
        Ok(given(&[("access", self.token.lock().unwrap().as_str())]))
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        ensure!(link.get("access") == *self.token.lock().unwrap(), SIGN_IN);
        let mut t = Thing::new("door", "Door", "lock");
        t.says(Capability::bool("lock"), link.get("access") != "one");
        Ok(vec![t])
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        Ok(())
    }
    async fn listen(&self, _: &Client, _: &Link, tx: Sender<Change>) -> Result<()> {
        let Some(mut news) = self.news.lock().await.take() else { return std::future::pending().await };
        while let Some(change) = news.recv().await {
            tx.send(change).await?;
        }
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn a_token_refused_before_its_time_is_renewed_and_what_the_maker_gave_is_kept() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let ((tell, news), token) = (tokio::sync::mpsc::channel(1), Arc::new(Mutex::new("one".to_string())));
    let strict = |news| Strict { token: token.clone(), news: tokio::sync::Mutex::new(news) };
    let made = Made::new(&hub, Box::new(strict(Some(news)))).unwrap();
    hub.add_adapter(made.clone());
    made.connect(&hub, None, Map::new()).await.unwrap();
    let id = add(&hub, "strict", "door").await.id;
    until(&hub, &id, |d| d.state.get("lock") == Some(&json!(false))).await;
    *token.lock().unwrap() = "two".into();
    sleep(Duration::from_secs(200)).await;
    assert_eq!(hub.device(&id).unwrap().state["lock"], true);
    assert!(made.describe()["links"][0]["error"].is_null(), "it helped itself");

    // Nobody speaks for a device of another connection.
    let says = |key: &str| Change::Says { key: key.into(), state: Map::from_iter([("lock".into(), json!(false))]) };
    hub.insert_for_test(Device { id: "other".into(), key: "window".into(), config: json!({"link": "x"}), ..hub.device(&id).unwrap() });
    for change in [says("window"), says("door"), Change::Keep(given(&[("subscription", "s1")]))] {
        tell.send(change).await.unwrap();
    }
    until(&hub, &id, |d| d.state["lock"] == false).await;
    sleep(Duration::from_millis(10)).await;
    assert_eq!(hub.device("other").unwrap().state["lock"], true);
    let again = Made::new(&hub, Box::new(strict(None))).unwrap();
    assert_eq!(again.all()[0].link().keys, given(&[("access", "two"), ("refresh", "r"), ("subscription", "s1")]));
    let door = hub.device(&id).unwrap();
    for refused in [made.snapshot(&hub, &door).await.map(drop), made.webrtc(&hub, &door, "v=0".into()).await.map(drop)] {
        assert!(refused.unwrap_err().to_string().contains("camera"), "a lock has no picture");
    }
}

/// Two bridges at home that take in new devices by a code.
struct Bridges;
#[async_trait]
impl Maker for Bridges {
    fn about(&self) -> About {
        About { id: "bridges", name: "Bridges", cloud: false, kind: "light", needs: vec![host()], mdns: None }
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        ensure!(!link.get("host").is_empty(), SILENT);
        Ok(vec![])
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        Ok(())
    }
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        Ok(found.send(("10.0.0.66".into(), "Hall".into())).await?)
    }
    fn adds(&self) -> Vec<Need> {
        vec![ask("code", "Code")]
    }
    async fn add(&self, _: &Client, link: &Link, answers: &Map<String, Value>) -> Result<Thing> {
        Ok(Thing::new(format!("{}:{}", link.get("host"), answers["code"].as_str().unwrap()), "Lamp", "light"))
    }
}

#[tokio::test]
async fn an_address_that_was_found_is_connected_first_and_only_once() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let made = Made::new(&hub, Box::new(Bridges)).unwrap();
    hub.add_adapter(made.clone());
    let mut events = hub.events.subscribe();
    hub.discover("session-1".into(), "bridges", None).unwrap();
    let c = loop {
        if let Event::Candidate { candidate, .. } = events.recv().await.unwrap() {
            break candidate;
        }
    };
    assert_eq!((c.key.as_str(), c.name.as_str(), c.detail.as_deref()), ("bridges:host:10.0.0.66", "Hall", Some("10.0.0.66")));
    assert_eq!(c.needs[0].value.as_deref(), Some("10.0.0.66"), "the owner need not type it");
    let early = hub.add_device("session-1", &c.key, None, None, given(&[("host", "10.0.0.66")])).await.unwrap_err();
    assert!(early.to_string().contains("Connect it first"), "{early}");

    let host = || given(&[("host", "10.0.0.66")]);
    let id = made.connect(&hub, None, host()).await.unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(made.connect(&hub, None, host()).await.unwrap_err().to_string(), "This address is connected already.");
    assert_eq!(made.connect(&hub, Some("other".into()), host()).await.unwrap_err().to_string(), GONE);
    assert_eq!(made.connect(&hub, Some(id.clone()), host()).await.unwrap()["id"], id.as_str());
    assert_eq!(made.describe()["links"].as_array().unwrap().len(), 1, "connected anew, it takes the place of the old one");
    made.disconnect(&hub, &id).unwrap();
    assert_eq!(made.disconnect(&hub, &id).unwrap_err().to_string(), GONE);
}

#[tokio::test]
async fn a_new_device_joins_through_the_bridge_that_was_chosen() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let made = Made::new(&hub, Box::new(Bridges)).unwrap();
    hub.add_adapter(made.clone());
    let mut ids = vec![];
    for host in ["10.0.0.5", "10.0.0.6"] {
        ids.push(made.connect(&hub, None, given(&[("host", host)])).await.unwrap()["id"].as_str().unwrap().to_string());
    }
    let mut events = hub.events.subscribe();
    hub.discover("session-1".into(), "bridges", None).unwrap();
    let mut found = vec![];
    loop {
        match events.recv().await.unwrap() {
            Event::Candidate { candidate, .. } if candidate.config["link"].is_string() => found.push(candidate),
            Event::DiscoveryDone { .. } => break,
            _ => {}
        }
    }
    let of = |i: usize| found.iter().find(|c| c.config["link"] == ids[i].as_str()).unwrap();
    assert_eq!((found.len(), of(0).detail.as_deref(), of(1).detail.as_deref()), (2, Some("10.0.0.5"), Some("10.0.0.6")));
    assert!(made.patience() > Duration::from_secs(60), "joining takes longer than a sign-in");
    for (i, host) in [(1, "10.0.0.6"), (0, "10.0.0.5")] {
        let d = hub.add_device("session-1", &of(i).key, None, None, given(&[("code", "42")])).await.unwrap();
        assert_eq!((d.key, d.config["link"].as_str()), (format!("{host}:42"), Some(ids[i].as_str())));
    }
}

#[tokio::test]
async fn what_an_answer_to_a_sign_in_means() {
    let app = axum::Router::new().fallback(|uri: axum::http::Uri| async move {
        let (status, body) = match uri.path() {
            "/yes" => (200, json!({"access_token": "a"})),
            "/busy" => (429, json!({})),
            "/broken" => (503, json!({})),
            word => (400, json!({"error": word.trim_start_matches('/')})),
        };
        (axum::http::StatusCode::from_u16(status).unwrap(), axum::Json(body))
    });
    let at = served(app).await;
    let ask = async |word: &str| granted(Client::new().post(format!("{at}/{word}"))).await;
    assert_eq!(ask("yes").await.unwrap().unwrap()["access"], "a");
    assert!(ask("authorization_pending").await.unwrap().is_none() && ask("slow_down").await.unwrap().is_none());
    for (word, says) in [
        ("access_denied", "The access was not allowed."),
        ("expired_token", "The code has expired. Connect again."),
        ("invalid_grant", SIGN_IN),
        ("busy", BUSY),
        ("broken", "The answer was an error: 503"),
    ] {
        assert_eq!(ask(word).await.unwrap_err().to_string(), says);
    }
    let wait = renewed(Client::new().post(format!("{at}/authorization_pending"))).await;
    assert_eq!(wait.unwrap_err().to_string(), SIGN_IN, "nobody has to agree to a renewal");
    assert_eq!(bytes(Client::new().get(format!("{at}/busy"))).await.unwrap_err().to_string(), BUSY);
}

/// Every connector: nothing may be mixed up in what is stored, and whoever connects it reads its fields in their own language.
#[test]
fn every_maker_can_be_told_apart_and_asks_in_both_languages() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let (russian, icons) = (
        concat!(include_str!("../../../web/src/i18n/makers.ts"), include_str!("../../../web/src/i18n/server.ts")),
        include_str!("../../../web/src/lib/device-ui.tsx"),
    );
    let (mut ids, mut names) = (HashSet::new(), HashSet::new());
    for made in all(&hub).unwrap() {
        let about = made.maker.about();
        assert!(plain(about.id) && ids.insert(about.id) && names.insert(about.name), "{} is there twice", about.id);
        assert!(icons.contains(&format!(" {}: ", about.kind)), "{} is a kind without a picture", about.kind);
        let needs = [about.needs, made.maker.adds()].concat();
        let fields: HashSet<&str> = needs.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(fields.len(), needs.len(), "{} asks the same twice", about.id);
        for n in needs {
            let translated = russian.contains(&format!("'{}':", n.label.replace('\'', "\\'")));
            // These are written the same way on the page where the owner finds them.
            let theirs = n.label.split(' ').all(|word| {
                ["Client", "Consumer", "Application", "Project", "ID", "Key", "API"].contains(&word)
                    || ["app", "access", "secret"].iter().any(|start| word.to_lowercase().starts_with(start))
            });
            assert!(translated || theirs, "{}: “{}” has no translation", about.id, n.label);
        }
        assert!(made.maker.every(1) >= Duration::from_secs(1) && about.mdns.is_none_or(|m| m.ends_with(".local.")), "{}", about.id);
    }
    assert!(ids.len() > 100);
}

/// A box at home with a certificate of its own and a password.
struct Safe;
#[async_trait]
impl Maker for Safe {
    fn about(&self) -> About {
        About { id: "safe", name: "Safe", cloud: false, kind: "other", needs: vec![host(), secret("password", "Password")], mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        answer(http.get(link.url("https", "/")?)).await?;
        ensure!(link.get("password") == "right", SIGN_IN);
        Ok(vec![])
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!(GONE)
    }
}

#[tokio::test]
async fn a_link_that_could_not_be_connected_again_goes_on_with_the_certificate_it_knows() {
    use pins::tests::{asks, certificate, device, learned};
    let ((url, tls), own) = (device(84).await, certificate().await);
    tls.reload_from_config(own.get_inner());
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let made = Made::new(&hub, Box::new(Safe)).unwrap();
    let at = url.trim_start_matches("https://").trim_end_matches('/');
    let connect = |id: Option<&str>, password: &str| made.connect(&hub, id.map(String::from), given(&[("host", at), ("password", password)]));
    assert!(connect(None, "wrong").await.is_err() && !pins::knows("127.0.0.84"), "nothing stays of a first attempt");
    let id = connect(None, "right").await.unwrap()["id"].as_str().unwrap().to_string();
    learned("127.0.0.84");

    // Somebody else answers there now.
    tls.reload_from_config(certificate().await.get_inner());
    assert_eq!(connect(Some(&id), "wrong").await.unwrap_err().to_string(), SIGN_IN);
    assert!(made.http.get(&url).send().await.is_err(), "nor over a connection that the attempt has left open");
    assert!(!asks(&url).await && pins::refused("127.0.0.84"));

    connect(Some(&id), "right").await.unwrap();
    assert!(made.http.get(&url).send().await.is_ok() && !pins::refused("127.0.0.84"));
    learned("127.0.0.84");
    tls.reload_from_config(own.get_inner());
    assert!(!asks(&url).await, "that was the old one");
}

/// A TV that is known by its answer to a search, which gets lost now and then.
#[derive(Clone, Default)]
struct Searched(Arc<Mutex<Option<&'static str>>>);
#[async_trait]
impl Maker for Searched {
    fn about(&self) -> About {
        About { id: "searched", name: "Searched", cloud: false, kind: "tv", needs: vec![host()], mdns: None }
    }
    async fn connect(&self, _: &Client, _: &Link) -> Result<Step> {
        Ok(Step::Done(self.0.lock().unwrap().map(|udn| given(&[("udn", udn), ("name", "Bedroom")])).unwrap_or_default()))
    }
    async fn list(&self, _: &Client, _: &Link) -> Result<Vec<Thing>> {
        Ok(vec![])
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn a_tv_that_is_connected_again_keeps_its_name() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    // What answered at first, what answers later, and what it is called from then on.
    for (first, later, then) in [(Some("a"), None, "a"), (None, Some("a"), ""), (Some("a"), Some("b"), "b")] {
        let tv = Searched::default();
        let made = Made::new(&hub, Box::new(tv.clone())).unwrap();
        for id in [first, later] {
            *tv.0.lock().unwrap() = id;
            let known = made.all().first().map(|l| l.link().id);
            made.connect(&hub, known, given(&[("host", "10.0.0.7")])).await.unwrap();
        }
        let link = made.all()[0].link();
        assert_eq!((link.get("udn"), made.all().len()), (then, 1), "{first:?} {later:?}");
        made.disconnect(&hub, &link.id).unwrap();
    }
}

/// Lamps that say who they are only when they are asked for it, and which of them answers at which address.
#[derive(Clone, Default)]
struct Lamps(Arc<Mutex<BTreeMap<&'static str, &'static str>>>);
#[async_trait]
impl Maker for Lamps {
    fn about(&self) -> About {
        About { id: "lamps", name: "Lamps", cloud: false, kind: "light", needs: vec![host()], mdns: None }
    }
    async fn connect(&self, _: &Client, link: &Link) -> Result<Step> {
        let lamp = *self.0.lock().unwrap().get(link.get("host")).context(SILENT)?;
        Ok(Step::Done(given(&[("lamp", lamp)])))
    }
    fn tells(&self) -> Option<&'static str> {
        Some("lamp")
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        self.connect(http, link).await?;
        let mut t = Thing::new(link.get("lamp"), "Lamp", "light");
        t.says(Capability::bool("on").writable(), true);
        Ok(vec![t])
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        match link.get("lamp") {
            "another time" => Ok(devices.iter().map(Thing::skipped).collect()),
            _ => self.list(http, link).await,
        }
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        Ok(())
    }
    async fn find(&self, found: Sender<(String, String)>) -> Result<()> {
        let all = self.0.lock().unwrap().clone();
        for (host, lamp) in all {
            found.send((host.into(), lamp.into())).await?;
        }
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn a_lamp_is_followed_and_never_taken_for_the_one_that_got_its_address() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let lamps = Lamps::default();
    let live = |all: &[(&'static str, &'static str)]| *lamps.0.lock().unwrap() = all.iter().copied().collect();
    live(&[("10.0.0.5", "hall"), ("10.0.0.6", "attic")]);
    let made = Made::new(&hub, Box::new(lamps.clone())).unwrap();
    hub.add_adapter(made.clone());
    made.connect(&hub, None, given(&[("host", "10.0.0.5"), ("name", "hall")])).await.unwrap();
    let id = add(&hub, "lamps", "hall").await.id;
    let at = || made.all()[0].link().get("host").to_string();
    // Another one has its address, and it is nowhere yet.
    live(&[("10.0.0.5", "attic")]);
    sleep(AGAIN).await;
    assert!(!hub.device(&id).unwrap().online);
    assert_eq!(hub.command(&id, "on", json!(false)).await.unwrap_err().to_string(), SILENT);
    // It comes back long after the first search.
    sleep(Duration::from_secs(3600)).await;
    live(&[("10.0.0.5", "attic"), ("10.0.0.7", "hall")]);
    sleep(2 * AGAIN).await;
    assert_eq!((at().as_str(), hub.device(&id).unwrap().online), ("10.0.0.7", true));
    hub.command(&id, "on", json!(false)).await.unwrap();

    // The same where nobody answers at the old address any more.
    live(&[]);
    sleep(Duration::from_secs(3600)).await;
    live(&[("10.0.0.8", "hall")]);
    sleep(2 * AGAIN).await;
    assert_eq!((at().as_str(), hub.device(&id).unwrap().online), ("10.0.0.8", true));
}

#[tokio::test(start_paused = true)]
async fn whoever_was_not_asked_has_not_answered() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let lamps = Lamps::default();
    lamps.0.lock().unwrap().insert("10.0.0.5", "another time");
    let made = Made::new(&hub, Box::new(lamps)).unwrap();
    hub.add_adapter(made.clone());
    made.connect(&hub, None, given(&[("host", "10.0.0.5")])).await.unwrap();
    let d = add(&hub, "lamps", "another time").await;
    hub.set_online(&d.id, false);
    sleep(AGAIN).await;
    assert!(!hub.device(&d.id).unwrap().online && made.describe()["links"][0]["error"].is_null());
}

#[test]
fn an_open_connection_is_only_lent_to_the_settings_it_was_opened_with() {
    let (held, link) = (Held::default(), Link { id: "l".into(), answers: given(&[("password", "old")]), ..Default::default() });
    let _kept = held.keep(&link, 7);
    assert!(held.borrow(&link).is_some());
    assert!(held.borrow(&Link { answers: given(&[("password", "new")]), ..link }).is_none());
}

#[test]
fn a_new_mode_takes_back_what_it_does_not_name() {
    let of = |v: Value| Thing { state: v.as_object().unwrap().clone(), ..Thing::new("a", "", "ac") };
    let was =
        of(json!({"mode": "cool", "target_temperature": 22, "fan_mode": "auto", "power": 5, "mode_2": "heat", "target_temperature_2": 40})).state;
    assert_eq!(Value::Object(withdrawn(&was, &of(json!({"mode": "fan_only", "fan_mode": "2"})))), json!({"target_temperature": null}));
    for same in [json!({"mode": "off"}), json!({"fan_mode": "2"})] {
        assert!(withdrawn(&was, &of(same)).is_empty(), "what is off keeps its settings, and who does not name a mode has not changed it");
    }
    // A lamp shines white or in a colour.
    let lamp = |v: Value| withdrawn(&of(json!({"color": "#ff0000", "color_temp": 2700, "color_2": "#00ff00"})).state, &of(v));
    assert_eq!(Value::Object(lamp(json!({"on": true, "color_temp": 3000}))), json!({"color": null}));
    assert_eq!(Value::Object(lamp(json!({"on": true, "color": "#0000ff"}))), json!({"color_temp": null}));
    assert!(lamp(json!({"on": false})).is_empty() && lamp(json!({"color": "#0000ff", "color_temp": 2700})).is_empty());
}

#[test]
fn what_a_device_lacks_does_not_go_on() {
    let plug = |watts: Option<f64>, open: Option<bool>| {
        let mut t = Thing::new("p", "", "plug");
        t.says(Capability::number("power", "W"), json!(watts));
        t.says(Capability::number("energy", "kWh"), if watts.is_some() { json!(7) } else { Value::Null });
        t.says(Capability::bool("contact"), json!(open));
        t.says(Capability::bool("on"), true);
        t
    };
    let (was, now) = (plug(Some(900.), Some(false)), plug(None, None));
    assert_eq!(Value::Object(now.state.clone()), json!({"on": true}), "whoever never had it does not get it");
    let [Change::Says { state, .. }] = &news(&was, &now)[..] else { panic!() };
    assert_eq!(Value::Object(state.clone()), json!({"power": null, "contact": null}), "a counter stays where it was");
    assert!(news(&now, &now).is_empty());
}
