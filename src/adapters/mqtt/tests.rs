use super::*;
use crate::{db::Db, hub::Event as HubEvent};
use serde_json::json;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

#[test]
fn frigate_events() {
    let event = |kind: &str, label: &str, unsure: bool| {
        let e = json!({"type":kind,"after":{"camera":"front_door","label":label,"false_positive":unsure,"end_time":null}});
        parse_frigate_event(e.to_string().as_bytes()).map(|e| (e.label, e.ended))
    };
    assert_eq!(event("new", "person", false), Some(("person", false)));
    assert_eq!(event("end", "truck", false), Some(("vehicle", true)));
    assert_eq!(event("update", "cat", true), None);
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let camera = |name: &str, stream: &str| {
        let d = json!({"id":name,"name":name,"key":name,"kind":"camera","adapter":"camera","model":null,"capabilities":[],"online":true,"lastSeen":null,"state":{}});
        let d = Device { config: json!({"stream":stream}), ..serde_json::from_value(d).unwrap() };
        hub.insert_for_test(d.clone());
        d
    };
    let (a, b, other) =
        (camera("Front door", "rtsp://1.1.1.1/x"), camera("Porch", "rtsp://frigate:8554/front_door?x=1"), camera("Yard", "rtsp://frigate:8554/yard"));
    assert!(is_frigate_camera(&a, "front_door") && is_frigate_camera(&b, "front_door") && !is_frigate_camera(&other, "front_door"));
    hub.noticed(&a.id, "person", true);
    let d = hub.device(&a.id).unwrap();
    assert!(d.capabilities.iter().any(|c| c.id == "person") && d.state["person"] == true && d.state["motion"] == true);
    hub.noticed(&a.id, "person", false);
    assert_eq!(hub.device(&a.id).unwrap().state["motion"], false);
}

#[test]
fn a_gate_says_what_it_does() {
    let n = node("cover", json!({"uniq_id":"g","dev_cla":"garage","stat_t":"state","cmd_t":"cmd","pl_open":"UP","pl_stop":null}));
    assert_eq!(n.candidate.kind, "gate");
    let caps: Vec<_> = n.candidate.capabilities.iter().map(|c| (c.id.as_str(), c.options.len())).collect();
    assert_eq!(caps, [("status", 5), ("action", 2)]);
    let e = &n.entities[0];
    let field = |id: &str| e.fields.iter().find(|f| f.id == id).unwrap();
    assert_eq!(e.read(field("status"), "opening", &Value::Null), Some(json!("opening")));
    assert_eq!((e.encode(field("action"), &json!("open")), e.encode(field("action"), &json!("close"))), (Some("UP".into()), Some("CLOSE".into())));
    // This one tells only where it is, and counts from the open end.
    let n = node("cover", json!({"uniq_id":"g","dev_cla":"gate","pos_t":"pos","set_pos_t":"go","cmd_t":"cmd","pos_open":0,"pos_clsd":100}));
    let e = &n.entities[0];
    let status = e.fields.iter().find(|f| f.id == "status").unwrap();
    assert_eq!([e.read(status, "100", &json!(100)), e.read(status, "30", &json!(30))], [Some(json!("closed")), Some(json!("open"))]);
    assert!(n.candidate.capabilities.iter().any(|c| c.id == "position" && c.writable));
}

