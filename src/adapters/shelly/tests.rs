use super::*;
use crate::{db::Db, hub::Event};
use axum::{
    Json, Router,
    http::{HeaderMap, Uri},
    response::{IntoResponse, Response},
    routing::get,
};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

#[test]
fn channels_and_counters() {
    let legacy = Status::parse(
        &json!({"relays":[{"ison":true},{"ison":false}],
            "meters":[{"power":3.1,"total":60000},{"power":0,"total":30000}]}),
        false,
    )
    .unwrap();
    assert_eq!(legacy.state["energy"], 1.);
    assert_eq!(legacy.state["energy_2"], 0.5);
    assert_eq!(legacy.state["on_2"], false);
    assert_eq!(legacy.controls["on_2"]["id"], 1);
    assert!(legacy.caps.iter().all(|c| c.name.is_some()));
    let bulb =
        Status::parse(&json!({"lights":[{"mode":"color","red":255,"green":127,"blue":0,"temp":5406,"gain":100,"brightness":90,"ison":true}]}), false)
            .unwrap();
    assert_eq!(bulb.state["color"], "#ff7f00");
    assert_eq!((&bulb.state["brightness"], &bulb.state["color_temp"]), (&json!(100), &Value::Null));
    let white = json!({"lights":[{"mode":"white","red":255,"green":0,"blue":0,"temp":4000,"gain":100,"brightness":90,"ison":true}]});
    let white = Status::parse(&white, false).unwrap();
    assert_eq!((&white.state["color"], &white.state["color_temp"], &white.state["brightness"]), (&Value::Null, &json!(4000), &json!(90)));
    assert!(white.controls.contains_key("color"), "it can be coloured again");
    let config = json!({"host":"192.168.1.1","gen2":false,"controls":bulb.controls});
    assert_eq!(control_url(&config, "color", &json!("#00ff00")).unwrap().query(), Some("turn=on&mode=color&red=0&green=255&blue=0&white=0"));
    let strip = json!({"lights":[{"mode":"color","red":0,"green":0,"blue":0,"white":255,"gain":100,"ison":true}]});
    assert_eq!(Status::parse(&strip, false).unwrap().state["color"], "#ffffff", "only its white LEDs shine");
    let invalid = json!({"emeters":[{"power":5,"total":1000},{"power":0,"total":0,"is_valid":false}]});
    assert_eq!(
        Status::parse(&invalid, false).unwrap().state.keys().collect::<Vec<_>>(),
        ["energy", "power"],
        "zeros of a meter that is starting are no numbers"
    );
    let em = Status::parse(&json!({"emeters":[{"power":-80.1,"voltage":230,"total":1000,"total_returned":500}]}), false).unwrap();
    assert_eq!(em.state["energy_export"], 0.5);
    let plus = Status::parse(
        &json!({
            "em:0":{"a_voltage":220.8,"b_voltage":221.1,"c_voltage":224.2,"total_act_power":300.5},
            "emdata:0":{"total_act":3200,"total_act_ret":500}
        }),
        true,
    )
    .unwrap();
    assert_eq!(plus.state["power"], 300.5);
    assert_eq!(plus.state["voltage_3"], 224.2);
    assert_eq!(plus.state["energy"], 3.2);
    let plus = Status::parse(
        &json!({"em1:0":{"act_power":123.4,"current":1.1},"em1data:0":{"total_act_energy":1200,"total_act_ret_energy":25},
            "pm1:1":{"apower":8,"aenergy":{"total":3020}}}),
        true,
    )
    .unwrap();
    assert_eq!(plus.state["energy"], 1.2);
    assert_eq!(plus.state["energy_2"], 3.02);
    assert_eq!(plus.state["power_2"], 8);
    let s = Status::parse(&json!({"light:0":{"output":false,"brightness":60},"cover:1":{"current_pos":50,"state":"stopped"}}), true).unwrap();
    let config = json!({"host":"192.168.1.1","gen2":true,"controls":s.controls});
    assert_eq!(control_url(&config, "brightness", &json!(25)).unwrap().as_str(), "http://192.168.1.1/rpc/Light.Set?id=0&on=true&brightness=25");
    assert_eq!(control_url(&config, "brightness", &json!(0)).unwrap().as_str(), "http://192.168.1.1/rpc/Light.Set?id=0&on=false");
    assert_eq!(s.state["status_2"], "stopped");
    assert!(!s.state.contains_key("action_2"));
    assert_eq!(control_url(&config, "action_2", &json!("open")).unwrap().as_str(), "http://192.168.1.1/rpc/Cover.Open?id=1");
    assert_eq!(control_url(&config, "position_2", &json!(40)).unwrap().as_str(), "http://192.168.1.1/rpc/Cover.GoToPosition?id=1&pos=40");
    for bad in ["", "user:pass@host", "host/path", "host?cmd=x", "https://host", "bad:port", "bad:999999"] {
        assert!(base(bad).is_err(), "{bad}")
    }
}
#[test]
fn what_lamps_and_shutters_of_both_generations_are_told() {
    let config = |status: Value, gen2: bool| json!({"host":"192.168.1.1","gen2":gen2,"controls":Status::parse(&status, gen2).unwrap().controls});
    let colored = config(json!({"lights":[{"mode":"color","red":255,"green":127,"blue":0,"temp":5406,"gain":100,"ison":true}]}), false);
    let white = config(json!({"lights":[{"mode":"white","temp":3000,"brightness":40,"ison":true}]}), false);
    let relay = config(json!({"relays":[{"ison":true}]}), false);
    let shutter = config(json!({"switch:0":{"output":true},"cover:0":{"state":"calibrating","current_pos":10}}), true);
    let roller = |state: &str, at: u32, knows: bool| {
        let status = json!({"relays":[{"ison":true},{"ison":false}],"rollers":[{"state":state,"current_pos":at,"positioning":knows}],"meters":[{"power":0,"total":60000}]});
        Status::parse(&status, false).unwrap().state
    };
    let is = |state: &str, at: u32| json!({"status": state, "position": at as f64, "power": 0, "energy": 1.0});
    for (state, at, now) in [("stop", 50, "stopped"), ("stop", 0, "closed"), ("stop", 100, "open"), ("open", 20, "opening"), ("close", 20, "closing")]
    {
        assert_eq!(Value::Object(roller(state, at, true)), is(now, at), "{state} {at}");
    }
    assert_eq!(roller("stop", 101, false).get("position"), None);
    let first = config(json!({"rollers":[{"state":"stop","current_pos":50,"positioning":true}]}), false);
    for (config, cap, value, sent) in [
        (&colored, "on", json!(false), "light/0?turn=off"),
        (&colored, "brightness", json!(49.6), "light/0?turn=on&gain=50&brightness=50"),
        (&colored, "color_temp", json!(3000), "light/0?turn=on&mode=white&temp=3000"),
        (&white, "brightness", json!(50), "light/0?turn=on&brightness=50"),
        (&white, "brightness", json!(0), "light/0?turn=off"),
        (&white, "color_temp", json!(2700), "light/0?turn=on&temp=2700"),
        (&relay, "on", json!(false), "relay/0?turn=off"),
        (&shutter, "on", json!(false), "rpc/Switch.Set?id=0&on=false"),
        (&first, "action", json!("open"), "roller/0?go=open"),
        (&first, "action", json!("stop"), "roller/0?go=stop"),
        (&first, "position", json!(40), "roller/0?go=to_pos&roller_pos=40"),
        (&shutter, "action", json!("close"), "rpc/Cover.Close?id=0"),
        (&shutter, "action", json!("stop"), "rpc/Cover.Stop?id=0"),
    ] {
        assert_eq!(control_url(config, cap, &value).unwrap().as_str(), format!("http://192.168.1.1/{sent}"));
    }
    assert!(control_url(&relay, "brightness", &json!(1)).is_err() && control_url(&colored, "color", &json!("reddish")).is_err());
    assert_eq!(Status::parse(&json!({"cover:0":{"state":"calibrating"}}), true).unwrap().state["status"], "stopped");
    for nothing in [json!({"sys":{},"switch:999":{"output":true},"switch:x":{"output":true}}), json!({}), json!([])] {
        assert!(Status::parse(&nothing, true).is_err());
    }
    let named = |model: &str, caps: &[&str]| kind(model, &caps.iter().map(|c| Capability::number(c, "")).collect::<Vec<_>>());
    for (model, caps, what) in [
        ("Shelly Plus 2PM", &["position", "on"][..], "cover"),
        ("Shelly Plus 2PM", &["status", "action", "power"], "cover"),
        ("SHBLB-1", &["on"], "light"),
        ("SHPLG-S", &["on", "power"], "plug"),
        ("Shelly Pro 3EM", &["power"], "meter"),
        ("shellyem3-1 SHEM-3", &["on", "power", "energy"], "meter"),
        ("shellyproem50-1 SPEM-002CEBEU50", &["on", "power", "energy"], "meter"),
        ("Shelly Uni", &[], "switch"),
    ] {
        assert_eq!(named(model, caps), what);
    }
    // Before it is asked what it can do only its own names count, and not what somebody calls it.
    for (id, name, model, what) in [
        ("shellyplus1pm-84fd276ed988", Value::Null, "SNSW-001P16EU", "other"),
        ("shellyplus1-84fd276ed988", json!("Basement light"), "SNSW-001X16EU", "other"),
        ("shellyplugsg3-84fd276ed988", json!("Fridge"), "S3PL-00112EU", "plug"),
        ("shellypro3em-84fd276ed988", json!("Mains"), "SPEM-003CEBEU", "meter"),
    ] {
        let info = json!({"id": id, "mac": "84FD276ED988", "name": name, "gen": 2, "model": model});
        assert_eq!(candidate("192.168.1.1", "", Some(&info)).unwrap().kind, what, "{id}");
    }
}

