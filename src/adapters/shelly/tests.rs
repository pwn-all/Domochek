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
    assert_eq!(bulb.state["brightness"], 100);
    let config = json!({"host":"192.168.1.1","gen2":false,"controls":bulb.controls});
    assert_eq!(control_url(&config, "color", &json!("#00ff00")).unwrap().query(), Some("mode=color&red=0&green=255&blue=0"));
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
    assert_eq!(control_url(&config, "brightness", &json!(25)).unwrap().as_str(), "http://192.168.1.1/rpc/Light.Set?id=0&brightness=25");
    assert_eq!(s.state["status_2"], "stopped");
    assert!(!s.state.contains_key("action_2"));
    assert_eq!(control_url(&config, "action_2", &json!("open")).unwrap().as_str(), "http://192.168.1.1/rpc/Cover.Open?id=1");
    assert_eq!(control_url(&config, "position_2", &json!(40)).unwrap().as_str(), "http://192.168.1.1/rpc/Cover.GoToPosition?id=1&pos=40");
    for bad in ["", "user:pass@host", "host/path", "host?cmd=x", "https://host", "bad:port", "bad:999999"] {
        assert!(base(bad).is_err(), "{bad}")
    }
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
async fn gen1_basic_and_gen2_digest() {
    timeout(Duration::from_secs(5), async {
        tokio::join!(roundtrip(false), roundtrip(true));
    })
    .await
    .unwrap()
}
