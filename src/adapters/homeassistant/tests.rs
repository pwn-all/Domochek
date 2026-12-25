use super::*;
use crate::{db::Db, hub::Event, settings::Settings};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

#[test]
fn services_and_state() {
    let route = json!({"entity":"climate.office","role":"target_temperature","unit_of_measurement":"°F"});
    let v = service(&route, &json!(20)).unwrap();
    assert_eq!(v["service"], "set_temperature");
    assert!((v["service_data"]["temperature"].as_f64().unwrap() - 68.).abs() < 1e-8);
    let s = reading("climate", "target_temperature", "heat", &json!({"temperature":68}), &route).unwrap();
    assert!((s.as_f64().unwrap() - 20.).abs() < 1e-8);
    for (domain, role, value, expected) in [
        ("light", "color", json!("#ff9911"), "turn_on"),
        ("cover", "position", json!(60), "set_cover_position"),
        ("cover", "action", json!("open"), "open_cover"),
        ("cover", "action", json!("stop"), "stop_cover"),
        ("select", "fan", json!("low"), "select_option"),
        ("lock", "lock", json!(false), "unlock"),
        ("number", "limit", json!(42), "set_value"),
        ("climate", "mode", json!("auto"), "set_hvac_mode"),
        ("climate", "fan_mode", json!("low"), "set_fan_mode"),
        ("vacuum", "action", json!("dock"), "return_to_base"),
        ("vacuum", "action", json!("start"), "start"),
        ("lawn_mower", "action", json!("start"), "start_mowing"),
        ("lawn_mower", "action", json!("dock"), "dock"),
        ("vacuum", "fan_mode", json!("max"), "set_fan_speed"),
        ("media_player", "action", json!("next"), "media_next_track"),
        ("media_player", "on", json!(false), "turn_off"),
        ("humidifier", "target_humidity", json!(45), "set_humidity"),
        ("water_heater", "mode", json!("eco"), "set_operation_mode"),
        ("water_heater", "target_temperature", json!(55), "set_temperature"),
        ("button", "feed", json!("press"), "press"),
        ("valve", "on", json!(true), "open_valve"),
        ("valve", "on", json!(false), "close_valve"),
        ("valve", "position", json!(40), "set_valve_position"),
    ] {
        let req = service(&json!({"entity":format!("{domain}.test"),"role":role}), &value).unwrap();
        assert_eq!(req["domain"], domain);
        assert_eq!(req["service"], expected);
    }
    let cfg = settings::HomeAssistant { url: "https://ha.example/home/".into(), token: "test".into() };
    assert_eq!(endpoint(&cfg, true).unwrap().as_str(), "wss://ha.example/home/api/websocket");
}

