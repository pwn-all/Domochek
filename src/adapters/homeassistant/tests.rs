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
fn what_every_entity_says_and_takes() {
    let none = json!({});
    for (domain, role, state, a, value) in [
        ("light", "on", "on", json!({}), json!(true)),
        ("light", "brightness", "on", json!({"brightness":128}), json!(50.0)),
        ("light", "color_temp", "on", json!({"color_temp_kelvin":2700}), json!(2700.0)),
        ("light", "color_temp", "on", json!({"color_temp":250}), json!(4000.0)),
        ("light", "color", "on", json!({"hs_color":[120,100]}), json!("#00ff00")),
        ("cover", "position", "open", json!({}), json!(100.0)),
        ("cover", "position", "closed", json!({}), json!(0.0)),
        ("cover", "position", "open", json!({"current_position":30}), json!(30.0)),
        ("valve", "on", "closing", json!({}), json!(true)),
        ("climate", "swing_mode", "heat", json!({"swing_mode":"on"}), json!("on")),
        ("climate", "mode", "heat", json!({}), json!("heat")),
        ("humidifier", "mode", "on", json!({"mode":"sleep"}), json!("sleep")),
        ("fan", "speed", "on", json!({"percentage":66}), json!(66.0)),
        ("fan", "mode", "on", json!({"preset_mode":"auto"}), json!("auto")),
        ("media_player", "on", "standby", json!({}), json!(false)),
        ("media_player", "title", "idle", json!({}), json!("")),
        ("media_player", "mute", "on", json!({"is_volume_muted":true}), json!(true)),
        ("binary_sensor", "motion", "off", json!({}), json!(false)),
    ] {
        assert_eq!(reading(domain, role, state, &a, &none), Some(value), "{domain} {role}");
    }
    for (domain, role, state) in [
        ("camera", "stream", "idle"),
        ("switch", "on", "what"),
        ("cover", "status", "what"),
        ("cover", "action", "open"),
        ("cover", "position", "opening"),
        ("valve", "on", "what"),
        ("button", "press", "2026-01-01T00:00:00+00:00"),
    ] {
        assert_eq!(reading(domain, role, state, &none, &none), None, "{domain} {role}");
    }
    for (entity, role, value, name, data) in [
        ("switch.a", "on", json!(true), "turn_on", json!({})),
        ("light.a", "brightness", json!(40), "turn_on", json!({"brightness_pct":40})),
        ("light.a", "color_temp", json!(2700), "turn_on", json!({"color_temp_kelvin":2700})),
        ("cover.a", "action", json!("close"), "close_cover", json!({})),
        ("lock.a", "lock", json!(true), "lock", json!({})),
        ("climate.a", "swing_mode", json!("on"), "set_swing_mode", json!({"swing_mode":"on"})),
        ("humidifier.a", "mode", json!("sleep"), "set_mode", json!({"mode":"sleep"})),
        ("fan.a", "speed", json!(50), "set_percentage", json!({"percentage":50.0})),
        ("fan.a", "mode", json!("auto"), "set_preset_mode", json!({"preset_mode":"auto"})),
        ("media_player.a", "source", json!("TV"), "select_source", json!({"source":"TV"})),
        ("media_player.a", "volume", json!(35), "volume_set", json!({"volume_level":0.35})),
        ("media_player.a", "mute", json!(true), "volume_mute", json!({"is_volume_muted":true})),
        ("media_player.a", "action", json!("play"), "media_play", json!({})),
        ("media_player.a", "action", json!("pause"), "media_pause", json!({})),
        ("media_player.a", "action", json!("previous"), "media_previous_track", json!({})),
    ] {
        let v = service(&json!({"entity":entity,"role":role}), &value).unwrap();
        assert_eq!((&v["service"], &v["service_data"], &v["target"]["entity_id"]), (&json!(name), &data, &json!(entity)), "{entity} {role}");
    }
    assert!(service(&json!({"entity":"sensor.a","role":"power"}), &json!(1)).is_err());
    assert!(service(&json!({"entity":"light.a","role":"color"}), &json!("reddish")).unwrap_err().to_string().contains("#ff8000"));
    for (url, ws, is) in [
        ("http://ha:8123", false, Some("http://ha:8123/api/camera_proxy")),
        ("https://ha", false, Some("https://ha/api/camera_proxy")),
        ("ftp://ha", true, None),
    ] {
        let cfg = settings::HomeAssistant { url: url.into(), token: "t".into() };
        assert_eq!(endpoint(&cfg, ws).ok().map(|u| u.to_string()).as_deref(), is);
    }
}

#[test]
fn a_door_that_only_tells_whether_it_is_locked() {
    // For Home Assistant the “on” of such a sensor means that the door is open to everybody.
    let one = |state: &str| json!({"entity_id":"binary_sensor.door","state":state,"attributes":{"device_class":"lock","friendly_name":"Door"}});
    let mut b = Bridge::load(&json!([]), &json!([]), &json!([one("off")]), "°C", &HashMap::new(), mpsc::channel(1).0).unwrap();
    let g = b.groups.get_mut("homeassistant:binary_sensor.door").unwrap();
    assert_eq!(g.values["lock"], true);
    assert_eq!(
        ["on", "unknown", "off", "unavailable"].map(|s| g.update("binary_sensor.door", &one(s))["lock"].clone()),
        [json!(false), Value::Null, json!(true), Value::Null]
    );
    // One that leaves does not say any more what it was.
    for gone in [Value::Null, json!({"state":"unavailable","attributes":{}})] {
        g.update("binary_sensor.door", &one("off"));
        assert_eq!(g.update("binary_sensor.door", &gone).get("lock"), Some(&Value::Null), "nobody may believe that it is still locked");
    }
}

