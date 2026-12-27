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
        let e = json!({"type":kind,"after":{"id":"1","camera":"front_door","label":label,"false_positive":unsure,"end_time":null}});
        parse_frigate_event(e.to_string().as_bytes()).map(|e| (e.label, e.ended))
    };
    assert_eq!(event("new", "person", false), Some(("person", false)));
    assert_eq!(event("end", "truck", false), Some(("vehicle", true)));
    assert_eq!(event("update", "cat", true), Some(("animal", true)), "it was no cat after all");
    let long = json!({"type":"new","after":{"id":"1".repeat(600),"camera":"front_door","label":"person"}});
    assert_eq!(parse_frigate_event(long.to_string().as_bytes()), None, "Frigate has no such names");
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
    hub.noticed(&a.id, "camera", "person", true);
    let d = hub.device(&a.id).unwrap();
    assert!(d.capabilities.iter().any(|c| c.id == "person") && d.state["person"] == true && d.state["motion"] == true);
    hub.noticed(&a.id, "camera", "person", false);
    assert_eq!(hub.device(&a.id).unwrap().state["motion"], false);
    let (mqtt, now) = (Mqtt::default(), |label: &str| hub.device(&a.id).unwrap().state[label] == true);
    let says = |id: &str, label, ended| mqtt.noticed(&hub, FrigateEvent { id: id.into(), camera: "front_door".into(), label, ended });
    says("1", "person", false);
    says("2", "animal", false);
    says("2", "person", false);
    assert!(now("person") && !now("animal"), "it was no dog");
    says("1", "person", true);
    assert!(now("person") && now("motion"), "the other one is still there");
    mqtt.forget(&hub, Duration::ZERO);
    assert!(!now("person") && !now("motion"));
    says("6", "motion", false);
    says("7", "person", false);
    says("7", "person", true);
    assert!(!now("person") && now("motion"), "what nobody has a name for still moves");
    says("6", "motion", true);
    assert!(!now("motion"));
    // The camera itself sees the same person, and neither of the two speaks for the other.
    for (first, last) in [("frigate", "camera"), ("camera", "frigate")] {
        let gone = |who: &str| if who == "frigate" { says("8", "person", true) } else { hub.noticed(&a.id, "camera", "person", false) };
        says("8", "person", false);
        hub.noticed(&a.id, "camera", "person", true);
        gone(first);
        assert!(now("person") && now("motion"), "{last} still sees somebody");
        gone(last);
        assert!(!now("person") && !now("motion"));
    }

    // Nor for a detector of the camera that another system tells of, such as Home Assistant.
    let own = |on: bool| hub.learn(&a.id, Map::from_iter([("motion".into(), json!(on))]), true);
    own(true);
    says("9", "person", false);
    says("9", "person", true);
    assert!(!now("person") && now("motion"), "it still moves");
    says("10", "person", false);
    own(false);
    assert!(now("person") && now("motion"), "somebody is still there");
    hub.learn(&a.id, Map::from_iter([("motion".into(), Value::Null)]), false);
    assert!(now("motion"), "whoever has gone silent denies nothing");
    says("10", "person", true);
    assert!(!now("motion"));

    // What is taken back before anybody has heard of it leaves no trace.
    says("3", "package", true);
    assert!(!hub.device(&a.id).unwrap().state.contains_key("package"));
    // An end that got lost does not keep somebody at the door for ever, and neither does it fill the memory.
    says("4", "person", false);
    mqtt.seen.lock().unwrap().get_mut("4").unwrap().2 -= FORGOTTEN;
    says("5", "vehicle", false);
    mqtt.forget(&hub, FORGOTTEN);
    assert!(!now("person") && now("vehicle"));
    (0..MOST_SEEN).for_each(|i| says(&format!("many {i}"), "animal", false));
    assert!(mqtt.seen.lock().unwrap().len() == MOST_SEEN && !now("vehicle") && now("animal"), "the oldest one makes room");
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
    // Blinds that say only words are nowhere while they move, nor where they were when somebody stops them.
    let n = node("cover", json!({"uniq_id":"b","stat_t":"state","cmd_t":"cmd"}));
    let e = &n.entities[0];
    let position = e.fields.iter().find(|f| f.id == "position").unwrap();
    let told = ["closed", "opening", "stopped", "open", "odd"].map(|word| e.read(position, word, &Value::Null));
    assert_eq!(told, [Some(json!(0)), Some(Value::Null), Some(Value::Null), Some(json!(100)), None]);
    // This one tells only where it is, and counts from the open end.
    let n = node("cover", json!({"uniq_id":"g","dev_cla":"gate","pos_t":"pos","set_pos_t":"go","cmd_t":"cmd","pos_open":0,"pos_clsd":100}));
    let e = &n.entities[0];
    let status = e.fields.iter().find(|f| f.id == "status").unwrap();
    assert_eq!([e.read(status, "100", &json!(100)), e.read(status, "30", &json!(30))], [Some(json!("closed")), Some(json!("open"))]);
    assert!(n.candidate.capabilities.iter().any(|c| c.id == "position" && c.writable));
}

