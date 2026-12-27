use super::*;
use crate::{db::Db, hub::Event};
use axum::{
    Router,
    extract::Query,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post, put},
};
use std::sync::{
    Mutex as StdMutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use tokio::net::{TcpListener, UdpSocket};

/// A Reolink camera that knows one user, forgets its first session and has seen somebody press the bell.
#[derive(Clone, Default)]
struct Bell(Arc<StdMutex<Vec<String>>>);
impl Bell {
    fn answer(&self, q: &HashMap<String, String>, ask: Value) -> Value {
        let (cmd, mut sessions) = (q["cmd"].as_str(), self.0.lock().unwrap());
        let refuse = |code: i64| json!([{"cmd": cmd, "code": 1, "error": {"rspCode": code, "detail": "no"}}]);
        if cmd == "Login" {
            if ask[0]["param"]["User"]["password"] != "p@ss" {
                return refuse(-7);
            }
            let name = format!("t{}", sessions.len());
            sessions.push(name.clone());
            return json!([{"cmd": cmd, "code": 0, "value": {"Token": {"leaseTime": 3600, "name": name}}}]);
        }
        let known = q.get("token").and_then(|t| sessions.iter().position(|s| s == t));
        match (cmd, known) {
            (_, None) => refuse(-6),
            ("Logout", Some(i)) => {
                sessions[i] = "over".into();
                json!([{"cmd": cmd, "code": 0}])
            }
            ("GetEvents", Some(_)) if ask[0]["action"] == 0 => json!([{"cmd": cmd, "code": 0, "value": {"channel": 0,
                "ai": {"people": {"alarm_state": 0, "support": 1}}, "md": {"alarm_state": 0, "support": 1}, "visitor": {"alarm_state": 1, "support": 1}}}]),
            _ => refuse(-9),
        }
    }
    fn routes(&self) -> Router {
        let (a, b, c) = (self.clone(), self.clone(), self.clone());
        type Params = Query<HashMap<String, String>>;
        let picture = move |q: Params| async move {
            assert!(q["cmd"] == "Snap" && q["channel"] == "0" && !q["rs"].is_empty());
            let known = c.0.lock().unwrap().contains(&q["token"]);
            if known { JPEG_BYTES.into_response() } else { "[{}]".into_response() }
        };
        Router::new()
            .route(
                "/api.cgi",
                post(move |q: Params, axum::Json(ask): axum::Json<Value>| async move { axum::Json(a.answer(&q, ask)) })
                    .get(move |q: Params| async move { axum::Json(b.answer(&q, Value::Null)) }),
            )
            .route("/cgi-bin/api.cgi", get(picture))
    }
}

async fn serve(app: Router) -> String {
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", tcp.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(tcp, app).await.unwrap() });
    base
}

fn user(password: &str) -> Credentials {
    Credentials { username: "admin".into(), password: password.into() }
}

const JPEG_BYTES: &[u8] = b"\xff\xd8\xff\xe0\x00\x10JFIF\x00\x01\x01\x00\x00\x01\x00\x01\x00\x00\xff\xd9";

#[tokio::test]
async fn onvif_to_go2rtc_and_digest_snapshot() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = tcp.local_addr().unwrap();
    let base = format!("http://{address}");
    hub.save_settings(crate::settings::Settings { go2rtc_url: base.clone(), ..Default::default() }).unwrap();
    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let camera = Arc::new(Camera { target: Some(udp.local_addr().unwrap()), ..Default::default() });
    hub.add_adapter(camera.clone());
    let discovery = tokio::spawn(async move {
        let mut data = [0; 4096];
        let (size, from) = udp.recv_from(&mut data).await.unwrap();
        assert!(std::str::from_utf8(&data[..size]).unwrap().contains("NetworkVideoTransmitter"));
        let response = format!(
            r#"<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope" xmlns:d="http://schemas.xmlsoap.org/ws/2005/04/discovery"><s:Body><d:ProbeMatches><d:ProbeMatch>
        <d:XAddrs>http://192.0.2.1/onvif {base}/onvif</d:XAddrs></d:ProbeMatch></d:ProbeMatches></s:Body></s:Envelope>"#
        );
        udp.send_to(response.as_bytes(), from).await.unwrap();
    });
    let requests = Arc::new(AtomicUsize::new(0));
    let count = requests.clone();
    let streams = Arc::new(StdMutex::new(HashMap::new()));
    let (add, remove, known) = (streams.clone(), streams.clone(), streams.clone());
    type Params = Query<HashMap<String, String>>;
    let onvif = move |request: String| async move {
        assert!(request.contains("PasswordDigest") && request.contains("admin&amp;me") && !request.contains("p@ss"));
        let payload = if request.contains("<t:GetCapabilities>") {
            format!(
                "<tt:Capabilities><tt:Media><tt:XAddr>http://{address}/onvif</tt:XAddr></tt:Media><tt:Events><tt:XAddr>http://{address}/onvif</tt:XAddr></tt:Events></tt:Capabilities>"
            )
        } else if request.contains("<t:CreatePullPointSubscription>") {
            format!("<t:SubscriptionReference><a:Address>http://192.0.2.1:{}/onvif?sub=1</a:Address></t:SubscriptionReference>", address.port())
        } else if request.contains("<t:PullMessages>") {
            assert!(request.contains("onvif?sub=1</a:To>"));
            let topic = "tns1:RuleEngine/MyRuleDetector/PeopleDetect";
            let yes = r#"<tt:Data><tt:SimpleItem Name="State" Value="true"/></tt:Data>"#;
            // The other lens looks at the street.
            let car = |name: &str, lens: &str| {
                let from = format!(r#"<tt:Source><tt:SimpleItem Name="{name}" Value="{lens}"/></tt:Source>"#);
                format!("<w:NotificationMessage><w:Topic>tns1:RuleEngine/VehicleDetect</w:Topic>{from}{yes}</w:NotificationMessage>")
            };
            let cars = car("Source", "V2") + &car("VideoSourceConfigurationToken", "S-V2");
            format!("{cars}<w:NotificationMessage><w:Topic>{topic}</w:Topic>{yes}</w:NotificationMessage>")
        } else if request.contains("<t:GetProfiles>") {
            // The smallest one shows what another lens sees.
            [("lo", "V1", 640), ("other", "V2", 320), ("hi", "V1", 1920)]
                .into_iter()
                .map(|(token, lens, w)| {
                    format!(
                        r#"<trt:Profiles token="{token}"><tt:VideoSourceConfiguration token="S-{lens}"><tt:SourceToken>{lens}</tt:SourceToken></tt:VideoSourceConfiguration>
<tt:VideoEncoderConfiguration><tt:Resolution><tt:Width>{w}</tt:Width></tt:Resolution></tt:VideoEncoderConfiguration>
</trt:Profiles>"#
                    )
                })
                .collect()
        } else if request.contains("<t:GetStreamUri>") {
            let name = [("hi", "primary"), ("lo", "small"), ("other", "elsewhere")]
                .into_iter()
                .find_map(|(token, name)| request.contains(&format!(">{token}</t:ProfileToken>")).then_some(name))
                .unwrap();
            format!("<trt:MediaUri><tt:Uri>rtsp://{address}/{name}?a=1&amp;b=2</tt:Uri></trt:MediaUri>")
        } else {
            assert!(request.contains("<t:GetSnapshotUri>"));
            format!("<trt:MediaUri><tt:Uri>http://{address}/jpeg</tt:Uri></trt:MediaUri>")
        };
        format!(
            r#"<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope" xmlns:tt="http://www.onvif.org/ver10/schema" xmlns:trt="http://www.onvif.org/ver10/media/wsdl" xmlns:t="t" xmlns:a="a" xmlns:w="w"><s:Body>{payload}</s:Body></s:Envelope>"#
        )
    };
    let app = Bell::default()
        .routes()
        .route("/onvif", post(onvif))
        .route(
            "/jpeg",
            get(move |headers: HeaderMap| async move {
                count.fetch_add(1, Ordering::SeqCst);
                if headers.get("Authorization").is_some_and(|h| h.to_str().unwrap().starts_with("Digest ")) {
                    JPEG_BYTES.into_response()
                } else {
                    (StatusCode::UNAUTHORIZED, [("WWW-Authenticate", r#"Digest realm="camera", nonce="123", qop="auth""#)]).into_response()
                }
            }),
        )
        .route(
            "/api/streams",
            put(move |q: Params| async move {
                add.lock().unwrap().insert(q["name"].clone(), q["src"].clone());
            })
            .delete(move |q: Params| async move {
                remove.lock().unwrap().remove(&q["src"]);
            })
            .get(move || async move { axum::Json(json!(*known.lock().unwrap())) }),
        )
        .route("/api/frame.jpeg", get(|| async { JPEG_BYTES }))
        .route(
            "/api/webrtc",
            post(|q: Params, headers: HeaderMap, offer: String| async move {
                assert_eq!(headers["content-type"], "application/sdp");
                assert!(q["src"].starts_with("domochek_"));
                assert_eq!(offer, "v=0\r\ns=offer");
                "v=0\r\ns=answer"
            }),
        );
    let server = tokio::spawn(async move { axum::serve(tcp, app).await.unwrap() });
    let mut events = hub.events.subscribe();
    let session = crate::hub::new_id();
    hub.discover(session.clone(), "network", Some("camera".into())).unwrap();
    let candidate = timeout(Duration::from_secs(2), async {
        loop {
            if let Event::Candidate { candidate, .. } = events.recv().await.unwrap()
                && candidate.key != "camera:manual"
            {
                break candidate;
            }
        }
    })
    .await
    .unwrap();
    discovery.await.unwrap();
    let address = candidate.needs[0].value.clone().unwrap();
    let answers = Map::from_iter([("address".into(), address.into()), ("username".into(), "admin&me".into()), ("password".into(), "p@ss".into())]);
    let d = hub.add_device(&session, &candidate.key, None, None, answers).await.unwrap();
    assert!(!json!(d).to_string().contains("p@ss"));
    // Another one behind the same address, on a port of its own, is another camera.
    let mut beside = Url::parse(candidate.needs[0].value.as_deref().unwrap()).unwrap();
    assert_eq!(key_of(&hub, &beside), candidate.key);
    beside.set_port(Some(9)).unwrap();
    assert_eq!(key_of(&hub, &beside), format!("{}:9", candidate.key));
    let seen = async {
        while hub.device(&d.id).unwrap().state.get("person") != Some(&json!(true)) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(Duration::from_secs(5), seen).await.expect("the camera's events are heard");
    assert_eq!(hub.device(&d.id).unwrap().state.get("vehicle"), None, "what another lens sees is not in this picture");
    let rung = async {
        while hub.device(&d.id).unwrap().state.get("doorbell") != Some(&json!(true)) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(Duration::from_secs(5), rung).await.expect("the bell, which this camera does not tell over ONVIF");
    assert_eq!(hub.device(&d.id).unwrap().state["person"], true, "what comes over ONVIF is not asked for again");
    {
        let map = streams.lock().unwrap();
        assert_eq!(map.len(), 2);
        assert!(map[&stream_name(&d, false)].ends_with("/primary?a=1&b=2"));
        assert!(map[&stream_name(&d, true)].ends_with("/small?a=1&b=2"));
        assert!(map.values().all(|v| v.contains("p%40ss")));
    }
    assert_eq!(requests.swap(0, Ordering::SeqCst), 2, "tried once when it is added");
    let (a, b) = tokio::join!(camera.snapshot(&hub, &d), camera.snapshot(&hub, &d));
    assert_eq!(a.unwrap(), JPEG_BYTES);
    assert_eq!(b.unwrap(), JPEG_BYTES);
    assert_eq!(requests.load(Ordering::SeqCst), 2);
    // go2rtc has restarted and knows nothing any more.
    let before = std::mem::take(&mut *streams.lock().unwrap());
    assert_eq!(camera.webrtc(&hub, &d, "v=0\r\ns=offer".into()).await.unwrap(), "v=0\r\ns=answer");
    assert_eq!(*streams.lock().unwrap(), before);
    let mut fallback = d.clone();
    fallback.config["snapshot"] = Value::Null;
    assert_eq!(fetch(&hub, &fallback).await.unwrap(), JPEG_BYTES);
    withdraw(&hub, &fallback).await;
    hub.remove_device(&d.id).await.unwrap();
    assert!(streams.lock().unwrap().is_empty());
    server.abort();
}

#[tokio::test]
async fn basic_snapshot_rejects_non_jpeg_redirect_and_oversize() {
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = tcp.local_addr().unwrap();
    let app = Router::new()
        .route(
            "/picture",
            get(|h: HeaderMap| async move {
                if h.get("Authorization").is_some_and(|v| v == "Basic dTpw") {
                    JPEG_BYTES.into_response()
                } else {
                    (StatusCode::UNAUTHORIZED, [("WWW-Authenticate", "Basic realm=\"ipcam\"")]).into_response()
                }
            }),
        )
        .route("/bad", get(|| async { "<html>login</html>" }))
        .route("/large", get(|| async { vec![0u8; 5 * 1024 * 1024 + 1] }))
        .route("/redirect", get(|| async { axum::response::Redirect::temporary("/picture") }));
    let server = tokio::spawn(async move { axum::serve(tcp, app).await.unwrap() });
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    for path in ["picture", "bad", "large", "redirect"] {
        let answers = Map::from_iter([
            ("url".into(), format!("http://{addr}/{path}").into()),
            ("username".into(), "u".into()),
            ("password".into(), "p".into()),
        ]);
        assert_eq!(Camera::default().pair(&hub, candidate(None), answers).await.is_ok(), path == "picture");
    }
    server.abort();
}

#[test]
fn rejects_unsafe_sources() {
    for s in ["exec:run", "rtsp://other@host/path", "rtsp://host/stream#video=bad", "file:///etc/hosts"] {
        assert!(parse_url(s, &["rtsp", "http"]).is_err());
    }
    assert!(xml::parse(br#"<!DOCTYPE x SYSTEM "file:///etc/hosts"><x/>"#).is_err());
    assert!(xml::parse(b"<x>").is_err());
}

#[tokio::test]
async fn reolink_keeps_one_session() {
    let bell = Bell::default();
    let base = serve(bell.routes()).await;
    let refused = brands::find(vec![base.clone()], &user("wrong")).await.err().unwrap().to_string();
    assert_eq!(refused, REFUSED);
    let found = brands::find(vec![base], &user("p@ss")).await.unwrap().unwrap();
    assert_eq!((found.brand, found.model.as_deref()), ("reolink", Some("Reolink")));
    let (stream, sub, picture) = brands::addresses(&found).unwrap();
    assert_eq!((stream.as_str(), sub.unwrap().as_str(), picture), ("rtsp://127.0.0.1/Preview_01_main", "rtsp://127.0.0.1/Preview_01_sub", None));
    assert_eq!(*bell.0.lock().unwrap(), ["over"], "the first look leaves no session behind");

    let camera = Reolink::new(found.base, user("p@ss"), 1).unwrap();
    assert_eq!(camera.snapshot().await.unwrap(), JPEG_BYTES);
    assert_eq!(camera.snapshot().await.unwrap(), JPEG_BYTES);
    assert_eq!(*bell.0.lock().unwrap(), ["over", "t1"]);
    bell.0.lock().unwrap()[1] = "restarted".into();
    assert_eq!(camera.snapshot().await.unwrap(), JPEG_BYTES);
    camera.sign_out().await;
    assert_eq!(*bell.0.lock().unwrap(), ["over", "restarted", "over"]);
}

#[tokio::test]
async fn doorbird_is_found_heard_and_opens_the_door() {
    let opened = Arc::new(StdMutex::new(vec![]));
    let doors = opened.clone();
    let locked = |h: &HeaderMap| h.get("Authorization").is_none_or(|v| v != "Basic YWRtaW46cEBzcw==");
    let ask = || (StatusCode::UNAUTHORIZED, [("WWW-Authenticate", "Basic realm=\"DoorBird\"")]).into_response();
    let info = json!({"BHA": {"RETURNCODE": "1", "VERSION": [{"PRIMARY_MAC_ADDR": "1CCAE3700000", "RELAYS": ["1", "2", "gggaaa@1", "3&x=1"], "DEVICE-TYPE": "DoorBird D101"}]}});
    let app = Router::new()
        .route("/bha-api/info.cgi", get(move |h: HeaderMap| async move { if locked(&h) { ask() } else { axum::Json(info).into_response() } }))
        .route(
            "/bha-api/open-door.cgi",
            get(move |h: HeaderMap, uri: axum::http::Uri| async move {
                if locked(&h) {
                    return ask();
                }
                doors.lock().unwrap().push(uri.query().unwrap().to_string());
                StatusCode::OK.into_response()
            }),
        )
        .route(
            "/bha-api/monitor.cgi",
            get(move |h: HeaderMap| async move {
                if locked(&h) {
                    return ask();
                }
                let parts = ["--ioboundary\r\nContent-Type: text/plain\r\n\r\ndoor", "bell:", "H"].map(Ok::<_, std::io::Error>);
                // The next part never comes, but the bell has rung.
                let body = futures_util::StreamExt::chain(futures_util::stream::iter(parts), futures_util::stream::pending());
                ([("Content-Type", "multipart/x-mixed-replace; boundary=--ioboundary")], axum::body::Body::from_stream(body)).into_response()
            }),
        );
    let base = serve(app).await;
    assert_eq!(brands::find(vec![base.clone()], &user("wrong")).await.err().unwrap().to_string(), REFUSED);
    assert!(brands::find(vec!["http://127.0.0.1:1".into()], &user("p@ss")).await.is_err(), "nobody is there");
    let found = brands::find(vec!["http://127.0.0.1:1".into(), base], &user("p@ss")).await.unwrap().unwrap();
    assert_eq!((found.brand, found.model.as_deref()), ("doorbird", Some("DoorBird D101")));
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let d = json!({"id": "door", "name": "Door", "key": "door", "kind": "camera", "adapter": "camera", "state": {}, "capabilities": brands::doors(&found.relays),
        "config": {"stream": "rtsp://127.0.0.1/mpeg/media.amp", "brand": found.brand, "base": found.base.as_str(), "relays": found.relays, "credentials": user("p@ss")}});
    let d: Device = serde_json::from_value(d).unwrap();
    hub.insert_for_test(d.clone());
    let camera = Arc::new(Camera::default());
    hub.add_adapter(camera.clone());
    let rung = async {
        while hub.device("door").unwrap().state.get("doorbell") != Some(&json!(true)) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(Duration::from_secs(5), rung).await.expect("the bell is heard");
    for (cap, value) in [("action", "open"), ("action_3", "press")] {
        hub.command("door", cap, json!(value)).await.unwrap();
    }
    assert!(hub.command("door", "action_4", json!("press")).await.is_err() && camera.command(&hub, &d, "stream", &json!("open")).await.is_err());
    assert_eq!(*opened.lock().unwrap(), ["r=1", "r=gggaaa@1"]);
}

#[test]
fn channels_of_recorders() {
    for (stream, expected) in [
        ("rtsp://h/cam/realmonitor?channel=3&subtype=0", 3),
        ("rtsp://h/Streaming/Channels/201?transportmode=unicast", 2),
        ("rtsp://h/Preview_04_main", 4),
        ("rtsp://h//h264Preview_02_main", 2),
        ("rtsp://h/live", 1),
        ("rtsp://h/stream1?channel=0", 1),
    ] {
        let d = json!({"id": "", "name": "", "kind": "camera", "adapter": "camera", "capabilities": [], "config": {"stream": stream}});
        assert_eq!(brands::channel(&serde_json::from_value(d).unwrap()), expected, "{stream}");
    }
}

type Params = Query<HashMap<String, String>>;

/// What the hub knows of a camera that it has connected.
fn connected(hub: &Hub, config: Value) -> Device {
    let d =
        json!({"id": "cam", "name": "Yard", "key": "cam", "kind": "camera", "adapter": "camera", "state": {}, "capabilities": [], "config": config});
    let d: Device = serde_json::from_value(d).unwrap();
    hub.insert_for_test(d.clone());
    d
}
async fn until(what: impl Fn() -> bool) {
    let wait = async {
        while !what() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(Duration::from_secs(5), wait).await.expect("it never happened")
}

#[tokio::test]
async fn an_older_reolink_is_asked_for_movement_and_people_one_by_one() {
    let (logins, gone) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
    let (count, left) = (logins.clone(), gone.clone());
    let app = Router::new().route(
        "/api.cgi",
        post(move |q: Params| async move {
            let (cmd, first) = (q["cmd"].as_str(), q.get("token").is_some_and(|t| t == "t0"));
            let there = i32::from(!left.load(Ordering::SeqCst));
            let says = |value: Value| axum::Json(json!([{"cmd": cmd, "code": 0, "value": value}]));
            let refuses = |code: i64| axum::Json(json!([{"cmd": cmd, "code": 1, "error": {"rspCode": code}}]));
            match cmd {
                "Login" => says(json!({"Token": {"leaseTime": 3600, "name": format!("t{}", count.fetch_add(1, Ordering::SeqCst))}})),
                // It has been restarted in the meantime and has forgotten the first session.
                "GetMdState" if first => refuses(-6),
                "GetMdState" => says(json!({"state": 1})),
                "GetAiState" => {
                    says(json!({"channel": 0, "people": {"alarm_state": there, "support": 1}, "vehicle": {"alarm_state": 1, "support": 1}}))
                }
                _ => refuses(-9),
            }
        }),
    );
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let d = connected(&hub, Value::Null);
    let camera = Reolink::new(Url::parse(&serve(app).await).unwrap(), user("p@ss"), 1).unwrap();
    let (sight, heard) = (Sight::new(&hub, std::slice::from_ref(&d)), StdMutex::new(HashSet::from(["vehicle"])));
    let sees = |what: &str| hub.device("cam").unwrap().state.get(what) == Some(&json!(true));
    tokio::select! {
        end = camera.watch(&sight, &d, &heard) => panic!("{end:?}"),
        _ = until(|| sees("motion") && sees("person")) => {}
    }
    assert!(!sees("vehicle"), "ONVIF tells that already");
    // ONVIF takes over while somebody is there, and says itself when they have gone.
    let onvif = |on| sight.says("cam", sight::Seen { by: "topic".into(), label: "person", on, brief: false });
    heard.lock().unwrap().insert("person");
    onvif(true);
    gone.store(true, Ordering::SeqCst);
    onvif(false);
    tokio::select! {
        end = camera.watch(&sight, &d, &heard) => panic!("{end:?}"),
        _ = until(|| !sees("person")) => {}
    }
    assert_eq!(logins.load(Ordering::SeqCst), 2);

    // With too many programs signed in the owner has to do something, and is told what.
    let full = Router::new().route("/api.cgi", post(|| async { axum::Json(json!([{"cmd": "Login", "code": 1, "error": {"rspCode": -5}}])) }));
    let camera = Reolink::new(Url::parse(&serve(full).await).unwrap(), user("p@ss"), 1).unwrap();
    assert!(camera.sign_in().await.unwrap_err().to_string().starts_with("Too many programs"));
    assert!(camera.watch(&sight, &d, &heard).await.is_err() && camera.snapshot().await.is_err());
}

#[tokio::test]
async fn dahua_and_hikvision_are_found_and_heard() {
    let alert = "<EventNotificationAlert><channelID>1</channelID><eventType>VMD</eventType><eventState>active</eventState></EventNotificationAlert>";
    for (brand, path, says, video, picture) in [
        (
            "dahua",
            "/cgi-bin/eventManager.cgi",
            "Code=VideoMotion;action=Start;index=0\r\n",
            "/cam/realmonitor?channel=1&subtype=0",
            "/cgi-bin/snapshot.cgi?channel=1&type=0",
        ),
        ("hikvision", "/ISAPI/Event/notification/alertStream", alert, "/streaming/channels/101", "/ISAPI/Streaming/channels/101/picture"),
    ] {
        let app = Router::new().route(path, get(move || async move { ([("Content-Type", "multipart/x-mixed-replace; boundary=b")], says) }));
        let base = serve(app).await;
        let found = brands::find(vec![base.clone()], &user("p@ss")).await.unwrap().unwrap();
        assert_eq!(found.brand, brand);
        let (stream, _, shot) = brands::addresses(&found).unwrap();
        assert_eq!((stream.as_str(), shot.unwrap().as_str()), (&*format!("rtsp://127.0.0.1{video}"), &*format!("{base}{picture}")));
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let d = connected(&hub, json!({"brand": brand, "base": base, "stream": stream.as_str(), "credentials": user("p@ss")}));
        let sight = Sight::new(&hub, std::slice::from_ref(&d));
        assert!(brands::listen(&sight, &d).await.unwrap_err().to_string().contains("closed the connection"));
        assert_eq!(hub.device("cam").unwrap().state["motion"], true, "{brand}");
    }
    // A web page is no camera, and one of an unknown maker needs the address of its video.
    let page = serve(Router::new().fallback(|| async { "<html>hello</html>" })).await;
    assert!(brands::find(vec![page.clone()], &user("p@ss")).await.unwrap().is_none());
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let answers = Map::from_iter([("url".into(), json!(page)), ("username".into(), json!("u")), ("password".into(), json!("p"))]);
    assert_eq!(Camera::default().pair(&hub, candidate(None), answers).await.err().unwrap().to_string(), UNKNOWN);
}

/// A go2rtc and the names of the streams it knows.
async fn go2rtc() -> (String, Arc<StdMutex<HashSet<String>>>) {
    let streams = Arc::new(StdMutex::new(HashSet::new()));
    let (add, remove, all) = (streams.clone(), streams.clone(), streams.clone());
    let app = Router::new()
        .route(
            "/api/streams",
            put(move |q: Params| async move {
                add.lock().unwrap().insert(q["name"].clone());
            })
            .delete(move |q: Params| async move {
                remove.lock().unwrap().remove(&q["src"]);
            })
            .get(move || async move { axum::Json(all.lock().unwrap().iter().map(|n| (n.clone(), json!({}))).collect::<Map<_, _>>()) }),
        )
        .route("/api/stream.mp4", get(|q: Params| async move { format!("{} s of {}", q["duration"], q["src"]) }));
    (serve(app).await, streams)
}

#[tokio::test]
async fn a_camera_moves_with_the_video_server_and_is_recorded_there() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let ((first, before), (second, after)) = (go2rtc().await, go2rtc().await);
    let settings = |url: &str| crate::settings::Settings { go2rtc_url: url.into(), ..Default::default() };
    hub.save_settings(settings(&first)).unwrap();
    let video = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("rtsp://{}", video.local_addr().unwrap());
    let d = connected(&hub, json!({"stream": format!("{at}/main"), "sub": format!("{at}/small"), "credentials": user("p@ss")}));
    let camera = Arc::new(Camera::default());
    camera.attach(&hub, &d).await.unwrap();
    assert_eq!(*before.lock().unwrap(), HashSet::from([stream_name(&d, false), stream_name(&d, true)]));
    hub.save_settings(settings(&second)).unwrap();
    until(|| after.lock().unwrap().len() == 2 && before.lock().unwrap().is_empty()).await;
    assert!(hub.device("cam").unwrap().online, "somebody answers where its video is");
    let clip = camera.clip(&hub, &d, 7).await.unwrap();
    assert_eq!(String::from_utf8(clip).unwrap(), format!("7 s of {}", stream_name(&d, true)), "the small one spares the disk");
    // The server has started again, and only the big one could be told to it.
    after.lock().unwrap().remove(&stream_name(&d, true));
    camera.clip(&hub, &d, 7).await.unwrap();
    assert_eq!(after.lock().unwrap().len(), 2);
    camera.detach(&hub, &d).await;
    assert!(after.lock().unwrap().is_empty() && camera.tasks.lock().await.is_empty());
    let still = Device { config: json!({"snapshot": "http://127.0.0.1/a.jpg", "credentials": user("")}), ..d };
    for refused in [camera.clip(&hub, &still, 7).await.map(drop), camera.webrtc(&hub, &still, "v=0".into()).await.map(drop)] {
        assert_eq!(refused.unwrap_err().to_string(), "Add an RTSP stream to use live video.");
    }
}

#[tokio::test(start_paused = true)]
async fn what_was_seen_before_a_restart_fades_on_a_camera_that_tells_nothing() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let bool = |id: &str| json!({"id": id, "type": "bool"});
    let d = json!({"id": "cam", "name": "Cam", "key": "cam", "kind": "camera", "adapter": "camera", "capabilities": [bool("person"), bool("motion")],
        "state": {"person": true, "motion": true}});
    let d = Device { config: json!({"stream": "rtsp://127.0.0.1/x"}), ..serde_json::from_value(d).unwrap() };
    hub.insert_for_test(d.clone());
    let _ = timeout(Duration::from_secs(15), watch(hub.clone(), d, None)).await;
    assert_eq!(Value::Object(hub.device("cam").unwrap().state), json!({"person": false, "motion": false}));
}
