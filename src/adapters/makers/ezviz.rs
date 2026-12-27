//! EZVIZ cameras and doorbells through the maker's cloud: https://open.ys7.com/help/en/473 (access token) and the pages
//! 476 (devices and their state), 477 (arming), 475 (taking a picture), 480 (alarms) and 534 (live video) next to it.
//! EZVIZ would send alarms to an address on the internet, which a home does not have, so the hub asks for them.
use super::*;

const LOGIN: &str = "https://open.ezvizlife.com";
const SPENT: &str = "EZVIZ allows no more requests today, or the free plan of this account is over. Look at its console.";
const APART: &str = "The device is not connected to the internet right now.";
const LOCKED: &str =
    "This camera encrypts its pictures, so only the EZVIZ app can show them. Switch the encryption off in the app, in the settings of the camera.";
/// How long ago an alarm may be to still be news.
const NEWS: i64 = 180_000;

#[derive(Default)]
pub struct Ezviz {
    /// Instead of the maker's address, for the test.
    pub api: Option<String>,
    /// The alarms that were passed on already, by link.
    heard: Mutex<HashMap<String, HashSet<String>>>,
    /// Each picture costs one of a thousand a day, and several parts of the hub want one at the same time.
    taken: Taken,
}

fn result(mut answer: Value) -> Result<Value> {
    let code = answer["code"].as_str().map(String::from).unwrap_or_else(|| answer["code"].to_string());
    match code.as_str() {
        "200" => Ok(answer["data"].take()),
        "10002" => bail!(SIGN_IN),
        "10001" | "10017" | "10030" => bail!("EZVIZ does not accept these keys. Compare the AppKey and the Secret with its console."),
        "10005" => bail!("EZVIZ has frozen this application. Look at its console."),
        "10007" => bail!(SPENT),
        "10029" => bail!(BUSY),
        "20002" | "20014" | "20018" | "20032" => bail!("This device is not in the EZVIZ account of these keys."),
        "20006" | "20007" => bail!(APART),
        "20008" => bail!("The device did not answer EZVIZ in time. Try again."),
        "60017" => bail!("The camera could not take a picture. Try again."),
        "60019" => bail!(LOCKED),
        "60020" => bail!("This device does not support that."),
        _ => bail!("EZVIZ refused: {}", answer["msg"].as_str().unwrap_or("no reason given").chars().take(200).collect::<String>()),
    }
}

/// The token goes to the address EZVIZ names for the account's region, but nowhere else.
fn own(address: &str) -> bool {
    let url = reqwest::Url::parse(address).ok().filter(|u| u.scheme() == "https");
    url.is_some_and(|u| u.host_str().is_some_and(|h| [".ezvizlife.com", ".ezviz.com", ".ys7.com"].iter().any(|own| h.ends_with(own))))
}

/// EZVIZ writes the number of a channel as a number or as text.
fn channel(v: &Value) -> Option<i64> {
    v["channelNo"].as_i64().or_else(|| v["channelNo"].as_str()?.parse().ok())
}
fn key(v: &Value) -> Option<String> {
    Some(format!("{}:{}", v["deviceSerial"].as_str().filter(|id| plain(id))?, channel(v)?))
}