#[test]
fn household() {
    let registry = json!([
        {"entity_id":"button.washer_restart","device_id":"washer","entity_category":"diagnostic"},
        {"entity_id":"sensor.washer_state","device_id":"washer"},
        {"entity_id":"sensor.washer_left","device_id":"washer"},
        {"entity_id":"valve.main","device_id":"tap"},
        {"entity_id":"sensor.main_flow","device_id":"tap"}
    ]);
    let devices = json!([{"id":"washer","name":"Washing machine"}, {"id":"tap","name":"Water main"}]);
    let states = json!([
        {"entity_id":"vacuum.robot","state":"cleaning","attributes":{"friendly_name":"Robot","supported_features":8212,"fan_speed":"max","fan_speed_list":["min","max"]}},
        {"entity_id":"lawn_mower.max","state":"mowing","attributes":{"friendly_name":"Max","supported_features":7}},
        {"entity_id":"media_player.tv","state":"playing","attributes":{"friendly_name":"Living room","device_class":"tv","supported_features":18829,"volume_level":0.35,"is_volume_muted":false,"source":"HDMI 1","source_list":["TV","HDMI 1"],"media_title":"News"}},
        {"entity_id":"climate.ac","state":"cool","attributes":{"friendly_name":"Bedroom","hvac_modes":["off","cool","dry"],"temperature_unit":"°C","current_temperature":26,"temperature":22,"fan_mode":"low","fan_modes":["low","high"]}},
        {"entity_id":"climate.nest","state":"heat","attributes":{"friendly_name":"Hall","hvac_modes":["off","heat","cool"],"temperature_unit":"°C"}},
        {"entity_id":"humidifier.cellar","state":"on","attributes":{"friendly_name":"Cellar","device_class":"dehumidifier","humidity":45,"current_humidity":61}},
        {"entity_id":"cover.garage","state":"opening","attributes":{"friendly_name":"Garage","device_class":"garage","supported_features":3}},
        {"entity_id":"water_heater.tank","state":"eco","attributes":{"friendly_name":"Tank","temperature_unit":"°F","current_temperature":122,"temperature":131,"operation_list":["off","eco"]}},
        {"entity_id":"sensor.washer_state","state":"run","attributes":{"friendly_name":"Washing machine Operation state","device_class":"enum"}},
        {"entity_id":"sensor.washer_left","state":"35","attributes":{"friendly_name":"Washing machine Time remaining","device_class":"duration","unit_of_measurement":"min"}},
        {"entity_id":"button.washer_restart","state":"unknown","attributes":{"friendly_name":"Washing machine Restart"}},
        {"entity_id":"valve.main","state":"open","attributes":{"friendly_name":"Water main","device_class":"water","supported_features":15,"current_position":100}},
        {"entity_id":"sensor.main_flow","state":"0.3","attributes":{"friendly_name":"Flow","device_class":"volume_flow_rate","unit_of_measurement":"m³/h"}},
        {"entity_id":"valve.cooker","state":"closed","attributes":{"friendly_name":"Cooker","device_class":"gas","supported_features":3}},
        {"entity_id":"valve.beds","state":"closed","attributes":{"friendly_name":"Garden beds","device_class":"water","supported_features":3}},
        {"entity_id":"climate.nibe","state":"heat","attributes":{"friendly_name":"Wärmepumpe","hvac_modes":["off","heat","cool"],"temperature_unit":"°C"}}
    ]);
    let b = Bridge::load(&devices, &registry, &states, "°C", mpsc::channel(1).0).unwrap();
    let of = |id: &str| &b.groups[&format!("homeassistant:{id}")];
    for (id, kind, cap, value) in [
        ("vacuum.robot", "vacuum", "status", json!("cleaning")),
        ("vacuum.robot", "vacuum", "fan_mode", json!("max")),
        ("lawn_mower.max", "mower", "status", json!("mowing")),
        ("media_player.tv", "tv", "volume", json!(35.0)),
        ("media_player.tv", "tv", "source", json!("HDMI 1")),
        ("climate.ac", "ac", "fan_mode", json!("low")),
        ("climate.nest", "thermostat", "mode", json!("heat")),
        ("humidifier.cellar", "dehumidifier", "target_humidity", json!(45.0)),
        ("humidifier.cellar", "dehumidifier", "humidity", json!(61.0)),
        ("cover.garage", "gate", "status", json!("opening")),
        ("washer", "washer", "status", json!("run")),
        ("washer", "washer", "remaining", json!(35.0)),
        ("tap", "valve", "on", json!(true)),
        ("tap", "valve", "position", json!(100.0)),
        ("tap", "valve", "flow", json!(5.0)),
        ("valve.cooker", "switch", "on", json!(false)),
        ("valve.beds", "sprinkler", "on", json!(false)),
        ("climate.nibe", "heat_pump", "mode", json!("heat")),
    ] {
        assert_eq!((of(id).candidate.kind.as_str(), &of(id).values[cap]), (kind, &value), "{id} {cap}");
    }
    let tank = of("water_heater.tank");
    assert_eq!((tank.candidate.kind.as_str(), tank.values["water_temperature"].as_f64().unwrap().round()), ("boiler", 50.));
    let cap = |id: &str, cap: &str| of(id).candidate.capabilities.iter().find(|c| c.id == cap).unwrap().clone();
    assert_eq!(cap("vacuum.robot", "action").options, ["start", "pause", "dock"]);
    assert_eq!(cap("media_player.tv", "action").options, ["play", "pause"].map(String::from)[..]);
    assert!(cap("washer", "washing_machine_restart").setting);
}

