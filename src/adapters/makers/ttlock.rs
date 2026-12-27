//! TTLock and the many locks sold on its platform, in the maker's cloud. Requests, fields and error numbers are from the
//! Cloud API at https://euopen.ttlock.com/document. A lock answers there only if it has Wi-Fi or a TTLock gateway near it.
//! The free plan allows 30,000 requests a month, and every question to the lock itself costs its battery. So the records
//! that the gateway sends to the cloud are watched, and the lock is asked only when there is a new one.
use super::*;
use md5::Md5;

const EUROPE: &str = "https://euapi.ttlock.com";
const CHINA: &str = "https://cnapi.ttlock.com";
const OWNER: &str = "Only the owner of the lock may do this. Sign in with the account to which the lock was added.";
const REFUSED: &str = "The lock refused. Look at the door before you try again.";

#[derive(Default)]
pub struct TtLock {
    /// Instead of the maker's address, for the test.
    pub api: Option<String>,
    /// Locks that were told something, and when: what the records say is old until the lock itself has answered.
    told: Mutex<HashMap<String, std::time::Instant>>,
}

/// The answer, unless it names an error.
fn said(answer: Value) -> Result<Value> {
    match answer["errcode"].as_i64().unwrap_or(0) {
        0 => Ok(answer),
        10000 | 10001 => bail!("Check the Client ID and the Client Secret."),
        10003 | 10004 | 10011 => bail!(SIGN_IN),
        10007 => bail!("Check the name and the password of the TTLock app."),
        30006 => bail!(BUSY),
        30007 => bail!("This month's requests to TTLock are used up. They start again next month."),
        80000 => bail!("The clock of the hub is wrong."),
        -2012 | -3002 => bail!("The gateway of the lock is not connected. Check its power and its Wi-Fi."),
        -3035 | -3036 => bail!("The lock is not connected to the Wi-Fi right now."),
        -3046 | -4043 => bail!("Allow remote unlocking in the settings of the lock in the TTLock app."),
        -2018 | 20002 => bail!(OWNER),
        other => {
            tracing::debug!("TTLock: {other} {}", answer["errmsg"]);
            bail!(REFUSED)
        }
    }
}

impl TtLock {
    async fn sign_in(&self, http: &Client, link: &Link, api: &str, more: &[(&str, &str)]) -> Result<Value> {
        let me = [("clientId", link.get("client")), ("clientSecret", link.get("secret"))];
        json(http.post(format!("{api}/oauth2/token")).form(&[&me, more].concat())).await
    }
    fn request(&self, http: &Client, link: &Link, method: reqwest::Method, path: &str, more: &[(&str, &str)]) -> RequestBuilder {
        let api = if link.get("api") == CHINA { CHINA } else { self.api.as_deref().unwrap_or(EUROPE) };
        let date = now_ms().to_string();
        let form = [&[("clientId", link.get("client")), ("accessToken", link.get("access")), ("date", &date)], more].concat();
        let request = http.request(method.clone(), format!("{api}/v3/{path}"));
        if method == reqwest::Method::GET { request.query(&form) } else { request.form(&form) }
    }
    async fn get(&self, http: &Client, link: &Link, path: &str, more: &[(&str, &str)]) -> Result<Value> {
        said(json(self.request(http, link, reqwest::Method::GET, path, more)).await?)
    }
}

/// What the cloud knows about a lock without asking it. Without a gateway that is only what the app brought there.
fn thing(v: &Value) -> Option<Thing> {
    let id = v["lockId"].as_u64()?.to_string();
    let name = ["lockAlias", "lockName"].iter().find_map(|k| v[*k].as_str().filter(|n| !n.is_empty())).unwrap_or("TTLock");
    let mut t = Thing::new(id, name, "lock");
    t.model = v["lockName"].as_str().map(String::from);
    let near = v["hasGateway"] == 1;
    if near {
        t.can(Capability::bool("lock").writable());
    }
    t.says(Capability::number("battery", "%"), v["electricQuantity"].clone());
    t.config.insert("gateway".into(), json!(near));
    Some(t)
}