#[test]
fn a_mode_without_a_target_takes_back_the_old_one() {
    let one = |state: &str, a: Value| json!({"entity_id":"climate.ac","state":state,"attributes":a});
    let cool = one("cool", json!({"hvac_modes":["off","cool","fan_only"],"temperature":22,"current_temperature":25}));
    let mut b = Bridge::load(&json!([]), &json!([]), &json!([cool]), "°C", &HashMap::new(), mpsc::channel(1).0).unwrap();
    let g = b.groups.get_mut("homeassistant:climate.ac").unwrap();
    assert_eq!(g.update("climate.ac", &one("off", json!({"temperature":null,"current_temperature":25}))).get("target_temperature"), None);
    let blows = g.update("climate.ac", &one("fan_only", json!({"temperature":null,"current_temperature":null})));
    assert_eq!((blows.get("target_temperature"), blows.get("temperature")), (Some(&Value::Null), Some(&Value::Null)));
}

#[test]
fn a_gate_and_a_tap_without_a_position_do_not_keep_the_old_one() {
    let one = |id: &str, state: &str, at: Value| json!({"entity_id":id,"state":state,"attributes":{"device_class":"garage","supported_features":7,"current_position":at}});
    let states = json!([one("cover.gate", "closed", json!(0)), one("valve.tap", "open", json!(100))]);
    let mut b = Bridge::load(&json!([]), &json!([]), &states, "°C", &HashMap::new(), mpsc::channel(1).0).unwrap();
    let mut said = |id: &str, state: &str| {
        b.groups.get_mut(&format!("homeassistant:{id}")).unwrap().update(id, &one(id, state, Value::Null))["position"].clone()
    };
    assert_eq!([said("cover.gate", "opening"), said("cover.gate", "open")], [Value::Null, json!(100.)]);
    assert_eq!([said("valve.tap", "closed"), said("valve.tap", "opening")], [json!(0.), Value::Null]);
}

#[test]
fn another_name_in_home_assistant_changes_no_automation() {
    let one = |id: &str, name: &str, more: Value| {
        let mut a = json!({"friendly_name": name});
        a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({"entity_id": id, "state": "5", "attributes": a})
    };
    let load = |names: [&str; 4], known: &HashMap<String, Value>| {
        let [cycle, start, count, light] = names;
        let all = json!([
            one("select.cycle", cycle, json!({"options": ["5"]})),
            one("button.start", start, json!({})),
            one("sensor.count", count, json!({"state_class": "total"})),
            one("switch.light", light, json!({}))
        ]);
        let registry: Value = all.as_array().unwrap().iter().map(|s| json!({"entity_id": s["entity_id"], "device_id": "d"})).collect();
        let mut b = Bridge::load(&json!([{"id":"d","name":"Washer"}]), &registry, &all, "°C", known, mpsc::channel(1).0).unwrap();
        b.groups.remove("homeassistant:d").unwrap().candidate
    };
    let mut c = load(["Wash Cycle", "Start", "Runs", "Light"], &HashMap::new());
    let ids = |c: &Candidate| c.capabilities.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
    let before = ids(&c);
    assert_eq!(before, ["start", "wash_cycle", "on", "runs"].map(String::from).into_iter().collect::<Vec<_>>());
    // Twice, because each new name takes the place of the one before.
    for names in [["Laundry Cycle", "Go", "Washes", "Lamp"], ["Programme", "Begin", "Loads", "Bulb"]] {
        c = load(names, &HashMap::from([(c.key.clone(), c.config.clone())]));
        assert_eq!(ids(&c), before);
    }
    assert!(c.capabilities.iter().any(|c| c.id == "wash_cycle" && c.name.as_deref() == Some("Programme")));
}

#[test]
fn a_counter_is_known_by_its_id_and_a_flag_is_no_level() {
    let one = |id: &str, name: &str, state: &str, class: &str, unit: &str| json!({"entity_id":id,"state":state,"attributes":{"device_class":class,"unit_of_measurement":unit,"friendly_name":name}});
    let states = json!([
        one("sensor.grid_energy_import", "Получено из сети", "10", "energy", "kWh"),
        one("sensor.grid_energy_export", "Отдано в сеть", "4", "energy", "kWh"),
        one("binary_sensor.hall_battery_low", "Battery", "off", "battery", ""),
        one("sensor.hall_battery", "Battery", "12", "battery", "%")
    ]);
    let all = ["sensor.grid_energy_import", "sensor.grid_energy_export", "binary_sensor.hall_battery_low", "sensor.hall_battery"];
    let registry: Value = all.iter().map(|id| json!({"entity_id":id,"device_id":"d"})).collect();
    let b = Bridge::load(&json!([{"id":"d","name":"Meter"}]), &registry, &states, "°C", &HashMap::new(), mpsc::channel(1).0).unwrap();
    let said = Value::Object(b.groups["homeassistant:d"].values.clone());
    assert_eq!(said, json!({"energy": 10.0, "energy_export": 4.0, "battery_low": false, "battery": 12.0}));
    // What a Dutch meter calls “production” was sold. What an inverter calls so was made.
    let states = json!([
        one("sensor.electricity_meter_power_consumption", "Power consumption", "0", "power", "kW"),
        one("sensor.electricity_meter_power_production", "Power production", "2", "power", "kW"),
        one("sensor.electricity_meter_energy_consumption_tarif_1", "Energy consumption (tarif 1)", "10", "energy", "kWh"),
        one("sensor.electricity_meter_energy_production_tarif_1", "Energy production (tarif 1)", "4", "energy", "kWh")
    ]);
    let keys = ["current_electricity_usage", "current_electricity_delivery", "electricity_used_tariff_1", "electricity_delivered_tariff_1"];
    for (platform, sold) in [("dsmr", true), ("fronius", false)] {
        let entries = states.as_array().unwrap().iter().zip(keys);
        let registry: Value =
            entries.map(|(s, key)| json!({"entity_id":s["entity_id"],"device_id":"d","platform":platform,"translation_key":key})).collect();
        let b = Bridge::load(&json!([{"id":"d","name":"Meter"}]), &registry, &states, "°C", &HashMap::new(), mpsc::channel(1).0).unwrap();
        let said = &b.groups["homeassistant:d"].values;
        let sells = ["power_export", "energy_export"].map(|id| said.get(id).and_then(Value::as_f64));
        assert_eq!(sells, if sold { [Some(2000.), Some(4.)] } else { [None, None] }, "{platform}");
    }
}