/// One camera; `alone`: it is a device of its own and not one of several on a recorder.
fn thing(camera: &Value, device: &Value, alone: bool) -> Option<Thing> {
    let named = |v: &Value| v.as_str().map(str::trim).filter(|n| !n.is_empty()).map(String::from);
    let (own, line) = (named(&device["deviceName"]), named(&camera["channelName"]));
    let name = if alone { own.or(line) } else { line.or(own) };
    let mut t = Thing::new(key(camera)?, name.unwrap_or_else(|| "EZVIZ".into()), "camera");
    t.model = named(&device["deviceType"]);
    t.online = camera["status"] == 1;
    t.can(Capability { kind: "stream".into(), ..Capability::number("stream", "") });
    t.can(Capability::bool("motion"));
    // Doorbells, door phones and door viewers, by the names of the models: nothing else tells them apart.
    let model = t.model.as_deref().unwrap_or_default().trim_start_matches("CS-");
    if ["DB", "EP", "HP", "DP", "CP4", "CP5", "CP7"].iter().any(|m| model.starts_with(m)) {
        t.can(Capability::bool("doorbell"));
    }
    // Alarm systems count further than this and have no camera. On a recorder it is one switch for all of its cameras.
    let armed = device["defence"].as_i64().filter(|n| alone && [0, 1].contains(n)).map(|n| n == 1);
    t.says(Capability { name: Some("Motion detection".into()), ..Capability::bool("detection").writable() }, json!(armed));
    if !alone {
        t.state.insert("detection".into(), Value::Null);
    }
    t.config = Map::from_iter([
        ("device".into(), camera["deviceSerial"].clone()),
        ("channel".into(), json!(channel(camera))),
        ("alone".into(), json!(alone)),
    ]);
    Some(t)
}

/// What the camera says about itself; numbers below zero mean that it does not know.
fn state(t: &mut Thing, said: &Value) {
    if let Some(n) = said["privacyStatus"].as_i64() {
        t.knows(Capability { name: Some("Privacy mode".into()), ..Capability::bool("privacy") }, json!([0, 1].contains(&n).then_some(n == 1)));
    }
    t.says(Capability::number("battery", "%"), json!(said["battryStatus"].as_i64().filter(|n| (1..=100).contains(n))));
}

fn label(alarm: &Value) -> Option<&'static str> {
    Some(match alarm["alarmType"].as_i64()? {
        // Infrared, motion, crossed line, intrusion, a crowd, loitering, running, entering and leaving a region.
        10000 | 10002 | 10010 | 10013 | 10014 | 10026..=10030 | 10033 | 10035 | 12000 => "motion",
        10015 => "person",
        10016 => "doorbell",
        _ => return None,
    })
}

/// What is new in a list of alarms. `heard` is what was in the one before: whatever leaves the list is too old to come back.
fn noticed(alarms: &Value, now: i64, heard: &mut HashSet<String>) -> Vec<Change> {
    let (mut out, mut ids) = (vec![], HashSet::new());
    for a in alarms.as_array().into_iter().flatten().take(50) {
        let (Some(id), Some(label), Some(key)) = (a["alarmId"].as_str(), label(a), key(a)) else { continue };
        let news = a["alarmTime"].as_i64().is_some_and(|at| now.saturating_sub(at) < NEWS);
        if news && ids.insert(id.to_string()) && !heard.contains(id) {
            out.push(Change::Saw { key, seen: Seen { by: "ezviz".into(), label, on: true, brief: true } });
        }
    }
    *heard = ids;
    out
}

impl Ezviz {
    async fn send(&self, http: &Client, link: &Link, path: &str, form: &[(&str, &str)]) -> Result<Value> {
        let form = [&[("accessToken", link.get("access"))], form].concat();
        result(json(http.post(format!("{}/api/lapp/{path}", link.get("api"))).form(&form)).await?)
    }
    /// About one camera.
    async fn ask(&self, http: &Client, link: &Link, path: &str, d: &Device, more: &[(&str, &str)]) -> Result<Value> {
        let id = d.config["device"].as_str().context(GONE)?;
        let channel = d.config["channel"].as_i64().context(GONE)?.to_string();
        self.send(http, link, path, &[&[("deviceSerial", id), ("channelNo", &channel)], more].concat()).await
    }
    async fn all(&self, http: &Client, link: &Link, path: &str) -> Result<Vec<Value>> {
        let mut all = vec![];
        for page in 0..10 {
            let mut said = self.send(http, link, path, &[("pageStart", &page.to_string()), ("pageSize", "50")]).await?;
            let some = said.as_array_mut().map(std::mem::take).unwrap_or_default();
            let last = some.len() < 50;
            all.extend(some);
            if last {
                break;
            }
        }
        Ok(all)
    }
    async fn cameras(&self, http: &Client, link: &Link, wanted: impl Fn(&str) -> bool) -> Result<Vec<Thing>> {
        let (cameras, devices) = tokio::try_join!(self.all(http, link, "camera/list"), self.all(http, link, "device/list"))?;
        let mut out = vec![];
        for c in &cameras {
            let same = |v: &&Value| v["deviceSerial"] == c["deviceSerial"];
            let device = devices.iter().find(same).unwrap_or(&Value::Null);
            let Some(mut t) = thing(c, device, cameras.iter().filter(same).count() == 1).filter(|t| wanted(&t.key)) else { continue };
            if t.online {
                let (id, channel) = (c["deviceSerial"].as_str().unwrap_or_default(), t.config["channel"].to_string());
                let said = self.send(http, link, "device/status/get", &[("deviceSerial", id), ("channel", &channel)]).await;
                // Trouble with the account ends the round; trouble with one device leaves the others alone.
                let said = match said {
                    Err(e) if [SPENT, BUSY].contains(&e.to_string().as_str()) => return Err(e),
                    other => lacking(other)?,
                };
                state(&mut t, &said);
            }
            out.push(t);
        }
        Ok(out)
    }
}