fn node(domain: &str, a: Value) -> Node {
    let (mut candidate, mut entities) = parse("ha", &format!("ha/{domain}/lamp/config"), a.to_string().as_bytes()).unwrap();
    rebuild(&mut candidate, &mut entities);
    Node { candidate, entities }
}
#[test]
fn device_payload() {
    let n = node(
        "device",
        json!({
            "dev":{"ids":"ea334450945afc","name":"Kitchen","mdl":"Weather station"},"o":{"name":"bla2mqtt"},
            "~":"sensorBedroom","stat_t":"~/state","qos":2,"cmps":{
                "temp":{"p":"sensor","dev_cla":"temperature","unit_of_meas":"°F","val_tpl":"{{ value_json.temperature }}","uniq_id":"temp01"},
                "wind":{"p":"sensor","device_class":"wind_speed","unit_of_measurement":"km/h","val_tpl":"{{ value_json['wind'] }}"},
                "occupancy":{"p":"binary_sensor","dev_cla":"occupancy","val_tpl":"{{ 'ON' if value_json.motion else 'OFF' }}"},
                "radon":{"p":"sensor","name":"Radon","unit_of_meas":"Bq/m³","val_tpl":"{{ value_json.radon }}"},
                "bad":{"p":"sensor","val_tpl":"{{ value_json.bogus | nonsense }}"}
            }
        }),
    );
    assert_eq!(n.candidate.kind, "weather");
    assert_eq!(n.candidate.capabilities.len(), 4);
    let mut out = Map::new();
    for e in n.entities {
        let f = &e.fields[0];
        assert_eq!(f.state, "sensorBedroom/state");
        out.insert(f.id.clone(), e.read(f, "", &json!({"motion":true,"temperature":68,"wind":36,"radon":40})).unwrap());
    }
    assert_eq!(out["occupancy"], true);
    assert_eq!(out["wind_speed"], 10.0);
    assert_eq!(out["radon"], 40.0);
    assert!((out["temperature"].as_f64().unwrap() - 20.).abs() < 1e-8);
}
#[test]
fn meters_alarms_and_own_settings() {
    let n = node("sensor", json!({"stat_t":"m","dev_cla":"water","unit_of_meas":"L","stat_cla":"total_increasing"}));
    let e = &n.entities[0];
    assert_eq!((n.candidate.kind.as_str(), e.fields[0].id.as_str()), ("water_meter", "water"));
    assert_eq!(e.read(&e.fields[0], "1500", &Value::Null), Some(json!(1.5)));
    assert_eq!(node("sensor", json!({"stat_t":"m","dev_cla":"gas","unit_of_meas":"m³"})).candidate.kind, "gas_meter");
    let alarm = node("binary_sensor", json!({"stat_t":"m","dev_cla":"gas"})).candidate;
    assert_eq!((alarm.kind.as_str(), alarm.capabilities[0].id.as_str()), ("gas_leak", "gas_leak"));
    let led = node("switch", json!({"stat_t":"m","cmd_t":"s","name":"LED at night","ent_cat":"config"}));
    let cap = &led.candidate.capabilities[0];
    assert_eq!((cap.id.as_str(), cap.setting), ("led_at_night", true));
    assert_eq!(led.entities[0].encode(&led.entities[0].fields[0], &json!(true)).unwrap(), "ON");
}

#[test]
fn lights_and_other_controls() {
    let n = node("light", json!({"schema":"json","stat_t":"lamp","cmd_t":"lamp/set","sup_clrm":["hs","color_temp"],"bri_scl":254}));
    let e = &n.entities[0];
    let message = json!({"state":"ON","brightness":127,"color_temp":250,"color":{"h":120,"s":100}});
    for (role, value) in [("on", json!(true)), ("brightness", json!(50.)), ("color_temp", json!(4000.)), ("color", json!("#00ff00"))] {
        let f = e.fields.iter().find(|f| f.id == role).unwrap();
        assert_eq!(e.read(f, "", &message), Some(value.clone()));
        let body: Value = serde_json::from_str(&e.encode(f, &value).unwrap()).unwrap();
        assert_eq!(body["state"], "ON");
        assert_eq!(e.read(f, "", &body), Some(value))
    }
    let n = node("light", json!({"rgb_cmd_t":"rgb/set","rgb_stat_t":"rgb","clr_temp_cmd_t":"k","clr_temp_k":true}));
    let e = &n.entities[0];
    assert_eq!(e.encode(&e.fields[0], &json!(3000)).unwrap(), "3000");
    assert_eq!(e.read(&e.fields[1], "255,0,0", &Value::Null), Some(json!("#ff0000")));
    assert_eq!(entities::color("xy", &entities::color_command("xy", [255, 0, 0])), Some(json!("#ff0000")));
    for (domain, conf, cap, value, expected) in [
        ("cover", json!({"set_pos_t":"cmd","pos_open":0,"pos_clsd":100}), "position", json!(25), "75"),
        ("climate", json!({"temp_unit":"F","temp_cmd_t":"cmd"}), "target_temperature", json!(20), "68"),
        ("lock", json!({"cmd_t":"cmd"}), "lock", json!(false), "UNLOCK"),
        ("select", json!({"name":"Fan","cmd_t":"cmd","options":["auto","low"]}), "fan", json!("low"), "low"),
        ("number", json!({"name":"Limit","cmd_t":"cmd","unit_of_meas":"kW"}), "limit", json!(1500), "1.5"),
    ] {
        let n = node(domain, conf);
        let e = &n.entities[0];
        let f = &e.fields[0];
        assert_eq!(f.id, cap);
        assert_eq!(e.encode(f, &value).unwrap(), expected)
    }
}