#[test]
fn each_of_two_blinds_goes_by_one_number() {
    let one = |id: &str, features: u8, at: u8| json!({"entity_id":id,"state":"open","attributes":{"device_class":"blind","supported_features":features,"current_position":at,"friendly_name":id}});
    let states = json!([one("cover.a", 15, 0), one("cover.b", 11, 100)]);
    let registry = json!([{"entity_id":"cover.a","device_id":"d"},{"entity_id":"cover.b","device_id":"d"}]);
    let mut known = HashMap::new();
    for _ in 0..2 {
        let b = Bridge::load(&json!([{"id":"d","name":"Blinds"}]), &registry, &states, "°C", &known, mpsc::channel(1).0).unwrap();
        let c = &b.groups["homeassistant:d"].candidate;
        let mut ids: Vec<_> = c.capabilities.iter().map(|c| c.id.as_str()).collect();
        ids.sort_unstable();
        assert_eq!(ids, ["action_2", "position", "position_2", "status_2"]);
        known.insert(c.key.clone(), c.config.clone());
    }
}

#[test]
fn the_child_lock_of_a_plug_is_no_door() {
    let states = json!([
        {"entity_id":"switch.plug","state":"on","attributes":{"friendly_name":"Plug"}},
        {"entity_id":"lock.plug_child_lock","state":"unlocked","attributes":{"friendly_name":"Kindersicherung"}}
    ]);
    let registry: Value = ["switch.plug", "lock.plug_child_lock"].iter().map(|id| json!({"entity_id":id,"device_id":"d"})).collect();
    let b = Bridge::load(&json!([{"id":"d","name":"Plug"}]), &registry, &states, "°C", &HashMap::new(), mpsc::channel(1).0).unwrap();
    let c = &b.groups["homeassistant:d"].candidate;
    assert!(
        c.kind != "lock" && c.capabilities.iter().all(|c| c.id != "lock") && c.capabilities.iter().any(|c| c.setting),
        "{} {:?}",
        c.kind,
        c.capabilities
    );
}

#[test]
fn a_sensor_may_get_another_unit_at_any_time() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let one = |id: &str, state: &str, class: &str, unit: &str| json!({"entity_id":id,"state":state,"attributes":{"device_class":class,"unit_of_measurement":unit,"min":0,"max":100}});
    let all = ["sensor.meter", "sensor.way", "number.limit", "valve.tap", "sensor.flow", "number.offset"];
    let registry: Value = all.iter().map(|id| json!({"entity_id":id,"device_id":"d"})).collect();
    let states = json!([
        one("sensor.meter", "2", "energy", "kWh"),
        one("sensor.way", "5", "distance", "km"),
        one("number.limit", "20", "temperature", "°C"),
        {"entity_id":"valve.tap","state":"open","attributes":{"device_class":"water"}},
        one("sensor.flow", "0.6", "volume_flow_rate", "m³/h"),
        one("number.offset", "0", "temperature_delta", "°F")
    ]);
    let mut b = Bridge::load(&json!([{"id":"d","name":"Tap"}]), &registry, &states, "°C", &HashMap::new(), mpsc::channel(1).0).unwrap();
    let c = &b.groups["homeassistant:d"].candidate;
    assert_eq!(c.kind, "valve");
    let more = c.capabilities.iter().find(|c| c.id == "temperature_delta").unwrap();
    assert!(more.min == Some(0.) && more.unit.as_deref() == Some("°C") && more.max.unwrap() < 56., "no degrees more in °F are none in °C");
    let d = json!({"id":"d","name":"Tap","key":c.key,"kind":c.kind,"adapter":"homeassistant","capabilities":c.capabilities,"state":{}});
    hub.insert_for_test(Device { config: c.config.clone(), ..serde_json::from_value(d).unwrap() });
    for (id, state, class, unit, cap, value, ours, max) in [
        ("sensor.meter", "2500", "energy", "Wh", "energy", 2.5, "kWh", None),
        ("sensor.flow", "12", "volume_flow_rate", "L/s", "flow", 720., "L/min", None),
        ("sensor.way", "3", "distance", "mi", "distance", 3., "mi", None),
        ("number.limit", "50", "temperature", "°F", "temperature", 10., "°C", Some(37.8)),
    ] {
        let new = one(id, state, class, unit);
        b.event(&hub, &json!({"event_type":"state_changed","data":{"entity_id":id,"new_state":new}}));
        let d = hub.device("d").unwrap();
        let c = d.capabilities.iter().find(|c| c.id == cap).unwrap();
        let near = |v: Option<f64>| v.map(|v| (v * 10.).round() / 10.);
        assert_eq!((near(d.state[cap].as_f64()), c.unit.as_deref(), near(c.max)), (Some(value), Some(ours), max), "{id}");
        assert_eq!(d.config, b.groups["homeassistant:d"].candidate.config, "what is sent goes in the new unit as well");
    }
}