#[tokio::test]
async fn websocket_and_snapshot() {
    timeout(Duration::from_secs(4), roundtrip()).await.unwrap()
}
async fn roundtrip() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let adapter = Arc::new(HomeAssistant::default());
    assert!(adapter.discover(&hub, None, mpsc::channel(1).0).await.is_err());
    let cfg = settings::HomeAssistant { url: format!("http://{}", listener.local_addr().unwrap()), token: "test".into() };
    hub.save_settings(Settings { homeassistant: Some(cfg), ..Default::default() }).unwrap();
    hub.add_adapter(adapter);
    let mut events = hub.events.subscribe();
    let session = crate::hub::new_id();
    hub.discover(session.clone(), "homeassistant", None).unwrap();
    let (s, _) = listener.accept().await.unwrap();
    let mut ws = tokio_tungstenite::accept_async(s).await.unwrap();
    let reply = |v: Value| Message::Text(v.to_string().into());
    ws.send(reply(json!({"type":"auth_required","ha_version":"2025.1.0"}))).await.unwrap();
    let auth: Value = serde_json::from_slice(&ws.next().await.unwrap().unwrap().into_data()).unwrap();
    assert_eq!(auth, json!({"type":"auth","access_token":"test"}));
    ws.send(reply(json!({"type":"auth_ok"}))).await.unwrap();
    for _ in 0..4 {
        let req: Value = serde_json::from_slice(&ws.next().await.unwrap().unwrap().into_data()).unwrap();
        let result = match text(&req, "type") {
            "subscribe_events" => {
                assert_eq!(req["event_type"], "state_changed");
                Value::Null
            }
            "get_states" => json!([
                {"entity_id":"switch.kitchen","state":"off","attributes":{"friendly_name":"Socket"}},
                {"entity_id":"sensor.power","state":"1.25","attributes":{"device_class":"power","unit_of_measurement":"kW"}},
                {"entity_id":"camera.front","state":"idle","attributes":{"friendly_name":"Front door","access_token":"private"}}
            ]),
            "config/device_registry/list" => json!([{"id":"dev42","name_by_user":"Kitchen plug","model":"Mini"}]),
            "config/entity_registry/list" => {
                json!([{"entity_id":"switch.kitchen","device_id":"dev42"},{"entity_id":"sensor.power","device_id":"dev42"}])
            }
            _ => panic!(),
        };
        ws.send(reply(json!({"type":"result","id":req["id"],"success":true,"result":result}))).await.unwrap();
    }
    while !matches!(events.recv().await.unwrap(), Event::DiscoveryDone { .. }) {}
    let d = hub.add_device(&session, "homeassistant:dev42", None, None, Map::new()).await.unwrap();
    assert_eq!(d.name, "Kitchen plug");
    assert_eq!(d.kind, "plug");
    assert_eq!(d.state["power"], 1250.);
    assert_eq!(d.state["on"], false);
    let camera = hub.add_device(&session, "homeassistant:camera.front", None, None, Map::new()).await.unwrap();
    assert_eq!(camera.capabilities[0].kind, "stream");
    assert!(!camera.config.to_string().contains("private"));
    let (command, ()) = tokio::join!(hub.command(&d.id, "on", json!(true)), async {
        let req: Value = serde_json::from_slice(&ws.next().await.unwrap().unwrap().into_data()).unwrap();
        assert_eq!(req["type"], "call_service");
        assert_eq!(req["service"], "turn_on");
        assert_eq!(req["target"]["entity_id"], "switch.kitchen");
        let state = json!({"entity_id":"switch.kitchen","state":"on","attributes":{}});
        let event = json!({"event_type":"state_changed","data":{"entity_id":"switch.kitchen","new_state":state}});
        ws.send(reply(json!({"type":"event","id":3,"event":event}))).await.unwrap();
        ws.send(reply(json!({"type":"result","id":req["id"],"success":true,"result":{}}))).await.unwrap();
    });
    command.unwrap();
    assert_eq!(hub.device(&d.id).unwrap().state["on"], true);
    let (rejected, ()) = tokio::join!(hub.command(&d.id, "on", json!(false)), async {
        let req: Value = serde_json::from_slice(&ws.next().await.unwrap().unwrap().into_data()).unwrap();
        let error = json!({"code":"unauthorized","message":"private response"});
        ws.send(reply(json!({"type":"result","id":req["id"],"success":false,"error":error}))).await.unwrap();
    });
    assert!(!rejected.unwrap_err().to_string().contains("private"));
    assert_eq!(hub.device(&d.id).unwrap().state["on"], true);
    let a = hub.adapter("homeassistant").unwrap();
    let (snapshot, ()) = tokio::join!(a.snapshot(&hub, &camera), async {
        let (mut s, _) = listener.accept().await.unwrap();
        let mut bytes = vec![];
        while !bytes.ends_with(b"\r\n\r\n") {
            bytes.push(s.read_u8().await.unwrap());
        }
        let header = String::from_utf8(bytes).unwrap();
        assert!(header.starts_with("GET /api/camera_proxy/camera.front "));
        assert!(header.contains("authorization: Bearer test"));
        s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nContent-Type: image/jpeg\r\n\r\n\xff\xd8\xff\xd9").await.unwrap();
    });
    assert_eq!(snapshot.unwrap(), [255, 216, 255, 217]);
    hub.save_settings(Settings::default()).unwrap();
    while hub.device(&d.id).unwrap().online {
        events.recv().await.unwrap();
    }
}