#[tokio::test]
async fn an_answer_that_is_no_shelly_is_refused_with_a_reason() {
    let answer = |uri: Uri| async move {
        let (status, body) = match uri.path() {
            "/refused" => (403, "{}".to_string()),
            "/broken" => (500, "{}".into()),
            "/words" => (200, "hello".into()),
            "/list" => (200, "[]".into()),
            "/error" => (200, r#"{"error":"no such method"}"#.into()),
            "/long" => (200, " ".repeat(300 * 1024)),
            "/shelly" => (200, r#"{"mac":"../../x"}"#.into()),
            _ => (401, String::new()),
        };
        Response::builder().status(status).header(header::WWW_AUTHENTICATE, "Digest qop=\"auth\"").body(axum::body::Body::from(body)).unwrap()
    };
    let at = crate::adapters::makers::tests::served(Router::new().fallback(get(answer))).await;
    let (http, host) = (client().unwrap(), at.strip_prefix("http://").unwrap());
    for (path, password, says) in [
        ("refused", "pw", AUTH),
        ("broken", "", CONNECT),
        ("words", "", CONNECT),
        ("list", "", "configuration"),
        ("error", "", "configuration"),
        ("long", "", "size"),
        ("locked", "", AUTH),
        // Its question lacks what an answer needs: the password does not go out in another way.
        ("locked", "pw", AUTH),
    ] {
        let e = super::get(&http, format!("{at}/{path}").parse().unwrap(), true, password).await.unwrap_err().to_string();
        assert!(e.contains(says), "{path}: {e}");
    }
    assert_eq!(identify(&http, host).await.unwrap_err().to_string(), CONNECT);
    let url = Url::parse("http://192.168.1.1/rpc/x").unwrap();
    for challenge in ["Basic realm=\"x\"", "Digest realm=\"x\", nonce=\"1\", qop=\"auth\", algorithm=MD5", "Digest realm=\"a\"b\"", "Digest"] {
        assert!(digest(challenge, &url, "pw").is_none(), "{challenge}");
    }
}

#[tokio::test]
async fn what_announces_itself_is_found_and_added_without_an_address() {
    let answer = |uri: Uri| async move {
        Json(match uri.path() {
            "/shelly" => json!({"id":"shellyplusi4-aabbccddeeff","mac":"AABBCCDDEEFF","gen":2,"name":"Hall"}),
            _ => json!({"switch:0":{"output":false}}),
        })
    };
    let at = crate::adapters::makers::tests::served(Router::new().fallback(get(answer))).await;
    let host = at.strip_prefix("http://").unwrap().to_string();
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let a = Shelly::default();
    a.addresses.send_replace(Addresses::from([("shelly-x._shelly._tcp.local.".into(), host.clone()), ("gone".into(), "127.0.0.1:1".into())]));
    let (tx, mut found) = tokio::sync::mpsc::channel::<Candidate>(8);
    let search = async {
        assert_eq!(found.recv().await.unwrap().key, MANUAL);
        found.recv().await.unwrap()
    };
    let c = tokio::select! {
        c = search => c,
        _ = a.discover(&hub, Some("switch"), tx) => panic!(),
    };
    assert_eq!((c.key.as_str(), c.name.as_str(), c.detail.as_deref()), ("shelly:aabbccddeeff", "Hall", Some(&*host)));
    assert_eq!((c.needs[0].id.as_str(), c.needs[0].value.as_deref()), ("host", Some(&*host)));
    let c = a.pair(&hub, c, Map::new()).await.unwrap();
    assert!(c.needs.is_empty() && c.capabilities[0].id == "on" && c.config["mdns"] == "shelly-x._shelly._tcp.local.");
    // Whoever looks for a camera is not shown a relay.
    let (tx, mut found) = tokio::sync::mpsc::channel(8);
    a.discover(&hub, Some("camera"), tx).await.unwrap();
    assert!(found.recv().await.is_none());
}

#[tokio::test(start_paused = true)]
async fn one_that_is_silent_three_times_is_gone() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let a = Shelly::default();
    let d =
        json!({"id":"s","name":"Relay","key":"shelly:aabbccddeeff","kind":"switch","adapter":"shelly","capabilities":[],"state":{},"online":true});
    let d = Device { config: json!({"host":"127.0.0.1:1","gen2":true}), online: true, ..serde_json::from_value(d).unwrap() };
    hub.insert_for_test(d.clone());
    a.attach(&hub, &d).await.unwrap();
    tokio::time::sleep(Duration::from_secs(8)).await;
    assert!(hub.device("s").unwrap().online, "a single lost question is no reason");
    tokio::time::sleep(Duration::from_secs(12)).await;
    assert!(!hub.device("s").unwrap().online);
}

#[tokio::test]
async fn a_shutter_that_is_calibrated_later_learns_its_position() {
    let place = Arc::new(std::sync::Mutex::new(Value::Null));
    let now = place.clone();
    let app = Router::new().fallback(get(move |uri: Uri| async move {
        Json(match uri.path() {
            "/shelly" => json!({"id":"shelly2pm-aabbccddeeff","mac":"AABBCCDDEEFF","gen":2,"model":"SNSW-102P16EU"}),
            _ => json!({"cover:0":{"state":"stopped","apower":0.0,"current_pos":*now.lock().unwrap()}}),
        })
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = listener.local_addr().unwrap().to_string();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let http = client().unwrap();
    let c = candidate(&host, "", Some(&identify(&http, &host).await.unwrap())).unwrap();
    let c = Shelly::default().pair(&hub, c, Map::new()).await.unwrap();
    let ids = |caps: &[Capability]| caps.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&c.capabilities), ["status", "action", "power"]);
    let d = json!({"id":"s","name":"Blind","key":c.key,"kind":"meter","adapter":"shelly","capabilities":c.capabilities,"state":{}});
    hub.insert_for_test(Device { config: c.config, ..serde_json::from_value(d).unwrap() });
    for (said, shown) in [(Value::Null, None), (json!(40), Some(json!(40.0))), (Value::Null, None)] {
        *place.lock().unwrap() = said;
        poll(&hub, &http, &hub.device("s").unwrap(), &Addresses::new()).await.unwrap();
        assert_eq!(hub.device("s").unwrap().state.get("position"), shown.as_ref());
    }
    let d = hub.device("s").unwrap();
    assert_eq!((d.kind.as_str(), ids(&d.capabilities)), ("cover", ["status", "action", "power", "position"].map(String::from).to_vec()));
    assert_eq!(control_url(&d.config, "position", &json!(30)).unwrap().path(), "/rpc/Cover.GoToPosition");
}

#[tokio::test]
async fn two_relays_that_became_a_shutter_are_no_switches_any_more() {
    let turned = Arc::new(AtomicBool::new(false));
    let now = turned.clone();
    let relays = json!([{"ison":true},{"ison":false}]);
    let app = Router::new().fallback(get(move |uri: Uri| async move {
        Json(match (uri.path(), now.load(std::sync::atomic::Ordering::SeqCst)) {
            ("/shelly", _) => json!({"type":"SHSW-25","mac":"AABBCCDDEEFF"}),
            (_, false) => json!({"relays":relays,"meters":[{"power":3.0,"total":60}]}),
            _ => json!({"relays":relays,"rollers":[{"state":"stop","current_pos":40,"positioning":true}],"meters":[{"power":3.0,"total":60}]}),
        })
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = listener.local_addr().unwrap().to_string();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let http = client().unwrap();
    let c = candidate(&host, "", Some(&identify(&http, &host).await.unwrap())).unwrap();
    let c = Shelly::default().pair(&hub, c, Map::new()).await.unwrap();
    let d = json!({"id":"s","name":"Blind","key":c.key,"kind":c.kind,"adapter":"shelly","capabilities":c.capabilities,"state":{}});
    hub.insert_for_test(Device { config: c.config, ..serde_json::from_value(d).unwrap() });
    let mut seen = vec![];
    for shutter in [false, true, true, false] {
        turned.store(shutter, std::sync::atomic::Ordering::SeqCst);
        poll(&hub, &http, &hub.device("s").unwrap(), &Addresses::new()).await.unwrap();
        let d = hub.device("s").unwrap();
        let can: Vec<_> = d.capabilities.iter().filter(|c| c.writable).map(|c| c.id.clone()).collect();
        assert_eq!(d.config["controls"].as_object().unwrap().len(), can.len());
        seen.push(format!("{}: {}{}", d.kind, can.join(" "), if d.capabilities.iter().any(|c| c.id == "status") { ", tells" } else { "" }));
    }
    assert_eq!(seen, ["switch: on on_2", "cover: action position, tells", "cover: action position, tells", "switch: on on_2"]);
}

async fn roundtrip(gen2: bool) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let changed = Arc::new(AtomicBool::new(false));
    let change = changed.clone();
    let output = Arc::new(AtomicBool::new(false));
    let app = Router::new().fallback(get(move |uri: Uri, headers: HeaderMap| {
        let changed = changed.clone();
        let output = output.clone();
        async move {
            let mac = if changed.load(SeqCst) { "001122334455" } else { "84FD276ED988" };
            if uri.path() == "/shelly" {
                return Json(if gen2 {
                    json!({"id":"shellyplus1pm-84fd276ed988","mac":mac,"gen":2,"model":"SNSW-001P16EU","auth_en":true})
                } else {
                    json!({"type":"SHPLG-S","mac":mac,"auth":true})
                })
                .into_response();
            }
            let challenge = if gen2 {
                r#"Digest qop="auth", realm="shellyplus1pm-84fd276ed988", nonce="12345", algorithm=SHA-256"#
            } else {
                r#"Basic realm="Shelly""#
            };
            let Some(auth) = headers.get(header::AUTHORIZATION) else {
                return Response::builder().status(401).header(header::WWW_AUTHENTICATE, challenge).body(axum::body::Body::empty()).unwrap();
            };
            let auth = auth.to_str().unwrap();
            if gen2 {
                let nonce = auth.split("cnonce=\"").nth(1).unwrap().split('"').next().unwrap();
                let ha1 = sha("admin:shellyplus1pm-84fd276ed988:pw".into());
                let ha2 = sha(format!("GET:{uri}"));
                let expected = sha(format!("{ha1}:12345:00000001:{nonce}:auth:{ha2}"));
                assert!(auth.contains(&expected));
            } else {
                assert_eq!(auth, "Basic YWRtaW46cHc=")
            }
            match uri.path() {
                "/relay/0" | "/rpc/Switch.Set" => {
                    assert_eq!(uri.query(), Some(if gen2 { "id=0&on=true" } else { "turn=on" }));
                    output.store(true, SeqCst);
                    Json(json!({"was_on":false})).into_response()
                }
                "/rpc/Shelly.GetStatus" => {
                    Json(json!({"switch:0":{"id":0,"output":output.load(SeqCst),"apower":8.4,"aenergy":{"total":1250}}})).into_response()
                }
                "/status" => Json(json!({"relays":[{"ison":output.load(SeqCst)}],"meters":[{"power":8.4,"total":75000}]})).into_response(),
                _ => panic!(),
            }
        }
    }));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let a = Arc::new(Shelly::default());
    hub.add_adapter(a.clone());
    let mut events = hub.events.subscribe();
    let session = crate::hub::new_id();
    hub.discover(session.clone(), "network", None).unwrap();
    loop {
        if let Event::Candidate { candidate, .. } = events.recv().await.unwrap()
            && candidate.key == MANUAL
        {
            assert!(candidate.needs.iter().any(|n| n.id == "password" && n.secret && n.optional));
            break;
        }
    }
    let answers = json!({"host":host,"password":"pw"});
    let d = hub.add_device(&session, MANUAL, None, None, answers.as_object().unwrap().clone()).await.unwrap();
    while hub.device(&d.id).unwrap().state.is_empty() {
        events.recv().await.unwrap();
    }
    let d = hub.device(&d.id).unwrap();
    assert_eq!(d.state["energy"], 1.25);
    assert_eq!(d.state["on"], false);
    hub.command(&d.id, "on", json!(true)).await.unwrap();
    assert_eq!(hub.device(&d.id).unwrap().state["on"], true);
    // The owner opens the connection form: the password stays on the hub and does not go to another address.
    let form = hub.connection(&d.id).unwrap();
    assert_eq!((form[0].value.as_deref(), form[1].value.as_deref()), (Some(&*host), Some(crate::settings::MASK)));
    let answers = |host: &str| Map::from_iter([("host".into(), json!(host)), ("password".into(), json!(crate::settings::MASK))]);
    let refused = hub.reconnect(&d.id, &answers("192.0.2.1")).await.unwrap_err().to_string();
    assert!(refused.contains("again"), "{refused}");
    hub.reconnect(&d.id, &answers(&host)).await.unwrap();
    assert_eq!(hub.device(&d.id).unwrap().config, d.config);
    // One that was found by itself before it was asked for its address gets the new one there, too.
    let key = format!("pairing:{}", d.id);
    let mut p: Value = hub.db.get(&key).unwrap().unwrap();
    p["candidate"]["key"] = json!(d.key);
    p["candidate"]["needs"].as_array_mut().unwrap().remove(0);
    p["answers"].as_object_mut().unwrap().remove("host");
    hub.db.set(&key, &p).unwrap();
    let mut away = d.config.clone();
    away["host"] = json!("127.0.0.1:1");
    hub.redefine(&d.id, None, Some(away)).unwrap();
    assert_eq!(hub.connection(&d.id).unwrap()[0].value.as_deref(), Some("127.0.0.1:1"));
    let new = Map::from_iter([("host".into(), json!(host)), ("password".into(), json!("pw"))]);
    hub.reconnect(&d.id, &new).await.unwrap();
    assert_eq!(hub.device(&d.id).unwrap().config, d.config);
    let prior = candidate(&host, "", Some(&identify(&client().unwrap(), &host).await.unwrap())).unwrap();
    let mut stale = d.config.clone();
    stale["host"] = json!("127.0.0.1:0");
    let name = "shellyplus1pm-84fd276ed988._shelly._tcp.local.";
    stale["mdns"] = json!(name);
    hub.redefine(&d.id, None, Some(stale)).unwrap();
    let advertised = Addresses::from([(name.to_owned(), host.clone())]);
    // Whoever answers there could guess the password at home, so one that has it does not follow by itself.
    let mut moved = hub.device(&d.id).unwrap();
    let http = client().unwrap();
    assert_eq!(poll(&hub, &http, &moved, &advertised).await.unwrap_err().to_string(), CHANGED);
    // One without a password does, and this Shelly then asks for it.
    moved.config["password"] = json!("");
    assert_eq!(poll(&hub, &http, &moved, &advertised).await.unwrap_err().to_string(), AUTH);
    // What moves a gate stays where the owner has put it.
    moved.kind = "gate".into();
    assert_eq!(poll(&hub, &http, &moved, &advertised).await.unwrap_err().to_string(), CHANGED);
    hub.redefine(&d.id, None, Some(d.config.clone())).unwrap();
    assert_eq!(hub.device(&d.id).unwrap().config["host"], host);
    change.store(true, SeqCst);
    assert!(hub.command(&d.id, "on", json!(false)).await.is_err());
    assert!(a.pair(&hub, prior, Map::new()).await.is_err());
    hub.remove_device(&d.id).await.unwrap();
    assert!(a.tasks.lock().await.is_empty());
    server.abort();
}

#[test]
fn a_relay_is_what_it_is_called() {
    let relay = |name: &str| kind(name, &[Capability::bool("on").writable()]);
    assert_eq!(relay("Main water valve"), "valve");
    assert_eq!(relay("Garden irrigation valve"), "sprinkler");
    assert_eq!([relay("Gas valve"), relay("shellyplus1-441793ab3fb4")], ["switch", "switch"]);
}

#[tokio::test]
async fn a_shutter_of_the_second_generation_says_null_when_it_obeys() {
    let app = Router::new().fallback(|uri: Uri| async move {
        match uri.path() {
            "/shelly" => json!({"id":"shellyplus2pm-1","mac":"84FD276ED988","gen":2}).to_string(),
            "/rpc/Cover.Open" => "null".into(),
            _ => json!({"cover:0":{"id":0,"state":"opening"}}).to_string(),
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    hub.add_adapter(Arc::new(Shelly::default()));
    let status = Status::parse(&json!({"cover:0":{"id":0,"state":"closed"}}), true).unwrap();
    let config = json!({"host": host, "gen2": true, "controls": status.controls});
    let d = json!({"id":"c","name":"Shutter","kind":"cover","adapter":"shelly","key":"shelly:84fd276ed988","config":config,"capabilities":status.caps,"state":{}});
    hub.insert_for_test(serde_json::from_value(d).unwrap());
    hub.command("c", "action", json!("open")).await.unwrap();
    assert_eq!(hub.device("c").unwrap().state["status"], "opening");
    server.abort();
}

#[tokio::test]
async fn gen1_basic_and_gen2_digest() {
    timeout(Duration::from_secs(5), async {
        tokio::join!(roundtrip(false), roundtrip(true));
    })
    .await
    .unwrap()
}