#[tokio::test]
async fn what_was_added_to_home_assistant_later_is_found_without_a_restart() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let cfg = settings::HomeAssistant { url: format!("http://{}", listener.local_addr().unwrap()), token: "test".into() };
    hub.save_settings(Settings { homeassistant: Some(cfg), ..Default::default() }).unwrap();
    let ha = Arc::new(HomeAssistant::default());
    hub.add_adapter(ha.clone());
    let one = |id: &str, state: &str| json!({"entity_id":id,"state":state,"attributes":{}});
    let mut ws = tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await.unwrap();
    welcome(&mut ws, json!([one("switch.a", "on"), one("switch.b", "on")])).await;
    let [a, b] = ["a", "b"].map(|id| format!("homeassistant:switch.{id}"));
    let a = crate::adapters::makers::link_tests::add(&hub, "homeassistant", &a).await.id;
    let b = crate::adapters::makers::link_tests::add(&hub, "homeassistant", &b).await.id;
    ha.live.write().await.as_mut().unwrap().since -= Duration::from_secs(9);
    let later = json!([one("switch.a", "off"), one("switch.c", "on")]);
    let again = async {
        let mut ws = tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await.unwrap();
        welcome(&mut ws, later).await;
    };
    let (c, ()) = tokio::join!(crate::adapters::makers::link_tests::add(&hub, "homeassistant", "homeassistant:switch.c"), again);
    assert_eq!((&hub.device(&a).unwrap().state["on"], hub.device(&b).unwrap().online), (&json!(false), false), "the other one has gone");
    // Orders and news still go through the first connection.
    let sent = tokio::spawn({
        let (hub, id) = (hub.clone(), c.id.clone());
        async move { hub.command(&id, "on", json!(false)).await }
    });
    let req: Value = serde_json::from_slice(&ws.next().await.unwrap().unwrap().into_data()).unwrap();
    assert_eq!(req["target"]["entity_id"], "switch.c");
    let reply = |v: Value| Message::Text(v.to_string().into());
    ws.send(reply(json!({"type":"result","id":req["id"],"success":true,"result":null}))).await.unwrap();
    sent.await.unwrap().unwrap();
    let event = json!({"event_type":"state_changed","data":{"entity_id":"switch.c","new_state":one("switch.c", "off")}});
    ws.send(reply(json!({"type":"event","id":3,"event":event}))).await.unwrap();
    crate::adapters::makers::link_tests::until(&hub, &c.id, |d| d.state.get("on") == Some(&json!(false))).await;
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
        {"entity_id":"sensor.washer_left","state":"2071","attributes":{"friendly_name":"Washing machine Time remaining","device_class":"duration","unit_of_measurement":"s"}},
        {"entity_id":"button.washer_restart","state":"unknown","attributes":{"friendly_name":"Washing machine Restart"}},
        {"entity_id":"valve.main","state":"open","attributes":{"friendly_name":"Water main","device_class":"water","supported_features":15,"current_position":100}},
        {"entity_id":"sensor.main_flow","state":"0.3","attributes":{"friendly_name":"Flow","device_class":"volume_flow_rate","unit_of_measurement":"m³/h"}},
        {"entity_id":"valve.cooker","state":"closed","attributes":{"friendly_name":"Cooker","device_class":"gas","supported_features":3}},
        {"entity_id":"valve.beds","state":"closed","attributes":{"friendly_name":"Garden beds","device_class":"water","supported_features":3}},
        {"entity_id":"climate.nibe","state":"heat","attributes":{"friendly_name":"Wärmepumpe","hvac_modes":["off","heat","cool"],"temperature_unit":"°C"}}
    ]);
    let b = Bridge::load(&devices, &registry, &states, "°C", &HashMap::new(), mpsc::channel(1).0).unwrap();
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
    // What a sensor says of the connection, or in its own words, is not what the gate, the robot or the plug does.
    let registry = json!([
        {"entity_id":"cover.garage","device_id":"g"},
        {"entity_id":"sensor.garage_node_status","device_id":"g","entity_category":"diagnostic"},
        {"entity_id":"vacuum.s7","device_id":"r"},
        {"entity_id":"sensor.s7_status","device_id":"r"},
        {"entity_id":"switch.plug","device_id":"p"},
        {"entity_id":"sensor.plug_node_status","device_id":"p","entity_category":"diagnostic"}
    ]);
    let one = |id: &str, name: &str, state: &str, class: Value| json!({"entity_id":id,"state":state,"attributes":{"friendly_name":name,"device_class":class}});
    let states = json!([
        one("cover.garage", "Garage", "closed", json!("garage")),
        one("sensor.garage_node_status", "Garage Node status", "alive", Value::Null),
        one("sensor.s7_status", "S7 Status", "segment_cleaning", json!("enum")),
        one("vacuum.s7", "S7", "cleaning", Value::Null),
        one("switch.plug", "Plug", "on", Value::Null),
        one("sensor.plug_node_status", "Plug Node status", "alive", Value::Null)
    ]);
    let own = Bridge::load(&json!([]), &registry, &states, "°C", &HashMap::new(), mpsc::channel(1).0).unwrap();
    let said = |id: &str| Value::Object(own.groups[&format!("homeassistant:{id}")].values.clone());
    assert_eq!(said("g"), json!({"status": "closed", "garage_node_status": "alive"}));
    assert_eq!(said("r"), json!({"status": "cleaning", "s7_status": "segment_cleaning"}));
    assert_eq!(said("p"), json!({"on": true, "plug_node_status": "alive"}));
    let tank = of("water_heater.tank");
    assert_eq!((tank.candidate.kind.as_str(), tank.values["water_temperature"].as_f64().unwrap().round()), ("boiler", 50.));
    // One boiler takes only a temperature, the other only a way to heat.
    let boiler = |f: u32| {
        let caps = fields("water_heater", &json!({"supported_features":f,"temperature_unit":"°C"}), "");
        caps.into_iter().filter(|c| c.writable).map(|c| c.id).collect::<Vec<_>>()
    };
    assert_eq!([1, 2, 3].map(boiler), [vec!["target_temperature"], vec!["mode"], vec!["target_temperature", "mode"]]);
    let cap = |id: &str, cap: &str| of(id).candidate.capabilities.iter().find(|c| c.id == cap).unwrap().clone();
    assert_eq!(cap("vacuum.robot", "action").options, ["start", "pause", "dock"]);
    assert_eq!(cap("media_player.tv", "action").options, ["play", "pause"].map(String::from)[..]);
    assert!(cap("washer", "washing_machine_restart").setting);
    let left = &of("washer").candidate.config["remaining"];
    assert_eq!([595., 600., 601.].map(|s| normalize(left, s)), [10., 10., 11.], "in minutes, and the last one counts");
}