#[async_trait]
impl Maker for Ezviz {
    fn about(&self) -> About {
        About { id: "ezviz", name: "EZVIZ", cloud: true, kind: "camera", needs: vec![ask("app", "AppKey"), secret("secret", "Secret")], mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        self.renew(http, link).await.map(Step::Done)
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        let login = format!("{}/api/lapp/token/get", self.api.as_deref().unwrap_or(LOGIN));
        let said = result(json(http.post(login).form(&[("appKey", link.get("app")), ("appSecret", link.get("secret"))])).await?)?;
        let api = said["areaDomain"].as_str().map(|a| a.trim_end_matches('/')).filter(|a| own(a) || self.api.is_some());
        let left = said["expireTime"].as_i64().map(|until| until.saturating_sub(now_ms()) / 1000);
        let mut keys = tokens(&json!({"access_token": said["accessToken"], "expires_in": left}))?;
        keys.insert("api".into(), json!(api.context("EZVIZ did not say which region this account is in.")?));
        Ok(keys)
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        self.cameras(http, link, |_| true).await
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        self.cameras(http, link, |key| devices.iter().any(|d| d.key == key)).await
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        ensure!(cap == "detection", GONE);
        ensure!(d.config["alone"] != false, "This switch belongs to the whole recorder. Use the EZVIZ app.");
        let id = d.config["device"].as_str().context(GONE)?;
        self.send(http, link, "device/defence/set", &[("deviceSerial", id), ("isDefence", if value == true { "1" } else { "0" })]).await.map(drop)
    }
    async fn snapshot(&self, http: &Client, link: &Link, d: &Device) -> Result<Vec<u8>> {
        let taken = self.taken.lock().unwrap().entry(d.key.clone()).or_default().clone();
        let mut taken = taken.lock().await;
        if let Some((_, picture)) = taken.as_ref().filter(|(at, _)| now_ms() - at < 10_000) {
            return Ok(picture.clone());
        }
        let said = self.ask(http, link, "device/capture", d, &[]).await?;
        let url = said["picUrl"].as_str().filter(|u| u.starts_with("https://") || self.api.is_some()).context(SILENT)?;
        let picture = bytes(http.get(url)).await?;
        ensure!(picture.starts_with(&[0xff, 0xd8]), LOCKED);
        *taken = Some((now_ms(), picture.clone()));
        Ok(picture)
    }
    async fn video(&self, http: &Client, link: &Link, d: &Device, small: bool) -> Result<String> {
        ensure!(self.ask(http, link, "device/info", d, &[]).await?["isEncrypt"] != 1, LOCKED);
        // HLS, for as long as anybody watches in one go. Whoever has the address can watch too, so it does not live for long.
        let form = [("protocol", "2"), ("quality", if small { "2" } else { "1" }), ("expireTime", "43200")];
        let said = self.ask(http, link, "live/address/get", d, &form).await?;
        // Never a camera at home, whatever the cloud says: that has no name for which a certificate could vouch.
        let public = |u: &&str| reqwest::Url::parse(u).is_ok_and(|u| u.scheme() == "https" && u.domain().is_some());
        let url = said["url"].as_str().filter(|u| public(u) || self.api.is_some());
        Ok(url.context("live video is not available for this camera")?.into())
    }
    /// One question for the whole account, some 2,900 a day out of the 10,000 that are free.
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        loop {
            let now = now_ms();
            let window = [("startTime", &*(now - NEWS).to_string()), ("status", "2"), ("pageSize", "50")];
            let said = self.send(http, link, "alarm/list", &window).await?;
            let news = noticed(&said, now, self.heard.lock().unwrap().entry(link.id.clone()).or_default());
            for change in news {
                tx.send(change).await?;
            }
            sleep(Duration::from_secs(30)).await;
        }
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(300)
    }
}