#[test]
fn household() {
    let n = node(
        "vacuum",
        json!({"~":"robot","stat_t":"~/state","cmd_t":"~/set","set_fan_spd_t":"~/fan","fanspd_lst":["min","max"],"sup_feat":["start","pause","return_home"],"pl_ret":"home"}),
    );
    let e = &n.entities[0];
    let field = |id: &str| e.fields.iter().find(|f| f.id == id).unwrap();
    let message = json!({"state":"docked","fan_speed":"min"});
    assert_eq!(n.candidate.kind, "vacuum");
    assert_eq!((e.read(field("status"), "", &message), e.read(field("fan_mode"), "", &message)), (Some(json!("docked")), Some(json!("min"))));
    assert_eq!(
        (e.encode(field("action"), &json!("dock")).unwrap(), e.encode(field("action"), &json!("pause")).unwrap()),
        ("home".into(), "pause".into())
    );
    assert_eq!((field("fan_mode").command.as_str(), e.encode(field("fan_mode"), &json!("max")).unwrap()), ("robot/fan", "max".into()));

    let n = node(
        "fan",
        json!({"name":"Air purifier","stat_t":"f","cmd_t":"f/set","pct_stat_t":"f/pct","pct_cmd_t":"f/pct/set","spd_rng_max":4,"pr_mode_cmd_t":"f/mode","pr_modes":["auto","sleep"]}),
    );
    let e = &n.entities[0];
    assert_eq!((n.candidate.kind.as_str(), e.fields.iter().map(|f| f.id.as_str()).collect::<Vec<_>>()), ("freshener", vec!["on", "speed", "mode"]));
    assert_eq!((e.read(&e.fields[1], "2", &json!(2)), e.encode(&e.fields[1], &json!(60)).unwrap()), (Some(json!(50.)), "3".into()));

    let topics = |kind: &str, a: Value, id: &str| {
        let n = node(kind, a);
        let f = n.entities[0].fields.iter().find(|f| f.id == id).unwrap().clone();
        (n.candidate.kind.clone(), f.state, f.command)
    };
    let own = |kind: &str, state: &str, command: &str| (kind.to_string(), state.to_string(), command.to_string());
    let a = json!({"hum_stat_t":"h","hum_cmd_t":"h/set","cmd_t":"set","dev_cla":"dehumidifier"});
    assert_eq!(topics("humidifier", a, "target_humidity"), own("dehumidifier", "h", "h/set"));
    let a = json!({"temp_stat_t":"t","temp_cmd_t":"t/set","curr_temp_t":"now","mode_cmd_t":"m"});
    assert_eq!(topics("water_heater", a.clone(), "target_temperature"), own("boiler", "t", "t/set"));
    assert_eq!(topics("water_heater", a, "water_temperature"), own("boiler", "now", ""));
    let a = json!({"temp_cmd_t":"t","modes":["off","cool"],"swing_mode_cmd_t":"s","swing_mode_stat_t":"s/now"});
    assert_eq!(topics("climate", a, "swing_mode"), own("ac", "s/now", "s"));

    let feed = node("button", json!({"name":"Feed","cmd_t":"feeder/feed","dev":{"ids":"f1","name":"Pet feeder"}}));
    assert_eq!(
        (feed.candidate.kind.as_str(), feed.entities[0].encode(&feed.entities[0].fields[0], &json!("press")).unwrap()),
        ("feeder", "PRESS".into())
    );
    let soil = node("sensor", json!({"stat_t":"m","dev_cla":"moisture","unit_of_meas":"%"})).candidate;
    assert_eq!((soil.kind.as_str(), soil.capabilities[0].id.as_str()), ("planter", "soil_moisture"));
    // What only guards a washing machine is not one, and neither is its socket.
    for (domain, a, kind) in [
        ("binary_sensor", json!({"stat_t":"m","dev_cla":"moisture","dev":{"ids":"1","name":"Washing machine leak"}}), "leak"),
        ("binary_sensor", json!({"stat_t":"m","dev_cla":"door","dev":{"ids":"1","name":"Dishwasher door"}}), "contact"),
        ("switch", json!({"stat_t":"m","cmd_t":"s","dev":{"ids":"1","name":"Dryer plug"}}), "plug"),
        ("switch", json!({"stat_t":"m","cmd_t":"s","dev":{"ids":"1","name":"Кофемашина"}}), "coffee_machine"),
        ("light", json!({"stat_t":"m","cmd_t":"s","dev":{"ids":"1","name":"Oven light"}}), "light"),
    ] {
        assert_eq!(node(domain, a).candidate.kind, kind);
    }
}