#[test]
fn names_stay_and_a_jammed_lock_is_not_locked() {
    let devices = json!([{"id":"d","name":"Strip"}]);
    let registry =
        json!([{"entity_id":"switch.a","device_id":"d"},{"entity_id":"switch.b","device_id":"d"},{"entity_id":"lock.door","device_id":"d"}]);
    let one = |id: &str, state: &str| json!({"entity_id":id,"state":state,"attributes":{}});
    let load = |states: Value, known: &HashMap<String, Value>| {
        Bridge::load(&devices, &registry, &states, "°C", known, mpsc::channel(1).0).unwrap().groups.remove("homeassistant:d").unwrap()
    };
    let old = load(json!([one("switch.b", "on"), one("lock.door", "locked")]), &HashMap::new());
    let known = HashMap::from([("homeassistant:d".to_string(), old.candidate.config.clone())]);
    let mut new = load(json!([one("switch.a", "off"), one("switch.b", "on"), one("lock.door", "locked")]), &known);
    assert_eq!((&old.candidate.config["on"]["entity"], &new.candidate.config["on"]["entity"]), (&json!("switch.b"), &json!("switch.b")));
    assert_eq!((&new.values["on"], &new.values["on_2"], &new.values["lock"]), (&json!(true), &json!(false), &json!(true)));
    for state in ["jammed", "unknown", "unavailable"] {
        assert_eq!(new.update("lock.door", &one("lock.door", state))["lock"], Value::Null, "{state}");
    }
    assert_eq!(new.update("lock.door", &one("lock.door", "unlocked"))["lock"], false);
    // The first one goes, everything is asked twice, and only then a third one comes.
    let mut known = known;
    for _ in 0..2 {
        let left = load(json!([one("lock.door", "locked")]), &known).candidate;
        assert!(left.capabilities.iter().all(|c| c.id == "lock"));
        known = HashMap::from([(left.key.clone(), left.config)]);
    }
    // Somebody gives an entity another name: it is still the same one.
    let named = |name: &str, known: &HashMap<String, Value>| {
        let list = json!([{"entity_id":name,"device_id":"d","id":"r1"}]);
        let states = json!([{"entity_id":name,"state":"21","attributes":{"device_class":"temperature","unit_of_measurement":"°C"}}]);
        let mut b = Bridge::load(&json!([{"id":"d","name":"Strip"}]), &list, &states, "°C", known, mpsc::channel(1).0).unwrap();
        b.groups.remove("homeassistant:d").unwrap().candidate
    };
    let before = named("sensor.bedroom", &HashMap::new());
    let after = named("sensor.nursery", &HashMap::from([(before.key.clone(), before.config)]));
    assert_eq!((after.capabilities.len(), &after.config["temperature"]["entity"]), (1, &json!("sensor.nursery")));
    // Nor is a helper that stands for itself another thing after that.
    let helper = |name: &str, known: &HashMap<String, Value>| {
        let states = json!([{"entity_id":name,"state":"on","attributes":{}}]);
        let mut b = Bridge::load(&json!([]), &json!([{"entity_id":name,"id":"r2"}]), &states, "°C", known, mpsc::channel(1).0).unwrap();
        let key = b.keys.remove(name).unwrap();
        b.groups.remove(&key).unwrap().candidate
    };
    let guests = helper("input_boolean.guests", &HashMap::new());
    let visitors = helper("input_boolean.visitors", &HashMap::from([(guests.key.clone(), guests.config)]));
    assert_eq!((&visitors.key, &visitors.config["on"]["entity"]), (&guests.key, &json!("input_boolean.visitors")));
    let third = load(json!([one("switch.a", "off"), one("lock.door", "locked")]), &known).candidate;
    assert_eq!((&third.config["on"]["entity"], &third.config["on_2"]["entity"]), (&json!("switch.b"), &json!("switch.a")));
    assert!(!third.capabilities.iter().any(|c| c.id == "on"), "nothing else answers to that name");
}

#[test]
fn a_lock_that_does_not_answer_was_not_seen_just_now() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let load = |state: &str| {
        let lock = json!([{"entity_id":"lock.door","state":state,"attributes":{}}]);
        let registry = json!([{"entity_id":"lock.door","device_id":"d"}]);
        Bridge::load(&json!([{"id":"d","name":"Door"}]), &registry, &lock, "°C", &HashMap::new(), mpsc::channel(1).0).unwrap()
    };
    let b = load("locked");
    let c = &b.groups["homeassistant:d"].candidate;
    let d = json!({"id":"d","name":"Door","key":c.key,"kind":"lock","adapter":"homeassistant","capabilities":c.capabilities,"state":{"lock":true}});
    hub.insert_for_test(Device { config: c.config.clone(), last_seen: Some(5), ..serde_json::from_value(d).unwrap() });
    load("unavailable").groups["homeassistant:d"].attach(&hub, &hub.device("d").unwrap());
    let d = hub.device("d").unwrap();
    assert_eq!((d.online, d.last_seen, d.state.get("lock")), (false, Some(5), None));
}

#[test]
fn what_was_seen_in_a_picture_outlives_a_new_look_at_the_entities() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let states = json!([{"entity_id":"camera.a","state":"idle","attributes":{}},{"entity_id":"sensor.b","state":"80","attributes":{"device_class":"battery","unit_of_measurement":"%"}}]);
    let registry = json!([{"entity_id":"camera.a","device_id":"d"},{"entity_id":"sensor.b","device_id":"d"}]);
    let b = Bridge::load(&json!([{"id":"d","name":"Front Door"}]), &registry, &states, "°C", &HashMap::new(), mpsc::channel(1).0).unwrap();
    let g = &b.groups["homeassistant:d"];
    let old = json!({"id":"d","name":"Front Door","key":g.candidate.key,"kind":"camera","adapter":"homeassistant","capabilities":[{"id":"doorbell","type":"bool"}],"config":{"doorbell":{"entity":"event.gone"}},"state":{}});
    hub.insert_for_test(serde_json::from_value(old).unwrap());
    hub.noticed("d", "frigate", "person", true);
    g.attach(&hub, &hub.device("d").unwrap());
    let d = hub.device("d").unwrap();
    assert!(d.state["person"] == true && d.state["battery"] == 80.0, "{:?}", d.state);
    assert!(!d.capabilities.iter().any(|c| c.id == "doorbell"), "that one was its own");
}