#[cfg(test)]
mod tests {
    use super::{super::lifx::tests::added, *};
    use axum::{Form, Json, Router, extract::Path, routing::post};

    #[test]
    fn cameras_and_what_they_notice() {
        assert!(own("https://iusopen.ezvizlife.com") && own("https://ieuopen.ezviz.com/"));
        for other in ["http://iusopen.ezvizlife.com", "https://ezvizlife.com.example", "https://example.com/.ezviz.com", "https://127.0.0.1", ""] {
            assert!(!own(other), "{other}");
        }
        let camera = json!({"deviceSerial": "427734444", "channelNo": 1, "channelName": "C1(427734444)", "status": 1, "isEncrypt": 1});
        let device = json!({"deviceSerial": "427734444", "deviceName": "Yard", "deviceType": "CS-DB1", "status": 1, "defence": 1});
        let mut t = thing(&camera, &device, true).unwrap();
        state(&mut t, &json!({"privacyStatus": 0, "battryStatus": 82, "pirStatus": -2}));
        assert_eq!((t.key.as_str(), t.name.as_str(), t.kind.as_str(), t.online), ("427734444:1", "Yard", "camera", true));
        assert_eq!(t.caps.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["stream", "motion", "doorbell", "detection", "privacy", "battery"]);
        assert_eq!(Value::Object(t.state), json!({"detection": true, "privacy": false, "battery": 82}));
        // One of several on a recorder, about which nothing more is known.
        let mut t =
            thing(&json!({"deviceSerial": "R1", "channelNo": "3", "channelName": "Gate", "status": 0}), &json!({"defence": 1}), false).unwrap();
        state(&mut t, &json!({"privacyStatus": -2, "battryStatus": -1}));
        assert_eq!((t.key.as_str(), t.name.as_str(), t.online, t.caps.len()), ("R1:3", "Gate", false, 2));
        assert_eq!((&Value::Object(t.state.clone()), &t.config["alone"]), (&json!({"detection": null, "privacy": null}), &json!(false)));
        assert!(thing(&json!({"deviceSerial": "../x", "channelNo": 1}), &Value::Null, true).is_none());

        let now = 1_800_000_000_000;
        let alarm = |id: &str, kind: i64, ago: i64| json!({"alarmId": id, "alarmType": kind, "alarmTime": now - ago, "deviceSerial": "427734444", "channelNo": 1});
        let said = json!([
            alarm("1", 10002, 5_000),
            alarm("1", 10002, 5_000),
            alarm("2", 10016, 9_000),
            alarm("3", 10002, 900_000),
            alarm("4", 10032, 1_000),
            {}
        ]);
        let mut heard = HashSet::new();
        let labels = |list: Vec<Change>| list.into_iter().map(|c| if let Change::Saw { seen, .. } = c { seen.label } else { "" }).collect::<Vec<_>>();
        assert_eq!(labels(noticed(&said, now, &mut heard)), ["motion", "doorbell"]);
        assert_eq!(labels(noticed(&json!([alarm("5", 10000, 100), alarm("1", 10002, 5_000)]), now, &mut heard)), ["motion"], "once is enough");
    }