fn node(domain: &str, a: Value) -> Node {
    let (mut candidate, mut entities) = parse("ha", &format!("ha/{domain}/lamp/config"), a.to_string().as_bytes()).unwrap();
    let mut names = Kept::new();
    rebuild(&mut candidate, &mut entities, &mut names);
    Node { candidate, entities, names }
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
    // What a message does not mention goes on.
    let n = node("sensor", json!({"stat_t":"m","dev_cla":"power","unit_of_meas":"W"}));
    let said = |raw: &str| n.entities[0].read(&n.entities[0].fields[0], raw, &serde_json::from_str(raw).unwrap());
    assert_eq!((said(r#"{"power":1600}"#), said(r#"{"voltage":231}"#), said("12")), (Some(json!(1600.0)), None, Some(json!(12.0))));
    let n = node("sensor", json!({"stat_t":"m","dev_cla":"water","unit_of_meas":"L","stat_cla":"total_increasing"}));
    let e = &n.entities[0];
    assert_eq!((n.candidate.kind.as_str(), e.fields[0].id.as_str()), ("water_meter", "water"));
    assert_eq!(e.read(&e.fields[0], "1500", &Value::Null), Some(json!(1.5)));
    assert_eq!(node("sensor", json!({"stat_t":"m","dev_cla":"gas","unit_of_meas":"m³"})).candidate.kind, "gas_meter");
    let alarm = node("binary_sensor", json!({"stat_t":"m","dev_cla":"gas"})).candidate;
    assert_eq!((alarm.kind.as_str(), alarm.capabilities[0].id.as_str()), ("gas_leak", "gas_leak"));
    let alarm = node("binary_sensor", json!({"stat_t":"m","dev_cla":"carbon_monoxide"})).candidate;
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
    // What it says of the other light is what it had before.
    for (mode, past, now) in [("color_temp", "color", "color_temp"), ("hs", "color_temp", "color")] {
        let of = |role: &str| {
            let f = e.fields.iter().find(|f| f.id == role).unwrap();
            e.read(f, "", &json!({"color_mode":mode,"color_temp":250,"color":{"h":120,"s":100}})).unwrap()
        };
        assert!(of(past).is_null() && !of(now).is_null(), "{mode}");
        let f = e.fields.iter().find(|f| f.id == past).unwrap();
        assert_eq!(e.read(f, "", &json!({"state":"ON","color_mode":mode})), Some(Value::Null));
        // Many never tell the mode, but only what they shine with.
        let other = if f.role == "color" { json!({"color_temp":250}) } else { json!({"color":{"h":120,"s":100}}) };
        assert_eq!((e.read(f, "", &other), e.read(f, "", &json!({"state":"ON"}))), (Some(Value::Null), None));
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

    let n = node("fan", json!({"cmd_t":"f/set","pct_stat_t":"f/pct","pct_cmd_t":"f/pct/set","spd_rng_max":255}));
    let speed = |v: i32| n.entities[0].read(&n.entities[0].fields[1], &v.to_string(), &json!(v));
    assert_eq!((speed(0), speed(1), speed(255)), (Some(json!(0.)), Some(json!(1.)), Some(json!(100.))), "slow is not off");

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
        rebuild(&mut n.candidate, &mut n.entities, &mut Kept::new());
        let unit = n.candidate.capabilities.iter().find(|c| c.id == "flow").unwrap().unit.clone().unwrap();
        let e = n.entities.iter().find(|e| e.domain == "sensor").unwrap();
        (unit, e.read(&e.fields[0], "0.6", &json!(0.6)).unwrap().as_f64().unwrap().round())
    };
    assert_eq!((flow("Water valve"), flow("Recuperator")), (("L/min".into(), 10.), ("m³/h".into(), 1.)));
    let limit = json!({"p":"number","name":"Flow","unit_of_meas":"L/h","min":60,"max":600,"step":60,"stat_t":"f","cmd_t":"g"});
    let mut n = node("device", json!({"dev":{"ids":"1","name":"Water valve"},"cmps":{"valve":{"p":"switch","stat_t":"s","cmd_t":"c"},"flow":limit}}));
    for _ in 0..2 {
        let cap = n.candidate.capabilities.iter().find(|c| c.id == "flow").unwrap();
        assert_eq!((cap.min, cap.max, cap.step), (Some(1.), Some(10.), Some(1.)));
        rebuild(&mut n.candidate, &mut n.entities, &mut Kept::new());
    }
}

#[test]
fn what_every_control_says_and_takes() {
    let color = json!({"hs_cmd_t":"h","hs_stat_t":"h"});
    let xy = json!({"xy_cmd_t":"h","xy_stat_t":"h"});
    let one = json!({"stat_t":"s","cmd_t":"c"});
    let whole = json!({"rgb_cmd_t":"r","clr_temp_cmd_t":"t","on_cmd_type":"brightness","bri_cmd_t":"d","stat_t":"s"});
    let robot = json!({"stat_t":"s","cmd_t":"c","set_fan_spd_t":"f","fanspd_lst":"max","sup_feat":["locate","stop","start"]});
    let tuned = |t: &str| json!({"name":"Limit","stat_t":"s","cmd_t":"c","cmd_tpl":t});
    for (domain, a, cap, says, value, order, sent) in [
        ("lock", one.clone(), "lock", "LOCKED", json!(true), json!(true), Some("LOCK")),
        ("lock", one.clone(), "lock", "JAMMED", Value::Null, json!(false), Some("UNLOCK")),
        ("switch", one.clone(), "on", "true", json!(true), json!(false), Some("OFF")),
        ("switch", one.clone(), "on", "0", json!(false), json!(true), Some("ON")),
        ("light", color, "color", "120,100", json!("#00ff00"), json!("#0000ff"), Some("240.0,100.0")),
        ("light", xy, "color", "0.7,0.3", json!("#ff0500"), json!("#000000"), Some("0.0,0.0")),
        ("light", whole.clone(), "on", "ON", json!(true), json!(false), Some("0")),
        ("light", whole, "color_temp", "250", json!(4000.0), json!(2000), Some("500")),
        ("cover", one.clone(), "position", "open", json!(100), json!(0), Some("CLOSE")),
        ("cover", one.clone(), "position", "closed", json!(0), json!(100), Some("OPEN")),
        ("cover", one.clone(), "position", "closed", json!(0), json!(50), None),
        ("vacuum", robot.clone(), "action", "", Value::Null, json!("locate"), Some("locate")),
        ("vacuum", robot.clone(), "action", "", Value::Null, json!("stop"), Some("stop")),
        ("vacuum", robot, "action", "", Value::Null, json!("start"), Some("start")),
        ("number", tuned(r#"{"limit": {{ value }}}"#), "limit", "7", json!(7.0), json!(16), Some(r#"{"limit": 16}"#)),
        ("number", tuned("{{ value | int }}"), "limit", "7", json!(7.0), json!(16.4), Some("16")),
        ("select", tuned(r#"{"limit": "{{ value }}"}"#), "limit", "a", json!("a"), json!("a"), Some(r#"{"limit": "a"}"#)),
        // A word does not go on with something else in a message in JSON.
        ("select", tuned(r#"{"limit": "{{ value }}"}"#), "limit", "a", json!("a"), json!(r#"a", "b": "c"#), None),
        ("climate", json!({"mode_cmd_t":"m","mode_stat_t":"m","temp_cmd_t":"t"}), "mode", "heat", json!("heat"), json!("off"), Some("off")),
    ] {
        let n = node(domain, a);
        let e = &n.entities[0];
        let f = e.fields.iter().find(|f| f.id == cap).unwrap_or_else(|| panic!("{domain} {cap}"));
        if !says.is_empty() {
            assert_eq!(e.read(f, says, &Value::Null), Some(value), "{domain} {cap}");
        }
        assert_eq!(e.encode(f, &order).as_deref(), sent, "{domain} {cap}");
    }
    // The ends of the scale of a lamp, and what makes no sense.
    let n = node("light", json!({"bri_cmd_t":"b","bri_stat_t":"b","clr_temp_cmd_t":"t","clr_temp_stat_t":"t","cmd_t":"c"}));
    let e = &n.entities[0];
    let f = |id: &str| e.fields.iter().find(|f| f.id == id).unwrap();
    assert_eq!(
        (e.encode(f("brightness"), &json!(100)).unwrap(), e.read(f("color_temp"), "0", &Value::Null), e.encode(f("color_temp"), &json!(0))),
        ("255".into(), None, None)
    );
    // A word of its own for “on” leaves nothing to be guessed.
    let n = node("switch", json!({"stat_t":"s","cmd_t":"c","pl_on":"AN","pl_off":"AUS"}));
    assert_eq!(
        ["AN", "AUS", "ON", "1"].map(|s| n.entities[0].read(&n.entities[0].fields[0], s, &Value::Null)),
        [Some(json!(true)), Some(json!(false)), None, None]
    );
    // For Home Assistant the “on” of a sensor in a door means that it is not locked.
    let n = node("binary_sensor", json!({"stat_t":"s","dev_cla":"lock"}));
    let says = |s: &str| n.entities[0].read(&n.entities[0].fields[0], s, &Value::Null);
    assert_eq!(
        (n.entities[0].fields[0].id.as_str(), ["ON", "OFF", "what"].map(says)),
        ("lock", [Some(json!(false)), Some(json!(true)), Some(Value::Null)])
    );
    assert_eq!(n.candidate.kind, "lock");
    // What Home Assistant says its things cannot do is not offered.
    let caps = |domain: &str, can: u64| entities::fields(domain, &json!({"supported_features":can}), "");
    let buttons = |can: u64| caps("cover", can).into_iter().find(|c| c.id == "action").map(|c| c.options);
    assert_eq!([buttons(0), buttons(1), buttons(11)], [None, Some(vec!["open".into()]), Some(["open", "stop", "close"].map(String::from).to_vec())]);
    let target = |can: u64| caps("climate", can).iter().any(|c| c.id == "target_temperature");
    assert_eq!([target(2), target(1), target(3)], [false, true, true], "between two temperatures is not one");
}

#[test]
fn what_a_sensor_measures_and_in_what() {
    for (class, unit, id, one, kind) in [
        ("atmospheric_pressure", "Pa", "pressure", 0.01, "climate_sensor"),
        ("pressure", "kPa", "pressure", 10., "climate_sensor"),
        ("pressure", "bar", "pressure", 1000., "climate_sensor"),
        ("pressure", "inHg", "pressure", 33.86389, "climate_sensor"),
        ("temperature", "C", "temperature", 1., "climate_sensor"),
        ("carbon_dioxide", "ppm", "co2", 1., "climate_sensor"),
        ("volatile_organic_compounds", "µg/m³", "voc", 1., "other"),
        ("pm2_5", "µg/m³", "pm25", 1., "other"),
        ("sound_pressure", "dB", "noise", 1., "other"),
        ("precipitation", "mm", "rain", 1., "weather"),
        ("precipitation_intensity", "mm/h", "rain_rate", 1., "other"),
        ("precipitation_intensity", "in/h", "rain_rate", 25.4, "other"),
        ("precipitation", "in", "rain", 25.4, "weather"),
        ("wind_speed", "mph", "wind_speed", 0.44704, "weather"),
        ("wind_speed", "kn", "wind_speed", 0.514444, "weather"),
        ("power", "mW", "power", 0.001, "meter"),
        ("energy", "Wh", "energy", 0.001, "meter"),
        ("energy", "MWh", "energy", 1000., "meter"),
        ("energy", "GJ", "energy", 1000. / 3.6, "meter"),
        ("energy", "mWh", "energy", 1e-6, "meter"),
        ("voltage", "mV", "voltage", 0.001, "meter"),
        ("current", "mA", "current", 0.001, "other"),
        ("water", "gal", "water", 0.003785411784, "water_meter"),
        ("gas", "ft³", "gas", 0.028316846592, "gas_meter"),
        ("gas", "CCF", "gas", 2.8316846592, "gas_meter"),
        ("battery", "%", "battery", 1., "other"),
    ] {
        let n = node("sensor", json!({"stat_t":"s","dev_cla":class,"unit_of_meas":unit}));
        let e = &n.entities[0];
        let says = e.read(&e.fields[0], "1", &json!(1)).unwrap().as_f64().unwrap();
        assert!((says - one).abs() < one * 1e-9, "{class} in {unit} is {says}");
        assert_eq!((e.fields[0].id.as_str(), n.candidate.kind.as_str()), (id, kind), "{class}");
    }
    for (class, id, kind) in
        [("presence", "occupancy", "motion"), ("smoke", "smoke", "smoke"), ("window", "contact", "contact"), ("moisture", "leak", "leak")]
    {
        let c = node("binary_sensor", json!({"stat_t":"s","dev_cla":class})).candidate;
        assert_eq!((c.capabilities[0].id.as_str(), c.kind.as_str()), (id, kind));
    }
    for (domain, name, kind) in [
        ("switch", "Wallbox", "ev_charger"),
        ("sensor", "Solar roof", "solar"),
        ("sensor", "Powerwall", "battery"),
        ("switch", "Water heater", "boiler"),
        ("fan", "Ceiling", "switch"),
        ("switch", "TV corner", "tv"),
        ("switch", "TVOC sensor", "switch"),
    ] {
        assert_eq!(node(domain, json!({"stat_t":"s","cmd_t":"c","dev":{"ids":"1","name":name}})).candidate.kind, kind, "{name}");
    }
}

#[tokio::test]
async fn it_ends_on_a_quiet_broker_too() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mqtt = Arc::new(Mqtt::default());
    let work = tokio::spawn(mqtt.clone().run(hub.clone()));
    sleep(Duration::from_millis(50)).await;
    {
        let mut b = mqtt.broker.lock().await;
        let a = json!({"dev":{"ids":"x"},"stat_t":"pir","dev_cla":"motion","off_dly":0.05});
        b.config(&hub, "ha", "ha/binary_sensor/x/config", a.to_string().as_bytes()).unwrap();
        let c = &b.nodes["mqtt:x"].candidate;
        let d = json!({"id":"x","name":"Hall","key":c.key,"kind":"motion","adapter":"mqtt","capabilities":c.capabilities,"state":{}});
        hub.insert_for_test(Device { config: c.config.clone(), ..serde_json::from_value(d).unwrap() });
        b.message(&hub, "pir", b"ON").unwrap();
        b.settle(&hub);
    }
    let moves = || hub.device("x").unwrap().state["motion"].clone();
    assert_eq!(moves(), true);
    timeout(Duration::from_secs(5), async {
        while moves() != false {
            sleep(Duration::from_millis(50)).await
        }
    })
    .await
    .unwrap();
    work.abort();
}

/// A radio sensor sends only that somebody moves.
#[test]
fn what_never_says_that_it_is_over_ends_by_itself() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mut b = Broker::default();
    let a = json!({"dev":{"ids":"x"},"stat_t":"pir","dev_cla":"motion","off_dly":0.05});
    b.config(&hub, "ha", "ha/binary_sensor/x/config", a.to_string().as_bytes()).unwrap();
    let c = &b.nodes["mqtt:x"].candidate;
    let d = json!({"id":"x","name":"Hall","key":c.key,"kind":"motion","adapter":"mqtt","capabilities":c.capabilities,"state":{}});
    hub.insert_for_test(Device { config: c.config.clone(), ..serde_json::from_value(d).unwrap() });
    let moves = |hub: &Hub| hub.device("x").unwrap().state["motion"].clone();
    for _ in 0..2 {
        b.message(&hub, "pir", b"ON").unwrap();
        b.settle(&hub);
        assert_eq!(moves(&hub), true);
    }
    assert_eq!(b.ends.len(), 1);
    std::thread::sleep(Duration::from_millis(60));
    b.settle(&hub);
    assert_eq!((moves(&hub), b.ends.len()), (json!(false), 0));
    // It shares its topic with a light sensor, which has news meanwhile.
    let a = json!({"dev":{"ids":"z"},"stat_t":"both","dev_cla":"motion","off_dly":0.05,"val_tpl":"{{ value_json.motion }}"});
    b.config(&hub, "ha", "ha/binary_sensor/z/config", a.to_string().as_bytes()).unwrap();
    let c = &b.nodes["mqtt:z"].candidate;
    let d = json!({"id":"z","name":"Yard","key":c.key,"kind":"motion","adapter":"mqtt","capabilities":c.capabilities,"state":{}});
    hub.insert_for_test(Device { config: c.config.clone(), ..serde_json::from_value(d).unwrap() });
    b.message(&hub, "both", br#"{"motion":"ON","lux":20}"#).unwrap();
    b.message(&hub, "both", br#"{"lux":22}"#).unwrap();
    b.settle(&hub);
    assert_eq!(hub.device("z").unwrap().state["motion"], true);
    std::thread::sleep(Duration::from_millis(60));
    b.settle(&hub);
    assert_eq!(hub.device("z").unwrap().state["motion"], false);
    // Nor does it matter that the same message brings a reading nobody has described.
    let a = json!({"dev":{"ids":"z"},"stat_t":"both","dev_cla":"battery","unit_of_meas":"%","val_tpl":"{{ value_json.battery }}"});
    b.config(&hub, "ha", "ha/sensor/z/config", a.to_string().as_bytes()).unwrap();
    b.message(&hub, "both", br#"{"motion":"ON","battery":90,"humidity":60}"#).unwrap();
    let z = hub.device("z").unwrap();
    assert_eq!((&z.state["motion"], &z.state["humidity"]), (&json!(true), &json!(60.)));
    std::thread::sleep(Duration::from_millis(60));
    b.settle(&hub);
    assert_eq!(hub.device("z").unwrap().state["motion"], false);
    // The broker goes away meanwhile, and keeps nothing of it.
    b.message(&hub, "pir", b"ON").unwrap();
    b.last.clear();
    hub.set_online("x", false);
    std::thread::sleep(Duration::from_millis(60));
    b.settle(&hub);
    assert_eq!((moves(&hub), hub.device("x").unwrap().online), (json!(false), false));
    // So does the hub.
    hub.report("x", Map::from_iter([("motion".into(), json!(true))]));
    let mut anew = Broker::default();
    anew.restore(&hub);
    std::thread::sleep(Duration::from_millis(60));
    anew.settle(&hub);
    assert_eq!(moves(&hub), false);
    // A bolt whose "on" is unlocked is locked when that is over.
    let a = json!({"dev":{"ids":"y"},"stat_t":"bolt","dev_cla":"lock","off_dly":0.05});
    b.config(&hub, "ha", "ha/binary_sensor/y/config", a.to_string().as_bytes()).unwrap();
    let c = &b.nodes["mqtt:y"].candidate;
    let d = json!({"id":"y","name":"Bolt","key":c.key,"kind":"lock","adapter":"mqtt","capabilities":c.capabilities,"state":{}});
    hub.insert_for_test(Device { config: c.config.clone(), ..serde_json::from_value(d).unwrap() });
    for (said, now, later) in [(b"ON".as_slice(), false, true), (b"OFF", true, true)] {
        b.message(&hub, "bolt", said).unwrap();
        b.settle(&hub);
        assert_eq!(hub.device("y").unwrap().state["lock"], now);
        std::thread::sleep(Duration::from_millis(60));
        b.settle(&hub);
        assert_eq!(hub.device("y").unwrap().state["lock"], later);
    }
    assert!(!discovery::valid_topic("a\u{1}b"), "for such a topic a broker hangs up");
}

/// An inverter sleeps at night, and the gateway that spoke for it is still there.
#[test]
fn what_counts_for_a_time_is_not_known_after_it() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mut b = Broker::default();
    let of = |id: &str, more: Value| {
        let mut a = json!({"dev":{"ids":"sun"},"uniq_id":id,"stat_t":"sun/now","avty_t":"dtu","unit_of_meas":"W","dev_cla":"power","name":id});
        a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        a.to_string()
    };
    b.config(&hub, "ha", "ha/sensor/sun/power/config", of("power", json!({"exp_aft":0.05})).as_bytes()).unwrap();
    b.config(&hub, "ha", "ha/sensor/sun/most/config", of("most", json!({"stat_t":"sun/most"})).as_bytes()).unwrap();
    let c = &b.nodes["mqtt:sun"].candidate;
    let d = json!({"id":"sun","name":"Roof","key":c.key,"kind":"solar","adapter":"mqtt","capabilities":c.capabilities,"state":{}});
    hub.insert_for_test(Device { config: c.config.clone(), ..serde_json::from_value(d).unwrap() });
    let shown = |hub: &Hub| hub.device("sun").map(|d| (d.online, d.state.values().cloned().collect::<Vec<_>>())).unwrap();
    for (topic, said) in [("dtu", "online"), ("sun/most", "600"), ("sun/now", "380")] {
        b.message(&hub, topic, said.as_bytes()).unwrap();
        b.settle(&hub);
    }
    assert_eq!(shown(&hub).1.len(), 2);
    std::thread::sleep(Duration::from_millis(60));
    b.settle(&hub);
    assert_eq!((shown(&hub), b.ends.len()), ((true, vec![json!(600.)]), 0));
    // The gateway comes back and does not make it new.
    for said in ["offline", "online"] {
        b.message(&hub, "dtu", said.as_bytes()).unwrap();
    }
    assert_eq!(shown(&hub), (true, vec![json!(600.)]));
    b.message(&hub, "sun/now", b"5").unwrap();
    assert_eq!(shown(&hub).1.len(), 2);
    // What was found in the same message ends with it.
    b.message(&hub, "sun/now", br#"{"voltage":231}"#).unwrap();
    let timed = b.nodes["mqtt:sun"].entities.iter().filter(|e| e.expires().is_some()).map(|e| e.extra.as_deref());
    assert_eq!(timed.collect::<Vec<_>>(), [None, Some("voltage")]);
    b.message(&hub, "sun/now", b"5").unwrap();
    // The hub was restarted meanwhile, and nobody says anything any more.
    let mut anew = Broker::default();
    anew.restore(&hub);
    std::thread::sleep(Duration::from_millis(60));
    anew.settle(&hub);
    assert_eq!(shown(&hub).1, [json!(600.)]);
}

#[test]
fn attributes_in_a_message_of_their_own() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mut b = Broker::default();
    // The name of the room may stand before the topic or after it.
    let a = json!({"~":"hall","dev":{"ids":"x"},"stat_t":"~/state","dev_cla":"temperature","unit_of_meas":"°C","json_attr_t":"attributes/~","json_attr_tpl":"{{ value_json.data }}"});
    b.config(&hub, "ha", "ha/sensor/x/config", a.to_string().as_bytes()).unwrap();
    b.message(&hub, "attributes/hall", br#"{"data":{"voltage":3,"open":true,"firmware":"1.2","nothing":null},"other":1}"#).unwrap();
    let caps = &b.nodes["mqtt:x"].candidate.capabilities;
    assert_eq!(
        caps.iter().map(|c| (c.id.as_str(), c.kind.as_str())).collect::<Vec<_>>(),
        [("temperature", "number"), ("firmware", "text"), ("open", "bool"), ("voltage", "number")]
    );
    let d = json!({"id":"x","name":"Hall","key":"mqtt:x","kind":"other","adapter":"mqtt","capabilities":caps,"state":{}});
    hub.insert_for_test(Device { config: b.nodes["mqtt:x"].candidate.config.clone(), ..serde_json::from_value(d).unwrap() });
    b.message(&hub, "attributes/hall", br#"{"data":{"voltage":2.9,"open":false,"firmware":"1.30"}}"#).unwrap();
    b.message(&hub, "hall/state", b"21.5").unwrap();
    let state = json!({"voltage":2.9,"open":false,"firmware":"1.30","temperature":21.5});
    assert_eq!(Value::Object(hub.device("x").unwrap().state), state);
    // What cannot be a message of a sensor changes nothing.
    b.message(&hub, "hall/state", &[0xff, 0xfe]).unwrap();
    b.message(&hub, "hall/state", "9".repeat(40_000).as_bytes()).unwrap();
    b.message(&hub, "somebody/else", b"5").unwrap();
    assert_eq!(Value::Object(hub.device("x").unwrap().state), state);
}

#[test]
fn a_publisher_cannot_fill_the_memory() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mut b = Broker::default();
    let tell = |b: &mut Broker, topic: &str, a: Value| b.config(&hub, "ha", &format!("ha/switch/{topic}/config"), a.to_string().as_bytes()).unwrap();
    // One device that calls its outlet anew every time.
    for i in 0..1100 {
        tell(&mut b, "one", json!({"dev":{"ids":"one"},"cmd_t":"c","uniq_id":i.to_string()}));
    }
    let n = &b.nodes["mqtt:one"];
    assert!(n.names.len() <= 1024 && n.candidate.capabilities.len() == 1, "{}", n.names.len());
    for i in 1..2100 {
        tell(&mut b, &format!("s{i}"), json!({"dev":{"ids":format!("d{i}")},"cmd_t":"c"}));
    }
    assert_eq!(b.nodes.len(), 2048);
    let many: Map<_, _> = (0..129).map(|i| (format!("o{i}"), json!({"p":"switch","cmd_t":"c"}))).collect();
    assert!(parse("ha", "ha/device/many/config", json!({"dev":{"ids":"many"},"cmps":many}).to_string().as_bytes()).is_none());
    assert!(!tell(&mut b, "long", json!({"dev":{"ids":"x".repeat(600)},"cmd_t":"c"})));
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

/// A broker with a password that goes away, and a Frigate behind it that does the same.
#[tokio::test]
async fn nobody_stays_at_the_door_when_frigate_or_the_broker_goes() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let c = json!({"id":"c","name":"Front door","key":"c","kind":"camera","adapter":"camera","capabilities":[],"state":{}});
    hub.insert_for_test(Device { config: json!({}), ..serde_json::from_value(c).unwrap() });
    let mqtt =
        settings::Mqtt { port: listener.local_addr().unwrap().port(), username: "hub".into(), password: "s3cret".into(), ..Default::default() };
    hub.save_settings(settings::Settings { mqtt: Some(mqtt), ..Default::default() }).unwrap();
    hub.add_adapter(Arc::new(Mqtt::default()));
    let event = |label: &str| json!({"type":"new","after":{"id":label,"camera":"front_door","label":label,"end_time":null}}).to_string();
    let sees = async |label: &str, there: bool| {
        crate::adapters::makers::link_tests::until(&hub, "c", |d| d.state.get(label).is_some_and(|v| *v == there)).await;
    };
    let (mut s, _) = connection(&listener).await;
    publish(&mut s, "frigate/events", &event("package")).await;
    publish(&mut s, "frigate/events", &event("umbrella")).await;
    publish(&mut s, "frigate/events", "no event").await;
    sees("package", true).await;
    publish(&mut s, "frigate/available", "online").await;
    publish(&mut s, "frigate/available", "offline").await;
    sees("package", false).await;
    publish(&mut s, "frigate/events", &event("person")).await;
    sees("person", true).await;
    drop(s);
    sees("person", false).await;
    let (mut s, _) = connection(&listener).await;
    publish(&mut s, "frigate/events", &event("person")).await;
    sees("person", true).await;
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
    while hub.device(&d.id).unwrap().state.contains_key("on") {
        events.recv().await.unwrap();
    }
    assert!(hub.device(&d.id).unwrap().online, "its meter goes on");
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
    let fan = json!({"dev":{"ids":"plug42","name":"Plug"},"cmd_t":"fan/set","pct_cmd_t":"fan/speed","spd_rng_min":10});
    publish(&mut s, "homeassistant/fan/test/config", &fan.to_string()).await;
    while !hub.device(&d.id).unwrap().capabilities.iter().any(|c| c.id == "speed") {
        events.recv().await.unwrap();
    }
    hub.command(&d.id, "speed", json!(0)).await.unwrap();
    assert_eq!(&packet(&mut s).await.1[2..], b"fan/setOFF", "9 is not a speed of this one");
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
fn every_step_of_a_fan_stays_where_it_is() {
    for (min, max, says) in
        [(1, 3, [(0, "0"), (33, "1"), (67, "2"), (68, "3"), (100, "3")]), (10, 209, [(0, "9"), (1, "11"), (50, "109"), (99, "207"), (100, "209")])]
    {
        let n = node("fan", json!({"cmd_t":"c","pct_cmd_t":"p","pct_stat_t":"p","spd_rng_min":min,"spd_rng_max":max}));
        let e = &n.entities[0];
        let speed = e.fields.iter().find(|f| f.id == "speed").unwrap();
        for (percent, sent) in says {
            assert_eq!(e.encode(speed, &json!(percent)).unwrap(), sent, "{percent} % of {min} to {max}");
        }
        for step in min..=(min + 2) {
            let shown = e.read(speed, &step.to_string(), &json!(step)).unwrap();
            assert_eq!(e.read(speed, &e.encode(speed, &shown).unwrap(), &Value::Null), Some(shown));
        }
    }
}

#[test]
fn a_meter_that_has_gone_while_its_plug_is_there_uses_nothing() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mut b = Broker::default();
    for (domain, more) in [("switch", json!({"cmd_t":"on/set"})), ("sensor", json!({"dev_cla":"power","unit_of_meas":"W"}))] {
        let mut a = json!({"dev":{"ids":"p","name":"Plug"},"uniq_id":domain,"stat_t":format!("{domain}/s"),"avty_t":format!("{domain}/a")});
        a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        b.config(&hub, "ha", &format!("ha/{domain}/p/config"), a.to_string().as_bytes()).unwrap();
    }
    let c = &b.nodes["mqtt:p"].candidate;
    let d = json!({"id":"p","name":"Plug","key":c.key,"kind":"plug","adapter":"mqtt","capabilities":c.capabilities,"state":{}});
    hub.insert_for_test(Device { config: c.config.clone(), ..serde_json::from_value(d).unwrap() });
    // The broker has just been asked: what it keeps comes one after the other.
    b.asked = Some(Instant::now());
    for (topic, payload) in [("switch/a", "online"), ("switch/s", "ON"), ("sensor/s", "1000")] {
        b.message(&hub, topic, payload.as_bytes()).unwrap();
        b.settle(&hub);
    }
    assert_eq!(Value::Object(hub.device("p").unwrap().state), json!({"on":true}), "nobody has said that the meter is there");
    b.asked = Some(Instant::now() - ARRIVES);
    b.settle(&hub);
    assert_eq!(Value::Object(hub.device("p").unwrap().state), json!({"on":true}));
    let mut says = |topic: &str, payload: &str| {
        b.message(&hub, topic, payload.as_bytes()).unwrap();
        let d = hub.device("p").unwrap();
        (Value::Object(d.state), d.online)
    };
    assert_eq!(says("sensor/s", "1000"), (json!({"on":true}), true));
    assert_eq!(says("sensor/a", "online"), (json!({"on":true,"power":1000.0}), true));
    assert_eq!(says("sensor/a", "offline"), (json!({"on":true}), true));
    assert_eq!(says("sensor/s", "900"), (json!({"on":true}), true));
    assert_eq!(says("sensor/a", "online"), (json!({"on":true,"power":900.0}), true), "what it said last counts again");
    says("sensor/a", "offline");
    assert_eq!(says("switch/a", "offline"), (json!({"on":true}), false), "a device that has gone keeps what it said last");
}

#[test]
fn what_the_broker_has_kept_waits_for_the_word_that_its_sensor_is_there() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mut b = Broker::default();
    for (domain, id, more) in
        [("switch", "on", json!({"cmd_t":"on/set"})), ("binary_sensor", "leak", json!({"dev_cla":"moisture"})), ("sensor", "t", json!({}))]
    {
        let mut a = json!({"dev":{"ids":"p"},"name":id,"uniq_id":id,"stat_t":format!("{id}/s"),"avty_t":format!("{id}/a")});
        a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        b.config(&hub, "ha", &format!("ha/{domain}/p/config"), a.to_string().as_bytes()).unwrap();
    }
    let c = &b.nodes["mqtt:p"].candidate;
    // It was dry when the hub went off.
    let d = json!({"id":"p","name":"Tap","key":c.key,"kind":"plug","adapter":"mqtt","capabilities":c.capabilities,"state":{"leak":false,"t":"old"}});
    hub.insert_for_test(Device { config: c.config.clone(), ..serde_json::from_value(d).unwrap() });
    b.asked = Some(Instant::now());
    let mut events = hub.events.subscribe();
    let mut says = |topic: &str, payload: &str| {
        b.message(&hub, topic, payload.as_bytes()).unwrap();
        Value::Object(hub.device("p").unwrap().state)
    };
    says("on/a", "online");
    assert_eq!(says("t/s", "new"), json!({"leak":false,"t":"old"}));
    says("t/a", "what");
    assert_eq!(says("t/a", "online"), json!({"leak":false,"t":"new"}), "it is there, and so is what was kept of it");
    assert_eq!(says("leak/s", "ON"), json!({"leak":false,"t":"new"}));
    assert_eq!(says("leak/a", "offline"), json!({"t":"new"}));
    assert!(std::iter::from_fn(|| events.try_recv().ok()).all(|e| !matches!(e, HubEvent::Notification { .. })), "no false alarm");
    assert_eq!(says("leak/a", "online"), json!({"leak":true,"t":"new"}));
}

#[test]
fn a_sensor_that_has_gone_does_not_take_along_one_that_never_tells() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mut b = Broker::default();
    for (id, more) in [("t", json!({})), ("h", json!({"avty_t":"h/a"}))] {
        let mut a = json!({"dev":{"ids":"p"},"name":id,"uniq_id":id,"stat_t":format!("{id}/s")});
        a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        b.config(&hub, "ha", &format!("ha/sensor/{id}/config"), a.to_string().as_bytes()).unwrap();
    }
    let c = &b.nodes["mqtt:p"].candidate;
    let d = json!({"id":"p","name":"Room","key":c.key,"kind":"sensor","adapter":"mqtt","capabilities":c.capabilities,"state":{"h":"old"}});
    hub.insert_for_test(Device { config: c.config.clone(), ..serde_json::from_value(d).unwrap() });
    hub.set_online("p", false);
    let mut says = |topic: &str, payload: &str| {
        b.message(&hub, topic, payload.as_bytes()).unwrap();
        let d = hub.device("p").unwrap();
        (d.online, Value::Object(d.state))
    };
    assert_eq!(says("h/a", "offline"), (false, json!({"h":"old"})), "nobody has heard the other one yet");
    assert_eq!(says("t/s", "20"), (true, json!({"t":"20"})));
    assert!(says("h/a", "online").0);
    assert_eq!(says("h/s", "50"), (true, json!({"t":"20","h":"50"})));
    assert_eq!(says("h/a", "offline"), (true, json!({"t":"20"})));
    assert_eq!(says("t/s", "21"), (true, json!({"t":"21"})));
}

#[test]
fn a_thermometer_that_tells_its_battery_is_no_meter() {
    let of = |all: &[(&str, &str, &str)]| {
        let part = |(class, unit, p): &(&str, &str, &str)| {
            let a = json!({"p":p,"dev_cla":class,"unit_of_meas":unit,"uniq_id":format!("{p}{class}{unit}"),"stat_t":"x","val_tpl":format!("{{{{ value_json.{class} }}}}")});
            (format!("{p}{class}"), if unit.is_empty() { json!({"p":p,"dev_cla":class,"uniq_id":class,"stat_t":"y"}) } else { a })
        };
        node("device", json!({"dev":{"ids":"x","name":"Study"},"cmps":Value::Object(all.iter().map(part).collect())})).candidate
    };
    let climate = [("temperature", "°C", "sensor"), ("humidity", "%", "sensor"), ("battery", "%", "sensor"), ("voltage", "mV", "sensor")];
    assert_eq!((of(&climate).kind.as_str(), of(&climate[3..]).kind.as_str()), ("climate_sensor", "meter"));
    // That there is power is no number of watts.
    let plug = of(&[("power", "", "binary_sensor"), ("power", "W", "sensor"), ("energy", "kWh", "sensor")]);
    let mut ids: Vec<_> = plug.capabilities.iter().map(|c| c.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["energy", "power", "powered"]);
    // Under 0.1.0 it was called "power", and automations go on by that name.
    let a = json!({"dev":{"ids":"x"},"stat_t":"y","dev_cla":"power","uniq_id":"runs"});
    let n = node("binary_sensor", a);
    let (from, _) = n.names.iter().next().unwrap();
    let mut names = std::collections::HashMap::from([(from.replace(" powered", " power"), "power".to_string())]);
    let mut c = n.candidate.clone();
    rebuild(&mut c, &mut n.entities.clone(), &mut names);
    assert_eq!(c.capabilities.iter().map(|c| (c.id.as_str(), c.kind.as_str())).collect::<Vec<_>>(), [("power", "bool")]);
    // The air outside is not the air inside, whichever of them is told first.
    let n = node("sensor", json!({"dev":{"ids":"x"},"stat_t":"x","dev_cla":"humidity","unit_of_meas":"%","val_tpl":"{{ value_json.humidity }}"}));
    let first = json!({"humidity":50,"outdoor_temperature":8});
    let mut all = n.entities.clone();
    all.extend(discovery::extras(&n.entities, "x", &first.to_string(), &first));
    let mut c = n.candidate.clone();
    rebuild(&mut c, &mut all, &mut n.names.clone());
    let then = json!({"humidity":50,"outdoor_temperature":8,"temperature":21});
    assert_eq!(discovery::extras(&all, "x", &then.to_string(), &then).len(), 1);
    // A unit that is told only later is read as well, and once.
    let mut all = n.entities.clone();
    let units = [json!({"humidity":50,"power":5}), json!({"humidity":50,"power":{"value":5,"unit":"kW"}})].map(|said| {
        let more = discovery::extras(&all, "x", &said.to_string(), &said);
        let units: Vec<_> = more.iter().map(|e| e.a["said_unit"].clone()).collect();
        all.retain(|e| e.extra.is_none());
        all.extend(more);
        rebuild(&mut n.candidate.clone(), &mut all, &mut n.names.clone());
        assert!(discovery::extras(&all, "x", &said.to_string(), &said).is_empty());
        units
    });
    assert_eq!(units, [vec![Value::Null], vec![json!("kW")]]);
}

#[test]
fn a_door_that_is_open_as_true_and_a_value_with_its_time() {
    let door = node(
        "binary_sensor",
        json!({"dev":{"ids":"x"},"stat_t":"x","dev_cla":"door","uniq_id":"d","val_tpl":"{{ value_json.open | is_defined }}","pl_on":"True","pl_off":"False"}),
    );
    let read = |said: Value| door.entities[0].read(&door.entities[0].fields[0], &said.to_string(), &said);
    assert_eq!((read(json!({"open": true})), read(json!({"open": false}))), (Some(json!(true)), Some(json!(false))));
    let online = json!({"value_template": "{{ value_json.up }}", "payload_available": "True", "payload_not_available": "False"});
    assert_eq!(discovery::available(&online, "", &json!({"up": false})), Some(false));

    let sensor = |reads: &str| {
        node("sensor", json!({"dev":{"ids":"z"},"stat_t":"z","dev_cla":"temperature","unit_of_meas":"°C","uniq_id":"z","val_tpl":reads}))
    };
    let mut wave = sensor("{{ value_json.value }}");
    let said = json!({"time": 1_798_331_522_123_i64, "value": 21.4});
    let extras = |n: &Node| discovery::extras(&n.entities, "z", &said.to_string(), &said);
    assert!(extras(&wave).is_empty());
    // An earlier version took it for a reading.
    let time = extras(&sensor("{{ value_json.degrees }}")).remove(0);
    wave.entities.push(time);
    rebuild(&mut wave.candidate, &mut wave.entities, &mut wave.names);
    assert_eq!(wave.candidate.capabilities.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["temperature"]);
}

#[test]
fn two_outlets_and_two_blinds_of_one_device_stay_apart() {
    let volts = |id: &str| json!({"p":"sensor","dev_cla":"voltage","unit_of_meas":"V","uniq_id":id,"stat_t":id,"val_tpl":"{{ value_json.voltage }}"});
    let mut n = node("device", json!({"dev":{"ids":"x","name":"Strip"},"o":{"name":"Zigbee2MQTT"},"cmps":{"a":volts("a"),"b":volts("b")}}));
    for topic in ["a", "b"] {
        let said = json!({"voltage":230,"energy":{"value":1,"unit":"kWh"}});
        let more = discovery::extras(&n.entities, topic, &said.to_string(), &said);
        assert_eq!(more[0].a["origin"]["name"], "Zigbee2MQTT");
        n.entities.extend(more);
    }
    let of = |n: &Node, topic: &str| n.entities.iter().find(|e| e.extra.is_some() && e.a["state_topic"] == topic).unwrap().fields[0].id.clone();
    for _ in 0..3 {
        rebuild(&mut n.candidate, &mut n.entities, &mut n.names);
        assert_eq!([of(&n, "a"), of(&n, "b")], ["energy", "energy_2"]);
    }

    let cover = |id: &str, more: Value| {
        let mut a = json!({"p":"cover","name":id,"uniq_id":id,"cmd_t":format!("{id}/set"),"pos_t":format!("{id}/at"),"dev_cla":"garage"});
        a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        a
    };
    let blind = json!({"p":"cover","name":"a","uniq_id":"a","set_pos_t":"a/to","pos_t":"a/at"});
    let n = node("device", json!({"dev":{"ids":"y","name":"Blinds"},"cmps":{"a":blind,"b":cover("b", json!({}))}}));
    let ids = |n: &Node| n.candidate.capabilities.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
    assert!(ids(&n).iter().all(|id| ["", "_2"].contains(&crate::recorder::channel(id).1)), "{:?}", ids(&n));
    let first: Vec<_> = n.entities[0].fields.iter().map(|f| crate::recorder::channel(&f.id).1.to_string()).collect();
    let second: Vec<_> = n.entities[1].fields.iter().map(|f| crate::recorder::channel(&f.id).1.to_string()).collect();
    assert!(first.iter().all(|s| s.is_empty()) && second.len() > 1 && second.iter().all(|s| s == "_2"), "{:?}", ids(&n));
    // A status that came first makes no second blind of the only one.
    let state = json!({"p":"sensor","name":"Work state","uniq_id":"a","stat_t":"s"});
    let n = node("device", json!({"dev":{"ids":"z","name":"Gate"},"cmps":{"a":state,"b":cover("b", json!({}))}}));
    assert_eq!(ids(&n), ["status", "action", "position", "work_state"]);
    // Of two gates that tell more or less every one keeps its own words together.
    let shows = json!({"p":"cover","name":"a","uniq_id":"a","stat_t":"a","dev_cla":"garage"});
    let n = node("device", json!({"dev":{"ids":"z","name":"Gate"},"cmps":{"a":shows,"b":cover("b", json!({}))}}));
    let second: Vec<_> = n.entities[1].fields.iter().map(|f| crate::recorder::channel(&f.id).1.to_string()).collect();
    assert!(second.len() > 1 && second.iter().all(|s| s == "_2"), "{:?}", ids(&n));
    // Nor does it take a number from between two gates, and it may be announced before them.
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mut b = Broker::default();
    for (domain, id) in [("sensor", "s"), ("cover", "a"), ("cover", "b")] {
        let a = json!({"dev":{"ids":"q"},"name":if domain == "sensor" { "Status" } else { id },"uniq_id":id,"stat_t":id,"cmd_t":format!("{id}/set"),"dev_cla":(domain == "cover").then_some("garage")});
        b.config(&hub, "ha", &format!("ha/{domain}/{id}/config"), a.to_string().as_bytes()).unwrap();
    }
    let all: Vec<_> = b.nodes["mqtt:q"].candidate.capabilities.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(all, ["status", "action", "status_2", "action_2", "other_status"]);
    // What the second one tells only later is that of the second one.
    let (kept, caps) = (b.nodes["mqtt:q"].names.clone(), &b.nodes["mqtt:q"].candidate.capabilities);
    let of = |id: &str| kept.iter().find(|(_, x)| *x == id).unwrap().0.rsplit_once(' ').unwrap().0.to_string();
    assert_eq!([of("action"), of("action_2"), "new".into()].map(|e| entities::drive("cover", &e, caps, &kept)), ["", "_2", "_3"]);
    // Warmth in kelvins, but not the white of a lamp.
    let warm = |class: &str| node("sensor", json!({"dev":{"ids":"k"},"name":"T","stat_t":"t","dev_cla":class,"unit_of_meas":"K"}));
    let read = |n: &Node| n.entities[0].read(&n.entities[0].fields[0], "293.15", &Value::Null);
    assert_eq!((read(&warm("temperature")), read(&warm("color_temp"))), (Some(json!(20.0)), Some(json!(293.15))));
    let desk = node("sensor", json!({"dev":{"ids":"k"},"name":"Desk color temperature","stat_t":"t","unit_of_meas":"K"}));
    assert_eq!(desk.candidate.capabilities[0].id, "desk_color_temperature");
}

#[test]
fn a_child_lock_is_no_door() {
    // As Zigbee2MQTT describes a plug.
    let cmps = json!({
        "s":{"p":"switch","name":null,"uniq_id":"s","stat_t":"x","cmd_t":"x/set","val_tpl":"{{ value_json.state }}"},
        "p":{"p":"sensor","dev_cla":"power","unit_of_meas":"W","uniq_id":"p","stat_t":"x","val_tpl":"{{ value_json.power }}"},
        "l":{"p":"lock","name":"Child lock","uniq_id":"l","stat_t":"x","cmd_t":"x/set/child_lock","val_tpl":"{{ value_json.child_lock }}"}});
    let mut n = node("device", json!({"dev":{"ids":"x","name":"Plug","mdl":"Smart plug"},"cmps":cmps}));
    let lock = |n: &Node| n.candidate.capabilities.iter().find(|c| c.id == "child_lock").is_some_and(|c| c.setting && c.writable);
    assert!(n.candidate.kind != "lock" && lock(&n), "{} {:?}", n.candidate.kind, n.candidate.capabilities);
    // Also where an earlier version took it for one.
    n.names.values_mut().filter(|was| *was == "child_lock").for_each(|was| *was = "lock".into());
    rebuild(&mut n.candidate, &mut n.entities, &mut n.names);
    assert!(lock(&n));
    // One that can only be looked at.
    let told = json!({"dev":{"ids":"y","name":"Valve"},"p":"binary_sensor","dev_cla":"lock","name":"Child lock","uniq_id":"b","stat_t":"y"});
    let caps = node("binary_sensor", told).candidate.capabilities;
    assert!(caps.len() == 1 && caps[0].id == "child_lock" && caps[0].setting && !caps[0].writable, "{caps:?}");
    // How far its update has come is no reading.
    let said = json!({"state":"ON","power":3,"voltage":230,"update":{"state":"idle","installed_version":1}});
    let more = discovery::extras(&n.entities, "x", &said.to_string(), &said);
    assert!(more.len() == 1 && more[0].origin().ends_with(" voltage voltagex"), "{}", more[0].origin());
}

#[test]
fn a_lamp_with_two_topics_shines_as_it_was_told_last() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mut b = Broker::default();
    let a = json!({"dev":{"ids":"l","name":"Lamp"},"uniq_id":"l","cmd_t":"c","stat_t":"s","rgb_cmd_t":"rgb/set","rgb_stat_t":"rgb","clr_temp_cmd_t":"k/set","clr_temp_stat_t":"k"});
    b.config(&hub, "ha", "ha/light/l/config", a.to_string().as_bytes()).unwrap();
    let c = &b.nodes["mqtt:l"].candidate;
    let d = json!({"id":"l","name":"Lamp","kind":"light","adapter":"mqtt","key":"mqtt:l","capabilities":c.capabilities});
    hub.insert_for_test(Device { config: c.config.clone(), ..serde_json::from_value(d).unwrap() });
    let mut told = |topic: &str, said: &str| {
        b.message(&hub, topic, said.as_bytes()).unwrap();
        let d = hub.device_by_key("mqtt", "mqtt:l").unwrap();
        (d.state.get("color").cloned(), d.state.get("color_temp").cloned())
    };
    assert_eq!(told("rgb", "255,0,0"), (Some(json!("#ff0000")), None));
    assert_eq!(told("k", "370"), (None, Some(json!(2703.0))));
    assert_eq!(told("rgb", "0,255,0"), (Some(json!("#00ff00")), None));
    // It says after a new connection only how it shines now.
    b.last.clear();
    let lamp = |b: &mut Broker, topic: &str, said: &str| {
        b.message(&hub, topic, said.as_bytes()).unwrap();
        let d = hub.device_by_key("mqtt", "mqtt:l").unwrap();
        (d.state.get("color").cloned(), d.state.get("color_temp").cloned())
    };
    let (green, white) = ((Some(json!("#00ff00")), None), (None, Some(json!(2703.0))));
    assert_eq!(lamp(&mut b, "k", "370"), white);
    // Some say on a topic of its own which of the two it is, whatever they told last.
    let mut a = a.clone();
    a["clrm_stat_t"] = json!("mode");
    a["clrm_val_tpl"] = json!("{{ value_json.is }}");
    b.config(&hub, "ha", "ha/light/l/config", a.to_string().as_bytes()).unwrap();
    assert!(b.routes.contains_key("mode"));
    assert_eq!(lamp(&mut b, "rgb", "0,255,0"), green);
    assert_eq!(lamp(&mut b, "mode", r#"{"is":"color_temp"}"#), white);
    assert_eq!(lamp(&mut b, "rgb", "0,255,0"), white);
    assert_eq!(lamp(&mut b, "mode", r#"{"is":"rgb"}"#), green);
    // What it never tells stays as it was ordered.
    let mut deaf = b.nodes["mqtt:l"].entities[0].clone();
    let color = deaf.fields.iter().position(|f| f.role == "color").unwrap();
    deaf.fields[color].state.clear();
    assert!(!deaf.outshone(&deaf.fields[color], &b.last));
}

#[test]
fn what_was_found_in_a_message_stays_for_as_long_as_its_sensor() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mut b = Broker::default();
    let tell = |b: &mut Broker, topic: &str, humidity: &str| {
        let part = |name: &str, template: &str| json!({"p":"sensor","name":name,"uniq_id":name,"stat_t":topic,"val_tpl":template});
        let mut cmps = json!({"t":part("temperature", "{{ value_json.temperature }}")});
        if !humidity.is_empty() {
            cmps["z"] = part("Damp", humidity);
        }
        let a = json!({"dev":{"ids":"x"},"cmps":cmps});
        b.config(&hub, "ha", "ha/device/x/config", a.to_string().as_bytes()).unwrap();
        b.nodes["mqtt:x"].candidate.capabilities.iter().map(|c| c.id.clone()).collect::<Vec<_>>()
    };
    assert_eq!(tell(&mut b, "x", ""), ["temperature"]);
    b.message(&hub, "x", br#"{"temperature":21,"humidity":54}"#).unwrap();
    assert_eq!(tell(&mut b, "x", ""), ["temperature", "humidity"], "the same description once more");
    assert_eq!(tell(&mut b, "x", "{{ value_json.humidity }}"), ["temperature", "damp"], "it has one of its own now");
    b.message(&hub, "x", br#"{"temperature":21,"humidity":54,"voltage":3}"#).unwrap();
    assert_eq!(tell(&mut b, "x", ""), ["temperature", "voltage"]);
    assert_eq!(tell(&mut b, "y", ""), ["temperature"], "nobody has heard yet what comes there");
    b.message(&hub, "y", br#"{"temperature":21,"voltage":3}"#).unwrap();
    b.config(&hub, "ha", "ha/device/x/config", b"").unwrap();
    assert!(b.nodes["mqtt:x"].entities.is_empty() && b.routes.is_empty());
}

#[test]
fn an_outlet_keeps_its_name_when_another_one_goes() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mut b = Broker::default();
    let outlet =
        |n: u8| (format!("ha/switch/s{n}/config"), json!({"dev":{"ids":"s"},"uniq_id":n.to_string(),"cmd_t":format!("s/{n}/set")}).to_string());
    let commands =
        |b: &Broker| b.nodes["mqtt:s"].entities.iter().map(|e| (e.fields[0].id.clone(), e.fields[0].command.clone())).collect::<HashMap<_, _>>();
    for (topic, says) in [1, 2, 3].map(outlet) {
        b.config(&hub, "ha", &topic, says.as_bytes()).unwrap();
    }
    let d = &b.nodes["mqtt:s"].candidate;
    let stored = json!({"id":"s","name":"Strip","key":d.key,"kind":d.kind,"adapter":"mqtt","capabilities":d.capabilities,"state":{}});
    hub.insert_for_test(Device { config: d.config.clone(), ..serde_json::from_value(stored).unwrap() });
    b.config(&hub, "ha", &outlet(1).0, b"").unwrap();
    assert_eq!(commands(&b), HashMap::from([("on_2".into(), "s/2/set".into()), ("on_3".into(), "s/3/set".into())]));
    // An automation still knows the first one as “on”: nothing else may answer to that, not even after a restart.
    b = Broker::default();
    b.restore(&hub);
    b.config(&hub, "ha", &outlet(4).0, outlet(4).1.as_bytes()).unwrap();
    assert_eq!((commands(&b)["on_4"].as_str(), commands(&b)["on_2"].as_str(), commands(&b).get("on")), ("s/4/set", "s/2/set", None));
    b.config(&hub, "ha", &outlet(1).0, outlet(1).1.as_bytes()).unwrap();
    assert_eq!(commands(&b)["on"], "s/1/set", "it is back");

    // The way 0.1.0 has stored a device: its names of that day are those that count.
    let old = b.nodes["mqtt:s"].candidate.config["entities"].clone();
    assert!(old.is_array());
    hub.redefine("s", None, Some(old)).unwrap();
    b = Broker::default();
    b.restore(&hub);
    b.config(&hub, "ha", &outlet(2).0, b"").unwrap();
    b.config(&hub, "ha", &outlet(5).0, outlet(5).1.as_bytes()).unwrap();
    let all = [("on", "s/1/set"), ("on_3", "s/3/set"), ("on_4", "s/4/set"), ("on_5", "s/5/set")];
    assert_eq!(commands(&b), all.map(|(id, topic)| (id.to_string(), topic.to_string())).into());
}

#[test]
fn two_devices_may_speak_in_one_message() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mut b = Broker::default();
    for id in ["a", "b"] {
        let part = |what: &str, unit: &str| json!({"p":"sensor","uniq_id":format!("{id}{what}"),"dev_cla":what,"unit_of_meas":unit,"val_tpl":format!("{{{{ value_json.{what} }}}}")});
        let all =
            json!({"dev":{"ids":id,"name":id},"o":{"name":"x"},"stat_t":"both","cmps":{"t":part("temperature", "°C"),"h":part("humidity", "%")}});
        b.config(&hub, "ha", &format!("ha/device/{id}/config"), all.to_string().as_bytes()).unwrap();
    }
    b.message(&hub, "both", br#"{"temperature":20,"humidity":50}"#).unwrap();
    b.message(&hub, "both", br#"{"temperature":21,"humidity":50,"linkquality":80}"#).unwrap();
    for id in ["a", "b"] {
        assert_eq!(b.nodes[&format!("mqtt:{id}")].candidate.capabilities.len(), 3, "{id}");
    }
}

#[test]
fn a_meter_that_describes_itself_later_is_counted_once() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mut b = Broker::default();
    let sensor = |b: &mut Broker, name: &str, unit: &str, class: &str, template: &str| {
        let a = json!({"dev":{"ids":"m","name":"Meter"},"uniq_id":name,"stat_t":"m","dev_cla":class,"unit_of_meas":unit,"val_tpl":template});
        b.config(&hub, "ha", &format!("ha/sensor/{name}/config"), a.to_string().as_bytes()).unwrap();
    };
    let ids = |b: &Broker| b.nodes["mqtt:m"].candidate.capabilities.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
    sensor(&mut b, "p", "W", "power", "{{ value_json.power }}");
    b.message(&hub, "m", br#"{"power":5,"energy":100,"battery":true,"total":7}"#).unwrap();
    assert_eq!(ids(&b), ["power", "battery", "energy", "total"]);
    let a = json!({"dev":{"ids":"g"},"uniq_id":"g","stat_t":"g","dev_cla":"power","val_tpl":"{{ value_json.power }}","avty_t":"g/a"});
    b.config(&hub, "ha", "ha/sensor/g/config", a.to_string().as_bytes()).unwrap();
    b.message(&hub, "g", br#"{"power":5,"energy":100}"#).unwrap();
    let all = &b.nodes["mqtt:g"].entities;
    assert!(all.len() == 2 && all.iter().all(|e| e.availability().count() == 1), "what comes with a sensor goes with it");
    let c = &b.nodes["mqtt:m"].candidate;
    let d = json!({"id":"m","name":"Meter","key":c.key,"kind":"meter","adapter":"mqtt","capabilities":c.capabilities,"state":{}});
    hub.insert_for_test(Device { config: c.config.clone(), ..serde_json::from_value(d).unwrap() });
    b.message(&hub, "m", br#"{"power":5,"energy":100}"#).unwrap();
    sensor(&mut b, "e", "kWh", "energy", "{{ value_json.energy | round(2) }}");
    // Its level is something else than whether it is empty, and a total in Wh cannot go on where one in kWh was.
    sensor(&mut b, "b", "%", "battery", "{{ value_json.battery }}");
    sensor(&mut b, "t", "", "", "{{ value_json.total / 1000 }}");
    assert_eq!(ids(&b), ["power", "energy", "battery_2", "t", "battery", "total"]);
    b.message(&hub, "m", br#"{"power":5,"energy":101}"#).unwrap();
    let d = hub.device("m").unwrap();
    assert_eq!((&d.state["energy"], d.state.get("energy_2")), (&json!(101.0), None), "it goes on where it was");
    assert_eq!(d.capabilities.iter().filter(|c| c.id.starts_with("energy")).count(), 1);
}

#[test]
fn only_temperatures_are_in_fahrenheit() {
    let n = node("climate", json!({"temp_unit":"F","curr_temp_t":"c/t","current_humidity_topic":"c/h"}));
    let e = &n.entities[0];
    let says = |role: &str, raw: &str| e.fields.iter().find(|f| f.role == role).map(|f| e.read(f, raw, &json!(null)).unwrap());
    assert_eq!((says("temperature", "68"), says("humidity", "45")), (Some(json!(20.0)), Some(json!(45.0))));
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
}

#[test]
fn a_lamp_switched_on_by_its_brightness_hears_it_in_its_own_words() {
    let sent = |a: Value, cap: &str, v: Value| {
        let n = node("light", a);
        let e = &n.entities[0];
        let (f, told) = e.order(e.fields.iter().find(|f| f.id == cap).unwrap(), &v);
        (f.id.clone(), f.command.clone(), e.encode(f, &told).unwrap())
    };
    let of = |id: &str, topic: &str, body: &str| (id.to_string(), topic.to_string(), body.to_string());
    let lamp = json!({"cmd_t":"lamp/switch","bri_cmd_t":"lamp/level","on_cmd_type":"brightness","bri_cmd_tpl":r#"{"level":{{ value }}}"#});
    assert_eq!(sent(lamp.clone(), "on", json!(true)), of("brightness", "lamp/level", r#"{"level":255}"#));
    assert_eq!(sent(lamp.clone(), "brightness", json!(20)), of("brightness", "lamp/level", r#"{"level":51}"#));
    let tight = json!({"cmd_t":"lamp/switch","bri_cmd_t":"lamp/level","bri_cmd_tpl":r#"{"level":{{value}}}"#});
    assert_eq!(sent(tight, "brightness", json!(20)), of("brightness", "lamp/level", r#"{"level":51}"#));
    assert_eq!(sent(lamp, "on", json!(false)), of("on", "lamp/switch", "OFF"));
    assert_eq!(sent(json!({"cmd_t":"lamp/switch","on_cmd_type":"brightness"}), "on", json!(true)), of("on", "lamp/switch", "ON"));
    // No light at all is “off”, unless it can only be told how bright.
    assert_eq!(sent(json!({"cmd_t":"c","bri_cmd_t":"b"}), "brightness", json!(0)), of("on", "c", "OFF"));
    assert_eq!(sent(json!({"schema":"json","cmd_t":"c","brightness":true}), "brightness", json!(0)), of("on", "c", r#"{"state":"OFF"}"#));
    assert_eq!(sent(json!({"bri_cmd_t":"b"}), "brightness", json!(0)), of("brightness", "b", "0"));
}

#[test]
fn what_was_said_in_watt_hours_is_not_taken_for_kilowatt_hours() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mut b = Broker::default();
    let tell = |b: &mut Broker, unit: &str| {
        let a = json!({"dev":{"ids":"p","name":"Plug"},"uniq_id":"e","stat_t":"e/s","dev_cla":"energy","unit_of_meas":unit,"stat_cla":"total_increasing"});
        b.config(&hub, "ha", "ha/sensor/p/config", a.to_string().as_bytes()).unwrap();
    };
    tell(&mut b, "Wh");
    let c = &b.nodes["mqtt:p"].candidate;
    let d = json!({"id":"p","name":"Plug","key":c.key,"kind":"plug","adapter":"mqtt","capabilities":c.capabilities,"state":{}});
    hub.insert_for_test(Device { config: c.config.clone(), ..serde_json::from_value(d).unwrap() });
    b.message(&hub, "e/s", b"12000").unwrap();
    assert_eq!(hub.device("p").unwrap().state["energy"], 12.0);
    tell(&mut b, "kWh");
    assert_eq!(hub.device("p").unwrap().state["energy"], 12.0);
    b.message(&hub, "e/s", b"12.5").unwrap();
    assert_eq!(hub.device("p").unwrap().state["energy"], 12.5);
}

#[test]
fn a_device_takes_back_what_it_has_said() {
    let fan = json!({"cmd_t":"c","pct_cmd_t":"p","pct_stat_t":"p","pr_mode_cmd_t":"m","pr_mode_stat_t":"m","pr_modes":["sleep"]});
    let damp = json!({"cmd_t":"c","hum_cmd_t":"h","hum_stat_t":"h","mode_cmd_t":"m","mode_stat_t":"m","modes":["sleep"]});
    for (domain, a, cap, says) in [
        ("fan", fan.clone(), "mode", Value::Null),
        ("fan", fan, "speed", Value::Null),
        ("humidifier", damp.clone(), "mode", Value::Null),
        ("humidifier", damp, "target_humidity", Value::Null),
        ("binary_sensor", json!({"stat_t":"s","dev_cla":"door"}), "contact", Value::Null),
        ("sensor", json!({"stat_t":"s","dev_cla":"temperature"}), "temperature", Value::Null),
        ("select", json!({"name":"Scene","stat_t":"s","cmd_t":"c","options":["None"]}), "scene", json!("None")),
        ("sensor", json!({"name":"Error","stat_t":"s"}), "error", json!("None")),
    ] {
        let n = node(domain, a);
        let e = &n.entities[0];
        let f = e.fields.iter().find(|f| f.id == cap).unwrap();
        assert_eq!(e.read(f, "None", &Value::Null), Some(says.clone()), "{domain} {cap}");
        assert!(!says.is_null() || e.read(f, "null", &Value::Null) == Some(says), "{domain} {cap}");
    }
    let n = node("climate", json!({"name":"Bath","curr_temp_t":"t","temp_stat_t":"w","temp_cmd_t":"c","curr_hum_t":"h","modes":["heat"]}));
    for id in ["temperature", "target_temperature", "humidity"] {
        let f = n.entities[0].fields.iter().find(|f| f.id == id).unwrap();
        assert_eq!(["unknown", "18"].map(|v| n.entities[0].read(f, v, &Value::Null)), [Some(Value::Null), Some(json!(18.0))], "{id}");
    }
    // What was sold is not what was used, also when only the name tells it.
    for (name, id) in [("Grid import energy", "energy"), ("Grid export energy", "energy_export")] {
        let mut n = node("sensor", json!({"name":name,"stat_t":"s","unit_of_meas":"kWh"}));
        assert_eq!(n.candidate.capabilities[0].id, id);
        // Also where an earlier version took it for the other one.
        n.names.values_mut().for_each(|was| *was = "energy".into());
        rebuild(&mut n.candidate, &mut n.entities, &mut n.names);
        assert_eq!(n.candidate.capabilities[0].id, id);
    }
    for (from, id) in [("Zigbee2MQTT", "energy_export"), ("OpenDTU", "energy")] {
        let n = node("sensor", json!({"name":"Produced energy","stat_t":"s","unit_of_meas":"kWh","dev_cla":"energy","origin":{"name":from}}));
        assert_eq!(n.candidate.capabilities[0].id, id);
        let bare = node("sensor", json!({"name":"energy_produced","stat_t":"s","unit_of_meas":"kWh","origin":{"name":from}}));
        assert_eq!(bare.candidate.capabilities[0].id == "energy_export", id == "energy_export");
    }
    for (name, id) in [("Grid import power", "power"), ("Grid export power", "power_export")] {
        let n = node("sensor", json!({"name":name,"stat_t":"s","unit_of_meas":"kW","dev_cla":"power"}));
        assert_eq!((&*n.candidate.capabilities[0].id, &*n.candidate.kind), (id, "meter"));
    }
    // In a message of its own it may be called just "power", and is not found there once more.
    let n = node("sensor", json!({"name":"Export power","stat_t":"s","unit_of_meas":"W","dev_cla":"power"}));
    let said = json!({"power":720});
    assert_eq!(n.entities[0].read(&n.entities[0].fields[0], &said.to_string(), &said), Some(json!(720.0)));
    assert!(discovery::extras(&n.entities, "s", &said.to_string(), &said).is_empty());
    assert_eq!(discovery::extras(&n.entities, "s", "", &json!({"power":0,"power_export":720})).len(), 1, "what is bought is another reading");
    assert!(entities::is_sold("grid_feedin_power") && !entities::is_sold("feeding_station_plug_power"));
    // White LEDs shine as well.
    for (mode, light) in [("rgbw", json!({"r":0,"g":0,"b":0,"w":255})), ("rgbww", json!({"r":0,"g":0,"b":0,"c":0,"w":255}))] {
        assert_eq!(entities::color(mode, &light), Some(json!("#ffffff")));
    }
    let n = node("light", json!({"schema":"json","stat_t":"s","cmd_t":"c","supported_color_modes":["rgbw"]}));
    let both = json!({"color_mode":"rgb","color":{"r":255,"g":0,"b":0,"x":0.15,"y":0.06}});
    let shade = n.entities[0].fields.iter().find(|f| f.role == "color").unwrap();
    assert_eq!(n.entities[0].read(shade, "", &both), Some(json!("#ff0000")));
    let said = json!({"state":"ON","color_mode":"rgbw","color":{"r":0,"g":0,"b":0,"w":255}});
    let f = n.entities[0].fields.iter().find(|f| f.id == "color").unwrap();
    assert_eq!(n.entities[0].read(f, &said.to_string(), &said), Some(json!("#ffffff")));
    for color in [json!({"r":0,"g":0,"b":0,"w":255}), json!({"r":0,"g":0,"b":0,"c":255,"w":0})] {
        assert_eq!(n.entities[0].read(f, "", &json!({"state":"ON","color":color})), Some(json!("#ffffff")), "without its mode");
    }
    // 70 °F stay 70 where only the whole number is sent.
    let n =
        node("climate", json!({"temp_cmd_t":"c","temp_cmd_tpl":"{{ value | int }}","temp_unit":"F","min_temp":59,"max_temp":86,"modes":["heat"]}));
    let f = n.entities[0].fields.iter().find(|f| f.id == "target_temperature").unwrap();
    assert_eq!([21.111, 21.667].map(|v| n.entities[0].encode(f, &json!(v)).unwrap()), ["70", "71"]);
    // What is bought is found also where a template takes the missing sale for nothing.
    let n = node(
        "sensor",
        json!({"name":"Export power","stat_t":"s","unit_of_meas":"W","dev_cla":"power","val_tpl":"{{ value_json.power_export | default(0) }}"}),
    );
    assert_eq!(discovery::extras(&n.entities, "s", "", &json!({"power":650})).len(), 1);
    let n = node("sensor", json!({"name":"Nursery battery","stat_t":"s","dev_cla":"enum","options":["low","high"]}));
    assert_eq!(n.entities[0].read(&n.entities[0].fields[0], "low", &json!("low")), Some(json!("low")));
    // The value may stand beside its unit.
    let n = node("sensor", json!({"stat_t":"s","dev_cla":"power","unit_of_meas":"W"}));
    let said = json!({"power":{"value":900,"unit":"W"}});
    assert_eq!(n.entities[0].read(&n.entities[0].fields[0], &said.to_string(), &said), Some(json!(900.0)));
    // A lamp that still shines is not at zero, and does not go out when somebody wants it as dark as it can be.
    let n = node("light", json!({"schema":"json","stat_t":"s","cmd_t":"c","brightness":true,"bri_scl":10}));
    let f = n.entities[0].fields.iter().find(|f| f.id == "brightness").unwrap();
    assert_eq!([4., 60., 0.].map(|v| n.entities[0].encode(f, &json!(v)).unwrap().contains("\"brightness\":0")), [false, false, true]);
    let n = node("light", json!({"schema":"json","stat_t":"s","cmd_t":"c","brightness":true}));
    let shown = json!({"state":"ON","brightness":1});
    assert_eq!(n.entities[0].read(n.entities[0].fields.iter().find(|f| f.id == "brightness").unwrap(), &shown.to_string(), &shown), Some(json!(1.0)));
    let n = node("sensor", json!({"stat_t":"s","dev_cla":"temperature"}));
    let says = |v: &str| n.entities[0].read(&n.entities[0].fields[0], v, &Value::Null);
    assert_eq!(["nan", "unavailable", "21.5"].map(says), [Some(Value::Null), Some(Value::Null), Some(json!(21.5))]);
    let n = node("sensor", json!({"stat_t":"s","dev_cla":"temperature","val_tpl":"{{ value_json.t }}"}));
    let e = &n.entities[0];
    assert_eq!([json!({"t":null}), json!({})].map(|v| e.read(&e.fields[0], &v.to_string(), &v)), [Some(Value::Null), None]);
}

#[test]
fn what_is_left_of_a_programme_is_told_in_minutes() {
    for (unit, said, minutes) in [("s", "601", 11.), ("s", "600", 10.), ("h", "1.5", 90.), ("min", "7", 7.)] {
        let n = node("sensor", json!({"name":"Remaining time","stat_t":"s","dev_cla":"duration","unit_of_meas":unit}));
        let (e, cap) = (&n.entities[0], &n.candidate.capabilities[0]);
        let read = e.read(&e.fields[0], said, &Value::Null);
        assert_eq!((cap.id.as_str(), cap.unit.as_deref(), read), ("remaining", Some("min"), Some(json!(minutes))), "{unit}");
    }
}

#[tokio::test]
async fn a_lamp_that_never_answers_is_on_once_it_was_told_how_to_shine() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mqtt = settings::Mqtt { port: listener.local_addr().unwrap().port(), ..Default::default() };
    hub.save_settings(settings::Settings { mqtt: Some(mqtt), ..Default::default() }).unwrap();
    hub.add_adapter(Arc::new(Mqtt::default()));
    let (mut s, _) = connection(&listener).await;
    for (key, mut lamp) in [
        ("desk", json!({"cmd_t":"desk/set","bri_cmd_t":"desk/level"})),
        ("shelf", json!({"schema":"json","cmd_t":"shelf/set","brightness":true})),
        ("hall", json!({"cmd_t":"hall/set","bri_cmd_t":"hall/level","on_cmd_type":"brightness"})),
    ] {
        lamp["dev"] = json!({"ids":key,"name":key});
        publish(&mut s, &format!("homeassistant/light/{key}/config"), &lamp.to_string()).await;
        let id = crate::adapters::makers::link_tests::add(&hub, "mqtt", &format!("mqtt:{key}")).await.id;
        for (cap, value, on) in [("on", json!(false), false), ("brightness", json!(50), true), ("brightness", json!(0), false)] {
            hub.command(&id, cap, value.clone()).await.unwrap();
            assert_eq!(hub.device(&id).unwrap().state["on"], on, "{key} {cap} {value}");
        }
    }
}

#[tokio::test]
async fn a_lamp_hears_that_it_is_on_in_its_own_words_too() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mqtt = settings::Mqtt { port: listener.local_addr().unwrap().port(), ..Default::default() };
    hub.save_settings(settings::Settings { mqtt: Some(mqtt), ..Default::default() }).unwrap();
    hub.add_adapter(Arc::new(Mqtt::default()));
    let (mut s, _) = connection(&listener).await;
    let lamp = json!({"dev":{"ids":"desk"},"cmd_t":"desk/set","cmd_tpl":"{\"state\":\"{{ value }}\"}","bri_cmd_t":"desk/level"});
    publish(&mut s, "homeassistant/light/desk/config", &lamp.to_string()).await;
    let id = crate::adapters::makers::link_tests::add(&hub, "mqtt", "mqtt:desk").await.id;
    hub.command(&id, "brightness", json!(50)).await.unwrap();
    let mut said = vec![];
    while said.len() < 2 {
        let (header, data) = packet(&mut s).await;
        said.extend((header == 0x30).then(|| String::from_utf8_lossy(&data[2..]).into_owned()));
    }
    assert_eq!(said, ["desk/level128", r#"desk/set{"state":"ON"}"#]);
    // It never tells its colour: white takes the place of what was ordered before, and the other way round.
    let lamp = json!({"dev":{"ids":"rgb"},"cmd_t":"rgb/set","rgb_cmd_t":"rgb/color","clr_temp_cmd_t":"rgb/white"});
    publish(&mut s, "homeassistant/light/rgb/config", &lamp.to_string()).await;
    let id = crate::adapters::makers::link_tests::add(&hub, "mqtt", "mqtt:rgb").await.id;
    for (cap, value, other) in
        [("color", json!("#ff0000"), "color_temp"), ("color_temp", json!(2700.0), "color"), ("color", json!("#00ff00"), "color_temp")]
    {
        hub.command(&id, cap, value.clone()).await.unwrap();
        let state = hub.device(&id).unwrap().state;
        assert_eq!((state.get(cap), state.get(other).filter(|v| !v.is_null())), (Some(&value), None));
    }
}

#[test]
fn another_name_of_a_choice_changes_no_automation() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mut b = Broker::default();
    let cycle = |name: &str| json!({"dev":{"ids":"w"},"uniq_id":"c","name":name,"cmd_t":"w/set","options":["cotton"]}).to_string();
    b.config(&hub, "ha", "ha/select/w/config", cycle("Wash cycle").as_bytes()).unwrap();
    let d = &b.nodes["mqtt:w"].candidate;
    let stored = json!({"id":"w","name":"Washer","key":d.key,"kind":d.kind,"adapter":"mqtt","capabilities":d.capabilities,"state":{}});
    hub.insert_for_test(Device { config: d.config.clone(), ..serde_json::from_value(stored).unwrap() });
    for name in ["Laundry cycle", "Programme"] {
        b.config(&hub, "ha", "ha/select/w/config", cycle(name).as_bytes()).unwrap();
        let caps = &b.nodes["mqtt:w"].candidate.capabilities;
        assert_eq!((caps.len(), caps[0].id.as_str(), caps[0].name.as_deref()), (1, "wash_cycle", Some(name)));
    }
}

#[test]
fn a_name_that_begins_like_another_one_hides_nothing() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mut b = Broker::default();
    let factor = json!({"dev":{"ids":"x"},"name":"Factor","uniq_id":"f","stat_t":"x","val_tpl":"{{ value_json.power_factor }}"});
    b.config(&hub, "ha", "ha/sensor/x/config", factor.to_string().as_bytes()).unwrap();
    b.message(&hub, "x", br#"{"power_factor":0.97,"power":450}"#).unwrap();
    let caps: Vec<_> = b.nodes["mqtt:x"].candidate.capabilities.iter().map(|c| c.id.clone()).collect();
    assert_eq!(caps, ["factor", "power"]);
}

/// Two plugs behind one gateway, which tells of both in one message.
#[test]
fn devices_that_share_a_topic_keep_their_readings_apart() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mut b = Broker::default();
    let found = |b: &mut Broker, id: &str| {
        let a = json!({"dev":{"ids":id,"name":id},"uniq_id":id,"stat_t":"house","dev_cla":"power","unit_of_meas":"W","val_tpl":format!("{{{{ value_json.{id}_power }}}}")});
        b.config(&hub, "ha", &format!("ha/sensor/{id}/config"), a.to_string().as_bytes()).unwrap();
    };
    let caps = |b: &Broker, id: &str| b.nodes[&format!("mqtt:{id}")].candidate.capabilities.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
    found(&mut b, "kitchen");
    b.message(&hub, "house", br#"{"kitchen_power":100,"hall_power":500,"total":{"value":1200,"unit":"Wh"}}"#).unwrap();
    assert_eq!(caps(&b, "kitchen").len(), 3, "nobody else has claimed it yet");
    found(&mut b, "hall");
    for _ in 0..2 {
        b.message(&hub, "house", br#"{"kitchen_power":100,"hall_power":500,"total":{"value":1200,"unit":"Wh"}}"#).unwrap();
        assert_eq!((caps(&b, "kitchen").len(), caps(&b, "hall").len()), (2, 2), "{:?}", caps(&b, "hall"));
    }
    // After an update it counts in another unit.
    let total = |b: &Broker| {
        let e = b.nodes["mqtt:hall"].entities.iter().find(|e| e.extra.is_some()).unwrap();
        e.read(&e.fields[0], &b.last["house"].raw, &b.last["house"].parsed).unwrap()
    };
    let was = total(&b);
    b.message(&hub, "house", br#"{"kitchen_power":100,"hall_power":500,"total":{"value":1.2,"unit":"kWh"}}"#).unwrap();
    assert_eq!((total(&b), caps(&b, "hall").len()), (was.clone(), 2));
    // Up to 0.1.1 only the unit it is read in was kept.
    for e in b.nodes.get_mut("mqtt:hall").unwrap().entities.iter_mut().filter(|e| e.extra.is_some()) {
        e.a.as_object_mut().unwrap().remove("said_unit");
    }
    b.message(&hub, "house", br#"{"kitchen_power":100,"hall_power":500,"total":{"value":1200,"unit":"Wh"}}"#).unwrap();
    assert_eq!((total(&b), caps(&b, "hall").len()), (was, 2));
    // What one of them sells under a plain name is not what the other one uses.
    let of = |id: &str, more: Value| {
        let mut a = json!({"dev":{"ids":id,"name":id},"uniq_id":id,"stat_t":"roof"});
        a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        a.to_string()
    };
    let sold = of("sold", json!({"name":"Export energy","dev_cla":"energy","unit_of_meas":"kWh"}));
    let warm = of("warm", json!({"name":"Roof","dev_cla":"temperature","unit_of_meas":"°C","val_tpl":"{{ value_json.temperature }}"}));
    b.config(&hub, "ha", "ha/sensor/sold/config", sold.as_bytes()).unwrap();
    b.config(&hub, "ha", "ha/sensor/warm/config", warm.as_bytes()).unwrap();
    b.message(&hub, "roof", br#"{"energy":12,"temperature":21}"#).unwrap();
    assert_eq!((caps(&b, "sold"), caps(&b, "warm")), (vec!["energy_export".to_string()], vec!["temperature".to_string()]));
}

/// Zigbee2MQTT says only that a button was pressed.
#[tokio::test]
async fn a_button_can_be_pressed_twice() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mut b = Broker::default();
    let a = json!({"dev":{"ids":"remote","name":"Remote"},"uniq_id":"b","stat_t":"z/remote","dev_cla":"battery","unit_of_meas":"%","val_tpl":"{{ value_json.battery }}"});
    b.config(&hub, "ha", "ha/sensor/remote/config", a.to_string().as_bytes()).unwrap();
    let press = br#"{"action":"single","battery":90}"#;
    b.message(&hub, "z/remote", press).unwrap();
    let d = json!({"id":"r","key":"mqtt:remote","adapter":"mqtt","online":true,"lastSeen":null,"state":{},"model":null,"name":"Remote","kind":"other",
        "capabilities":b.nodes["mqtt:remote"].candidate.capabilities});
    hub.insert_for_test(serde_json::from_value(d).unwrap());
    let mut events = hub.events.subscribe();
    let mut said = || {
        let mut all = vec![];
        while let Ok(e) = events.try_recv() {
            if let HubEvent::State { state, .. } = e {
                all.extend(state.get("action").cloned());
            }
        }
        all
    };
    for _ in 0..2 {
        b.message(&hub, "z/remote", press).unwrap();
        assert_eq!(said(), [json!("single"), json!("")]);
    }
    // Neither a message about something else nor a look at the last one is a press, and one the broker has kept is none either.
    b.message(&hub, "z/remote", br#"{"battery":89}"#).unwrap();
    b.message(&hub, "z/remote", press).unwrap();
    said();
    b.nodes["mqtt:remote"].report(&hub, "r", &b, None);
    b.message(&hub, "z/remote", &kept(press).unwrap()).unwrap();
    assert!(said().is_empty() && kept(br#"{"battery":1}"#).is_none());
}

/// Tasmota has an announcement of its own, and says the same in several places.
#[tokio::test]
async fn tasmota_is_found_by_its_own_announcement() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let mut b = Broker::default();
    let found = |b: &mut Broker, mac: &str, config: Value, sensors: Value| -> Value {
        let mut c = json!({"ip":"192.168.15.10","dn":"Tasmota","fn":["Washer",null],"hn":"tasmota-49A3BC-0956","mac":mac,"md":"Sonoff POW","ty":0,"if":0,
            "ofln":"Offline","onln":"Online","state":["OFF","ON","TOGGLE","HOLD"],"t":mac,"ft":"%prefix%/%topic%/","tp":["cmnd","stat","tele"],
            "rl":[0,0,0,0,0,0,0,0],"so":{"4":0,"30":0,"68":0,"82":0},"lk":1,"lt_st":0,"dslp":0,"sho":[0,0,0,0],"ver":1});
        c.as_object_mut().unwrap().extend(config.as_object().unwrap().clone());
        let place = format!("tasmota/discovery/{mac}");
        // Only both together tell what it is, and they may come in any order.
        assert!(!b.tasmota(&hub, &format!("{place}/sensors"), json!({"sn": sensors, "ver": 1}).to_string().as_bytes()).unwrap());
        assert!(b.tasmota(&hub, &format!("{place}/config"), c.to_string().as_bytes()).unwrap());
        assert!(!b.tasmota(&hub, &format!("{place}/config"), c.to_string().as_bytes()).unwrap(), "nothing new");
        let c = &b.nodes[&format!("mqtt:tasmota_{mac}")].candidate;
        let d = json!({"id":mac,"key":c.key,"adapter":"mqtt","online":false,"lastSeen":null,"state":{},"model":c.model,"name":c.name,"kind":c.kind,"capabilities":c.capabilities});
        hub.insert_for_test(Device { config: c.config.clone(), ..serde_json::from_value(d).unwrap() });
        json!([c.name, c.kind])
    };
    let state = |mac: &str| Value::Object(hub.device(mac).unwrap().state);
    let sends = |b: &Broker, mac: &str, cap: &str, v: Value| {
        let e = b.nodes[&format!("mqtt:tasmota_{mac}")].entities.iter().find(|e| e.fields.iter().any(|f| f.id == cap)).unwrap();
        let (f, v) = e.order(e.fields.iter().find(|f| f.id == cap).unwrap(), &v);
        format!("{} {}", f.command, e.encode(f, &v).unwrap())
    };
    let energy = json!({"TotalStartTime":"2026-10-26T15:51:39","Total":3.5,"Today":0.2,"Power":0,"ApparentPower":0,"Voltage":0,"Current":0});
    let plug = found(&mut b, "A1", json!({"rl":[1,0,0]}), json!({"Time":"x","ENERGY":energy,"ESP32":{"Temperature":53.3},"TempUnit":"C"}));
    assert_eq!(plug, json!(["Tasmota", "plug"]));
    for (topic, said) in [
        ("tele/A1/LWT", "Online"),
        ("tele/A1/STATE", r#"{"Time":"x","Uptime":"0T00","Heap":25,"POWER":"ON","Wifi":{"RSSI":70}}"#),
        ("tele/A1/SENSOR", r#"{"Time":"x","ENERGY":{"Total":3.6,"Power":1200,"Voltage":231,"Current":5.2},"ESP32":{"Temperature":53.3}}"#),
        ("stat/A1/RESULT", r#"{"TelePeriod":300}"#),
        ("stat/A1/RESULT", "no json"),
    ] {
        b.message(&hub, topic, said.as_bytes()).unwrap();
    }
    assert_eq!(state("A1"), json!({"on":true,"energy":3.6,"power":1200.0,"voltage":231.0,"current":5.2}));
    b.message(&hub, "stat/A1/RESULT", br#"{"POWER":"OFF"}"#).unwrap();
    assert_eq!(
        (&state("A1")["on"], &state("A1")["power"], sends(&b, "A1", "on", json!(true))),
        (&json!(false), &json!(1200.0), "cmnd/A1/POWER ON".into())
    );
    b.message(&hub, "tele/A1/LWT", b"Offline").unwrap();
    assert!(!hub.device("A1").unwrap().online);

    // A lamp with colour and white light, whose answers have topics of their own.
    let lamp = found(&mut b, "B2", json!({"rl":[2],"lt_st":5,"so":{"4":1,"82":1},"ft":"%topic%/%prefix%"}), json!({"Time":"x"}));
    assert_eq!(lamp, json!(["Tasmota", "light"]));
    b.message(&hub, "B2/tele/LWT", b"Online").unwrap();
    b.message(&hub, "B2/tele/STATE", br#"{"POWER":"ON","Dimmer":40,"Color":"66,0,0,0,0","HSBColor":"0,100,40","White":0,"CT":250}"#).unwrap();
    assert_eq!(state("B2"), json!({"on":true,"brightness":40.0,"color":"#ff0000"}));
    b.message(&hub, "B2/stat/CT", br#"{"POWER":"ON","Dimmer":40,"HSBColor":"0,100,0","White":40,"CT":250}"#).unwrap();
    assert_eq!(state("B2"), json!({"on":true,"brightness":40.0,"color_temp":4000.0}));
    let orders = [("brightness", json!(55)), ("brightness", json!(0)), ("color", json!("#00ff00")), ("color_temp", json!(5000))];
    let sent = orders.map(|(cap, v)| sends(&b, "B2", cap, v));
    assert_eq!(sent, ["B2/cmnd/Dimmer 55", "B2/cmnd/POWER OFF", "B2/cmnd/HSBColor 120.0,100.0", "B2/cmnd/CT 200"]);

    // Two shutters, and the second counts the other way round.
    let blinds = found(&mut b, "C3", json!({"rl":[3,3,3,3],"sho":[0,1,0,0],"dslp":1}), json!({"Time":"x"}));
    assert_eq!(blinds, json!(["Tasmota", "cover"]));
    b.message(&hub, "tele/C3/SENSOR", br#"{"Shutter1":{"Position":30,"Direction":0},"Shutter2":{"Position":30,"Direction":0}}"#).unwrap();
    assert_eq!(state("C3"), json!({"position":30.0,"position_2":70.0}), "it sleeps, so nobody waits for its word that it is there");
    assert_eq!(sends(&b, "C3", "position_2", json!(100)), "cmnd/C3/ShutterPosition2 0");

    // Three phases, and what they make together.
    let phases = json!({"ENERGY":{"Total":1749.7,"ExportActive":[1.0,1.0,1.0],"ExportActiveTotal":3.0,"Power":[174,38,130],"PowerTotal":342,"Voltage":[230,232,230]}});
    assert_eq!(found(&mut b, "D4", json!({}), phases.clone()), json!(["Tasmota", "meter"]));
    b.message(&hub, "tele/D4/LWT", b"Online").unwrap();
    b.message(&hub, "tele/D4/SENSOR", phases.to_string().as_bytes()).unwrap();
    let d = hub.device("D4").unwrap();
    assert_eq!((d.state["energy"].clone(), crate::recorder::watts(&d)), (json!(1749.7), Some(342.0)));

    let fan = found(&mut b, "E5", json!({"rl":[2,0,0,0],"if":1}), json!({"DHT11":{"Temperature":68,"Humidity":null},"TempUnit":"F"}));
    assert_eq!(fan, json!(["Tasmota", "light"]), "the lamp of a ceiling fan comes first");
    b.message(&hub, "tele/E5/LWT", b"Online").unwrap();
    b.message(&hub, "stat/E5/RESULT", br#"{"POWER1":"ON","FanSpeed":2,"DHT11":{"Temperature":68,"Humidity":40}}"#).unwrap();
    assert_eq!(state("E5"), json!({"on":true,"on_2":true,"speed":67.0,"temperature":20.0,"humidity":40.0}));
    assert_eq!(
        (sends(&b, "E5", "speed", json!(100)), sends(&b, "E5", "on_2", json!(false))),
        ("cmnd/E5/FanSpeed 3".into(), "cmnd/E5/FanSpeed 0".into())
    );

    // It takes its announcement back.
    assert!(b.tasmota(&hub, "tasmota/discovery/A1/config", b"").unwrap() && b.nodes["mqtt:tasmota_A1"].entities.is_empty());
    let wrong = json!({"mac":"AABBCCDDEEFF","t":"#","ft":"%prefix%/%topic%/","tp":["cmnd","stat","tele"],"rl":[1]});
    assert_eq!(tasmota::described(&wrong, &json!({})), None, "it may not listen to everything");
}