#[test]
fn a_fan_that_goes_by_a_preset_has_no_speed() {
    let fan = |a: Value| json!({"entity_id":"fan.a","state":"on","attributes":a});
    let states = json!([fan(json!({"percentage":100,"percentage_step":25,"preset_modes":["sleep"]}))]);
    let mut b = Bridge::load(&json!([]), &json!([]), &states, "°C", &HashMap::new(), mpsc::channel(1).0).unwrap();
    let g = b.groups.get_mut("homeassistant:fan.a").unwrap();
    assert_eq!(g.values["speed"], 100.0);
    let now = fan(json!({"percentage":null,"percentage_step":25,"preset_modes":["sleep"],"preset_mode":"sleep"}));
    let said = g.update("fan.a", &now);
    assert_eq!((&said["speed"], &said["mode"]), (&Value::Null, &json!("sleep")));
}

#[tokio::test]
async fn watts_that_home_assistant_only_remembers_are_no_news() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let cfg = settings::HomeAssistant { url: format!("http://{}", listener.local_addr().unwrap()), token: "test".into() };
    hub.save_settings(Settings { homeassistant: Some(cfg), ..Default::default() }).unwrap();
    hub.add_adapter(Arc::new(HomeAssistant::default()));
    let watts = |id: &str, state: &str| json!({"entity_id":id,"state":state,"attributes":{"device_class":"power","unit_of_measurement":"W"}});
    let mut pump = watts("sensor.old_pump", "800");
    pump["last_updated"] = json!(chrono::Utc::now().to_rfc3339());
    let mains = json!({"entity_id":"binary_sensor.old_mains","state":"on","attributes":{"device_class":"power"}});
    let mut ws = tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await.unwrap();
    welcome(&mut ws, json!([watts("sensor.steady", "8"), watts("sensor.old_dead", "2800"), watts("sensor.old_off", "0"), mains, pump])).await;
    let mut told = vec![];
    for id in ["sensor.steady", "sensor.old_dead", "sensor.old_off", "binary_sensor.old_mains", "sensor.old_pump"] {
        let d = crate::adapters::makers::link_tests::add(&hub, "homeassistant", &format!("homeassistant:{id}")).await;
        told.push(d.state.values().next().cloned());
    }
    assert_eq!(told, [Some(json!(8.)), None, Some(json!(0.)), Some(json!(true)), Some(json!(800.))], "the pump has started while the hub was asking");
}

#[test]
fn a_plug_without_its_meter_uses_nothing() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let registry =
        json!([{"entity_id":"switch.a","device_id":"d"},{"entity_id":"sensor.w","device_id":"d"},{"entity_id":"sensor.t","device_id":"d"}]);
    let one = |id: &str, state: &str| {
        let class = if id == "sensor.w" { json!({"device_class":"power","unit_of_measurement":"W"}) } else { json!({}) };
        json!({"entity_id":id,"state":state,"attributes":class})
    };
    let states = json!([one("switch.a", "on"), one("sensor.w", "1500"), one("sensor.t", "washing")]);
    let mut b = Bridge::load(&json!([{"id":"d","name":"Plug"}]), &registry, &states, "°C", &HashMap::new(), mpsc::channel(1).0).unwrap();
    let c = &b.groups["homeassistant:d"].candidate;
    let d = json!({"id":"d","name":"Plug","key":c.key,"kind":c.kind,"adapter":"homeassistant","capabilities":c.capabilities,"state":{}});
    hub.insert_for_test(Device { config: c.config.clone(), ..serde_json::from_value(d).unwrap() });
    b.groups["homeassistant:d"].attach(&hub, &hub.device("d").unwrap());
    let state = || Value::Object(hub.device("d").unwrap().state);
    let event = |id: &str, s: Value| json!({"event_type":"state_changed","data":{"entity_id":id,"new_state":s}});
    let all = json!({"on":true,"power":1500.0,"t":"washing"});
    assert_eq!(state(), all);
    for gone in [one("sensor.w", "unavailable"), one("sensor.w", "unknown"), Value::Null] {
        b.event(&hub, &event("sensor.w", gone));
        assert_eq!(state(), all, "the rest of the device may be about to go as well");
        b.silence(&hub);
        assert_eq!((&state()["power"], &state()["on"]), (&Value::Null, &json!(true)));
        b.event(&hub, &event("sensor.w", one("sensor.w", "1500")));
        b.silence(&hub);
        assert_eq!(state(), all);
    }
    b.event(&hub, &event("switch.a", one("switch.a", "unavailable")));
    b.silence(&hub);
    assert_eq!((&state()["on"], &state()["power"]), (&Value::Null, &json!(1500.0)), "nobody knows any more whether it is on");
    b.event(&hub, &event("switch.a", one("switch.a", "on")));
    assert_eq!(state(), all);
    // A device that is not there keeps what it said last, as every other does.
    for id in ["sensor.w", "sensor.t", "switch.a"] {
        b.event(&hub, &event(id, one(id, "unavailable")));
    }
    b.silence(&hub);
    assert!(state() == all && !hub.device("d").unwrap().online);
}