/// The number of the newest record, and whether the door is open, if it has a sensor.
fn records(answer: &Value) -> (Value, Option<bool>) {
    let mut all: Vec<&Value> = answer["list"].as_array().into_iter().flatten().take(200).collect();
    all.sort_by_key(|r| std::cmp::Reverse(r["lockDate"].as_i64()));
    let door = all.iter().find_map(|r| r["recordType"].as_i64().filter(|t| matches!(t, 30 | 31)));
    (all.first().map_or(Value::Null, |r| r["recordId"].clone()), door.map(|t| t == 31))
}

#[async_trait]
impl Maker for TtLock {
    fn about(&self) -> About {
        let needs = vec![
            ask("client", "Client ID"),
            secret("secret", "Client Secret"),
            ask("username", "Phone number or e-mail in the TTLock app"),
            secret("password", "Password of the TTLock app"),
        ];
        About { id: "ttlock", name: "TTLock", cloud: true, kind: "lock", needs, mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        let password = hex::encode(Md5::digest(link.get("password")));
        let who = [("username", link.get("username")), ("password", password.as_str())];
        let mut api = self.api.as_deref().unwrap_or(EUROPE);
        let mut answer = self.sign_in(http, link, api, &who).await?;
        if answer["errcode"] == 30008 {
            // This account is kept in China.
            api = CHINA;
            answer = self.sign_in(http, link, api, &who).await?;
        }
        let mut keys = tokens(&said(answer)?)?;
        keys.insert("api".into(), json!(api));
        Ok(Step::Done(keys))
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        let api = if link.get("api") == CHINA { CHINA } else { self.api.as_deref().unwrap_or(EUROPE) };
        tokens(&said(self.sign_in(http, link, api, &[("grant_type", "refresh_token"), ("refresh_token", link.get("refresh"))]).await?)?)
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = self.get(http, link, "lock/list", &[("pageNo", "1"), ("pageSize", "100")]).await?;
        Ok(all["list"].as_array().into_iter().flatten().take(100).filter_map(thing).collect())
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let (mut out, mut old) = (vec![], false);
        let (told, mut answered) = (self.told.lock().unwrap().clone(), vec![]);
        for d in devices {
            let mut t = Thing::new(&d.key, &d.name, "lock");
            let said = match self.get(http, link, "lockRecord/list", &[("lockId", &d.key), ("pageNo", "1"), ("pageSize", "20")]).await {
                // One that was deleted in the app takes nobody else along.
                Err(e) if [REFUSED, OWNER].contains(&e.to_string().as_str()) => {
                    t.online = false;
                    out.push(t);
                    continue;
                }
                said => said?,
            };
            let (newest, door) = records(&said);
            // The last records may be about something else.
            if let Some(open) = door {
                t.says(Capability::bool("contact"), open);
            }
            let near = d.config["gateway"] == true;
            // Only “locked” may be believed until something happens at the lock.
            let mut news = told.contains_key(&d.key) || newest != d.config["record"];
            if near && (news || d.state.get("lock") != Some(&json!(true))) {
                match self.get(http, link, "lock/queryOpenState", &[("lockId", &d.key)]).await {
                    Ok(v) => {
                        t.can(Capability::bool("lock").writable());
                        t.state.insert("lock".into(), json!(v["state"].as_i64().filter(|s| matches!(s, 0 | 1)).map(|s| s == 0)));
                        t.config.insert("record".into(), newest);
                        answered.push(d.key.as_str());
                    }
                    Err(e) if [SILENT, SIGN_IN, BUSY].contains(&e.to_string().as_str()) => return Err(e),
                    // As long as its gateway is away the list has nothing new either, and three requests each time are more than a month has.
                    Err(_) => (t.online, news) = (false, false),
                }
            }
            old |= news || !near;
            out.push(t);
        }
        if old {
            for now in self.list(http, link).await? {
                if let Some(t) = out.iter_mut().find(|t| t.key == now.key) {
                    now.caps.into_iter().for_each(|c| t.can(c));
                    t.state.extend(now.state);
                    t.config.extend(now.config);
                }
            }
        }
        // Only now: an error on the way here means that nobody hears these answers.
        self.told.lock().unwrap().retain(|key, at| !answered.contains(&key.as_str()) || told.get(key) != Some(at));
        Ok(out)
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let path = match (cap, value) {
            ("lock", Value::Bool(true)) => "lock/lock",
            ("lock", Value::Bool(false)) => "lock/unlock",
            _ => bail!(GONE),
        };
        self.told.lock().unwrap().insert(d.key.clone(), std::time::Instant::now());
        // Sent once. After a silence nobody knows whether the door is open, so it is for the owner to decide what is next.
        let answer = json(self.request(http, link, reqwest::Method::POST, path, &[("lockId", &d.key)])).await;
        said(answer.map_err(|e| if e.to_string() == SILENT { anyhow::anyhow!(REFUSED) } else { e })?).map(drop)
    }
    /// At most two requests per lock each time: 28,800 a month.
    fn every(&self, devices: usize) -> Duration {
        Duration::from_secs(180) * devices.max(1) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::{super::lifx::tests::added, *};
    use axum::{
        Form, Json, Router,
        extract::Query,
        routing::{get, post},
    };

    #[test]
    fn the_newest_record_tells_about_the_door() {
        let all = json!({"list": [
            {"recordId": 7, "recordType": 31, "lockDate": 1000}, {"recordId": 9, "recordType": 45, "lockDate": 3000},
            {"recordId": 8, "recordType": 30, "lockDate": 2000}]});
        assert_eq!(records(&all), (json!(9), Some(false)));
        assert_eq!(records(&json!({"list": []})), (Value::Null, None));
        let alone = thing(&json!({"lockId": 5, "lockName": "S31_0a1b", "lockAlias": "", "electricQuantity": 80, "hasGateway": 0})).unwrap();
        assert!(alone.name == "S31_0a1b" && alone.caps.iter().all(|c| c.id != "lock"), "nothing reaches it");
        assert!(thing(&json!({"lockName": "x"})).is_none());
    }

    #[test]
    fn what_a_refusal_means() {
        for (code, says) in [
            (10001, "Client Secret"),
            (10004, SIGN_IN),
            (30007, "next month"),
            (80000, "clock"),
            (-3002, "gateway"),
            (-3036, "Wi-Fi"),
            (-4043, "Allow remote unlocking"),
            (20002, "Only the owner"),
            (-1, REFUSED),
        ] {
            assert!(said(json!({"errcode": code})).unwrap_err().to_string().contains(says), "{code}");
        }
    }

    #[tokio::test]
    async fn a_lock_is_asked_only_when_something_happened() {
        type Asked = Arc<Mutex<Vec<String>>>;
        let asked = Asked::default();
        let note = |asked: &Asked, what: &str| asked.lock().unwrap().push(what.into());
        let (a, b, c) = (asked.clone(), asked.clone(), asked.clone());
        let (lists, broken) = (Arc::new(std::sync::atomic::AtomicU32::new(0)), Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let (listed, breaks) = (lists.clone(), broken.clone());
        let app = Router::new()
            .route(
                "/oauth2/token",
                post(|Form(f): Form<HashMap<String, String>>| async move {
                    Json(match f.get("password").map(String::as_str) {
                        Some("5ebe2294ecd0e0f08eab7690d2a6ee69") => json!({"access_token": "a1", "refresh_token": "r1", "expires_in": 7776000}),
                        _ => json!({"errcode": 10007, "errmsg": "invalid account"}),
                    })
                }),
            )
            .route(
                "/v3/lock/list",
                get(move || async move {
                    listed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if breaks.load(std::sync::atomic::Ordering::Relaxed) {
                        return Json(json!({"errcode": 30006}));
                    }
                    Json(json!({"list": [{"lockId": 5, "lockAlias": "Door", "lockName": "S31", "electricQuantity": 80, "hasGateway": 1}]}))
                }),
            )
            .route(
                "/v3/lockRecord/list",
                get(|Query(q): Query<HashMap<String, String>>| async move {
                    let sold = json!({"errcode": 20002, "errmsg": "not lock admin"});
                    Json(if q["lockId"] == "6" { sold } else { json!({"list": [{"recordId": 1, "recordType": 12, "lockDate": 1000}]}) })
                }),
            )
            .route(
                "/v3/lock/queryOpenState",
                get(move |Query(q): Query<HashMap<String, String>>| async move {
                    note(&a, &format!("state {}", q["lockId"]));
                    Json(json!({"state": 0}))
                }),
            )
            .route(
                "/v3/lock/unlock",
                post(move |Form(f): Form<HashMap<String, String>>| async move {
                    note(&b, &format!("unlock {} {}", f["lockId"], f["accessToken"]));
                    Json(json!({"errcode": if b.lock().unwrap().len() > 4 { -3002 } else { 0 }}))
                }),
            );
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let maker = TtLock { api: Some(format!("http://{}", server.local_addr().unwrap())), ..Default::default() };
        tokio::spawn(async move { axum::serve(server, app).await });
        let answers = json!({"client": "id", "secret": "s", "username": "me@example.com", "password": "secret"});
        let (http, mut link) = (Client::new(), Link { answers: answers.as_object().cloned().unwrap(), ..Default::default() });
        let Step::Done(keys) = maker.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys = keys;
        let mut d = added(&maker.list(&http, &link).await.unwrap()[0]);
        for _ in 0..3 {
            let t = maker.read(&http, &link, std::slice::from_ref(&d)).await.unwrap().remove(0);
            assert!(t.lacks.is_empty(), "records about something else do not take back what is known of the door");
            d.config.as_object_mut().unwrap().extend(t.config);
            d.state.extend(t.state);
        }
        assert_eq!(*c.lock().unwrap(), ["state 5"], "its records did not change");
        assert_eq!((&d.state["lock"], &d.state["battery"]), (&json!(true), &json!(80)));
        // One that was deleted in the app stands before it.
        let sold = Device { key: "6".into(), ..d.clone() };
        let both = maker.read(&http, &link, &[sold, d.clone()]).await.unwrap();
        assert_eq!(both.iter().map(|t| (t.key.as_str(), t.online)).collect::<Vec<_>>(), [("6", false), ("5", true)]);
        maker.command(&http, &link, &d, "lock", &json!(false)).await.unwrap();
        // Its answer is lost because the question after it fails, so it is asked again.
        broken.store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(maker.read(&http, &link, std::slice::from_ref(&d)).await.unwrap_err().to_string(), BUSY);
        broken.store(false, std::sync::atomic::Ordering::Relaxed);
        for _ in 0..2 {
            maker.read(&http, &link, std::slice::from_ref(&d)).await.unwrap();
        }
        assert_eq!(c.lock().unwrap()[1..], ["unlock 5 a1", "state 5", "state 5"]);
        // While it stays open, it is asked for its records and its state, and for nothing else.
        d.state.insert("lock".into(), json!(false));
        let before = lists.load(std::sync::atomic::Ordering::Relaxed);
        maker.read(&http, &link, std::slice::from_ref(&d)).await.unwrap();
        assert_eq!((c.lock().unwrap().pop().unwrap().as_str(), lists.load(std::sync::atomic::Ordering::Relaxed)), ("state 5", before));
        assert!(maker.command(&http, &link, &d, "lock", &json!(false)).await.unwrap_err().to_string().contains("gateway"));
        assert!(maker.command(&http, &link, &d, "lock", &json!("false")).await.is_err() && c.lock().unwrap().len() == 5, "sent once");
        assert_eq!(maker.renew(&http, &link).await.unwrap_err().to_string(), "Check the name and the password of the TTLock app.");
        link.answers.insert("password".into(), json!("wrong"));
        assert!(maker.connect(&http, &link).await.err().unwrap().to_string().starts_with("Check the name"));
    }
}