#[test]
fn taps_and_heat_pumps() {
    let n = node("valve", json!({"name":null,"stat_t":"v","cmd_t":"v/set","dev_cla":"water","stat_clsd":"SHUT","dev":{"ids":"1","name":"Main"}}));
    let e = &n.entities[0];
    let caps: Vec<_> = n.candidate.capabilities.iter().map(|c| (c.id.as_str(), c.writable)).collect();
    assert_eq!((n.candidate.kind.as_str(), caps), ("valve", vec![("on", true)]));
    let read = |s: &str| e.read(&e.fields[0], s, &Value::Null);
    // It is open until it says that it is shut.
    assert_eq!(["open", "SHUT", "closing", "what"].map(read), [Some(json!(true)), Some(json!(false)), Some(json!(true)), None]);
    assert_eq!([true, false].map(|on| e.encode(&e.fields[0], &json!(on)).unwrap()), ["OPEN", "CLOSE"]);

    // This one counts from the other end.
    let n = node("valve", json!({"stat_t":"v","cmd_t":"v/set","pos":true,"pos_open":0,"pos_clsd":200,"dev":{"ids":"1","name":"Кран"}}));
    let e = &n.entities[0];
    let both = |raw: &str| [0, 1].map(|i| e.read(&e.fields[i], raw, &serde_json::from_str(raw).unwrap_or_default()));
    assert_eq!(both("200"), [Some(json!(false)), Some(json!(0.))]);
    assert_eq!(both(r#"{"state":"opening","position":150}"#), [Some(json!(true)), Some(json!(25.))]);
    assert_eq!(both("opening"), [None, None]);
    assert_eq!((e.encode(&e.fields[0], &json!(true)).unwrap(), e.encode(&e.fields[1], &json!(25)).unwrap()), ("0".into(), "150".into()));

    let of = |domain: &str, name: &str, model: &str, more: Value| {
        let mut a = json!({"stat_t":"s","cmd_t":"c","dev":{"ids":"1","name":name,"mdl":model}});
        a.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap_or_default());
        node(domain, a).candidate.kind
    };
    for (domain, name, model, kind) in [
        // Zigbee2MQTT calls its taps switches.
        ("switch", "0x00158d0001a2b3c4", "Zigbee smart water valve", "valve"),
        ("switch", "Bath", "Smart water/gas valve", "valve"),
        ("switch", "Wasserhahn", "", "valve"),
        ("switch", "Кран на вводе", "", "valve"),
        ("switch", "Газовый клапан", "", "switch"),
        ("switch", "Boiler", "Gas valve", "boiler"),
        ("switch", "Экран", "", "switch"),
        ("switch", "Ventilator", "", "switch"),
        ("switch", "Underfloor heating valve", "", "switch"),
        ("switch", "Tap", "Smart garden irrigation valve", "sprinkler"),
        ("valve", "Полив: сад", "", "sprinkler"),
        ("valve", "Main", "", "valve"),
        ("climate", "Bedroom", "Zigbee thermostatic radiator valve", "thermostat"),
        ("climate", "Heat pump", "", "heat_pump"),
        ("climate", "Тепловой насос", "", "heat_pump"),
        ("water_heater", "Luft-Wasser-Wärmepumpe", "", "heat_pump"),
        ("water_heater", "Tank", "", "boiler"),
        ("switch", "Heat-pump dryer", "", "dryer"),
    ] {
        assert_eq!(of(domain, name, model, json!({"temp_cmd_t":"t"})), kind, "{domain} {name} {model}");
    }
    assert_eq!(of("valve", "Main", "", json!({"dev_cla":"gas"})), "switch");
    assert_eq!(of("climate", "Heat pump", "", json!({"temp_cmd_t":"t","modes":["cool","heat","dry"]})), "ac");

    // Water is counted in litres a minute, once and for all; the air of a ventilation unit is not.
    let flow = |name: &str| {
        let cmps = json!({"valve":{"p":"switch","stat_t":"s","cmd_t":"c"},"flow":{"p":"sensor","name":"Flow","dev_cla":"volume_flow_rate","unit_of_meas":"m³/h","stat_t":"f"}});
        let mut n = node("device", json!({"dev":{"ids":"1","name":name},"cmps":cmps}));
        rebuild(&mut n.candidate, &mut n.entities);
        let unit = n.candidate.capabilities.iter().find(|c| c.id == "flow").unwrap().unit.clone().unwrap();
        let e = n.entities.iter().find(|e| e.domain == "sensor").unwrap();
        (unit, e.read(&e.fields[0], "0.6", &json!(0.6)).unwrap().as_f64().unwrap().round())
    };
    assert_eq!((flow("Water valve"), flow("Recuperator")), (("L/min".into(), 10.), ("m³/h".into(), 1.)));
}

async fn packet(s: &mut TcpStream) -> (u8, Vec<u8>) {
    let header = s.read_u8().await.unwrap();
    let mut len = 0;
    for shift in [0, 7, 14, 21] {
        let b = s.read_u8().await.unwrap();
        len |= usize::from(b & 127) << shift;
        if b < 128 {
            break;
        }
    }
    let mut data = vec![0; len];
    s.read_exact(&mut data).await.unwrap();
    (header, data)
}
async fn publish(s: &mut TcpStream, topic: &str, payload: &str) {
    let mut data = vec![];
    data.extend((topic.len() as u16).to_be_bytes());
    data.extend(topic.as_bytes());
    data.extend(payload.as_bytes());
    s.write_u8(0x31).await.unwrap();
    let mut n = data.len();
    while n >= 128 {
        s.write_u8((n as u8 & 127) | 128).await.unwrap();
        n >>= 7
    }
    s.write_u8(n as u8).await.unwrap();
    s.write_all(&data).await.unwrap();
}
async fn connection(listener: &TcpListener) -> (TcpStream, String) {
    let (mut s, _) = listener.accept().await.unwrap();
    assert_eq!(packet(&mut s).await.0, 0x10);
    s.write_all(&[0x20, 2, 0, 0]).await.unwrap();
    let mut topics = String::new();
    loop {
        let (header, data) = packet(&mut s).await;
        if header == 0x30 {
            assert_eq!(&data[2..], b"homeassistant/statusonline");
            break;
        }
        assert_eq!(header, 0x82);
        topics.push_str(&String::from_utf8_lossy(&data));
        let mut i = 2;
        let mut ack = vec![0x90, 2, data[0], data[1]];
        while i < data.len() {
            i += 3 + u16::from_be_bytes([data[i], data[i + 1]]) as usize;
            ack.push(0);
            ack[1] += 1;
        }
        s.write_all(&ack).await.unwrap();
    }
    assert!(topics.contains("homeassistant/+/+/config") && topics.contains("homeassistant/+/+/+/config") && topics.contains("frigate/events"));
    (s, topics)
}

#[tokio::test]
async fn broker_roundtrip_and_restart() {
    timeout(Duration::from_secs(4), roundtrip()).await.unwrap()
}
async fn roundtrip() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mut cfg =
        settings::Settings { mqtt: Some(settings::Mqtt { port: listener.local_addr().unwrap().port(), ..Default::default() }), ..Default::default() };
    hub.save_settings(cfg.clone()).unwrap();
    hub.add_adapter(Arc::new(Mqtt::default()));
    let (mut s, _) = connection(&listener).await;
    let outlet = json!({
        "dev":{"ids":["plug42"],"name":"Plug"},"stat_t":"plug","cmd_t":"plug/set",
        "avty_t":"live","qos":1,"retain":true,"val_tpl":"{{ value_json.state }}"
    });
    publish(&mut s, "homeassistant/switch/test/outlet/config", &outlet.to_string()).await;
    publish(
        &mut s,
        "homeassistant/sensor/power/config",
        &json!({"dev":{"ids":"plug42"},"stat_t":"plug","dev_cla":"power","unit_of_meas":"kW","val_tpl":"{{ value_json.power }}"}).to_string(),
    )
    .await;
    let (header, data) = packet(&mut s).await;
    assert_eq!(header, 0x82);
    assert!(data.windows(4).any(|s| s == b"live") && data.windows(4).any(|s| s == b"plug"));
    publish(&mut s, "live", "online").await;
    publish(&mut s, "plug", r#"{"state":"OFF","power":0.1,"linkquality":68,"noise":{"unit":"dB","value":45}}"#).await;
    let mut events = hub.events.subscribe();
    let session = crate::hub::new_id();
    hub.discover(session.clone(), "mqtt", None).unwrap();
    while !matches!(events.recv().await.unwrap(), HubEvent::Candidate { .. }) {}
    let d = hub.add_device(&session, "mqtt:plug42", None, None, Map::new()).await.unwrap();
    assert_eq!(d.state["power"], 100.);
    assert_eq!(d.state["linkquality"], 68.);
    assert_eq!(d.state["noise"], 45.);
    assert!(d.capabilities.iter().any(|c| c.id == "noise" && c.unit.as_deref() == Some("dB")));
    assert_eq!(d.state["on"], false);
    assert!(d.online);
    hub.command(&d.id, "on", json!(true)).await.unwrap();
    let (header, data) = packet(&mut s).await;
    assert_eq!(header, 0x33);
    assert_eq!(&data[2..10], b"plug/set");
    assert_eq!(&data[12..], b"ON");
    assert_eq!(hub.device(&d.id).unwrap().state["on"], false);
    publish(&mut s, "plug", r#"{"state":"ON","power":0.2}"#).await;
    while hub.device(&d.id).unwrap().state["on"] != true {
        events.recv().await.unwrap();
    }
    publish(&mut s, "live", "offline").await;
    while hub.device(&d.id).unwrap().online {
        events.recv().await.unwrap();
    }
    let enabled = cfg.mqtt.take();
    hub.save_settings(cfg.clone()).unwrap();
    assert!(s.read_u8().await.is_err());
    cfg.mqtt = enabled;
    hub.save_settings(cfg).unwrap();
    let (mut s, topics) = connection(&listener).await;
    assert!(topics.contains("plug") && topics.contains("live"));
    publish(&mut s, "live", "online").await;
    publish(&mut s, "plug", r#"{"state":"OFF","power":0.3}"#).await;
    while hub.device(&d.id).unwrap().state["power"] != 300. {
        events.recv().await.unwrap();
    }
    assert!(hub.device(&d.id).unwrap().online);
    let replacement = json!({"dev":{"ids":"plug42","name":"Plug"},"cmd_t":"new/set","pl_on":"1","pl_off":"0"});
    publish(&mut s, "homeassistant/switch/test/outlet/config", &replacement.to_string()).await;
    assert_eq!(packet(&mut s).await.0, 0xa2);
    hub.command(&d.id, "on", json!(true)).await.unwrap();
    let (header, data) = packet(&mut s).await;
    assert_eq!(header, 0x30);
    assert_eq!(&data[2..], b"new/set1");
    assert_eq!(hub.device(&d.id).unwrap().state["on"], true);
    assert!(hub.device(&d.id).unwrap().config.to_string().contains("new/set"));
}

#[test]
fn availability_modes_and_topic_removal() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mut b = Broker::default();
    let topic = "ha/sensor/room/config";
    for (mode, first, second, third) in [("all", false, false, true), ("any", true, true, true), ("latest", true, false, true)] {
        let settings = json!({"stat_t":"room","dev":{"ids":"r"},"avty_mode":mode,
            "avty":[{"t":"bridge","val_tpl":"{{ value_json.state }}"},{"t":"room/availability","pl_avail":"ready","pl_not_avail":"gone"}]});
        b.config(&hub, "ha", topic, settings.to_string().as_bytes()).unwrap();
        b.message(&hub, "bridge", br#"{"state":"online"}"#).unwrap();
        assert_eq!(b.nodes["mqtt:r"].availability(&b.last), Some(first));
        b.message(&hub, "room/availability", b"gone").unwrap();
        assert_eq!(b.nodes["mqtt:r"].availability(&b.last), Some(second));
        b.message(&hub, "room/availability", b"ready").unwrap();
        assert_eq!(b.nodes["mqtt:r"].availability(&b.last), Some(third));
        b.config(&hub, "ha", topic, b"").unwrap();
        assert!(b.routes.is_empty() && b.last.is_empty())
    }
    for bad in [json!({"cmd_t":"plug/+"}), json!({"stat_t":"#"}), json!({"stat_t":"t","val_tpl":"{{ foo(value) }}"})] {
        assert!(node("switch", bad).entities.is_empty());
    }
}

#[test]
fn discovery_reassignment_and_bounds() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mut b = Broker::default();
    let topic = "ha/switch/plug/config";
    b.config(&hub, "ha", topic, br#"{"dev":{"ids":"a"},"cmd_t":"first/set","stat_t":"first"}"#).unwrap();
    b.config(&hub, "ha", topic, br#"{"dev":{"ids":"b"},"cmd_t":"second/set","stat_t":"second"}"#).unwrap();
    assert!(b.nodes["mqtt:a"].entities.is_empty());
    assert!(!b.routes.contains_key("first"));
    assert!(b.routes["second"].contains("mqtt:b"));
    let nested = format!(r#"{{"cmd_t":"x","nested":{}0{}}}"#, "[".repeat(32), "]".repeat(32));
    assert!(parse("ha", topic, nested.as_bytes()).is_none());
    assert!(parse("ha", topic, &vec![0; 65537]).is_none());
    let n = node("light", json!({"cmd_t":"lamp/set","bri_cmd_t":"lamp/dim","on_cmd_type":"brightness","bri_scl":100}));
    let e = &n.entities[0];
    assert_eq!(e.encode(&e.fields[0], &json!(true)).unwrap(), "100");
}