#[test]
fn a_sensor_that_was_away_is_asked_about_again_once_it_measures() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let away = json!({"entity_id":"sensor.load","state":"unavailable","attributes":{"friendly_name":"Kitchen Load"}});
    let back = json!({"entity_id":"sensor.load","state":"1.5","attributes":{"friendly_name":"Kitchen Load","device_class":"power","unit_of_measurement":"kW"}});
    let bare = json!({"entity_id":"sensor.load","state":"5","attributes":{"friendly_name":"Kitchen Load"}});
    let load =
        |s: &Value, known: &HashMap<String, Value>| Bridge::load(&json!([]), &json!([]), &json!([s]), "°C", known, mpsc::channel(1).0).unwrap();
    let event = |s: &Value| json!({"event_type":"state_changed","data":{"entity_id":"sensor.load","new_state":s}});
    let first = load(&back, &HashMap::new());
    let known = HashMap::from([("homeassistant:sensor.load".to_string(), first.groups["homeassistant:sensor.load"].candidate.config.clone())]);
    let mut b = load(&away, &known);
    assert_eq!([&away, &bare, &back].map(|s| b.event(&hub, &event(s))), [false, true, true]);
    let mut b = load(&back, &known);
    assert_eq!(Value::Object(b.groups["homeassistant:sensor.load"].values.clone()), json!({"power": 1500.0}));
    assert!(!b.event(&hub, &event(&back)), "once is enough");
    // Whoever takes the unit away means watts, as if it had never had another.
    let plain = json!({"entity_id":"sensor.load","state":"800","attributes":{"friendly_name":"Kitchen Load","device_class":"power"}});
    b.event(&hub, &event(&plain));
    assert_eq!(b.groups["homeassistant:sensor.load"].values["power"], 800.0);
    // Added while it was only a word, it keeps that name for itself.
    let config = load(&away, &HashMap::new()).groups["homeassistant:sensor.load"].candidate.config.clone();
    assert!(config.as_object().unwrap().values().any(|r| r["numeric"] == false), "{config}");
    let mut b = load(&back, &HashMap::from([("homeassistant:sensor.load".to_string(), config)]));
    assert!(!b.event(&hub, &event(&back)), "it is known by now");
    // “0” looks like a number until a word follows.
    let washer = |state: &str| json!({"entity_id":"sensor.load","state":state,"attributes":{"friendly_name":"Washer Status"}});
    let mut b = load(&washer("0"), &HashMap::new());
    assert_eq!(["1", "unknown", "Running"].map(|s| b.event(&hub, &event(&washer(s)))), [false, false, true]);
    let mut b = load(&washer("Running"), &HashMap::new());
    assert_eq!(["Finished", "0"].map(|s| b.event(&hub, &event(&washer(s)))), [false, false]);
    // Its name promises degrees, but it says words: they are shown, and nobody asks again at each of them.
    let wind = |state: &str| json!({"entity_id":"sensor.load","state":state,"attributes":{"friendly_name":"Wind direction"}});
    let mut b = load(&wind("NW"), &HashMap::new());
    let said = b.groups["homeassistant:sensor.load"].values.clone();
    assert!(said.values().eq(["NW"]) && !b.event(&hub, &event(&wind("NNW"))), "{said:?}");
    let mut b = load(&wind("270"), &HashMap::new());
    assert_eq!(["NW", "90"].map(|s| b.event(&hub, &event(&wind(s)))), [true, false]);
    // Nobody knew what it is while it said nothing.
    let mut b = load(&washer("unknown"), &HashMap::new());
    assert_eq!(["7", "8"].map(|s| b.event(&hub, &event(&washer(s)))), [true, false]);
    // A lamp tells what it can do together with how it is.
    let lamp =
        |state: &str, a: Value| json!({"entity_id":"sensor.load","state":state,"attributes":a}).to_string().replace("sensor.load", "light.hall");
    let away: Value = serde_json::from_str(&lamp("unavailable", json!({}))).unwrap();
    let back: Value = serde_json::from_str(&lamp("on", json!({"supported_color_modes":["brightness"],"brightness":180}))).unwrap();
    let event = |s: &Value| json!({"event_type":"state_changed","data":{"entity_id":"light.hall","new_state":s}});
    let mut b = load(&away, &HashMap::new());
    assert!(b.event(&hub, &event(&back)) && !b.event(&hub, &event(&back)));
    let mut b = load(&back, &HashMap::new());
    assert!(!b.event(&hub, &event(&away)) && !b.event(&hub, &event(&back)), "nothing new");
    // The limits of cooling are not those of heating.
    let limits = |s: &str, min: u32| json!({"entity_id":"light.hall","state":s,"attributes":{"min_temp":min}});
    let change = |was: Value, new: Value| json!({"event_type":"state_changed","data":{"entity_id":"light.hall","old_state":was,"new_state":new}});
    let news = [("cool", 16), ("heat", 16), ("unavailable", 16)].map(|(was, min)| b.event(&hub, &change(limits(was, min), limits("heat", 7))));
    assert_eq!((news, b.event(&hub, &change(limits("heat", 7), limits("cool", 7)))), ([true, true, false], false));
    // How humid it is, some know only after a while.
    let air = |a: Value| json!({"entity_id":"climate.hall","state":"heat","attributes":a});
    let mut hall = load(&air(json!({"current_humidity":null})), &HashMap::new());
    let mut hears = |was: Value, new: Value| {
        hall.event(&hub, &json!({"event_type":"state_changed","data":{"entity_id":"climate.hall","old_state":air(was),"new_state":air(new)}}))
    };
    assert!(
        hears(json!({"current_humidity":null}), json!({"current_humidity":47}))
            && !hears(json!({"current_humidity":47}), json!({"current_humidity":48}))
    );
    // A white lamp also says which colour its white is like.
    let white = json!({"supported_color_modes":["color_temp"],"color_mode":"color_temp","color_temp_kelvin":2700,"rgb_color":[255,166,87]});
    assert_eq!(fields("light", &white, "").iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["on", "brightness", "color_temp"]);
    // Something that was not there yet when the list was made.
    let late = |id: &str, new: Value| json!({"event_type":"state_changed","data":{"entity_id":id,"new_state":new}});
    let heard = [("sun.sun", json!(null)), ("sun.sun", json!({"state":"up"})), ("sun.sun", json!({"state":"down"})), ("light.hall", back.clone())];
    assert_eq!(heard.map(|(id, new)| b.event(&hub, &late(id, new))), [false, true, false, false], "asked about once");
    // A blind that was away when the list was made has told only a word, and can be moved now.
    let blind = |state: &str, a: Value| json!({"entity_id":"cover.hall","state":state,"attributes":a});
    let away = blind("unavailable", json!({"device_class":"blind","supported_features":0}));
    let back = blind("open", json!({"device_class":"blind","supported_features":15,"current_position":40}));
    let mut b = load(&away, &HashMap::new());
    let change = |was: &Value, new: &Value| json!({"event_type":"state_changed","data":{"entity_id":"cover.hall","old_state":was,"new_state":new}});
    assert!(b.event(&hub, &change(&away, &back)));
    let mut b = load(&back, &HashMap::new());
    assert!(!b.event(&hub, &change(&back, &away)) && !b.event(&hub, &change(&away, &back)), "nothing new");
    let tap =
        |state: &str, does: u32| json!({"entity_id":"valve.main","state":state,"attributes":{"device_class":"water","supported_features":does}});
    let mut b = load(&tap("unavailable", 0), &HashMap::new());
    let back = json!({"event_type":"state_changed","data":{"entity_id":"valve.main","old_state":tap("unavailable", 0),"new_state":tap("closed", 3)}});
    assert!(b.event(&hub, &back), "a tap that can be turned now");
}