    #[tokio::test]
    async fn asks_the_region_of_the_account_and_keeps_locked_cameras_to_the_app() {
        let sent = Arc::new(Mutex::new(vec![]));
        let (log, server) = (sent.clone(), tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap());
        let base = format!("http://{}", server.local_addr().unwrap());
        let home = base.clone();
        let app = Router::new()
            .route("/shot.jpg", axum::routing::get(|| async { [0xff, 0xd8, 1, 2] }))
            .route("/locked.jpg", axum::routing::get(|| async { "hikencodepicture" }))
            .route(
                "/api/lapp/{*path}",
                post(|Path(path): Path<String>, Form(f): Form<HashMap<String, String>>| async move {
                    let is = |k: &str, v: &str| f.get(k).is_some_and(|x| x == v);
                    let data = match path.as_str() {
                        "token/get" if is("appKey", "K") && is("appSecret", "S") => json!({"accessToken": "at.1", "expireTime": now_ms() + 604_800_000, "areaDomain": home}),
                        "token/get" => return Json(json!({"code": "10030", "msg": "mismatched"})),
                        _ if !is("accessToken", "at.1") => return Json(json!({"code": "10002"})),
                        "camera/list" => json!([{"deviceSerial": "A1", "channelNo": 1, "status": 1}, {"deviceSerial": "B2", "channelNo": 1, "status": 1}, {"deviceSerial": "C3", "channelNo": 1, "status": 0}]),
                        "device/list" => json!([{"deviceSerial": "A1", "deviceName": "Yard", "defence": 0}]),
                        // Trouble with one camera leaves the others alone.
                        "device/status/get" if is("deviceSerial", "B2") => return Json(json!({"code": "20008"})),
                        "device/status/get" => json!({"privacyStatus": 1}),
                        "device/capture" if is("deviceSerial", "A1") && is("channelNo", "1") => json!({"picUrl": format!("{home}/shot.jpg")}),
                        "device/capture" => json!({"picUrl": format!("{home}/locked.jpg")}),
                        "device/info" => json!({"isEncrypt": is("deviceSerial", "B2") as u8}),
                        "live/address/get" if is("protocol", "2") => json!({"id": "5", "url": format!("https://x.ezvizlife.com/v3/openlive/A1_1_{}.m3u8?t=0", f["quality"])}),
                        _ => {
                            log.lock().unwrap().push((path, f["deviceSerial"].clone(), f["isDefence"].clone()));
                            Value::Null
                        }
                    };
                    Json(json!({"code": "200", "msg": "Operation succeeded!", "data": data}))
                }),
            );
        tokio::spawn(async move { axum::serve(server, app).await });
        let maker = Ezviz { api: Some(base.clone()), ..Default::default() };
        let (http, mut link) = (Client::new(), super::super::lifx::tests::link("", &[("app", "K"), ("secret", "wrong")]));
        assert!(maker.connect(&http, &link).await.err().unwrap().to_string().starts_with("EZVIZ does not accept these keys"));
        link.keys.insert("secret".into(), json!("S"));
        let Step::Done(keys) = maker.connect(&http, &link).await.unwrap() else { panic!() };
        assert_eq!((&keys["access"], &keys["api"]), (&json!("at.1"), &json!(base)));
        link.keys.extend(keys);

        let list = maker.list(&http, &link).await.unwrap();
        assert_eq!(
            list.iter().map(|t| (t.key.as_str(), t.online, t.state.get("privacy") == Some(&json!(true)))).collect::<Vec<_>>(),
            [("A1:1", true, true), ("B2:1", true, false), ("C3:1", false, false)]
        );
        let (yard, locked) = (added(&list[0]), added(&list[1]));
        assert_eq!(maker.read(&http, &link, std::slice::from_ref(&yard)).await.unwrap().len(), 1);
        assert_eq!(maker.snapshot(&http, &link, &yard).await.unwrap(), [0xff, 0xd8, 1, 2]);
        assert_eq!(maker.snapshot(&http, &link, &locked).await.unwrap_err().to_string(), LOCKED);
        assert_eq!(maker.video(&http, &link, &yard, true).await.unwrap(), "https://x.ezvizlife.com/v3/openlive/A1_1_2.m3u8?t=0");
        assert_eq!(maker.video(&http, &link, &locked, false).await.unwrap_err().to_string(), LOCKED);
        maker.command(&http, &link, &yard, "detection", &json!(true)).await.unwrap();
        assert_eq!(*sent.lock().unwrap(), [("device/defence/set".to_string(), "A1".to_string(), "1".to_string())]);
        link.keys.insert("access".into(), json!("old"));
        assert_eq!(maker.list(&http, &link).await.err().unwrap().to_string(), SIGN_IN);
    }