/// Answers what the hub asks at the beginning of a session. Whatever is called “old…” was not heard of for long.
async fn welcome(ws: &mut tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>, states: Value) {
    let reply = |v: Value| Message::Text(v.to_string().into());
    ws.send(reply(json!({"type":"auth_required"}))).await.unwrap();
    ws.next().await.unwrap().unwrap();
    ws.send(reply(json!({"type":"auth_ok"}))).await.unwrap();
    for _ in 0..6 {
        let req: Value = serde_json::from_slice(&ws.next().await.unwrap().unwrap().into_data()).unwrap();
        let result = if req["type"] == "get_states" { states.clone() } else { json!([]) };
        ws.send(reply(json!({"type":"result","id":req["id"],"success":true,"result":result}))).await.unwrap();
        if req["type"] == "render_template" {
            let old: Vec<_> = states.as_array().unwrap().iter().map(|s| text(s, "entity_id")).filter(|id| id.contains(".old")).collect();
            ws.send(reply(json!({"type":"event","id":req["id"],"event":{"result":old.join(" ")}}))).await.unwrap();
        }
    }
}

#[tokio::test]
async fn a_thermostat_without_a_unit_has_that_of_the_house_and_a_lost_connection_is_made_again() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let cfg = settings::HomeAssistant { url: format!("http://{}", listener.local_addr().unwrap()), token: "test".into() };
    hub.save_settings(Settings { homeassistant: Some(cfg), ..Default::default() }).unwrap();
    hub.add_adapter(Arc::new(HomeAssistant::default()));
    let heat = |degrees: u32| json!({"entity_id":"climate.hall","state":"heat","attributes":{"friendly_name":"Hall","current_temperature":degrees}});
    let reply = |v: Value| Message::Text(v.to_string().into());
    let mut added = None;
    for (at_first, then, celsius) in [(50, 68, 20.0), (59, 59, 15.0)] {
        let mut ws = tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await.unwrap();
        welcome(&mut ws, json!([heat(at_first)])).await;
        let req: Value = serde_json::from_slice(&ws.next().await.unwrap().unwrap().into_data()).unwrap();
        assert_eq!(req["type"], "get_config");
        // It becomes warmer while the hub still asks.
        let event = json!({"event_type":"state_changed","data":{"entity_id":"climate.hall","new_state":heat(then)}});
        ws.send(reply(json!({"type":"event","id":3,"event":event}))).await.unwrap();
        ws.send(reply(json!({"type":"result","id":req["id"],"success":true,"result":{"unit_system":{"temperature":"°F"}}}))).await.unwrap();
        let id = match &added {
            Some(id) => id,
            None => added.insert(crate::adapters::makers::link_tests::add(&hub, "homeassistant", "homeassistant:climate.hall").await.id),
        };
        let near = |d: &Device| d.online && d.state["temperature"].as_f64().is_some_and(|t| (t - celsius).abs() < 0.01);
        crate::adapters::makers::link_tests::until(&hub, id, near).await;
        ws.close(None).await.unwrap();
        crate::adapters::makers::link_tests::until(&hub, id, |d| !d.online).await;
        assert!(hub.command(id, "mode", json!("off")).await.is_err(), "nobody is there to take it");
    }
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
    for _ in 0..6 {
        let req: Value = serde_json::from_slice(&ws.next().await.unwrap().unwrap().into_data()).unwrap();
        let result = match text(&req, "type") {
            // An old one does not know how to.
            "render_template" | "unsubscribe_events" => {
                ws.send(reply(json!({"type":"result","id":req["id"],"success":false}))).await.unwrap();
                continue;
            }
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

#[tokio::test(start_paused = true)]
async fn what_frigate_saw_before_a_restart_fades() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    let bool = |id: &str| json!({"id":id,"type":"bool"});
    let d = json!({"id":"cam","name":"Yard","key":"homeassistant:camera.yard","kind":"camera","adapter":"homeassistant",
        "capabilities":[bool("person"),bool("motion"),bool("vehicle")],"state":{"person":true,"motion":true,"vehicle":true}});
    let config = json!({"vehicle":{"entity":"binary_sensor.yard_vehicle","role":"vehicle"}});
    hub.insert_for_test(Device { config, ..serde_json::from_value(d).unwrap() });
    hub.add_adapter(Arc::new(HomeAssistant::default()));
    sleep(Duration::from_secs(15)).await;
    let now = hub.device("cam").unwrap().state;
    assert_eq!((&now["person"], &now["vehicle"]), (&json!(false), &json!(true)), "the car is what its own sensor tells");
}