    #[tokio::test]
    async fn every_refusal_and_the_news() {
        use super::super::tests::maker;
        for (code, says) in [
            ("10005", "EZVIZ has frozen this application."),
            ("10007", SPENT),
            ("10029", BUSY),
            ("20002", "This device is not in the EZVIZ account of these keys."),
            ("20007", APART),
            ("60017", "The camera could not take a picture."),
            ("60019", LOCKED),
            ("60020", "This device does not support that."),
            ("77", "EZVIZ refused: odd"),
        ] {
            assert!(result(json!({"code": code, "msg": "odd"})).unwrap_err().to_string().starts_with(says), "{code}");
        }
        assert_eq!(result(json!([1])).unwrap_err().to_string(), "EZVIZ refused: no reason given");
        let (at, _) = maker(|_, q| match q {
            q if q.contains("device/list") && q.contains("pageStart=0") => {
                json!({"code": "200", "data": vec![json!({"deviceSerial": "A1", "deviceName": "Yard"}); 50]})
            }
            q if q.contains("camera/list") && q.contains("pageStart=1") => json!({"code": "200", "data": [{"deviceSerial": "A1", "channelNo": 51}]}),
            q if q.contains("camera/list") => {
                json!({"code": "200", "data": (1..=50).map(|n| json!({"deviceSerial": "A1", "channelNo": n, "status": 0})).collect::<Vec<_>>()})
            }
            q if q.contains("alarm/list") => {
                json!({"code": 200, "data": [{"alarmId": "1", "alarmType": 10015, "alarmTime": now_ms(), "deviceSerial": "A1", "channelNo": 1}]})
            }
            q if q.contains("live/address") => json!({"code": "200", "data": {"url": "rtsp://192.168.1.5/"}}),
            _ => json!({"code": "200", "data": null}),
        })
        .await;
        let ezviz = Ezviz { api: Some(at.clone()), ..Default::default() };
        let (http, link) = (Client::new(), super::super::lifx::tests::link("", &[("access", "at.1"), ("api", &at)]));
        let all = ezviz.list(&http, &link).await.unwrap();
        assert_eq!((all.len(), all[50].key.as_str()), (51, "A1:51"), "a recorder may have more than one page of cameras");
        let camera = added(&all[0]);
        assert!(ezviz.command(&http, &link, &camera, "privacy", &json!(true)).await.is_err());
        // Somebody is already waiting for one.
        let first = ezviz.taken.lock().unwrap().entry(camera.key.clone()).or_default().clone();
        let mut first = first.lock().await;
        let both = async {
            tokio::task::yield_now().await;
            *first = Some((now_ms(), vec![7]));
            drop(first);
        };
        let (picture, _) = tokio::join!(ezviz.snapshot(&http, &link, &camera), both);
        assert_eq!(picture.unwrap(), [7], "a picture costs one of a thousand a day");
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        tokio::select! {
            r = ezviz.listen(&http, &link, tx) => panic!("{r:?}"),
            said = rx.recv() => assert!(matches!(said, Some(Change::Saw { seen, .. }) if seen.label == "person")),
        }
    }
}
