use super::*;
use crate::{adapters::demo::Demo, db::Db, hub::now_ms};
use serde_json::Map;

fn device(id: &str, name: &str, kind: &str, caps: Vec<Capability>, state: Value) -> Device {
    Device {
        id: id.into(),
        name: name.into(),
        kind: kind.into(),
        adapter: "demo".into(),
        model: None,
        key: id.into(),
        config: Value::Null,
        capabilities: caps,
        price: None,
        online: true,
        last_seen: Some(now_ms()),
        state: state.as_object().cloned().unwrap_or_else(Map::new),
    }
}

/// A flat with a kitchen, a living room, two bathrooms and a first floor above.
fn home() -> (Arc<Hub>, Arc<Engine>) {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    hub.add_adapter(Arc::new(Demo::default()));
    let on = || Capability::bool("on").writable();
    let n = |id: &str, unit: &str, a: f64, b: f64| Capability::number(id, unit).writable().range(a, b);
    let lamp = || vec![on(), n("brightness", "%", 0., 100.), n("color_temp", "K", 2200., 6500.)];
    let color = Capability { kind: "text".into(), ..Capability::number("color", "").writable() };
    let action = |o: &[&str]| Capability::list("action", "action", o).writable();
    let read = |id: &str, unit: &str| Capability::number(id, unit);
    let all = [
        ("k", device("light-k", "Свет", "light", [lamp(), vec![color]].concat(), json!({ "on": false, "brightness": 60 }))),
        ("k", device("plug-k", "Вытяжка", "plug", vec![on(), read("energy", "kWh")], json!({ "on": false, "energy": 40 }))),
        ("k", device("fridge", "Розетка холодильника", "plug", vec![on()], json!({ "on": true }))),
        ("k", device("coffee", "Кофемашина", "coffee_machine", vec![action(&["start", "stop"])], json!({}))),
        ("k", device("oven", "Духовка", "stove", vec![action(&["start", "stop"])], json!({}))),
        (
            "k",
            device(
                "air-k",
                "Датчик",
                "climate_sensor",
                vec![read("temperature", "°C"), read("co2", "ppm")],
                json!({ "temperature": 21.5, "co2": 640 }),
            ),
        ),
        ("liv", device("light-l", "Люстра", "light", lamp(), json!({ "on": true, "brightness": 50, "color_temp": 4000 }))),
        ("liv", device("lamp-l", "Торшер", "switch", vec![on()], json!({ "on": false }))),
        ("liv", device("tv", "Телевизор", "tv", vec![on(), n("volume", "%", 0., 100.)], json!({ "on": true, "volume": 30 }))),
        ("liv", device("blind", "Шторы", "cover", vec![n("position", "%", 0., 100.)], json!({ "position": 100 }))),
        (
            "liv",
            device(
                "heat-l",
                "Термостат",
                "thermostat",
                vec![n("target_temperature", "°C", 5., 30.), read("temperature", "°C")],
                json!({ "target_temperature": 21, "temperature": 20 }),
            ),
        ),
        (
            "liv",
            device(
                "ac",
                "Кондиционер",
                "ac",
                vec![n("target_temperature", "°C", 16., 30.), Capability::list("mode", "enum", &["off", "auto", "cool", "heat"]).writable()],
                json!({ "target_temperature": 24, "mode": "off" }),
            ),
        ),
        (
            "b2",
            device(
                "heat-b",
                "Тёплый пол",
                "heater",
                vec![on(), n("target_temperature", "°C", 5., 35.)],
                json!({ "on": true, "target_temperature": 25 }),
            ),
        ),
        ("b1", device("light-b", "Свет", "light", vec![on()], json!({ "on": false }))),
        ("", device("door", "Входная дверь", "lock", vec![Capability::bool("lock").writable()], json!({ "lock": true }))),
        ("", device("gate", "Ворота", "gate", vec![action(&["open", "stop", "close"])], json!({ "status": "closed" }))),
        ("", device("water", "Кран", "valve", vec![on()], json!({ "on": true }))),
        ("", device("meter-w", "Счётчик воды", "water_meter", vec![read("water", "m³")], json!({ "water": 120 }))),
        ("", device("robot", "Пылесос", "vacuum", vec![action(&["start", "pause", "dock"])], json!({ "status": "docked" }))),
        ("k", device("window", "Окно", "contact", vec![Capability::bool("contact")], json!({ "contact": true }))),
    ];
    let room = |id: &str, kind: &str, name: &str| json!({ "id": id, "type": kind, "name": name, "anchor": { "x": 1, "y": 1 } });
    let spots: Vec<_> = all.iter().map(|(r, d)| (d.id.clone(), d.kind.clone(), r.to_string())).collect();
    let mut plan = crate::plan::sample(&spots.iter().map(|(d, k, r)| (d.as_str(), k.as_str(), r.as_str())).collect::<Vec<_>>());
    for p in plan["levels"][0]["placements"].as_array_mut().unwrap() {
        if p["roomId"] == "" {
            p["roomId"] = Value::Null;
        }
    }
    plan["levels"][0]["name"] = json!("Первый этаж");
    plan["levels"][0]["rooms"] = json!([
        room("k", "kitchen", "Кухня"),
        room("liv", "living", "Гостиная"),
        room("b1", "bathroom", "Ванная"),
        room("b2", "bathroom", "Ванная 2")
    ]);
    let mut above = plan["levels"][0].clone();
    (above["id"], above["name"], above["placements"], above["rooms"]) =
        (json!("up"), json!("2 этаж"), json!([]), json!([room("s", "bedroom", "Спальня")]));
    above["placements"] = json!([{ "id": "p", "deviceId": "light-s", "kind": "light", "roomId": "s", "rot": 0, "anchor": { "type": "point", "x": 1, "y": 1, "height": 0 } }]);
    plan["levels"].as_array_mut().unwrap().push(above);
    hub.save_home(0, plan).unwrap();
    all.into_iter().for_each(|(_, d)| hub.insert_for_test(d));
    let dim = vec![on(), n("brightness", "%", 1., 100.)];
    hub.insert_for_test(device("light-s", "Ночник", "light", dim, json!({ "on": true, "brightness": 20 })));
    let engine = Engine::new(hub.clone());
    let evening = json!({ "id": "a", "name": "Кино", "enabled": true, "triggers": [], "conditions": [],
        "actions": [{ "type": "command", "target": { "scope": "device", "id": "light-l" }, "cap": "on", "value": false }] });
    engine.save(&serde_json::from_value(evening).unwrap()).unwrap();
    let dinner = json!({ "id": "d", "name": "Ужин", "enabled": true, "triggers": [], "conditions": [],
        "actions": [{ "type": "command", "target": { "scope": "device", "id": "oven" }, "cap": "action", "value": "start" }] });
    engine.save(&serde_json::from_value(dinner).unwrap()).unwrap();
    (hub, engine)
}

#[tokio::test]
async fn who_did_it_is_asked_about_the_thing() {
    let (hub, engine) = home();
    let said = |text: &str| heard(&hub, &engine, text, &[""]).join(" ");
    for (text, about) in [("Did anyone lock the front door?", "Входная дверь"), ("Кто-нибудь запер дверь?", "Входная дверь")]
    {
        assert!(said(text).contains(about), "{text}: {}", said(text));
    }
    assert!(!said("Did anyone leave the lights on?").contains("at home"), "{}", said("Did anyone leave the lights on?"));
    assert_eq!([said("Is anyone home?"), said("Есть кто дома?")], ["Nobody is at home.", "Дома никого нет."]);
    // A station called "Home" lends its name to its parts, and the word means the whole home all the same.
    let meter = |id: &str, name: &str| device(id, name, "meter", vec![Capability::number("power", "W")], json!({ "power": 300 }));
    hub.insert_for_test(meter("m1", "Дом meter"));
    hub.insert_for_test(meter("m2", "Home"));
    assert_eq!([said("Who is at home?"), said("Кто дома?")], ["Nobody is at home.", "Дома никого нет."]);
    assert!(said("Какая температура дома?").contains("21,5"), "{}", said("Какая температура дома?"));
    let off = said("Выключи весь свет дома");
    assert!(off.contains("light-l.on=false") && !off.contains("m1"), "{off}");
    let home = World::read(&hub, &engine, Some("k")).unwrap();
    let words = split("Кто здесь?");
    let w = language(&words, "ru");
    let here = home.decide(w, &plainly(w, words), &[], &mut vec![]);
    assert!(matches!(&here, Outcome::Say(text, _) if text == "Дома никого нет."));
}

#[tokio::test]
async fn rooms_of_one_name_and_lamps_of_two_channels() {
    let (hub, engine) = home();
    let mut plan = hub.home().unwrap().home;
    plan["levels"][1]["rooms"][0]["name"] = json!("Ванная");
    let warmer = json!({ "id": "w", "deviceId": "Towel warmer", "kind": "plug", "roomId": "k", "rot": 0, "anchor": { "type": "point", "x": 1, "y": 1, "height": 0 } });
    plan["levels"][0]["placements"].as_array_mut().unwrap().push(warmer);
    hub.save_home(1, plan).unwrap();
    // One that is in the bathroom only by its name does not know the floor.
    for id in 0..5 {
        hub.insert_for_test(device(&format!("fan{id}"), &format!("Ванная свет {id}"), "light", vec![Capability::bool("on").writable()], json!({})));
    }
    let asked = heard(&hub, &engine, "Включи свет", &[]).join(" ");
    assert!(asked.contains("Первый этаж: Ванная|") && asked.contains("2 этаж: Ванная|"), "{asked}");
    for (room, id) in [("Первый этаж: Ванная", "light-b"), ("2 этаж: Ванная", "light-s")] {
        assert_eq!(heard(&hub, &engine, &format!("Включи свет {room}"), &[]), [format!("{id}.on=true")], "{room}");
    }
    let n = |id: &str| Capability::number(id, "%").writable().range(0., 100.);
    let caps = vec![Capability::bool("on").writable(), n("brightness"), Capability::bool("on_2").writable(), n("brightness_2")];
    let state = json!({ "on": false, "brightness": 0, "on_2": true, "brightness_2": 80 });
    hub.insert_for_test(device("two", "Подсветка", "light", caps, state));
    hub.insert_for_test(device(
        "dim",
        "Dimmer",
        "light",
        vec![Capability::bool("on").writable(), n("brightness")],
        json!({ "on": true, "brightness": 80 }),
    ));
    assert_eq!(heard(&hub, &engine, "Turn off the dimmer", &[]), ["dim.on=false"]);
    assert_eq!(heard(&hub, &engine, "Turn on the dimmer", &[]), ["dim.on=true"]);
    for name in ["Towel warmer", "Water cooler", "Hot tub"] {
        hub.insert_for_test(device(name, name, "plug", vec![Capability::bool("on").writable()], json!({ "on": true })));
    }
    for (said, sent) in [
        ("Turn off the water cooler", "Water cooler.on=false"),
        ("Turn the towel warmer off", "Towel warmer.on=false"),
        ("Make it warmer on the first floor", "heat-l.target_temperature=22"),
        ("It's cold on the first floor", "heat-l.target_temperature=22"),
        ("It is hot in the living room on the first floor", "heat-l.target_temperature=20"),
        ("Turn off the dimmer and the towel warmer", "Towel warmer.on=false"),
        ("Turn off the towel warmer and the dimmer", "dim.on=false"),
        ("Turn off the dimmer and the water cooler", "Water cooler.on=false"),
        ("Turn off the dimmer, make it warmer on the first floor", "heat-l.target_temperature=22"),
        ("Turn off the hot tubs", "Hot tub.on=false"),
    ] {
        assert!(heard(&hub, &engine, said, &[]).contains(&sent.to_string()), "{said}: {:?}", heard(&hub, &engine, said, &[]));
    }
    // The heat is the heating, unless something is to be heated.
    for (heat, heating) in [
        ("Turn off the dimmer and the heat", "Turn off the dimmer and the heating"),
        ("Turn the dimmer and the heat off", "Turn the dimmer and the heating off"),
        ("Turn the heat and the dimmer off", "Turn off the dimmer and the heating"),
        ("Turn the dimmer and the heat off", "Turn off the dimmer and the heating"),
        ("Turn the towel warmer and the light in the bathroom off", "Turn off the towel warmer and the light in the bathroom"),
        ("Turn off the dimmer and heat the bathroom", "Turn off the dimmer and turn on the heating in the bathroom"),
        ("Turn off the dimmer and the heat pump", "Turn off the dimmer and the heat pump please"),
    ] {
        let [mut a, mut b] = [heat, heating].map(|s| heard(&hub, &engine, s, &[]));
        a.sort();
        b.sort();
        assert_eq!(a, b, "{heat}");
    }
    let but = heard(&hub, &engine, "Turn off all the plugs except the water cooler", &[]).join(" ");
    assert!(but.contains("Towel warmer.on=false") && !but.contains("Water cooler"), "{but}");
    let tub = heard(&hub, &engine, "Is the hot tub on?", &[]).join(" ");
    assert!(tub.starts_with("Hot tub"), "{tub}");
    hub.report("Towel warmer", json!({ "on": false }).as_object().unwrap().clone());
    assert_eq!(heard(&hub, &engine, "Put on the kitchen towel warmer", &[]), ["Towel warmer.on=true"]);
    hub.report("light-k", json!({ "on": true }).as_object().unwrap().clone());
    assert_eq!(heard(&hub, &engine, "Make the kitchen light dimmer", &[]), ["light-k.brightness=40"]);
    let off = heard(&hub, &engine, "Поставь подсветку на 0 процентов", &[]).join(" ");
    assert!(off.contains("two.on_2=false"), "{off}");
}

/// Has a temperature only while it heats or cools, and other limits for each.
struct Climate;
#[async_trait::async_trait]
impl crate::adapters::Adapter for Climate {
    fn id(&self) -> &str {
        "climate"
    }
    fn transport(&self) -> &str {
        "network"
    }
    async fn discover(&self, _: &Arc<Hub>, _: Option<&str>, _: tokio::sync::mpsc::Sender<crate::model::Candidate>) -> Result<()> {
        Ok(())
    }
    async fn command(&self, hub: &Arc<Hub>, d: &Device, cap: &str, value: &Value) -> Result<()> {
        if cap == "mode" {
            let most = if value == "heat" { 30. } else { 26. };
            hub.edit(&d.id, |d| {
                d.capabilities.retain(|c| c.id != "target_temperature");
                d.capabilities.push(Capability::number("target_temperature", "°C").writable().range(16., most));
            })?;
        }
        hub.report(&d.id, Map::from_iter([(cap.into(), value.clone())]));
        Ok(())
    }
}

/// Takes numbers and says nothing about it for a while.
struct Slow(Arc<std::sync::Mutex<Vec<f64>>>);
#[async_trait::async_trait]
impl crate::adapters::Adapter for Slow {
    fn id(&self) -> &str {
        "slow"
    }
    fn transport(&self) -> &str {
        "internet"
    }
    async fn discover(&self, _: &Arc<Hub>, _: Option<&str>, _: tokio::sync::mpsc::Sender<crate::model::Candidate>) -> Result<()> {
        Ok(())
    }
    async fn command(&self, _: &Arc<Hub>, _: &Device, _: &str, value: &Value) -> Result<()> {
        self.0.lock().unwrap().extend(value.as_f64().or(value.as_bool().map(f64::from)));
        Ok(())
    }
}

/// Orders as "device.cap=value", otherwise what is answered.
fn heard(hub: &Hub, engine: &Engine, text: &str, about: &[&str]) -> Vec<String> {
    let said = split(text);
    let w = language(&said, "ru");
    let mut home = World::read(hub, engine, None).unwrap();
    let (mut place, mut about, mut out) = (vec![], about.iter().map(|s| s.to_string()).collect::<Vec<_>>(), vec![]);
    let said = home.ones(w, plainly(w, said), &about);
    let said = home.quoted(w, said);
    for part in clauses(w, &said, |before, part| home.anew(w, before, part)) {
        match home.decide(w, &part, &about, &mut place) {
            Outcome::Do(orders, _) => {
                home.expect(hub, &orders, &[]);
                about = home.sent.clone();
                let mark = |o: &Order| if home.is_grave(o) { "?" } else { "" };
                out.extend(orders.iter().map(|o| format!("{}.{}={}{}", o.id, o.cap, o.value, mark(o)).replace('"', "")));
            }
            Outcome::Say(text, _) => out.push(text),
            Outcome::Run(a) => out.push(format!("run {}", a.name)),
            Outcome::Ask(text, choices, _) => out.push(format!("{text} {}", choices.join("|"))),
            Outcome::Weather(day, more) => {
                out.push(format!("weather{}", day.map_or("?".into(), |n| "+".repeat(n))));
                out.extend(Some(more).filter(|m| !m.is_empty()));
            }
            Outcome::Lost => out.push("lost".into()),
        }
    }
    out
}

#[tokio::test]
async fn orders_in_two_languages() {
    let (hub, engine) = home();
    let mut wrong = vec![];
    for (text, orders) in [
        ("Включи свет на кухне", "light-k.on=true"),
        ("включить пожалуйста свет в кухне!", "light-k.on=true"),
        ("Turn on the light in the kitchen", "light-k.on=true"),
        ("На кухне темно", "light-k.on=true"),
        ("Включи вытяжку", "plug-k.on=true"),
        ("Включи торшер", "lamp-l.on=true"),
        ("Включи торшор", "lamp-l.on=true"),
        ("Выключи весь свет", "light-k.on=false light-b.on=false light-l.on=false light-s.on=false lamp-l.on=false"),
        ("Выключи свет везде кроме спальни", "light-k.on=false light-b.on=false light-l.on=false lamp-l.on=false"),
        ("Выключи свет везде кроме люстры", "light-k.on=false light-b.on=false light-s.on=false lamp-l.on=false"),
        ("Выключи всё в гостиной, кроме телевизора", "light-l.on=false"),
        ("Turn off the kitchen light and the living room TV", "light-k.on=false tv.on=false"),
        ("Выключи свет на кухне, в ванной и телевизор в гостиной", "light-b.on=false light-k.on=false tv.on=false"),
        ("Поставь отопление в гостиной на 22, а в ванной 2 на 24", "heat-l.target_temperature=22 heat-b.target_temperature=24"),
        ("Turn on the light on floor 1 and floor 2", "light-l.on=true light-b.on=true light-k.on=true lamp-l.on=true light-s.on=true"),
        ("Turn off all lights except the kitchen", "light-b.on=false light-l.on=false light-s.on=false lamp-l.on=false"),
        ("Turn off the cold water", "water.on=false"),
        ("Сделай свет в гостиной ярче", "light-l.brightness=70"),
        ("Сделай свет в гостиной теплее", "light-l.color_temp=3140"),
        ("Яркость в гостиной 30 процентов", "light-l.brightness=30"),
        ("поставь люстру на максимум", "light-l.brightness=100"),
        ("открой шторы на 30 процентов и выключи тв", "blind.position=30 tv.on=false"),
        ("отопление в ванной 2 на 24", "heat-b.target_temperature=24"),
        ("Сделай телевизор потише", "tv.volume=20"),
        ("прибавь громкость на 5", "tv.volume=35"),
        ("Закрой шторы", "blind.position=0"),
        ("Открой шторы наполовину", "blind.position=50"),
        ("Поставь в гостиной двадцать три градуса", "heat-l.target_temperature=23"),
        ("Поставь термостат в гостиной на 22,5", "heat-l.target_temperature=22.5"),
        ("нагрей гостиную до двадцати двух с половиной градусов", "heat-l.target_temperature=22.5"),
        ("Мне холодно в гостиной", "heat-l.target_temperature=22"),
        ("включи кондиционер на охлаждение", "ac.mode=cool"),
        ("Включи кондиционер на обогрев до 23 градусов", "ac.mode=heat ac.target_temperature=23"),
        ("включи термостат на 22 градуса", "heat-l.target_temperature=22"),
        ("тёплый пол в ванной два на 28 градусов", "heat-b.target_temperature=28"),
        ("Перекрой воду", "water.on=false"),
        ("set the heating on the first floor to 23", "heat-l.target_temperature=23 heat-b.target_temperature=23"),
        ("Свари кофе", "coffee.action=start"),
        ("запусти пылесос", "robot.action=start"),
        ("верни пылесос на базу", "robot.action=dock"),
        ("Открой входную дверь", "door.lock=false?"),
        ("Открой ворота", "gate.action=open?"),
        ("Закрой ворота", "gate.action=close"),
        ("включи духовку", "oven.action=start?"),
        ("Включи свет на кухне и выключи телевизор", "light-k.on=true tv.on=false"),
        ("Выключи телевизор и свет на кухне", "light-k.on=false tv.on=false"),
        ("Turn off the kitchen light and the TV", "light-k.on=false tv.on=false"),
        ("выключи свет в гостиной, закрой шторы", "light-l.on=false lamp-l.on=false blind.position=0"),
        ("Turn off the lights on the first floor", "light-k.on=false light-b.on=false light-l.on=false lamp-l.on=false"),
        ("выключи свет на втором этаже", "light-s.on=false"),
        ("dim the light in the living room", "light-l.brightness=30"),
        ("set the light in the bedroom to 0%", "light-s.on=false"),
        ("set the light in the bedroom to the minimum", "light-s.brightness=1"),
        ("set the thermostat to twenty two", "heat-l.target_temperature=22"),
        // What the recogniser makes of it when the first letter is lost, and how people word things.
        ("ключи свет на кухне", "light-k.on=true"),
        ("оставь температуру в гостиной на двадцать один с половиной градус", "heat-l.target_temperature=21.5"),
        ("сделай свет на кухне синим", "light-k.on=true light-k.color=#0000ff"),
        ("смени цвет света на кухне на зелёный", "light-k.on=true light-k.color=#00ff00"),
        ("make the kitchen light red", "light-k.on=true light-k.color=#ff0000"),
        ("погаси свет в доме", "light-k.on=false light-b.on=false light-l.on=false light-s.on=false lamp-l.on=false"),
        ("сделай ярче каждый светильник в гостиной", "light-l.brightness=70"),
        ("начни уборку", "robot.action=start"),
        ("пропылесось", "robot.action=start"),
        ("ночной режим", "light-l.on=false light-s.on=false tv.on=false"),
        ("Спокойной ночи", "light-l.on=false light-s.on=false tv.on=false"),
        ("Доброй ночи!", "light-l.on=false light-s.on=false tv.on=false"),
        ("Turn on the light in the bedroom at 40 percent", "light-s.brightness=40"),
        ("Можешь включить свет на кухне?", "light-k.on=true"),
        ("Heat the living room to 23", "heat-l.target_temperature=23"),
        ("Cool the living room to 20", "ac.mode=cool ac.target_temperature=20"),
        ("Включи свет в спальне наполовину", "light-s.brightness=50"),
        ("set the heating on floor 1 at 21", "heat-l.target_temperature=21 heat-b.target_temperature=21"),
        ("Кино", "run Кино"),
        ("запусти кино", "run Кино"),
        ("я ухожу", "light-l.on=false light-s.on=false tv.on=false"),
    ] {
        let mut got = heard(&hub, &engine, text, &[]);
        let mut want: Vec<String> = if orders.starts_with("run") { vec![orders.into()] } else { orders.split(' ').map(String::from).collect() };
        got.sort();
        want.sort();
        if got != want {
            wrong.push(format!("{text}: {got:?}, not {want:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[tokio::test]
async fn hot_water_is_a_thing_and_the_garden_goes_with_a_room() {
    let (hub, engine) = home();
    let warm = vec![Capability::bool("on").writable(), Capability::number("target_temperature", "°C").writable().range(30., 80.)];
    hub.insert_for_test(device("boiler", "Бойлер", "boiler", warm, json!({ "on": true, "target_temperature": 55 })));
    hub.insert_for_test(device("lantern", "Фонарь во дворе", "light", vec![Capability::bool("on").writable()], json!({ "on": false })));
    let does = |text: &str| {
        let mut done = heard(&hub, &engine, text, &[]);
        done.sort();
        done.join(" ")
    };
    assert_eq!(does("Turn off the hot water"), "boiler.on=false");
    assert_eq!(does("выключи горячую воду"), "boiler.on=false");
    assert_eq!(does("включи свет на кухне и во дворе"), "lantern.on=true light-k.on=true");
    assert_eq!(does("Turn on the lights in the kitchen and the yard"), "lantern.on=true light-k.on=true");
}

/// A drive, the door for people beside it, and what is said about both.
#[tokio::test]
async fn a_garage_of_its_own_and_the_things_of_the_last_sentence() {
    let (hub, engine) = home();
    let mut plan = hub.home().unwrap().home;
    let mut spot = plan["levels"][0]["placements"][0].clone();
    plan["levels"][0]["rooms"].as_array_mut().unwrap().push(json!({ "id": "g", "type": "garage", "name": "Garage", "anchor": { "x": 1, "y": 1 } }));
    for (id, kind) in [("drive", "gate"), ("side", "lock")] {
        (spot["id"], spot["deviceId"], spot["kind"], spot["roomId"]) = (json!(id), json!(id), json!(kind), json!("g"));
        plan["levels"][0]["placements"].as_array_mut().unwrap().push(spot.clone());
    }
    hub.save_home(1, plan).unwrap();
    hub.insert_for_test(device("side", "Side", "lock", vec![Capability::bool("lock").writable()], json!({ "lock": false })));
    let says = |text: &str, about: &[&str]| heard(&hub, &engine, text, about).join(" ");
    assert_eq!(says("Close the garage door", &[]), "side.lock=true", "without a drive it is the only door");
    let action = Capability::list("action", "action", &["open", "stop", "close"]).writable();
    hub.insert_for_test(device("drive", "Drive", "gate", vec![action], json!({ "status": "open" })));
    assert_eq!(says("Close the garage door", &[]), "drive.action=close");
    assert_eq!(says("Lock the door in the garage", &[]), "side.lock=true");

    // "All" is all of the house, whatever was said before.
    let mut done = heard(&hub, &engine, "Turn off the living room TV and all lights", &[]);
    done.sort();
    assert_eq!(done, ["lamp-l.on=false", "light-b.on=false", "light-k.on=false", "light-l.on=false", "light-s.on=false", "tv.on=false"]);
    assert!(says("What is on?", &["light-k"]).contains("Телевизор"), "not only the lamp of a moment ago");
    let used = |about: &[&str]| {
        World::read(&hub, &engine, None)
            .unwrap()
            .aim(&words::ALL[1], &split("How much did it use today?"), &about.iter().map(|s| s.to_string()).collect::<Vec<_>>(), &mut vec![])
            .ids
            .len()
    };
    assert_eq!(used(&["plug-k"]), 1);

    // Its own temperature, and not that of the street.
    hub.insert_for_test(device("ref", "Fridge", "appliance", vec![Capability::number("temperature", "°C")], json!({ "temperature": 4 })));
    assert_eq!(says("How cold is the fridge?", &[]), "Fridge 4°.");
    assert_eq!(says("Is it cold?", &["light-k"]), "weather");

    // A tap that can stand half open warms nothing.
    let half = Capability::number("position", "%").writable().range(0., 100.);
    hub.edit("water", |d| d.capabilities.push(half)).unwrap();
    assert!(!says("Heat the water to 50", &[]).contains("water."));
    let warm = vec![Capability::bool("on").writable(), Capability::number("target_temperature", "°C").writable().range(30., 80.)];
    hub.insert_for_test(device("boiler", "Бойлер", "boiler", warm, json!({ "on": true, "target_temperature": 55 })));
    assert_eq!(says("Heat the water to 50", &[]), "boiler.target_temperature=50");

    // Who does not answer is not off.
    hub.set_online("light-l", false);
    hub.set_online("light-s", false);
    let told = says("where are the lights on", &[]);
    assert!(told.contains("Люстра") && told.contains("Ночник") && !told.contains("off"), "{told}");
    hub.set_online("tv", false);
    assert!(says("What is on in the living room?", &[]).contains("Телевизор"));
}

#[test]
fn of_two_doors_one_that_is_open_is_said() {
    let caps = |ids: &[&str]| {
        ids.iter()
            .map(|id| {
                if id.starts_with('p') {
                    Capability::number(id, "%")
                } else if *id == "contact" {
                    Capability::bool(id)
                } else {
                    Capability::list(id, "enum", &["open", "closed"])
                }
            })
            .collect::<Vec<_>>()
    };
    for (ids, state, open) in [
        // Only the second one knows its place, and nobody says that it is the second.
        (&["status", "status_2", "position"][..], json!({ "status": "open", "status_2": "closed", "position": 0 }), Some(true)),
        (&["status", "status_2", "contact"], json!({ "status": "closed", "status_2": "open", "contact": false }), Some(true)),
        (&["status", "contact"], json!({ "contact": false }), Some(false)),
        (&["status", "position"], json!({ "status": "open", "position": 0 }), Some(false)),
        (&["status", "status_2"], json!({ "status": "closed" }), None),
    ] {
        assert_eq!(is_open(&device("g", "Gate", "gate", caps(ids), state.clone())), open, "{state}");
    }
    // One that was added earlier still has the status of its radio beside its own.
    let radio = Capability { kind: "text".into(), ..Capability::number("status_2", "") };
    let both = [caps(&["status"]), vec![radio]].concat();
    assert_eq!(is_open(&device("g", "Gate", "gate", both, json!({ "status": "closed", "status_2": "alive" }))), Some(false));
}

/// What people ask in passing.
#[tokio::test]
async fn questions_about_right_now() {
    let (hub, engine) = home();
    let caps = vec![Capability::list("status", "enum", &[]), Capability::number("remaining", "min")];
    hub.insert_for_test(device("wash", "Стиральная машина", "washer", caps, json!({})));
    let washer = |state: Value| hub.report("wash", state.as_object().unwrap().clone());
    let asked = |text: &str| heard(&hub, &engine, text, &[]).join(" / ");
    let at = |m: i64| (chrono::Local::now() + chrono::Duration::minutes(m)).format("%H:%M").to_string();
    washer(json!({ "status": "running", "remaining": 80 }));
    let (before, text, after) = (at(80), asked("Сколько ещё будет стирка?"), at(80));
    assert!([before, after].iter().any(|t| text == format!("Стиральная машина: осталось 1 ч 20 мин, до {t}.")), "{text}");
    assert!(asked("Когда закончится стирка").contains("осталось 1 ч 20 мин"));
    assert!(asked("how much longer will the washing take?").contains("1 h 20 min left"));
    washer(json!({ "status": "rinsing", "remaining": 0 }));
    assert_eq!(asked("стирка скоро закончится?"), "Стиральная машина: работает, но сколько ещё, не сообщает.");
    washer(json!({ "status": "finished", "remaining": 0 }));
    assert_eq!(asked("сколько осталось стиралке"), "Стиральная машина: закончено.");
    washer(json!({ "status": "idle" }));
    assert_eq!(asked("Сколько ещё будет стирка?"), "Стиральная машина: сейчас не работает.");
    for (text, answer) in [
        ("Где в комнатах включен свет?", "Свет: Гостиная, Спальня."),
        ("where are the lights on", "Light: Гостиная, Спальня."),
        ("Есть не закрытое окно?", "Окно (Кухня): открыто."),
        ("есть ли открытые окна", "Окно (Кухня): открыто."),
        ("is any window open?", "Окно (Кухня): open."),
        ("окна закрыты?", "Окно (Кухня): открыто."),
    ] {
        assert_eq!(asked(text), answer, "{text}");
    }
    assert_eq!(asked("выключи телевизор в гостиной"), "tv.on=false");
    for (text, answer) in
        [("вода перекрыта?", "Кран: открыто."), ("шторы подняты?", "Шторы (Гостиная): "), ("свет в спальне погашен?", "Ночник (Спальня): включено")]
    {
        assert!(asked(text).starts_with(answer), "a question changes nothing: {text} → {}", asked(text));
    }
    assert_eq!(asked("пылесос убирает?"), "Пылесос: сейчас не работает.");
    assert_eq!(asked("утюг выключен?"), "Такого устройства там нет.", "the list of what is on would sound like a yes");
    assert_eq!(asked("закрыть шторы"), "blind.position=0", "and an order in the infinitive is one");
    assert_eq!(asked("перекрыть воду"), "water.on=false");
    assert_eq!(asked("есть протечка?"), "Такого устройства там нет.");
    for (id, kind) in [("wet", "leak"), ("gas", "gas_leak")] {
        hub.insert_for_test(device(id, "Датчик", kind, vec![Capability::bool(kind)], json!({ kind: false })));
    }
    assert_eq!(asked("есть протечка?"), "Нет, всё спокойно.");
    hub.report("wet", json!({ "leak": null }).as_object().unwrap().clone());
    assert_eq!(asked("есть протечка?"), "Датчик: нет связи.", "a detector that knows nothing is not a quiet one");
    hub.report("wet", json!({ "leak": false }).as_object().unwrap().clone());
    hub.report("gas", json!({ "gas_leak": true }).as_object().unwrap().clone());
    assert_eq!(asked("нет ли утечки газа?"), "Тревога: Датчик.");
    assert_eq!(asked("is there a gas leak"), "Alarm: Датчик.");
    assert_eq!(asked("где включена посудомойка"), "Такого устройства там нет.", "what is not there is not “off”");
    hub.report("window", json!({ "contact": false }).as_object().unwrap().clone());
    assert_eq!(asked("Всё ли закрыто?"), "Всё закрыто.");
    hub.set_online("window", false);
    assert_eq!(asked("Всё ли закрыто?"), "Окно (Кухня): нет связи.", "a window that keeps silent is not a shut one");
}

/// A lamp that is switched off at the wall, a sensor with an empty battery, a television that was switched off by hand.
#[tokio::test]
async fn what_does_not_answer_is_not_taken_for_true_and_spoils_nothing() {
    let (hub, engine) = home();
    let asked = |text: &str| heard(&hub, &engine, text, &[]).join(" ");
    let n = |id: &str, unit: &str| Capability::number(id, unit);
    let two = vec![Capability { name: Some("House".into()), ..n("power", "W") }, Capability { name: Some("Boiler".into()), ..n("power_2", "W") }];
    hub.insert_for_test(device("grid", "Счётчик", "meter", two, json!({ "power": 300, "power_2": 700 })));
    assert_eq!(asked("Сколько сейчас потребляет дом?"), "Сейчас 1000 Вт.");
    hub.set_online("light-l", false);
    let lights = "light-k.on=false light-b.on=false light-s.on=false lamp-l.on=false";
    assert_eq!(asked("Выключи весь свет").split(' ').collect::<HashSet<_>>(), lights.split(' ').collect());
    assert!(!asked("Спокойной ночи").contains("light-l"));
    assert_eq!(asked("Есть включённый свет?"), "Включено: Ночник (Спальня). Люстра (Гостиная): нет связи.");
    assert_eq!(asked("Выключи свет в гостиной кроме торшера"), "light-l.on=false", "alone it is tried, and the owner hears why not");

    let air = vec![n("temperature", "°C")];
    hub.insert_for_test(device("oven-air", "Кухня термометр", "thermostat", air, json!({ "temperature": 22 })));
    hub.set_online("air-k", false);
    assert_eq!(asked("Какая температура на кухне?"), "Кухня 22°.", "that of the sensor may be from last week");
    hub.set_online("oven-air", false);
    assert!(asked("Какая температура на кухне?").ends_with(": нет связи."));

    assert_eq!(asked("Включи телевизор"), "tv.on=true", "it is only remembered to be on");

    // A switch for two lamps, and one sensor for two windows.
    let yes_no = |id: &str| Capability::bool(id);
    let two = vec![yes_no("on").writable(), yes_no("on_2").writable()];
    hub.insert_for_test(device("two", "Бра", "light", two, json!({ "on": false, "on_2": true })));
    assert_eq!(asked("Выключи бра"), "two.on=false two.on_2=false");
    assert!(asked("Бра").contains("включено"));
    let two = vec![yes_no("contact"), yes_no("contact_2")];
    hub.insert_for_test(device("pair", "Форточка", "contact", two, json!({ "contact": false, "contact_2": true })));
    assert!(asked("Форточка закрыта?").contains("открыто"));
    hub.report("tv", Map::from_iter([("on".into(), json!(true))]));
    assert_eq!(asked("Включи телевизор"), "Уже сделано.");
}

/// A language is one file: a new one has to be complete, and is heard and answered in without a line of code.
#[test]
fn every_language_is_whole() {
    let files = std::fs::read_dir("src/assistant/lang").unwrap().count();
    assert_eq!(words::ALL.len(), files, "a file could not be read: `cargo test` shows why");
    assert_eq!(language(&split("хрум брум"), "xx").code, "en", "a page in a language without a file gets English");
    assert_eq!(language(&split("хрум брум"), "ru").code, "ru");
    let kinds = |w: &Words| w.kinds.iter().flat_map(|k| k.0.iter().map(|k| k.trim_start_matches('?'))).collect::<HashSet<_>>();
    let en = words::ALL.last().unwrap();
    for w in words::ALL.iter() {
        assert_eq!(kinds(w), kinds(en), "{}: device kinds", w.code);
        assert_eq!(w.rooms.iter().map(|r| r.0).collect::<Vec<_>>(), en.rooms.iter().map(|r| r.0).collect::<Vec<_>>(), "{}: rooms", w.code);
        assert!((1..=20).chain((30..=100).step_by(10)).all(|n| w.numbers.iter().any(|x| x.1 == n)), "{}: numbers", w.code);
        for (list, mine) in [("on", w.on), ("off", w.off), ("yes", w.yes), ("no", w.no), ("all", w.all)] {
            assert!(!mine.trim().is_empty() && !mine.contains("  "), "{}: “{list}”", w.code);
        }
    }
}

#[tokio::test]
async fn asks_or_refuses_instead_of_guessing() {
    let (hub, engine) = home();
    let mut wrong = vec![];
    for (text, answer) in [
        ("Включи свет", "Где? Кухня|Гостиная|Ванная|Спальня|везде"),
        ("Включи свет в беседке", "Где?"),
        ("Включи свет в 2 комнатах", "Где? Кухня|Гостиная|Ванная|Спальня|везде"),
        ("выключи розетку на кухне", "Что именно? Вытяжка|Розетка холодильника"),
        ("включи чайник", "Такого устройства там нет."),
        ("включи дрындулет", "lost"),
        ("выключи весь свет кроме дрындулета", "lost"),
        ("Water all the plants", "There is no such device here."),
        ("не включай свет на кухне", "Хорошо"),
        ("выключи свет через десять минут", "Я выполняю команды сразу"),
        ("включай каждый вечер свет на кухне", "Я выполняю команды сразу"),
        ("включи свет на кухне в 19:30", "Я выполняю команды сразу"),
        ("в 7 включи свет на кухне", "Я выполняю команды сразу"),
        ("Open the blinds at 7", "I carry out orders at once"),
        ("Turn off the kitchen lights at sunset", "I carry out orders at once"),
        ("Close the blinds when it gets dark", "I carry out orders at once"),
        ("Turn on the light on Monday", "I carry out orders at once"),
        ("turn on the light in the kitchen at 7", "I carry out orders at once"),
        ("leave the light in the kitchen on until 9", "I carry out orders at once"),
        ("Set the light in the kitchen to 40 percent at 7", "I carry out orders at once"),
        ("Set the thermostat to 21 at 7", "I carry out orders at once"),
        ("Turn off the lights at 7 in the kitchen", "I carry out orders at once"),
        ("Выключи свет в 7 на кухне", "Я выполняю команды сразу"),
        ("Поставь термостат на 21 градус в 7", "Я выполняю команды сразу"),
        ("сделай свет в гостиной красным", "Свет этого не умеет."),
        ("Включи свет на кухне, если темно", "Я выполняю команды сразу"),
        ("сделай ярче", "Где?"),
        ("закрой телевизор", "Телевизор этого не умеет."),
        ("абракадабра", "lost"),
        ("Какая температура на кухне?", "Кухня 21,5°."),
        ("Какая температура дома?", "Кухня 21,5°, Гостиная 20°."),
        ("Что включено?", "Включено: Люстра (Гостиная), Ночник (Спальня), Телевизор (Гостиная), Тёплый пол (Ванная 2)"),
        ("Включён ли свет на кухне?", "Свет (Кухня): выключено"),
        ("Закрыта ли входная дверь", "Входная дверь: заперто."),
        ("Всё ли закрыто?", "Открыто: Окно (Кухня)."),
        ("is the window open", "Окно (Кухня): open."),
        ("Is everything closed?", "Open: Окно (Кухня)."),
        ("Кто дома?", "Дома никого нет."),
        ("какая погода", "weather"),
        ("что ты умеешь?", "Я включаю"),
    ] {
        let got = heard(&hub, &engine, text, &[]).join(" / ");
        if !got.starts_with(answer) {
            wrong.push(format!("{text}: {got}, not {answer}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    for text in ["сделай ярче", "Сделай немного ярче", "A little brighter"] {
        assert_eq!(heard(&hub, &engine, text, &["light-l"]), ["light-l.brightness=70"], "what was talked about");
    }
    assert_eq!(heard(&hub, &engine, "выключи его", &["tv"]), ["tv.on=false"]);
}

#[tokio::test]
async fn a_conversation_waits_for_yes_and_for_the_room() {
    let (hub, engine) = home();
    let (bot, user) = (Assistant::default(), crate::auth::User { id: "u".into(), name: "Anna".into(), admin: false, guard: false });
    let hear = async |talk: &str, text: &str| {
        let by = Speaker { talk, user: &user, ip: "", lang: "ru", here: None };
        bot.hear(&hub, &engine, by, text).await.unwrap()
    };
    let doors = || crate::journal::list(&hub.db, None, 9).unwrap().iter().filter(|l| l["what"] == "assistant").count();
    let asked = hear("a", "Открой входную дверь").await;
    assert_eq!((asked.choices, doors()), (vec!["Да".to_string(), "Нет".into()], 0));
    assert_eq!(hear("b", "да").await.devices, Vec::<String>::new(), "a yes in another conversation opens nothing");
    assert_eq!((hear("a", "нет").await.text.as_str(), doors()), ("Хорошо, ничего не меняю.", 0));
    hear("a", "да").await;
    assert_eq!(doors(), 0, "the question is gone after the no");
    for not_a_yes in ["I'm not sure", "ok wait", "yes but leave it", "давай выключи люстру", "да нет"] {
        assert_eq!(hear("a", "Open the gate").await.choices.len(), 2);
        hear("a", not_a_yes).await;
        assert_eq!(doors(), 0, "{not_a_yes}");
    }
    hear("a", "Открой входную дверь").await;
    hear("a", "да, открой").await;
    assert_eq!(doors(), 1, "and it is written down");
    // Nobody answers for three minutes: a yes then is meant for something else.
    hear("a", "Открой входную дверь").await;
    bot.0.lock().unwrap().get_mut("a").unwrap().at -= MEMORY_MS;
    hear("a", "да").await;
    assert_eq!(doors(), 1);
    // Neither the question mark nor the name of an automation gets round the yes.
    assert!(hear("a", "The gate open?").await.choices.is_empty(), "a question is no order");
    // Neither does a thing that an order may begin with, as in "water the plants".
    for text in ["Water off?", "Пылесос выключился?", "Coffee on?"] {
        hear("a", text).await;
    }
    let now = |id: &str, cap: &str| hub.device(id).unwrap().state.get(cap).cloned();
    assert_eq!((now("water", "on"), now("robot", "status"), now("coffee", "status")), (Some(json!(true)), Some(json!("docked")), None));
    assert_eq!(hear("a", "Запусти ужин").await.choices, ["Да", "Нет"], "it lights the oven");
    hear("a", "Open the gate").await;
    assert_eq!(hear("a", "no").await.lang, "en", "answered in the language of the question, whatever the page speaks");
    hear("a", "Open the gate").await;
    hear("a", "Yes").await;
    assert_eq!(doors(), 2);
    hear("a", "Включи свет").await;
    assert_eq!(hear("a", "кухня").await.devices, ["light-k"]);
    hear("a", "Включи свет").await;
    assert_eq!(hear("a", "Закрой шторы").await.devices, ["blind"], "another order instead of an answer");
    // The answer is the room that is meant and not another exception, and it goes on in the language of the question.
    hub.insert_for_test(device("bath", "Bath lamp", "light", vec![Capability::bool("on").writable()], json!({ "on": true })));
    hub.report("light-l", json!({ "on": true }).as_object().unwrap().clone());
    let asked = hear("a", "Turn off the lights except the kitchen").await;
    assert!(asked.choices.contains(&"Гостиная".to_string()), "{} {:?}", asked.text, asked.choices);
    let asked = hear("a", "Гостиная").await;
    assert_eq!((asked.devices, asked.lang), (vec!["light-l".to_string(), "lamp-l".into()], "en"));
    hub.remove_device("bath").await.unwrap();
    // What cannot be done whole is not begun: a heater must not go on because 40 degrees were too many for it.
    let caps = vec![Capability::bool("on").writable(), Capability::number("target_temperature", "°C").writable().range(5., 30.)];
    hub.insert_for_test(device("fan", "Обогреватель", "heater", caps, json!({ "on": false, "target_temperature": 25 })));
    let on = || hub.device("fan").unwrap().state["on"] == true;
    assert!(!hear("a", "Поставь обогреватель на 40 градусов").await.errors.is_empty() && !on());
    // An air conditioner that cools to 26 at most may heat to 28: it says so once it heats. If it cannot, it cools again.
    hub.add_adapter(Arc::new(Climate));
    let mode = Capability::list("mode", "enum", &["off", "cool", "heat"]).writable();
    let target = || Capability::number("target_temperature", "°C").writable().range(16., 26.);
    let cooler = |id: &str, name: &str, caps: Vec<Capability>, state: Value| {
        hub.insert_for_test(Device { adapter: "climate".into(), ..device(id, name, "ac", caps, state) });
        hub.set_online(id, true);
    };
    let is = |id: &str, on: Value, mode: &str, target: f64| {
        let s = hub.device(id).unwrap().state;
        assert_eq!((s.get("on").cloned().unwrap_or_default(), &s["mode"], s["target_temperature"].as_f64()), (on, &json!(mode), Some(target)));
    };
    let both = vec![Capability::bool("on").writable(), mode.clone(), target()];
    cooler("split", "Сплит", both, json!({ "on": false, "mode": "cool", "target_temperature": 22 }));
    assert!(!hear("a", "Включи сплит на обогрев 31 градус").await.errors.is_empty());
    is("split", json!(false), "cool", 22.);
    assert!(hear("a", "Включи сплит на обогрев 28 градусов").await.errors.is_empty());
    is("split", json!(true), "heat", 28.);
    // While it only blows there is no temperature to set, and it is not left out in silence.
    cooler("fan-only", "Фанкойл", vec![mode], json!({ "mode": "off" }));
    assert!(hear("a", "Поставь фанкойл на обогрев 28 градусов").await.errors.is_empty());
    is("fan-only", Value::Null, "heat", 28.);
    assert!(hear("a", "Поставь обогреватель на 23 градуса").await.errors.is_empty() && on());
    // Each part of a sentence knows what the one before has ordered, though the lamp has not answered yet.
    let lamp = hear("a", "Turn off the light in the kitchen, then turn on the light in the kitchen").await;
    assert_eq!(lamp.devices, ["light-k", "light-k"], "{}", lamp.text);
    assert!(lamp.text.contains("Turning on") && lamp.text.contains("Turning off"), "{}", lamp.text);
    for id in ["one", "two"] {
        let caps = vec![Capability::number("position", "%").writable().range(0., 100.)];
        hub.insert_for_test(device(id, if id == "one" { "Blind 1" } else { "Blind 2" }, "cover", caps, json!({ "position": 0 })));
    }
    hub.edit("blind", |d| d.kind = "sensor".into()).unwrap();
    assert_eq!(heard(&hub, &engine, "Open all blinds except blind 2", &[]), ["one.position=100"], "wide, not by two percent");
    // Two drives of one controller, the second of which only takes words.
    let drives = vec![
        Capability::list("action", "action", &["open", "stop", "close"]).writable(),
        Capability::number("position", "%").writable().range(0., 100.),
        Capability::list("action_2", "action", &["open", "stop", "close"]).writable(),
    ];
    hub.insert_for_test(device("pair", "Pergola", "cover", drives, json!({ "position": 100 })));
    assert_eq!(heard(&hub, &engine, "Close the pergola", &[]), ["pair.action=close", "pair.action_2=close"]);
    assert_eq!(heard(&hub, &engine, "Open the pergola to 30 percent", &[]), ["pair.position=30"]);
    for text in [
        "Turn on the kitchen lights every night",
        "Turn off the kitchen lights at night",
        "Every night lock the front door",
        "Turn off the kitchen lights after dinner",
        "Turn off the kitchen lights at bedtime",
        "Turn off the kitchen lights after the film",
        "Turn off the kitchen lights after the dishwasher finishes",
        "Turn off the kitchen lights after 10",
        "Turn on the garden lights after dark",
        "Turn on the kitchen lights in the evenings",
    ] {
        assert!(heard(&hub, &engine, text, &[]).concat().contains("automations"), "{text}");
    }
    let bulb = vec![Capability::bool("on").writable(), Capability::number("brightness", "%").writable().range(0., 100.)];
    hub.insert_for_test(device("owl", "Night light", "light", bulb, json!({ "on": false })));
    assert_eq!(heard(&hub, &engine, "Turn on the night light at 40 percent", &[]), ["owl.on=true", "owl.brightness=40"]);
    assert_eq!(heard(&hub, &engine, "Turn on every night light", &[]), ["owl.on=true"]);
    assert_eq!(act(language(&split("свет"), "ru"), &split("Включи выключатель")).map(|a| a.0), Some(Act::On), "a switch is no order to switch off");
}

#[tokio::test]
async fn automations_are_run_by_name_and_the_dangerous_ones_after_a_yes() {
    let (hub, engine) = home();
    let bot = Assistant::default();
    let user = crate::auth::User { id: "u".into(), name: "Anna".into(), admin: false, guard: false };
    let hear = async |text: &str| {
        bot.hear(&hub, &engine, Speaker { talk: "t", user: &user, ip: "192.168.1.7", lang: "en", here: None }, text).await.unwrap()
    };
    let bell = |id: &str, name: &str, target: &str, cap: &str, value: Value| {
        let action = json!({ "type": "command", "target": { "scope": "device", "id": target }, "cap": cap, "value": value });
        engine.save(&serde_json::from_value(json!({ "id": id, "name": name, "enabled": true, "actions": [action] })).unwrap()).unwrap();
    };
    bell("h", "Holiday", "tv", "on", json!(false));
    let said = hear("Run Holiday").await;
    assert!(said.text.contains("Holiday") && said.choices.is_empty(), "{}", said.text);
    assert_eq!(engine.log(10).unwrap()[0]["automationId"], "h");

    bell("k", "Kitchen", "tv", "on", json!(false));
    hear("Make coffee in the kitchen").await;
    assert_eq!(engine.log(10).unwrap().len(), 1, "a room of that name is meant");

    bell("g", "Guests", "door", "lock", json!(false));
    assert_eq!(hear("Run Guests").await.choices, ["Yes", "No"]);
    assert_eq!(engine.log(10).unwrap().len(), 1, "not before the yes");
    hear("yes").await;
    assert_eq!(engine.log(10).unwrap().len(), 2);
    let log = crate::journal::list(&hub.db, None, 10).unwrap();
    assert!(log.iter().any(|l| l["who"] == "Anna" && l["what"] == "assistant" && l["about"] == "Guests"), "{log:?}");

    // Between the question and the yes somebody has switched it off.
    hear("Run Guests").await;
    let mut off = engine.list().unwrap().into_iter().find(|a| a.id == "g").unwrap();
    off.enabled = false;
    engine.save(&off).unwrap();
    assert_eq!(hear("yes").await.errors, ["no such automation"]);
    assert_eq!(engine.log(10).unwrap().len(), 2);
    // What an automation has changed is not "already" so.
    hub.report("tv", json!({ "on": true }).as_object().unwrap().clone());
    assert!(hear("Turn on the TV").await.text.contains("lready"));
    let said = hear("Run Holiday and turn on the TV").await;
    assert!(!said.text.contains("lready") && said.devices == ["tv"], "{} {:?}", said.text, said.devices);
}

#[tokio::test]
async fn the_weather_is_what_the_station_on_the_roof_says() {
    let (hub, engine) = home();
    let bot = Assistant::default();
    let user = crate::auth::User { id: "u".into(), name: "Anna".into(), admin: false, guard: false };
    let ask = async || {
        let by = Speaker { talk: "t", user: &user, ip: "", lang: "en", here: None };
        bot.hear(&hub, &engine, by, "What is the weather like?").await.unwrap().text
    };
    assert_eq!(ask().await, "Nothing at home measures this yet. Add a sensor.");
    hub.insert_for_test(device("roof", "Station", "weather", vec![Capability::number("temperature", "°C")], json!({ "temperature": 7.5 })));
    assert_eq!(ask().await, "7.5°.");
}

#[tokio::test]
async fn what_the_help_proposes_is_understood() {
    let (hub, engine) = home();
    for (w, example) in words::ALL.iter().flat_map(|w| w.say.examples.iter().map(move |e| (w, e))) {
        assert_ne!(heard(&hub, &engine, example, &[]), ["lost"], "{}: {example}", w.code);
    }
}

/// "This month" began on the first; "in a month" are the last thirty days.
#[tokio::test]
async fn this_month_is_the_one_in_the_calendar() {
    use chrono::{Datelike, Days, TimeZone};
    let (hub, engine) = home();
    let first = chrono::Local::now().date_naive().with_day(1).unwrap();
    for (day, m3) in [(first - Days::new(1), 8.), (first, 1.)] {
        let t = chrono::Local.from_local_datetime(&day.and_hms_opt(0, 0, 0).unwrap()).unwrap().timestamp();
        hub.db.lock().execute("INSERT INTO energy(device_id, cap, t, kwh, cost) VALUES ('meter-w', 'water', ?1, ?2, 0)", (t, m3)).unwrap();
    }
    for (text, want) in [
        ("How much water this month?", "This month: 1 m³."),
        ("Сколько воды в этом месяце?", "В этом месяце: 1 м³."),
        ("Сколько воды за этот месяц?", "В этом месяце: 1 м³."),
        ("Сколько воды за год?", "За год: 9 м³."),
        ("How much water did we use last month?", "Last month: 8 m³."),
        ("Сколько воды ушло в прошлом месяце?", "В прошлом месяце: 8 м³."),
    ] {
        assert_eq!(heard(&hub, &engine, text, &[]), [want], "{text}");
    }
    // On the 31st the last thirty days begin after the first.
    if chrono::Local::now().day() < 30 {
        assert_eq!(heard(&hub, &engine, "How much water in a month?", &[]), ["In a month: 9 m³."]);
    }
}

/// A floor and a room together are one place, whatever is asked or ordered.
#[tokio::test]
async fn a_terrace_is_outside_and_a_hall_without_a_name_is_not() {
    let (hub, engine) = home();
    let mut plan = hub.home().unwrap().home;
    let ground = &mut plan["levels"][0];
    let wall =
        |id: &str, a: [i32; 2], b: [i32; 2]| json!({ "id": id, "a": { "x": a[0], "y": a[1] }, "b": { "x": b[0], "y": b[1] }, "thickness": 0.2 });
    ground["walls"] = json!([wall("n", [0, 0], [4, 0]), wall("e", [4, 0], [4, 4]), wall("s", [4, 4], [0, 4]), wall("w", [0, 4], [0, 0])]);
    ground["rooms"].as_array_mut().unwrap().push(json!({ "id": "t", "type": "terrace", "name": "Терраса", "anchor": { "x": 6, "y": 1 } }));
    let mut spot = ground["placements"][0].clone();
    for (id, room, x) in [("hall", Value::Null, 2), ("torch", json!("t"), 6), ("post", Value::Null, 9)] {
        (spot["id"], spot["deviceId"], spot["kind"], spot["roomId"]) = (json!(id), json!(id), json!("light"), room);
        spot["anchor"] = json!({ "type": "point", "x": x, "y": 1, "height": 0 });
        ground["placements"].as_array_mut().unwrap().push(spot.clone());
    }
    hub.save_home(1, plan).unwrap();
    for (id, name) in [("hall", "Плафон"), ("torch", "Фонарь"), ("post", "Столбик")] {
        hub.insert_for_test(device(id, name, "light", vec![Capability::bool("on").writable()], json!({ "on": true })));
    }
    let mut off = heard(&hub, &engine, "Выключи свет на улице", &[]);
    off.sort();
    assert_eq!(off, ["post.on=false", "torch.on=false"]);
    // One of them is called what all of them are.
    hub.edit("post", |d| d.name = "Outdoor light".into()).unwrap();
    hub.edit("hall", |d| d.name = "Desk light".into()).unwrap();
    hub.edit("torch", |d| d.name = "Path light".into()).unwrap();
    let left = heard(&hub, &engine, "Turn off all lights except the outdoor lights", &[]);
    assert!(left.contains(&"hall.on=false".into()) && !left.iter().any(|o| o.starts_with("post") || o.starts_with("torch")), "{left:?}");
    assert_eq!(heard(&hub, &engine, "Turn off the outdoor light", &[]), ["post.on=false"], "word for word it is that one");
    // These are at the house, whatever they are called.
    let lock = vec![Capability::bool("lock").writable()];
    for (id, name) in [("yard", "Garden door"), ("back", "Садовая дверь")] {
        hub.insert_for_test(device(id, name, "lock", lock.clone(), json!({ "lock": false })));
    }
    hub.edit("hall", |d| d.name = "Garden lamps".into()).unwrap();
    assert_eq!(heard(&hub, &engine, "Lock the garden door", &[]), ["yard.lock=true"]);
    assert_eq!(heard(&hub, &engine, "Запри садовую дверь", &[]), ["back.lock=true"]);
    assert_eq!(heard(&hub, &engine, "Turn off the garden lamps", &[]), ["hall.on=false"]);
    // So does what it draws, and it is meant even if a lamp out there is called nearly so.
    let relay = vec![Capability::bool("on").writable(), Capability::number("power", "W")];
    hub.edit("hall", |d| {
        (d.name, d.kind, d.capabilities) = ("Уличный свет".into(), "switch".into(), relay.clone());
        d.state = json!({ "on": true, "power": 60 }).as_object().unwrap().clone();
    })
    .unwrap();
    hub.edit("post", |d| d.name = "Уличный фонарь".into()).unwrap();
    assert_eq!(heard(&hub, &engine, "Выключи уличный свет", &[]), ["hall.on=false"]);
    assert!(heard(&hub, &engine, "Сколько потребляет уличный свет?", &[]).concat().contains("60"));
    for text in [
        "Включай каждую ночь свет на улице",
        "Включай свет на улице по вечерам",
        "Выключи свет на улице после ужина",
        "Выключи перед сном свет на улице",
        "Выключи свет на улице после десяти",
    ] {
        assert!(heard(&hub, &engine, text, &[]).concat().contains("автоматизации"), "{text}");
    }
}

#[tokio::test]
async fn the_bathroom_on_the_second_floor_is_one_room() {
    let (hub, engine) = home();
    let mut plan = hub.home().unwrap().home;
    let bath = json!({ "id": "b3", "type": "bathroom", "name": "Ванная", "anchor": { "x": 1, "y": 1 } });
    plan["levels"][1]["rooms"].as_array_mut().unwrap().push(bath);
    // Otherwise the two would be its number.
    plan["levels"][0]["rooms"][3]["name"] = json!("Душевая");
    let mut spot = plan["levels"][1]["placements"][0].clone();
    (spot["id"], spot["deviceId"], spot["kind"], spot["roomId"]) = (json!("q"), json!("heat-up"), json!("heater"), json!("b3"));
    let mut lamp = spot.clone();
    (lamp["id"], lamp["deviceId"], lamp["kind"]) = (json!("r"), json!("light-up"), json!("light"));
    let up = plan["levels"][1]["placements"].as_array_mut().unwrap();
    up.extend([spot, lamp]);
    hub.save_home(1, plan).unwrap();
    let caps = vec![Capability::number("target_temperature", "°C").writable().range(5., 35.), Capability::number("temperature", "°C")];
    hub.insert_for_test(device("heat-up", "Радиатор", "heater", caps.clone(), json!({ "target_temperature": 20, "temperature": 19 })));
    hub.insert_for_test(device("light-up", "Свет", "light", vec![Capability::bool("on").writable()], json!({ "on": true })));
    hub.edit("heat-b", |d| (d.capabilities, d.state) = (caps, json!({ "target_temperature": 25, "temperature": 23 }).as_object().unwrap().clone()))
        .unwrap();
    for (text, want) in [
        ("Поставь 24 градуса в ванной на втором этаже", "heat-up.target_temperature=24"),
        ("Set 24 degrees in the bathroom on the second floor", "heat-up.target_temperature=24"),
        ("Выключи всё в ванной на втором этаже", "light-up.on=false"),
        ("Какая температура в ванной на втором этаже?", "Ванная 19°."),
        ("Что включено в ванной на втором этаже?", "Включено: Свет (Ванная)."),
    ] {
        assert_eq!(heard(&hub, &engine, text, &[]), [want], "{text}");
    }
}

#[tokio::test]
async fn a_jammed_lock_is_not_a_closed_door() {
    let (hub, engine) = home();
    let asked = |text: &str| heard(&hub, &engine, text, &[]).join(" / ");
    let says = |id: &str, state: Value| hub.report(id, state.as_object().unwrap().clone());
    says("window", json!({ "contact": false }));
    assert_eq!(asked("Is everything closed?"), "Everything is closed.");
    says("door", json!({ "lock": null }));
    assert_eq!(asked("Is everything closed?"), "Входная дверь: not reachable.");
    assert_eq!(asked("Закрыта ли входная дверь?"), "Входная дверь: нет связи.");
    let by = Speaker {
        talk: "t",
        user: &crate::auth::User { id: "u".into(), name: "Anna".into(), admin: false, guard: false },
        ip: "",
        lang: "en",
        here: None,
    };
    let bye = Assistant::default().hear(&hub, &engine, by, "I am leaving").await.unwrap().text;
    assert!(bye.contains("Входная дверь: not reachable.") && !bye.contains("Everything is closed"), "{bye}");
    for text in ["I'm leaving, turn off everything except the TV", "Я ухожу, выключи всё, кроме телевизора"] {
        says("tv", json!({ "on": true }));
        says("light-l", json!({ "on": true }));
        let bye = asked(text);
        assert!(bye.contains("light-l.on=false") && !bye.contains("tv."), "{bye}");
    }
    // A gate that nothing can be asked about is not named every time.
    hub.edit("gate", |d| d.state.clear()).unwrap();
    says("door", json!({ "lock": true }));
    assert_eq!(asked("Is everything closed?"), "Everything is closed.");
}

#[tokio::test]
async fn a_washing_machine_is_no_car() {
    let (hub, engine) = home();
    hub.insert_for_test(device("wash", "Стиральная машина", "washer", vec![Capability::bool("on").writable()], json!({ "on": true })));
    hub.insert_for_test(device("car", "Зарядка", "ev_charger", vec![Capability::bool("on").writable()], json!({ "on": true })));
    assert_eq!(heard(&hub, &engine, "Выключи стиральную машину", &[]), ["wash.on=false"]);
    assert_eq!(heard(&hub, &engine, "Перестань заряжать машину", &[]), heard(&hub, &engine, "Перестань зарядку", &[]));
    assert_eq!(heard(&hub, &engine, "включи кондиционер на авто", &[]), ["ac.mode=auto"]);
}

#[tokio::test]
async fn what_was_used_and_what_is_felt() {
    let (hub, engine) = home();
    hub.insert_for_test(device("tap-b", "Счётчик, Ванная", "water_meter", vec![Capability::number("water", "m³")], json!({})));
    let day = |ago: u64| {
        let noon = (chrono::Local::now().date_naive() - chrono::Days::new(ago)).and_hms_opt(0, 0, 0).unwrap();
        noon.and_local_timezone(chrono::Local).unwrap().timestamp()
    };
    for (t, id, cap, n, cost) in [
        (day(0), "plug-k", "energy", 1.5, 0.45),
        (day(1), "plug-k", "energy", 3., 0.9),
        (day(0), "meter-w", "water", 0.24, 1.),
        (day(9), "meter-w", "water", 2., 8.),
        (day(0), "tap-b", "water", 0.03, 0.),
        (day(9), "robot", "energy", 2., 0.),
    ] {
        hub.db
            .lock()
            .execute("INSERT INTO energy(device_id, cap, t, kwh, cost) VALUES (?1,?2,?3,?4,?5)", rusqlite::params![id, cap, t, n, cost])
            .unwrap();
    }
    for (text, about, want) in [
        ("Сколько энергии сегодня?", "ac", "Сегодня: 1,5 кВт·ч, 0,5 EUR."),
        ("Сколько электричества потратили вчера?", "", "Вчера: 3 кВт·ч, 0,9 EUR."),
        ("Сколько энергии вчера потратила вытяжка?", "", "Вчера: Вытяжка 3 кВт·ч, 0,9 EUR."),
        ("How much electricity did the kitchen use yesterday?", "", "Yesterday: Вытяжка 3 kWh, 0.9 EUR."),
        ("How much electricity did the dishwasher use yesterday?", "", "There is no such device here."),
        // It is not known here, and what the house has used is not taken for its.
        ("How much electricity did the iron use yesterday?", "", "Yesterday: the whole home 3 kWh, 0.9 EUR."),
        ("How much electricity did the fan use yesterday?", "", "Yesterday: the whole home 3 kWh, 0.9 EUR."),
        // The bathroom has no price: what the rest has cost is not what all of it has.
        ("Сколько воды сегодня?", "", "Сегодня: 270 л."),
        ("Сколько воды ушло за месяц?", "", "За месяц: 2,3 м³."),
        ("How much water did the kitchen use today?", "", "Nothing at home measures this yet. Add a sensor."),
        ("Сколько воды сегодня потратила ванная?", "", "Сегодня: 30 л."),
        ("Сколько энергии за месяц на улице?", "", "За месяц: Пылесос 2 кВт·ч."),
        ("Сколько воды сегодня потратила кофемашина?", "", "Таких показаний дома нет. Добавьте датчик."),
        ("Сколько газа за месяц?", "", "Таких показаний дома нет. Добавьте датчик."),
        ("Вода открыта?", "", "Кран: открыто."),
    ] {
        assert_eq!(heard(&hub, &engine, text, &[about]), [want], "{text}");
    }
    hub.edit("tap-b", |d| d.price = Some(0.)).unwrap();
    assert_eq!(heard(&hub, &engine, "Сколько воды сегодня?", &[""]), ["Сегодня: 270 л."], "the price of the other one was taken back");
    hub.edit("meter-w", |d| d.price = Some(4.)).unwrap();
    for (text, want) in [("Сколько воды ушло за месяц?", "За месяц: 2,3 м³, 9 EUR."), ("How much water did we use today?", "Today: 270 L, 1 EUR.")]
    {
        assert_eq!(heard(&hub, &engine, text, &[""]), [want], "{text}");
    }
    for (text, want) in [
        ("How many litres did we use today?", "Today: 270 L, 1 EUR."),
        ("Сколько литров мы потратили сегодня?", "Сегодня: 270 л, 1 EUR."),
        ("How many litres of water are we using?", "Today: 270 L, 1 EUR."),
        ("How many litres are we using?", "Today: 270 L, 1 EUR."),
        ("How much water are we using?", "Today: 270 L, 1 EUR."),
        ("Сколько воды мы тратим?", "Сегодня: 270 л, 1 EUR."),
    ] {
        assert_eq!(heard(&hub, &engine, text, &[""]), [want], "{text}");
    }
    let caps = vec![Capability::number("power", "W")];
    hub.insert_for_test(device("idle", "Ariston", "boiler", caps, json!({})));
    hub.report("idle", json!({ "power": 0 }).as_object().unwrap().clone());
    for (text, want) in
        [("How much power is our water heater using?", "Ariston 0 W."), ("Сколько у нас сейчас потребляет водонагреватель?", "Ariston 0 Вт.")]
    {
        assert_eq!(heard(&hub, &engine, text, &[""]), [want], "{text}");
    }
    assert_eq!(heard(&hub, &engine, "How much did the water heater use today?", &[""]), ["Today: Ariston 0 kWh."]);
    assert_eq!(heard(&hub, &engine, "Сколько потратил водонагреватель сегодня?", &[""]), ["Сегодня: Ariston 0 кВт·ч."]);
    assert_eq!(heard(&hub, &engine, "How many litres did the water heater use today?", &[""]), ["Nothing at home measures this yet. Add a sensor."]);
    hub.remove_device("idle").await.unwrap();
    // Hot water is water, whatever its heater has used.
    hub.insert_for_test(device("tank", "Bosch", "boiler", vec![Capability::number("energy", "kWh")], json!({ "energy": 90 })));
    let sql = "INSERT INTO energy(device_id, cap, t, kwh, cost) VALUES (?1,?2,?3,?4,0)";
    hub.db.lock().execute(sql, rusqlite::params!["tank", "energy", day(0), 9.]).unwrap();
    let used = |text: &str| heard(&hub, &engine, text, &[""]).join(" ");
    assert_eq!(used("How much did the water heater use today?"), "Today: Bosch 9 kWh.");
    assert_eq!(used("How much hot water did we use today?"), "Nothing at home measures this yet. Add a sensor.");
    let meter = device("tap-h", "Hot water, bathroom", "water_meter", vec![Capability::number("water", "m³")], json!({}));
    hub.insert_for_test(meter);
    hub.db.lock().execute(sql, rusqlite::params!["tap-h", "water", day(0), 0.05]).unwrap();
    for (text, want) in [("How much hot water did we use today?", "Today: 50 L."), ("Сколько горячей воды сегодня потратили?", "Сегодня: 50 л.")]
    {
        assert_eq!(used(text), want, "{text}");
    }
    hub.edit("tank", |d| d.capabilities.push(Capability::number("power", "W"))).unwrap();
    hub.report("tank", json!({ "power": 1500 }).as_object().unwrap().clone());
    assert_eq!(used("How much hot water are we using?"), "Today: 50 L.", "not the watts of its heater");
    for text in ["How many litres of hot water did we use today?", "How many litres of hot water have we used?"] {
        assert_eq!(used(text), "Today: 50 L.", "{text}");
    }
    for text in ["Сколько мы потратили горячей воды за сегодня?", "Сколько сегодня потратили горячей воды?", "Сколько литров горячей воды ушло?"]
    {
        assert_eq!(used(text), "Сегодня: 50 л.", "{text}");
    }
    assert_eq!(used("How much did the hot water use today?"), "Today: Bosch 9 kWh.");
    assert_eq!(used("How much hot water did we use in the kitchen today?"), "Nothing at home measures this yet. Add a sensor.");
    hub.insert_for_test(device("tap-c", "Cold water", "water_meter", vec![Capability::number("water", "m³")], json!({})));
    hub.db.lock().execute(sql, rusqlite::params!["tap-c", "water", day(0), 0.12]).unwrap();
    assert_eq!(used("How much cold water did we use today?"), "Today: 120 L.");
    assert_eq!(used("How much cold water today?"), "Today: 120 L.", "this is no question about the weather");
    for id in ["tank", "tap-h", "tap-c"] {
        hub.remove_device(id).await.unwrap();
    }
    // One whose battery alone has spoken has measured nothing.
    let caps = vec![Capability::number("gas", "m³"), Capability::number("battery", "%")];
    hub.insert_for_test(device("mute", "Counter", "gas_meter", caps, json!({ "battery": 80 })));
    assert_eq!(used("How much gas did we use this month?"), "Nothing at home measures this yet. Add a sensor.");
    hub.remove_device("mute").await.unwrap();
    // A price may be below zero: the grid then pays for what is taken from it.
    hub.db.lock().execute("UPDATE energy SET cost=-1.5 WHERE device_id='plug-k'", []).unwrap();
    assert_eq!(heard(&hub, &engine, "How much electricity did we use today?", &[]), ["Today: 1.5 kWh, -1.5 EUR."]);

    // What can only cool does not warm anybody.
    let cooler = vec![Capability::list("mode", "enum", &["off", "cool"]).writable(), Capability::number("target_temperature", "°C").writable()];
    hub.insert_for_test(device("cooler", "Cooler", "thermostat", cooler, json!({ "mode": "off", "target_temperature": 20 })));
    for text in ["I am cold", "Turn on the heating"] {
        let said = heard(&hub, &engine, text, &[]).join(" ");
        assert!(!said.contains("cooler."), "{text}: {said}");
    }
    hub.remove_device("cooler").await.unwrap();
    // Nor does one that was left cooling, and has a switch of its own.
    let caps = vec![
        Capability::bool("on").writable(),
        Capability::list("mode", "enum", &["heat", "cool"]).writable(),
        Capability::number("target_temperature", "°C").writable(),
    ];
    let left = json!({ "on": false, "mode": "cool", "target_temperature": 19, "temperature": 23 });
    hub.insert_for_test(device("cooler", "Cooler", "thermostat", caps, left));
    let said = heard(&hub, &engine, "I am cold", &[]).join(" ");
    assert!(!said.contains("cooler."), "{said}");
    hub.remove_device("cooler").await.unwrap();
    // Left to itself it cools just now, and never said how warm it is to be.
    let caps = vec![
        Capability::list("mode", "enum", &["heat", "cool", "heat_cool", "off"]).writable(),
        Capability::list("status", "enum", &["idle", "heating", "cooling"]),
        Capability::number("target_temperature", "°C").writable(),
    ];
    for (status, order) in [("cooling", true), ("heating", false)] {
        hub.insert_for_test(device("hall", "Hallway", "thermostat", caps.clone(), json!({ "mode": "heat_cool", "status": status })));
        let said = heard(&hub, &engine, "Turn on the Hallway heating", &[]).join(" ");
        assert_eq!(said.contains("hall.mode=heat") && !said.contains("heat_cool"), order, "{status}: {said}");
        let said = heard(&hub, &engine, "Lower the Hallway thermostat by one degree", &[]).join(" ");
        assert!(!said.contains("target_temperature"), "{said}");
        let said = heard(&hub, &engine, "Turn off the cooling", &[]).join(" ");
        assert_eq!(said.contains("hall.mode=off"), status == "cooling", "{status}: {said}");
        hub.remove_device("hall").await.unwrap();
    }
    // "Auto" may cool where it can, and is the schedule of the heating where it cannot.
    for (modes, now, order) in [
        (["off", "heat", "cool", "auto"].as_slice(), "off", "hall.mode=heat"),
        (&["off", "heat", "cool", "auto"], "auto", "hall.mode=heat"),
        (&["off", "heat", "auto"], "off", "hall.mode=auto"),
    ] {
        let caps = vec![Capability::list("mode", "enum", modes).writable(), Capability::number("target_temperature", "°C").writable()];
        hub.insert_for_test(device("hall", "Hallway", "thermostat", caps, json!({ "mode": now, "target_temperature": 20 })));
        let said = heard(&hub, &engine, "Turn on the Hallway heating", &[]).join(" ");
        assert_eq!(said, order, "{now} of {modes:?}");
        let said = heard(&hub, &engine, "Set the Hallway heating to 22 degrees", &[]).join(" ");
        let (warm, may_cool) = (said.contains("hall.mode=heat"), now == "off" && modes.contains(&"cool"));
        assert!(said.contains("hall.target_temperature=22") && warm == may_cool, "{now} of {modes:?}: {said}");
        hub.remove_device("hall").await.unwrap();
    }
    // Between two limits the upper one is that of the cooling.
    let ends = ["target_temperature", "target_cool"].map(|id| Capability::number(id, "°C").writable());
    let caps = [vec![Capability::list("mode", "enum", &["off", "heat", "cool", "heat_cool"]).writable()], ends.to_vec()].concat();
    let now = json!({ "mode": "heat_cool", "target_temperature": 20, "target_cool": 24 });
    hub.insert_for_test(device("hall", "Hallway", "thermostat", caps, now));
    for (text, order) in [
        ("Lower the Hallway cooling temperature by one degree", "hall.target_cool=23"),
        ("Set the Hallway cooling to 25 degrees", "hall.target_cool=25"),
        ("Lower the Hallway heating by one degree", "hall.target_temperature=19"),
    ] {
        assert_eq!(heard(&hub, &engine, text, &[]).join(" "), order, "{text}");
    }
    // "One degree lower" goes on with the one that was set last.
    let lower = |cooled: &[&str]| {
        let said = split("One degree lower");
        let mut home = World::read(&hub, &engine, None).unwrap();
        home.cooled = cooled.iter().map(|s| s.to_string()).collect();
        match home.decide(language(&said, "en"), &said, &["hall".to_string()], &mut vec![]) {
            Outcome::Do(o, _) => o.into_iter().map(|o| format!("{}={}", o.cap, o.value)).collect(),
            _ => String::new(),
        }
    };
    assert_eq!((lower(&["hall"]), lower(&[])), ("target_cool=23".into(), "target_temperature=19".into()));
    // What it answers to an order is known to the rest of the sentence.
    let mut home = World::read(&hub, &engine, None).unwrap();
    hub.report("hall", json!({ "mode": "cool" }).as_object().unwrap().clone());
    home.expect(&hub, &[Order { id: "hall".into(), cap: "target_cool".into(), value: json!(22) }], &[]);
    let state = &home.devices.iter().find(|d| d.id == "hall").unwrap().state;
    assert_eq!((&state["mode"], &state["target_cool"], home.cooled), (&json!("cool"), &json!(22), vec!["hall".to_string()]));
    hub.remove_device("hall").await.unwrap();
    // A colour in a name is no order.
    for (id, name) in [("desk", "Desk lamp"), ("white", "White lamp")] {
        hub.insert_for_test(device(id, name, "light", vec![Capability::bool("on").writable()], json!({ "on": true })));
    }
    let said = heard(&hub, &engine, "Turn off all lights except the desk lamp and the white lamp", &[]).join(" ");
    assert!(said.contains(".on=false") && !said.contains("white") && !said.contains("desk"), "{said}");
    for id in ["desk", "white"] {
        hub.remove_device(id).await.unwrap();
    }
    let cold = heard(&hub, &engine, "Мне холодно", &["light-k"]).join(" ");
    assert!(!cold.contains("light-k") && !cold.contains("lost"), "being cold is not about the lamp that was talked about: {cold}");
}

/// Words that mean one thing as an order and another as a name, a number or a time.
#[tokio::test]
async fn words_with_two_meanings() {
    let (hub, engine) = home();
    let on = || Capability::bool("on").writable();
    let watts = || Capability::number("power", "W");
    hub.insert_for_test(device("white", "White lamp", "light", vec![on(), Capability::number("brightness", "%").writable()], json!({ "on": true })));
    let modes = Capability::list("mode", "enum", &["auto", "cool", "heat"]).writable();
    hub.insert_for_test(device("split", "Сплит", "ac", vec![on(), modes, watts()], json!({ "on": false, "mode": "cool", "power": 900 })));
    let nuki = vec![Capability::bool("lock").writable(), Capability::list("action", "action", &["open"]).writable()];
    hub.insert_for_test(device("nuki", "Nuki", "lock", nuki, json!({ "lock": true })));
    let mut wrong = vec![];
    for (text, answer) in [
        ("Сделай свет на кухне синим на 40 процентов", "light-k.on=true light-k.color=#0000ff light-k.brightness=40"),
        ("Switch off the white lamp", "white.on=false"),
        ("Включи Сплит на обогрев", "split.on=true split.mode=heat"),
        ("Открой Nuki", "nuki.action=open?"),
        ("Поставь термостат на 22 с половиной", "heat-l.target_temperature=22.5"),
        ("Set the thermostat to 22 and a half", "heat-l.target_temperature=22.5"),
        ("Включи сценарий Кино", "run Кино"),
        ("Turn on the scene Кино", "run Кино"),
        ("Убавь свет в гостиной до 7", "light-l.brightness=7"),
        ("Dim the light in the living room at 7", "I carry out orders at once"),
        ("Set the thermostat heating to 21 degrees at 18 today", "I carry out orders at once"),
        ("Can you turn on the TV?", "tv.on=true"),
        ("Can you turn on the kitchen light?", "light-k.on=true"),
        ("Could you switch off the white lamp?", "white.on=false"),
        ("Turn off the light in the kitchen in a second", "I carry out orders at once"),
        ("Leave the light in the kitchen on till 9", "I carry out orders at once"),
        ("Где выключен свет?", "Свет: Ванная, Кухня, Гостиная."),
        ("Ярче в гостиной?", "light-l.brightness=70"),
        ("Какая температура кондиционера?", "Таких показаний"),
        ("What is the temperature of the air conditioner?", "Nothing at home"),
    ] {
        let got = heard(&hub, &engine, text, &[]).join(" ");
        if !got.starts_with(answer) {
            wrong.push(format!("{text}: {got}, not {answer}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    hub.insert_for_test(device("lantern", "Фонарь во дворе", "light", vec![on()], json!({ "on": true })));
    let mut spared = heard(&hub, &engine, "Выключи весь свет кроме кухни и улицы", &[]);
    spared.retain(|o| o.starts_with("lantern") || o.starts_with("light-k") || o.starts_with("light-s"));
    assert_eq!(spared, ["light-s.on=false"]);
    let bot = Assistant::default();
    let user = crate::auth::User { id: "u".into(), name: "Anna".into(), admin: false, guard: false };
    let left = bot.hear(&hub, &engine, Speaker { talk: "t", user: &user, ip: "", lang: "ru", here: None }, "Анна ушла?").await.unwrap();
    assert!(left.devices.is_empty() && hub.device("light-l").unwrap().state["on"] == true, "a question switches nothing off: {}", left.text);

    assert_eq!(split("Minus eighteen, −18 or -18, but 1-2"), ["-18", ",", "-18", "or", "-18", ",", "but", "1", "2"]);
    assert_eq!(split("in a second on the second floor"), ["in", "a", "second", "on", "the", "2", "floor"]);
}

/// What is said of the devices that are there, and what of those that are not meant.
#[tokio::test]
async fn which_one_is_meant_and_what_is_left_as_it_is() {
    let (hub, engine) = home();
    let asked = |text: &str| heard(&hub, &engine, text, &[]).join(" ");
    let on = || Capability::bool("on").writable();
    let n = |id: &str, unit: &str, a: f64, b: f64| Capability::number(id, unit).writable().range(a, b);
    hub.insert_for_test(device("desk-lamp", "Desk Reading Lamp", "light", vec![on()], json!({ "on": true })));
    hub.insert_for_test(device("desk-plug", "Desk", "plug", vec![on()], json!({ "on": true })));
    assert_eq!(asked("Turn off the desk lamp"), "desk-lamp.on=false");
    assert_eq!(asked("Turn off the desk plug"), "desk-plug.on=false");
    assert!(
        asked("Which lights are off?").starts_with("Off: ") && asked("Which lights are off?").contains("Свет (Кухня)"),
        "{}",
        asked("Which lights are off?")
    );
    assert!(asked("Are all lights off?").starts_with("On: "));
    // Not where the owner is.
    let user = crate::auth::add_user(&hub.db, "Anna", "correct horse battery", true, true).unwrap();
    let by = Speaker { talk: "t", user: &user, ip: "", lang: "en", here: Some("liv") };
    let left = Assistant::default().hear(&hub, &engine, by, "Turn off all lights except here").await.unwrap();
    assert!(left.devices.contains(&"desk-lamp".to_string()) && !left.devices.contains(&"light-l".to_string()), "{:?}", left.devices);
    // "This room" is the open one, "this floor" the one it is on; if none is open, that is asked and not taken for the whole home.
    let hear = async |here: Option<&str>, text: &str| {
        let by = Speaker { talk: "t", user: &user, ip: "", lang: "en", here };
        Assistant::default().hear(&hub, &engine, by, text).await.unwrap()
    };
    let liv = ["lamp-l", "light-l"];
    for text in
        ["Turn on all the lights in this room", "Включи весь свет в этой комнате", "Включи весь свет в комнате", "Turn on all the lights here"]
    {
        let mut done = hear(Some("liv"), text).await.devices;
        done.sort();
        assert_eq!(done, liv, "{text}");
        assert!(hear(Some("nameless"), text).await.devices.is_empty(), "{text}");
    }
    assert!(!hear(None, "Turn on all the lights in this room").await.choices.is_empty());
    hub.report("light-s", json!({ "on": true }).as_object().unwrap().clone());
    let off = hear(None, "Выключи всё в этой комнате").await;
    assert!(!off.choices.is_empty(), "{} {:?}", off.text, off.devices);
    let bot = Assistant::default();
    for text in ["Turn on all the lights in this room", "Turn on the light in the pantry room"] {
        let say = async |text: &str| {
            let by = Speaker { talk: "t", user: &user, ip: "", lang: "en", here: Some("nameless") };
            bot.hear(&hub, &engine, by, text).await.unwrap()
        };
        assert!(say(text).await.choices.contains(&"everywhere".to_string()), "{text}");
        assert!(say("everywhere").await.devices.len() > 3, "{text}: answered once, not asked again");
    }
    let floor = hear(Some("liv"), "Turn off all the lights on this floor").await.devices;
    assert!(floor.contains(&"light-k".to_string()) && !floor.contains(&"light-s".to_string()), "{floor:?}");
    let off = hear(Some("liv"), "Turn off everything in this room").await.devices;
    assert!(off.contains(&"light-l".to_string()) && !off.contains(&"light-k".to_string()), "{off:?}");
    // What cools already goes on cooling.
    let mode = |now: &str| {
        device("cooler", "Snowman", "ac", vec![Capability::list("mode", "enum", &["off", "auto", "cool"]).writable()], json!({ "mode": now }))
    };
    hub.insert_for_test(mode("cool"));
    assert_eq!(asked("Turn on the Snowman"), "cooler.mode=cool");
    hub.edit("cooler", |d| drop(d.state.insert("mode".into(), json!("off")))).unwrap();
    assert_eq!(asked("Turn on the Snowman"), "cooler.mode=auto");
    let water = vec![n("target_temperature", "°C", 30., 70.)];
    hub.insert_for_test(device("tank", "Tank", "boiler", water, json!({ "target_temperature": 50 })));
    for text in ["Make the water warmer", "Сделай воду теплее"] {
        assert_eq!(asked(text), "tank.target_temperature=51", "{text}");
    }
    assert_eq!(asked("Нагрей воду до 55"), "tank.target_temperature=55");
    // The tank of a heat pump is no room.
    let hot = vec![Capability { name: Some("Hot water target".into()), ..n("target_temperature", "°C", 10., 60.) }];
    hub.insert_for_test(device("geo", "Heat pump", "heat_pump", hot, json!({ "target_temperature": 50 })));
    assert!(!asked("Set all heating to 22 degrees").contains("geo"), "{}", asked("Set all heating to 22 degrees"));
    assert_eq!(asked("Set the heat pump to 52 degrees"), "geo.target_temperature=52");
    assert_eq!(asked("Охлади гостиную"), asked("Включи охлаждение в гостиной"));
    assert!(asked("Выключи свет на кухне в среду").contains("автоматизации"));
    let noon = chrono::Local::now().date_naive() - chrono::Days::new(1);
    let t = noon.and_hms_opt(12, 0, 0).unwrap().and_local_timezone(chrono::Local).unwrap().timestamp();
    hub.db.lock().execute("INSERT INTO energy(device_id, cap, t, kwh, cost) VALUES ('tank', 'energy', ?1, 3, 0)", [t]).unwrap();
    assert_eq!(asked("How much electricity did the water heater use yesterday?"), "Yesterday: Tank 3 kWh.");
}

#[tokio::test]
async fn a_door_with_only_a_sensor_and_a_player_that_cannot_be_switched_off() {
    let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
    hub.add_adapter(Arc::new(Demo::default()));
    let engine = Engine::new(hub.clone());
    let asked = |text: &str| heard(&hub, &engine, text, &[]).join(" ");
    for (id, name) in [("front", "Front Door"), ("side", "Side Door")] {
        hub.insert_for_test(device(id, name, "lock", vec![Capability::bool("lock").writable()], json!({ "lock": true })));
    }
    for (id, name) in [("patio", "Patio Door"), ("window", "Bedroom window")] {
        hub.insert_for_test(device(id, name, "contact", vec![Capability::bool("contact")], json!({ "contact": true })));
    }
    assert_eq!(asked("Are all doors closed?"), "Open: Patio Door.");
    ["patio", "window"].iter().for_each(|id| drop(hub.edit(id, |d| drop(d.state.insert("contact".into(), json!(false))))));
    assert_eq!(asked("Are all doors closed?"), "Everything is closed.");
    let volume = vec![Capability::number("volume", "%").writable().range(0., 100.), Capability::list("status", "enum", &["playing", "idle"])];
    hub.insert_for_test(device("player", "Player", "media", volume, json!({ "status": "playing", "volume": 20 })));
    assert_eq!(asked("I am leaving"), "On: Player. Everything is closed.");
    // Without a lock an open window is no open door either.
    for id in ["front", "side"] {
        hub.remove_device(id).await.unwrap();
    }
    hub.edit("window", |d| drop(d.state.insert("contact".into(), json!(true)))).unwrap();
    assert_eq!(asked("Are all the doors closed?"), "Patio Door: closed.");
}

#[tokio::test]
async fn heat_sun_leaks_and_names_that_exist_twice() {
    let (hub, engine) = home();
    let asked = |text: &str| heard(&hub, &engine, text, &[]).join(" ");
    let on = || Capability::bool("on").writable();
    let read = |id: &str, unit: &str| Capability::number(id, unit);
    let wish = || read("target_temperature", "°C").writable().range(5., 70.);
    // What only heats is switched on when nobody says how warm.
    hub.edit("heat-b", |d| drop(d.state.insert("on".into(), json!(false)))).unwrap();
    assert_eq!(asked("Нагрей ванную 2"), "heat-b.on=true");
    hub.insert_for_test(device("tank", "Бойлер", "boiler", vec![on(), wish()], json!({ "on": false, "target_temperature": 50 })));
    assert_eq!((asked("Нагрей воду").as_str(), asked("Heat the water").as_str()), ("tank.on=true", "tank.on=true"));
    assert_eq!(asked("Перекрой воду"), "water.on=false");
    assert!(asked("Выключи отопление в 18").contains("автоматизации"), "{}", asked("Выключи отопление в 18"));
    // The whole house knows this name, but only one of them hangs there.
    hub.insert_for_test(device("desk-b", "Desk reading lamp", "light", vec![on()], json!({ "on": true })));
    hub.insert_for_test(device("desk-o", "Desk lamp", "light", vec![on()], json!({ "on": true })));
    let crate::hub::StoredHome { rev, home: mut plan } = hub.home().unwrap();
    for (id, room) in [("desk-b", "k"), ("desk-o", "liv")] {
        let spot = json!({ "id": id, "deviceId": id, "kind": "light", "roomId": room, "rot": 0, "anchor": { "type": "point", "x": 1, "y": 1, "height": 0 } });
        plan["levels"][0]["placements"].as_array_mut().unwrap().push(spot);
    }
    hub.save_home(rev, plan).unwrap();
    let left = asked("Turn off all lights except the desk lamp in the kitchen");
    assert!(!left.contains("desk-b") && left.contains("desk-o.on=false"), "{left}");
    // A tap that feels a leak, beside a detector that is dry.
    hub.insert_for_test(device("dry", "Датчик", "leak", vec![Capability::bool("leak")], json!({ "leak": false })));
    hub.insert_for_test(device("smart", "Main tap", "valve", vec![on(), Capability::bool("leak")], json!({ "on": true, "leak": true })));
    assert_eq!(asked("Is there a water leak?"), "Alarm: Main tap.");
    // What charges is at work, and of two locks both count.
    let caps = vec![Capability::list("status", "enum", &["charging", "ready"]), on()];
    hub.insert_for_test(device("car", "Charger", "ev_charger", caps, json!({ "status": "charging", "on": true })));
    assert!(asked("How long is left on the charger?").starts_with("Charger: running"), "{}", asked("How long is left on the charger?"));
    hub.edit("door", |d| drop(d.state.insert("lock_2".into(), json!(false)))).unwrap();
    assert!(asked("Is the front door locked?").contains("not locked") || asked("Входная дверь заперта?").contains("не заперт"));
    // The first of two switches is gone.
    hub.insert_for_test(device("pair", "Hallway sconce", "light", vec![Capability::bool("on_2").writable()], json!({ "on_2": true })));
    assert_eq!(asked("Turn off the hallway sconce"), "pair.on_2=false");
    assert!(asked("What is off?").contains("Кондиционер"), "{}", asked("What is off?"));
    let now = chrono::Local::now().date_naive().and_hms_opt(0, 0, 0).unwrap().and_local_timezone(chrono::Local).unwrap().timestamp();
    hub.insert_for_test(device("roof", "Панели", "solar", vec![read("energy", "kWh")], json!({})));
    hub.insert_for_test(device("gas-b", "Gas boiler", "boiler", vec![read("energy", "kWh"), read("gas", "m³")], json!({})));
    for (id, cap, n) in [("roof", "energy", 12.), ("gas-b", "energy", 3.), ("gas-b", "gas", 2.)] {
        let sql = "INSERT INTO energy(device_id, cap, t, kwh, cost) VALUES (?1,?2,?3,?4,0)";
        hub.db.lock().execute(sql, rusqlite::params![id, cap, now, n]).unwrap();
    }
    assert_eq!(asked("How much energy did the solar panels produce today?"), "Today: 12 kWh.");
    hub.insert_for_test(device("shed", "Сарай", "solar", vec![read("energy", "kWh")], json!({})));
    hub.db.lock().execute("INSERT INTO energy(device_id, cap, t, kwh, cost) VALUES ('shed','energy',?1,5,0)", [now]).unwrap();
    assert_eq!(asked("Сколько энергии сегодня дали солнечные панели сарай?"), "Сегодня: 5 кВт·ч.");
    assert_eq!(asked("How much energy did the solar panels produce today?"), "Today: 17 kWh.");
    assert_eq!(asked("How much electricity did the gas boiler use today?"), "Today: Gas boiler 3 kWh.");
    assert_eq!(asked("How much gas did the gas boiler use today?"), "Today: 2 m³.");
}

/// "By two" is how much, not which.
#[tokio::test]
async fn the_number_of_a_room_stands_beside_its_name() {
    let (hub, engine) = home();
    let caps = vec![Capability::number("target_temperature", "°C").writable().range(5., 35.)];
    hub.insert_for_test(device("heat-1", "Радиатор", "thermostat", caps, json!({ "target_temperature": 20 })));
    let mut plan = hub.home().unwrap().home;
    let mut spot = plan["levels"][0]["placements"][0].clone();
    (spot["id"], spot["deviceId"], spot["kind"], spot["roomId"]) = (json!("h1"), json!("heat-1"), json!("thermostat"), json!("b1"));
    plan["levels"][0]["placements"].as_array_mut().unwrap().push(spot);
    hub.save_home(1, plan).unwrap();
    assert_eq!(heard(&hub, &engine, "Сделай в ванной теплее на 2 градуса", &[]), ["heat-1.target_temperature=22"]);
    assert_eq!(heard(&hub, &engine, "Сделай в ванной 2 теплее на 3 градуса", &[]), ["heat-b.target_temperature=28"]);
}

#[test]
fn the_second_bedroom_is_the_second_in_every_case() {
    for (name, said) in [("Первая спальня", "первой"), ("Вторая спальня", "второй"), ("Третья спальня", "третью"), ("Спальня 3", "третьей")]
    {
        assert!(name_words(name).contains(&split(said)[0]), "{name}: {:?}", split(said));
    }
}

#[test]
fn after_midnight_it_is_the_next_day_of_the_forecast() {
    let days = json!([0, 86_400, 172_800]);
    assert_eq!([86_399, 86_400, 172_801, 400_000].map(|now| day_of(&days, now)), [Some(0), Some(1), Some(2), None]);
}

#[tokio::test]
async fn the_weather_of_tomorrow_is_not_that_of_today() {
    let (hub, engine) = home();
    for (text, day) in [
        ("What is the weather like?", "weather"),
        ("What is the weather tomorrow?", "weather+"),
        ("Погода на завтра", "weather+"),
        ("What's tomorrow's weather?", "weather+"),
        ("Какой завтрашний прогноз погоды?", "weather+"),
        ("What's the weather in two days?", "weather?"),
        ("Какая погода будет через два дня?", "weather?"),
        ("Какая погода завтра?", "weather+"),
        ("What is the temperature tomorrow?", "weather+"),
        ("How hot will it be tomorrow?", "weather+"),
        ("Какая температура будет завтра?", "weather+"),
        ("What will the temperature be on Saturday?", "weather?"),
        ("Какая погода будет в субботу?", "weather?"),
        ("What will the weather be like the day after tomorrow?", "weather?"),
    ] {
        assert_eq!(heard(&hub, &engine, text, &[]), [day], "{text}");
    }
}

#[tokio::test]
async fn a_thermometer_outside_and_an_order_that_is_on_its_way() {
    let (hub, engine) = home();
    let read = || World::read(&hub, &engine, None).unwrap();
    let en = language(&split("weather"), "en");
    assert_eq!(read().weather(en, &hub, Some(0)).await, en.say.no_reading);
    let caps = vec![Capability::number("temperature", "°C")];
    hub.insert_for_test(device("yard", "Датчик на улице", "climate_sensor", caps, json!({ "temperature": 3.5 })));
    assert_eq!(read().weather(en, &hub, Some(0)).await, "3.5°.");

    // The cloud still tells 21 when the next sentence comes.
    let mut home = read();
    home.expect(&hub, &[Order { id: "heat-l".into(), cap: "target_temperature".into(), value: json!(24) }], &[]);
    let meant = home.meant;
    let ask = |text: &str| {
        let (mut home, said) = (read(), split(text));
        home.meant = meant.clone();
        match home.decide(en, &said, &["heat-l".to_string()], &mut vec![]) {
            Outcome::Do(o, _) => o[0].value.clone(),
            _ => Value::Null,
        }
    };
    assert_eq!(ask("One degree lower"), 23);
    // It may never have heard of it: said again, it is sent again. And back to what it still tells is an order as well.
    assert_eq!((ask("Set it to 24 degrees"), ask("Set it to 21 degrees")), (json!(24), json!(21)));
    // Somebody has turned the knob since.
    hub.report("heat-l", Map::from_iter([("target_temperature".into(), json!(19))]));
    assert_eq!((ask("One degree lower"), ask("Set it to 19 degrees")), (json!(18), Value::Null));
}

/// It has no switch, and what it does is no work.
#[tokio::test]
async fn a_battery_says_which_way_it_goes() {
    let (hub, engine) = home();
    let caps = vec![
        Capability::list("status", "enum", &["idle", "charging", "discharging"]),
        Capability::number("soc", "%"),
        Capability::number("power", "W"),
    ];
    let ask = |text: &str| heard(&hub, &engine, text, &[]).join(" ");
    for (status, said) in
        [("charging", "Store: charging, 55 %, 1500 W."), ("discharging", "Store: discharging, 55 %, 1500 W."), ("idle", "Store: 55 %, 1500 W.")]
    {
        hub.insert_for_test(device("store", "Store", "battery", caps.clone(), json!({ "status": status, "soc": 55, "power": 1500 })));
        assert_eq!(ask("Is the battery charging?"), said);
        hub.remove_device("store").await.unwrap();
    }
}

/// After a word about a lamp the next sentence may be about something else, and the sound of a television is not the television.
#[tokio::test]
async fn the_next_sentence_is_about_what_it_says() {
    let (hub, engine) = home();
    hub.insert_for_test(device("wash", "Bosch", "washer", vec![Capability::list("action", "action", &["start", "pause"]).writable()], json!({})));
    let n = |id: &str, unit: &str, a: f64, b: f64| Capability::number(id, unit).writable().range(a, b);
    hub.insert_for_test(device("ice", "Морозилка", "appliance", vec![n("target_temperature", "°C", -30., 0.)], json!({ "target_temperature": -20 })));
    hub.insert_for_test(device(
        "ten",
        "Lamp 10",
        "light",
        vec![Capability::bool("on").writable(), n("brightness", "%", 0., 100.)],
        json!({ "on": true, "brightness": 60 }),
    ));
    let caps = [hub.device("ac").unwrap().capabilities, vec![Capability::number("temperature", "°C")]].concat();
    hub.redefine("ac", Some(caps), None).unwrap();
    hub.report("ac", Map::from_iter([("temperature".into(), json!(23))]));
    let lamp = |text: &str| heard(&hub, &engine, text, &["light-l"]).join(" ");
    for (text, orders) in [
        ("turn the volume down", "tv.volume=20"),
        ("выключи обогрев", "heat-b.on=false"),
        ("выключи вентиляцию", "Такого устройства там нет."),
        ("включи вентиляцию", "Кондиционер этого не умеет."),
        ("выключи звук", "tv.volume=0"),
        ("mute the tv", "tv.volume=0"),
        ("открой гараж", "gate.action=open?"),
        ("pause the washing machine", "wash.action=pause"),
        ("Запусти робот-пылесос", "robot.action=start"),
        ("выключи", "light-l.on=false"),
        ("Stop the Кино scene", "lost"),
        ("Выключи сценарий Кино", "lost"),
        ("delete the Кино scene", "lost"),
        ("Включи сценарий Кино", "run Кино"),
        ("Выключи ночной режим", "lost"),
        ("поставь морозилку на минус 18,5", "ice.target_temperature=-18.5"),
        ("Set lamp 10 to 10%", "ten.brightness=10"),
        ("Is it cold in the kitchen?", "Кухня 21.5°."),
        ("What is the temperature of the air conditioner?", "Кондиционер 23°."),
    ] {
        assert_eq!(lamp(text), orders, "{text}");
    }
    assert!(lamp("поставь 22 градуса").starts_with("Где? "));
    let mute = vec![Capability::bool("on").writable(), Capability::bool("mute").writable()];
    hub.insert_for_test(device("box", "Проектор", "tv", mute, json!({ "on": true, "mute": false })));
    assert_eq!(lamp("выключи звук проектора"), "box.mute=true");
}

#[tokio::test]
async fn air_water_and_things_of_one_name() {
    let (hub, engine) = home();
    let asked = |text: &str| heard(&hub, &engine, text, &[]).join(" ");
    let n = |id: &str, unit: &str| Capability::number(id, unit);
    let on = || Capability::bool("on").writable();
    let air = json!({ "temperature": 22, "humidity": 45, "co2": 650 });
    hub.insert_for_test(device("air", "Гостиная климат", "climate_sensor", vec![n("temperature", "°C"), n("humidity", "%"), n("co2", "ppm")], air));
    hub.insert_for_test(device("mist", "Мойка", "freshener", vec![on()], json!({ "on": true })));
    assert_eq!(asked("Какая температура воздуха в гостиной?"), "Гостиная 22°.");
    assert_eq!(asked("What is the air humidity?"), "Гостиная 45 %.");
    let gas = json!({ "co2": 700, "co2_2": 1300 });
    hub.insert_for_test(device("atlas", "Atlas", "climate_sensor", vec![n("co2", "ppm"), n("co2_2", "mg/m³")], gas));
    assert_eq!(asked("What is the CO2 on Atlas?"), "Atlas 700 ppm / 1300 mg/m³.");
    // One lamp has refused, which says nothing about the other.
    let mut at_home = World::read(&hub, &engine, None).unwrap();
    let turn = |id: &str| Order { id: id.into(), cap: "on".into(), value: json!(true) };
    at_home.expect(&hub, &[turn("light-k"), turn("light-b")], &["light-b".into()]);
    let on_now = |id: &str| at_home.devices.iter().any(|d| d.id == id && d.has("on", true));
    assert!(on_now("light-k") && !on_now("light-b"));
    assert!(asked("Как там воздух в гостиной?").contains("650"));
    assert_eq!(asked("Включён ли увлажнитель воздуха?"), "Мойка: включено.");
    let tank = vec![n("water_temperature", "°C"), n("target_temperature", "°C").writable().range(30., 70.)];
    hub.insert_for_test(device("tank", "Накопитель", "boiler", tank, json!({ "water_temperature": 52, "target_temperature": 50 })));
    assert_eq!(asked("Какая температура воды?"), "Накопитель 52°.");
    assert_eq!(asked("Set the water temperature to 55"), "tank.target_temperature=55");
    assert_eq!(asked("Перекрой воду"), "water.on=false");

    // Two of one name: the answer to "where?" is still about them.
    for (id, room) in [("sonos-k", "Кухня"), ("sonos-l", "Гостиная")] {
        hub.insert_for_test(device(id, &format!("Sonos {room}"), "media", vec![on()], json!({ "on": true })));
    }
    let by = |hub: &Hub| crate::auth::add_user(&hub.db, "Anna", "correct horse battery", true, true).unwrap();
    let user = by(&hub);
    let who = || Speaker { talk: "t", user: &user, ip: "", lang: "ru", here: None };
    let assistant = Assistant::default();
    let reply = assistant.hear(&hub, &engine, who(), "Выключи Sonos").await.unwrap();
    assert!(reply.choices.contains(&"Кухня".to_string()), "{:?}", reply.choices);
    let reply = assistant.hear(&hub, &engine, who(), "Кухня").await.unwrap();
    assert_eq!(reply.devices, ["sonos-k"], "{}", reply.text);
}

#[tokio::test]
async fn numbers_times_and_questions_are_told_apart() {
    let (hub, engine) = home();
    let asked = |text: &str| heard(&hub, &engine, text, &[]).join(" ");
    let later = words::ALL.iter().map(|w| w.say.later).collect::<Vec<_>>();
    for text in [
        "Turn off the kitchen light at 7pm",
        "Turn off the kitchen light at 7 p.m.",
        "Turn off the kitchen light at 7:30pm",
        "When it gets dark, close the blinds",
        "When I get home turn on the light",
        "Когда стемнеет, включи свет на кухне",
        "Как только стемнеет, включи свет на кухне",
        "Когда откроется дверь, включи свет на кухне",
        "Когда закончится стирка, включи свет на кухне",
        "Когда откроется дверь включи свет на кухне",
        "Включи свет на кухне, когда откроется дверь",
        "When the vacuum is done, turn on the light in the kitchen",
        "Turn off all lights in 10 min",
        "Turn off the kitchen light in 10min",
        "Turn off the kitchen light in 1h",
        "Turn off the kitchen light in 5m",
        "Turn off the kitchen light in 30s",
        "Turn off the kitchen light in 30 s",
        "Turn off the kitchen light at 22.30",
        "Turn off the kitchen light at seven today",
        "Выключи свет на кухне в 7 сегодня",
        "Turn off the kitchen light at 7.05",
        "Выключи свет на кухне в 22.30",
        "Turn off the kitchen light in 1.5h",
        "выключи свет на кухне через 10мин",
        "Завтра закрой шторы, если будет дождь",
        "Turn off the lights in 1 hr",
        "выключи свет через 10 мин",
        "Поставь отопление на 21 в 8",
        "Set the heating to 21 at 18",
    ] {
        assert!(later.contains(&asked(text).as_str()), "{text}: {}", asked(text));
    }
    for text in ["When does the oven stop?", "When will the oven stop", "Когда закончит пылесос?", "Когда включили свет?"]
    {
        assert!(!later.contains(&asked(text).as_str()), "{text}: {}", asked(text));
    }
    for text in ["Поставь отопление в гостиной на 21", "Set the heating at 22 degrees in the kitchen and at 20 in the living room"]
    {
        assert!(!later.contains(&asked(text).as_str()), "{text}: {}", asked(text));
    }
    // 21.0 is 21.
    hub.report("heat-l", Map::from_iter([("target_temperature".into(), json!(21.0))]));
    assert_eq!(asked("Поставь термостат в гостиной на 21 градус"), "Уже сделано.");
    // Neither the second half of a question nor its words are orders.
    for (text, want) in [
        ("Are the kitchen lights on and the living room lights off", "Свет (Кухня): off. On: Люстра (Гостиная)."),
        ("Is the light on in the kitchen and the TV off", "Свет (Кухня): off. Телевизор (Гостиная): on."),
        ("Are the lights off in the kitchen and the blinds open", "Свет (Кухня): off. Шторы (Гостиная): open."),
        (
            "Turn off all lights and the TV in the living room",
            "light-l.on=false light-s.on=false light-b.on=false light-k.on=false lamp-l.on=false tv.on=false",
        ),
        ("Set the light in the living room to maximum and in the kitchen to 20", "light-l.brightness=100 light-k.on=true light-k.brightness=20"),
        ("Is the window open and turn off the light in the living room", "Окно (Кухня): open. light-l.on=false lamp-l.on=false"),
        ("Включён ли свет на кухне и выключен ли свет в гостиной", "Свет (Кухня): выключено. Включено: Люстра (Гостиная)."),
        ("Set the light in the living room to 50% and in the kitchen to 20%", "light-l.brightness=50 light-k.on=true light-k.brightness=20"),
        ("Поставь свет в гостиной на 50% и на кухне на 20%", "light-l.brightness=50 light-k.on=true light-k.brightness=20"),
    ] {
        assert_eq!(asked(text), want, "{text}");
    }
    let dim = || vec![Capability::bool("on").writable(), Capability::number("brightness", "%").writable().range(0., 100.)];
    let lamp = |id: &str| hub.insert_for_test(device(id, &format!("Lamp {}", &id[4..]), "light", dim(), json!({ "on": true, "brightness": 60 })));
    ["lamp1", "lamp2"].iter().for_each(|id| lamp(id));
    let all = asked("Dim all lights by 2 percent");
    assert!(["light-l.brightness=48", "lamp1.brightness=58", "lamp2.brightness=58"].iter().all(|o| all.contains(o)), "{all}");
    assert_eq!(asked("Dim all lights by 2"), all);
    assert_eq!(asked("I want to dim lamp 2 by 20 percent"), "lamp2.brightness=40");
    assert_eq!(asked("I want to dim lamp 2 to about 20 percent"), "lamp2.brightness=20");
    assert_eq!(asked("Set lamp 2 to 2 %"), "lamp2.brightness=2");
    assert_eq!(asked("Turn off lamp 2"), "lamp2.on=false");
}

#[tokio::test]
async fn water_is_no_air_and_a_lamp_no_thermometer() {
    let (hub, engine) = home();
    let asked = |text: &str| heard(&hub, &engine, text, &[]).join(" ");
    let n = |id: &str, unit: &str| Capability::number(id, unit);
    let room = n("target_temperature", "°C").writable().range(5., 30.);
    let state = json!({ "target_temperature": 21.5, "target_temperature_2": 50, "water_temperature": 48 });
    hub.insert_for_test(device("pump", "Тепловой насос", "heat_pump", vec![room, n("water_temperature", "°C")], state));
    assert_eq!(asked("Raise the water temperature"), "Тепловой насос cannot do that.");
    let water = Capability { name: Some("Hot water".into()), ..n("target_temperature_2", "°C").writable().range(30., 60.) };
    hub.edit("pump", |d| d.capabilities.push(water)).unwrap();
    assert_eq!(asked("Raise the water temperature"), "pump.target_temperature_2=51");
    assert_eq!(asked("Set the water temperature to 55 degrees"), "pump.target_temperature_2=55");

    // The house is heated in another way than the water, whatever modes there are.
    let mode = Capability::list("mode", "enum", &["off", "heat", "cool"]).writable();
    hub.edit("pump", |d| d.capabilities.push(mode)).unwrap();
    assert_eq!(asked("Heat the water to 55 degrees"), "pump.target_temperature_2=55");
    let modes = Capability::list("mode", "enum", &["off", "eco", "performance"]).writable();
    let tank = vec![modes, n("target_temperature", "°C").writable().range(30., 75.), n("water_temperature", "°C")];
    let state = json!({ "mode": "eco", "target_temperature": 50, "water_temperature": 52 });
    hub.insert_for_test(device("tank", "Бойлер", "boiler", tank, state));
    assert_eq!(asked("Heat the water to 60 degrees"), "tank.target_temperature=60");
    hub.insert_for_test(device("baker", "Духовка", "stove", vec![n("oven_temperature", "°C")], json!({ "oven_temperature": 180 })));
    assert!(asked("How hot is the oven?").contains("180"), "{}", asked("How hot is the oven?"));
    assert!(asked("How hot is the water?").contains("52"), "{}", asked("How hot is the water?"));
    // Not the water of the boiler, which stands first.
    let air = asked("What is the temperature at home?");
    assert!(air.contains("Кухня 21.5°") && !air.contains("52") && !air.contains("180"), "{air}");

    let recalled = heard(&hub, &engine, "What is the temperature at home?", &["light-k"]).join(" ");
    assert!(recalled.contains("Кухня 21.5°"), "{recalled}");
    // One that cannot be reached is named, whatever the others are already.
    ["light-k", "light-b", "lamp-l"].iter().for_each(|id| hub.report(id, Map::from_iter([("on".into(), json!(false))])));
    for id in ["light-l", "light-s"] {
        hub.edit(id, |d| d.kind = "sensor".into()).unwrap();
    }
    hub.set_online("light-b", false);
    assert_eq!(asked("Turn off all lights"), "That is done already. Свет (Ванная): not reachable.");

    let zone = vec![Capability::bool("on").writable(), n("remaining", "min")];
    hub.insert_for_test(device("zone", "Грядка", "sprinkler", zone, json!({ "on": true, "remaining": 10 })));
    assert!(asked("How much time is left on the sprinkler?").starts_with("Грядка: 10"), "{}", asked("How much time is left on the sprinkler?"));
    let probes = vec![Capability::bool("leak"), Capability::bool("leak_2")];
    hub.insert_for_test(device("probes", "Подвал", "leak", probes, json!({ "leak": true })));
    assert!(!asked("Is there a leak?").contains("not reachable"), "{}", asked("Is there a leak?"));

    // A tap that feels a leak belongs to it, and water is no gas.
    let calm = Map::from_iter([("leak".to_string(), json!(false)), ("leak_2".to_string(), json!(false))]);
    hub.report("probes", calm);
    let tap = vec![Capability::bool("on").writable(), Capability::bool("leak")];
    hub.insert_for_test(device("tap", "Стояк", "valve", tap, json!({ "on": true, "leak": true })));
    assert!(asked("Is there a leak?").contains("Стояк") && asked("Есть протечка?").contains("Стояк"), "{}", asked("Is there a leak?"));
    // Nobody here smells gas, and that all is quiet would be a lie.
    for text in ["Is there a gas leak?", "Есть утечка газа?"] {
        assert!(!asked(text).contains("quiet") && !asked(text).contains("спокойно"), "{text}: {}", asked(text));
    }
    hub.insert_for_test(device("sniffer", "Кухня газ", "gas_leak", vec![Capability::bool("gas_leak")], json!({ "gas_leak": false })));
    for text in ["Is there a gas leak?", "Есть утечка газа?"] {
        assert!(!asked(text).contains("Стояк") && !asked(text).contains("not reachable"), "{text}: {}", asked(text));
    }
    // Whoever asks for one gas is not told about dust.
    hub.insert_for_test(device("dust", "Пыль", "climate_sensor", vec![n("pm25", "µg/m³")], json!({ "pm25": 18 })));
    assert!(
        !asked("What is the CO2 at home?").contains("18") && asked("How is the air at home?").contains("18"),
        "{}",
        asked("How is the air at home?")
    );
    let front = vec![Capability::bool("lock").writable(), Capability::bool("contact")];
    hub.insert_for_test(device("porch", "Porch", "lock", front, json!({ "lock": false, "contact": true })));
    assert_eq!(asked("Is the porch open?"), "Porch: unlocked, open.");
    // The door of a dishwasher is not what it does.
    let caps = vec![Capability::list("status", "enum", &["idle", "running"]), Capability::bool("contact"), Capability::bool("on")];
    hub.insert_for_test(device("dish", "Посудомойка", "dishwasher", caps, json!({ "status": "running", "contact": false, "on": true })));
    assert_eq!(asked("Is the dishwasher running?"), asked("How long will the dishwasher take?"));
    hub.report("dish", Map::from_iter([("status".into(), json!("idle")), ("on".into(), json!(false))]));

    // Nobody knows an iron, and a list of the others would sound like "it is off".
    for (text, none) in [("Is the iron off?", "There is no such"), ("Утюг выключен?", "нет")] {
        assert!(asked(text).contains(none) && !asked(text).contains("ыключен"), "{text}: {}", asked(text));
    }
    assert!(asked("What is on right now?").contains("Телевизор") && asked("Что сейчас включено?").contains("Телевизор"));
    let status = Capability::list("status", "enum", &["idle", "playing", "paused"]);
    hub.insert_for_test(device("heos", "Patio speaker", "media", vec![status], json!({ "status": "paused" })));
    assert!(asked("What is on right now?").contains("Patio speaker"), "{}", asked("What is on right now?"));

    // "The windows" are not the front door, and the light of the kitchen is not hidden by a lamp of the bedroom.
    let shut = |id: &str, name: &str, open: bool| device(id, name, "contact", vec![Capability::bool("contact")], json!({ "contact": open }));
    hub.insert_for_test(shut("front", "Front door", true));
    hub.insert_for_test(shut("pane", "Attic window", false));
    assert!(
        !asked("Are the windows open?").contains("Front door") && asked("Are the doors open?").contains("Front door"),
        "{}",
        asked("Are the windows open?")
    );
    hub.edit("light-k", |d| d.name = "Ceiling light".into()).unwrap();
    hub.edit("light-b", |d| d.name = "Bedside lamp".into()).unwrap();
    hub.report("light-k", Map::from_iter([("on".into(), json!(true))]));
    assert_eq!(asked("Turn off the kitchen lamp"), "light-k.on=false");
    // The evening has hours too, and the same word is no degree in Russian.
    hub.insert_for_test(device("oil", "Обогреватель", "heater", vec![Capability::bool("on").writable()], json!({ "on": false })));
    assert!(!asked("Включи отопление в 20").contains("oil.on"), "{}", asked("Включи отопление в 20"));

    // A door that is shut but not locked, and the second of two garage doors.
    let door = vec![Capability::bool("contact"), Capability::bool("lock").writable()];
    let mut door = device("wicket", "Калитка", "lock", door, json!({ "contact": false, "lock": false }));
    assert_eq!(is_open(&door), Some(true));
    door.state.insert("lock".into(), json!(true));
    assert_eq!(is_open(&door), Some(false));
    let drive = |n: &str| [Capability::number(&format!("position{n}"), "%"), Capability::list(&format!("status{n}"), "enum", &["open", "closed"])];
    let mut garage = device("two", "Гараж", "gate", [drive(""), drive("_2")].concat(), json!({ "position": 0, "status": "closed" }));
    assert_eq!(is_open(&garage), None, "nobody knows about the second");
    garage.state.extend([("position_2".to_string(), json!(100)), ("status_2".to_string(), json!("open"))]);
    assert_eq!(is_open(&garage), Some(true));
    garage.state.extend([("position_2".to_string(), json!(0)), ("status_2".to_string(), json!("closed"))]);
    assert_eq!(is_open(&garage), Some(false));
}

#[tokio::test]
async fn spoken_times_doors_and_heat() {
    let (hub, engine) = home();
    let asked = |text: &str| heard(&hub, &engine, text, &[]).join(" ");
    for (text, number) in [
        ("twenty one point five degrees", "21.5"),
        ("двадцать один и пять десятых градуса", "21.5"),
        ("двадцать одна целая пять десятых", "21.5"),
        ("двадцать одну целую и одну десятую градуса", "21.1"),
        ("ноль целых пять", "0.5"),
    ] {
        assert_eq!(split(text)[0], number, "{text}");
    }
    assert_eq!(split("двадцать и пять ламп")[..3], ["20", "и", "5"]);
    // "At ten thirty" is a time.
    for text in ["Turn on the kitchen light at ten thirty", "Включи свет на кухне в десять тридцать"] {
        assert!(!asked(text).contains("light-k"), "{text}: {}", asked(text));
    }
    assert_eq!(asked("Set the kitchen light at 30 percent"), "light-k.on=true light-k.brightness=30");
    // A question goes on asking behind "and".
    for text in ["Are the lights on in the kitchen and off in the bedroom?", "Свет включен на кухне и выключен в спальне?"]
    {
        assert!(!asked(text).contains("=false"), "{text}: {}", asked(text));
    }

    // The front light is not any light.
    let on = || Capability::bool("on").writable();
    hub.insert_for_test(device("front-lamp", "Front light", "light", vec![on()], json!({ "on": false })));
    assert_eq!(asked("Turn on the front light"), "front-lamp.on=true");

    // The first target of this heat pump is its water.
    let n = |id: &str, unit: &str, a: f64, b: f64| Capability::number(id, unit).writable().range(a, b);
    let mode = || Capability::list("mode", "enum", &["off", "auto", "cool", "heat"]).writable();
    let targets = vec![on(), mode(), n("target_temperature", "°C", 15., 65.), n("target_temperature_2", "°C", 10., 30.)];
    hub.insert_for_test(device("pump", "Vaillant", "heat_pump", targets, json!({ "on": true, "mode": "cool" })));
    let warm = asked("Switch the Vaillant to heat at 22 degrees");
    assert!(warm.contains("pump.mode=heat") && warm.contains("pump.target_temperature_2=22"), "{warm}");
    // Heating is not switched on by going on to cool.
    assert_eq!(asked("Turn on the Vaillant heating"), "pump.mode=heat");

    // Two doors are shut, one of them only not locked.
    let door = |id: &str, name: &str, locked: bool| {
        let caps = vec![Capability::bool("lock").writable(), Capability::bool("contact")];
        device(id, name, "lock", caps, json!({ "lock": locked, "contact": false }))
    };
    hub.remove_device("door").await.unwrap();
    hub.insert_for_test(door("back", "Back door", false));
    hub.insert_for_test(door("side", "Side door", true));
    let shut = asked("Are the back door and the side door closed?");
    assert!(shut.contains("Back door: unlocked, closed") && !shut.contains("Open"), "{shut}");

    // What a humidifier is set to is not how humid it is, and what draws nothing has used nothing.
    let caps = vec![n("humidity", "%", 30., 80.), Capability::number("humidity_2", "%")];
    hub.insert_for_test(device("mist", "Mister", "freshener", caps, json!({ "humidity": 60, "humidity_2": 41 })));
    hub.edit("mist", |d| d.adapter = "hue".into()).unwrap();
    assert!(asked("What is the humidity of the mister?").contains("41"), "{}", asked("What is the humidity of the mister?"));
    let power = vec![Capability::number("power", "W")];
    hub.insert_for_test(device("idle", "Dishwasher", "dishwasher", power, json!({ "power": 0 })));
    assert!(asked("How much electricity did the dishwasher use today?").starts_with("Nothing"), "that was before a restart");
    for (power, nothing) in [(json!(0), false), (Value::Null, true), (json!(0), false)] {
        hub.report("idle", serde_json::from_value(json!({ "power": power })).unwrap());
        let said = asked("How much electricity did the dishwasher use today?");
        assert_eq!(said.starts_with("Nothing"), nothing, "{power}: {said}");
    }
    assert_eq!(asked("How much electricity did the dishwasher use today?"), "Today: Dishwasher 0 kWh.");
    assert_eq!(asked("How much electricity did we use today?"), "Today: 0 kWh.", "nobody needs a main meter for that");
    // Of a main meter that went silent before today nobody knows how much it was.
    hub.insert_for_test(device("main", "Main meter", "meter", vec![Capability::number("energy", "kWh")], json!({ "energy": 40 })));
    hub.report("main", serde_json::from_value(json!({ "energy": 40 })).unwrap());
    hub.db
        .lock()
        .execute("INSERT INTO energy(device_id, cap, t, kwh, cost) VALUES ('main', 'energy', ?1, 3, 0)", [now_ms() / 1000 - 3 * 86_400])
        .unwrap();
    assert_eq!(asked("How much electricity did we use today?"), "Today: 0 kWh.");
    hub.set_online("main", false);
    assert_eq!(asked("How much electricity did we use today?"), "Main meter: not reachable.");
    hub.remove_device("main").await.unwrap();
    // Of yesterday it knows nothing, and what a battery took in is not told here.
    assert!(
        asked("How much electricity did the dishwasher use yesterday?").starts_with("Nothing"),
        "{}",
        asked("How much electricity did the dishwasher use yesterday?")
    );
    let power = vec![Capability::number("power", "W"), Capability::number("energy", "kWh")];
    hub.insert_for_test(device("store", "Home battery", "battery", power, json!({ "power": 0, "energy": 12 })));
    let store = asked("How much electricity did the home battery use today?");
    assert!(!store.contains("0 kWh"), "{store}");
    // Nor do panels.
    hub.insert_for_test(device("roof", "Solar panels", "solar", vec![Capability::number("power", "W")], json!({ "power": 0 })));
    let made = asked("How much energy did the solar panels produce yesterday?");
    assert!(made.starts_with("Nothing"), "{made}");
    hub.set_online("roof", false);
    let made = asked("How much energy did the solar panels produce today?");
    assert!(made.starts_with("Solar panels: ") && !made.contains('0'), "{made}");
    // A meter that hangs since today knows nothing about yesterday.
    hub.insert_for_test(device("main", "Water meter", "water_meter", vec![Capability::number("water", "m³")], json!({ "water": 12 })));
    hub.report("main", serde_json::from_value(json!({ "water": 12 })).unwrap());
    assert_eq!(asked("How much water did we use today?"), "Today: 0 L.");
    assert!(asked("How much water did we use yesterday?").starts_with("Nothing"), "{}", asked("How much water did we use yesterday?"));
}

#[tokio::test]
async fn half_hours_little_ways_and_what_comes_after_a_yes() {
    let (hub, engine) = home();
    let asked = |text: &str| heard(&hub, &engine, text, &[]).join(" ");
    for text in [
        "Turn on the kitchen light at half past seven",
        "Turn on the heating at 21 30",
        "Turn on the kitchen light at half seven",
        "Turn on the kitchen light at a quarter to eight",
        "Turn on the kitchen light at ten to seven",
        "Turn on the kitchen light at 25 to 7",
        "Turn on the Vaillant heating at 20 to 7",
        "Turn on the kitchen light at seven oh five",
        "Включи свет на кухне в половине восьмого",
        "Включи свет на кухне в четверть третьего",
        "Включи свет на кухне без четверти восемь",
        "Включи свет на кухне в полвосьмого",
    ] {
        assert!(!asked(text).contains("light-k"), "{text}: {}", asked(text));
    }
    // A little is not all the way.
    hub.edit("blind", |d| drop(d.state.insert("position".into(), json!(0)))).unwrap();
    for text in ["Open the blinds in the living room a little", "Приоткрой шторы в гостиной"] {
        assert_eq!(asked(text), "blind.position=20", "{text}");
    }
    assert_eq!(asked("Open the blinds in the living room"), "blind.position=100");

    // To 22 degrees by heating, and not by cooling.
    let caps = || {
        let mode = Capability::list("mode", "enum", &["off", "cool", "heat"]).writable();
        vec![mode, Capability::number("target_temperature", "°C").writable().range(5., 30.)]
    };
    hub.insert_for_test(device("pump", "Vaillant", "heat_pump", caps(), json!({ "mode": "cool", "target_temperature": 25 })));
    let warm = asked("Set the Vaillant heating to 22 degrees");
    assert!(warm.contains("pump.mode=heat") && warm.contains("pump.target_temperature=22"), "{warm}");
    // It is called a heat pump also while it cools.
    assert_eq!(asked("Set the heat pump to 22 degrees"), "pump.target_temperature=22");
    for text in ["Raise the heat pump by half a degree", "Прибавь тепловой насос на полградуса"] {
        assert_eq!(asked(text), "pump.target_temperature=25.5", "{text}");
    }
    // "Lower" shuts what can be shut, and turns down the rest.
    for (text, wanted) in [
        ("Lower the heat pump to 19", "pump.target_temperature=19"),
        ("Raise the heat pump to 26", "pump.target_temperature=26"),
        ("Включи тепловой насос на 23", "pump.target_temperature=23"),
        ("Lower the blinds in the living room", "blind.position=0"),
    ] {
        assert!(asked(text).contains(wanted), "{text}: {}", asked(text));
    }
    // All of those it was about, but not all of a list that was only told.
    let both = |cap: &str| asked(&format!("Turn on all the lights and set {cap} to 40%")).matches(".brightness=40").count();
    assert!(both("them") > 1 && both("those") > 1 && both("it") > 1, "{}", asked("Turn on all the lights and set them to 40%"));
    assert!(!heard(&hub, &engine, "Turn it off", &["light-l", "tv"])[0].contains('='), "one of them");
    assert_eq!(heard(&hub, &engine, "Turn them off", &["light-l", "tv"]), ["light-l.on=false", "tv.on=false"]);
    for text in ["Выключи весь свет в квартире", "Выключи всё в квартире"] {
        assert!(asked(text).contains("light-l.on=false"), "{text}: {}", asked(text));
    }
    let warmer = heard(&hub, &engine, "Прибавь в гостиной на полградуса", &["light-l"]).join(" ");
    assert_eq!(warmer, "heat-l.target_temperature=21.5", "a lamp has no degrees");
    // Half of what it is, and the least there is: some count from nothing.
    hub.edit("light-k", |d| d.state.extend([("on".into(), json!(true)), ("brightness".into(), json!(40))])).unwrap();
    for (text, wanted) in [
        ("Dim the kitchen light by half", "light-k.brightness=20"),
        ("Приглуши свет на кухне наполовину", "light-k.brightness=20"),
        ("Убавь свет на кухне на минимум", "light-k.brightness=1"),
        ("Set the kitchen light to half", "light-k.brightness=50"),
        ("Set the kitchen light to minimum brightness", "light-k.brightness=1"),
        ("Set the kitchen light to 0%", "light-k.on=false"),
    ] {
        assert_eq!(asked(text), wanted, "{text}");
    }
    hub.edit("light-k", |d| drop(d.state.insert("on".into(), json!(false)))).unwrap();
    // At seven, whatever is to be done then.
    assert!(!asked("Set the kitchen light to blue at 7").contains("light-k"), "{}", asked("Set the kitchen light to blue at 7"));
    // Lamps that are called so do not take the television out of the sentence.
    for (id, name) in [("desk", "Desk lamp"), ("read", "Reading lamp"), ("screen", "TV")] {
        let kind = if id == "screen" { "tv" } else { "light" };
        hub.insert_for_test(device(id, name, kind, vec![Capability::bool("on").writable()], json!({ "on": true })));
    }
    let off = asked("Turn off all the lamps and the TV");
    assert!(["desk.on=false", "read.on=false", "screen.on=false"].iter().all(|o| off.contains(o)), "{off}");
    let off = asked("Turn off the desk lamp and the TV");
    assert!(off.starts_with("desk.on=false Where?"), "the name belongs to one of them, and there are two televisions: {off}");
    // A name on one side is enough, whatever is on the other: also if both are lamps, and if nothing says what it is.
    hub.insert_for_test(device("fish", "Aquarium", "plug", vec![Capability::bool("on").writable()], json!({ "on": true })));
    hub.edit("desk", |d| d.capabilities.push(Capability::number("brightness", "%").writable().range(0., 100.))).unwrap();
    for (text, wanted) in [
        ("Turn off the living room lights and the desk lamp", ["light-l.on=false", "desk.on=false"]),
        ("Turn off the desk lamp and the living room lights", ["light-l.on=false", "desk.on=false"]),
        ("Turn off the aquarium and the living room light", ["light-l.on=false", "fish.on=false"]),
        ("Turn off the desk lamp and the reading lamp", ["desk.on=false", "read.on=false"]),
        ("Выключи Aquarium и свет в гостиной", ["light-l.on=false", "fish.on=false"]),
        ("Set the desk lamp and the living room light to 40%", ["desk.brightness=40", "light-l.brightness=40"]),
    ] {
        let done = asked(text);
        assert!(wanted.iter().all(|o| done.contains(o)) && !done.contains("light-k") && !done.contains("Where"), "{text}: {done}");
    }
    // One value for all of them.
    let sorted = |text: &str| {
        let mut done = heard(&hub, &engine, text, &[]);
        done.retain(|o| !o.contains(".on="));
        done.sort();
        done.join(" ")
    };
    for text in [
        "Set the kitchen and living room lights to 40%",
        "Set the lights in the kitchen and the living room to 40%",
        "Set the kitchen light and the living room light to 40%",
        "Поставь свет на кухне и в гостиной на 40%",
        "Поставь на кухне и в гостиной свет на 40%",
    ] {
        assert_eq!(sorted(text), "light-k.brightness=40 light-l.brightness=40", "{text}");
    }
    hub.edit("read", |d| d.capabilities.push(Capability::number("brightness", "%").writable().range(0., 100.))).unwrap();
    let three = sorted("Set the desk lamp, the reading lamp and the living room light to 40%");
    assert_eq!(three, "desk.brightness=40 light-l.brightness=40 read.brightness=40");
    assert_eq!(
        sorted("Turn on the aquarium and the living room light to 40%"),
        "light-l.brightness=40",
        "{}",
        asked("Turn on the aquarium and the living room light to 40%")
    );
    // "The one" is no number, and one colour is for both.
    assert_eq!(asked("Turn on the kitchen light and the one in the living room").matches("brightness").count(), 0);
    let on = asked("Turn on the kitchen light and the one in the living room");
    assert!(on.contains("light-k.on=true") && !on.contains("Where"), "{on}");
    // A television again, and not the light of that room.
    let crate::hub::StoredHome { rev, home: was } = hub.home().unwrap();
    let mut plan = was.clone();
    let mut spot = plan["levels"][0]["placements"][0].clone();
    (spot["id"], spot["deviceId"], spot["kind"], spot["roomId"]) = (json!("p-tv"), json!("tv-k"), json!("tv"), json!("k"));
    plan["levels"][0]["placements"].as_array_mut().unwrap().push(spot);
    hub.save_home(rev, plan).unwrap();
    hub.insert_for_test(device("tv-k", "Samsung", "tv", vec![Capability::bool("on").writable()], json!({ "on": false })));
    let both = asked("Turn off the TV in the living room and turn on the one in the kitchen");
    assert!(both.contains("tv.on=false") && both.contains("tv-k.on=true") && !both.contains("light"), "{both}");
    hub.remove_device("tv-k").await.unwrap();
    hub.save_home(rev + 1, was).unwrap();
    // All that is spared, and what is asked behind an order.
    let rest = asked("Turn off all lights except the desk lamp and the reading lamp");
    assert!(rest.contains("light-k.on=false") && !rest.contains("desk") && !rest.contains("read"), "{rest}");
    let rest = asked("Turn off all lights except the kitchen, the living room and the desk lamp and close the blinds in the living room");
    assert!(
        rest.contains("read.on=false")
            && rest.contains("blind.position=0")
            && !rest.contains("light-k")
            && !rest.contains("light-l")
            && !rest.contains("desk"),
        "{rest}"
    );
    hub.insert_for_test(device("red", "Red lamp", "light", vec![Capability::bool("on").writable()], json!({ "on": false })));
    let red = asked("Turn on all lights except the red lamp");
    hub.remove_device("red").await.unwrap();
    assert!(red.contains("read.on=true"), "the red one is not asked for in red: {red}");
    let rest = asked("Turn off all lights except the desk lamp, please");
    assert!(rest.contains("read.on=false") && !rest.contains("desk"), "{rest}");
    let left = heard(&hub, &engine, "Turn them off except the desk lamp", &["desk", "read"]).join(" ");
    assert_eq!(left, "read.on=false");
    let two = asked("Turn off the kitchen light and tell me the temperature");
    assert!(two.contains("light-k.on=false") && two.contains("21.5"), "{two}");
    let paint = Capability { kind: "text".into(), ..Capability::number("color", "").writable() };
    for id in ["desk", "read"] {
        hub.edit(id, |d| d.capabilities.push(paint.clone())).unwrap();
    }
    for text in ["Set the desk lamp and the reading lamp to blue", "Make the desk lamp and the reading lamp blue"] {
        assert_eq!(sorted(text), "desk.color=#0000ff read.color=#0000ff", "{text}");
    }
    hub.remove_device("fish").await.unwrap();
    // One that does not say is not off.
    hub.edit("read", |d| drop(d.state.remove("on"))).unwrap();
    for text in ["Is the reading lamp on?", "Where are the lights on?", "What is on?", "What is off?"] {
        assert!(asked(text).contains("Reading lamp"), "{text}: {}", asked(text));
    }
    for id in ["desk", "read", "screen"] {
        hub.remove_device(id).await.unwrap();
    }
    // The child lock of a radiator is no switch for its heating, nor the light of a socket one for the socket.
    let lock = |id: &str| Capability { setting: true, ..Capability::bool(id).writable() };
    let caps = vec![
        lock("on"),
        Capability::list("mode", "enum", &["off", "heat"]).writable(),
        Capability::number("target_temperature", "°C").writable().range(5., 30.),
    ];
    hub.insert_for_test(device("trv", "Danfoss", "thermostat", caps, json!({ "on": false, "mode": "heat", "target_temperature": 20 })));
    assert!(!asked("Is the Danfoss on?").contains("off"), "{}", asked("Is the Danfoss on?"));
    assert_eq!((asked("Turn off the Danfoss"), asked("Set the Danfoss to 22")), ("trv.mode=off".into(), "trv.target_temperature=22".into()));
    hub.edit("trv", |d| d.state.extend([("on".into(), json!(true)), ("mode".into(), json!("off"))])).unwrap();
    assert_eq!(asked("Turn on the Danfoss"), "trv.mode=heat");
    hub.insert_for_test(device("led", "Sonoff", "plug", vec![lock("on"), Capability::bool("on_2").writable()], json!({ "on": true, "on_2": false })));
    assert_eq!(asked("Turn on the Sonoff"), "led.on_2=true");
    assert!(asked("Is the Sonoff on?").contains("off"), "{}", asked("Is the Sonoff on?"));
    for id in ["trv", "led"] {
        hub.remove_device(id).await.unwrap();
    }
    // How it is set up does not tell that it runs, and what is nowhere yet is not outdoors.
    let choice = Capability { setting: true, ..Capability::list("mode", "enum", &["off", "normal"]).writable() };
    hub.insert_for_test(device("eye", "Presence", "motion", vec![Capability::bool("motion"), choice], json!({ "motion": false, "mode": "normal" })));
    assert!(!asked("What is on?").contains("Presence"), "{}", asked("What is on?"));
    hub.insert_for_test(device("spare", "Spare lamp", "light", vec![Capability::bool("on").writable()], json!({ "on": true })));
    assert!(!asked("Turn off the outdoor lights").contains("spare"), "{}", asked("Turn off the outdoor lights"));
    let to_choose = asked("Turn off the light");
    assert!(to_choose.contains("Spare lamp|") && !to_choose.contains("Outside"), "{to_choose}");
    hub.edit("spare", |d| d.name = "Garden light".into()).unwrap();
    assert!(asked("Turn off the garden light").contains("spare.on=false"), "{}", asked("Turn off the garden light"));
    // Movement, and the warmth that such a sensor feels as well.
    assert_eq!(asked("Is there any movement?"), "No, all is quiet.");
    // Only its battery answers.
    let feels = vec![Capability::bool("occupancy"), Capability::number("battery", "%")];
    hub.insert_for_test(device("radar", "Radar", "motion", feels, json!({ "battery": 80 })));
    assert!(asked("Does the radar see any motion?").contains("reach"), "{}", asked("Does the radar see any motion?"));
    hub.remove_device("radar").await.unwrap();
    hub.insert_for_test(device("hue", "Hall sensor", "motion", vec![Capability::bool("motion")], json!({ "motion": true })));
    assert!(asked("Is there any motion?").starts_with("Movement: Hall sensor"), "{}", asked("Is there any motion?"));
    assert!(asked("Есть ли движение?").starts_with("Движение: Hall sensor"), "{}", asked("Есть ли движение?"));
    assert_eq!(asked("How much power is the dishwasher drawing?"), "There is no such device here.");
    for id in ["eye", "spare", "hue"] {
        hub.remove_device(id).await.unwrap();
    }
    // What has no position is not opened all the way instead.
    let plain = vec![Capability::list("action", "action", &["open", "close"]).writable()];
    hub.insert_for_test(device("awning", "Awning", "cover", plain, json!({})));
    for text in ["Open the awning a little", "Open the awning halfway", "Open the awning to 0%"] {
        assert!(!asked(text).contains("awning."), "{text}: {}", asked(text));
    }
    assert_eq!(asked("Open the awning"), "awning.action=open");
    assert!(!asked("Set the lights to full brightness at seven").contains("light"), "{}", asked("Set the lights to full brightness at seven"));

    // Both compartments of one appliance.
    let zones = ["temperature", "temperature_2"].map(|id| Capability::number(id, "°C")).to_vec();
    hub.insert_for_test(device("cold", "Liebherr", "appliance", zones, json!({ "temperature": 4, "temperature_2": -18 })));
    assert!(asked("What is the temperature of the Liebherr?").contains("4 / -18"), "{}", asked("What is the temperature of the Liebherr?"));

    // Shut, and not locked: that is no open door.
    hub.remove_device("door").await.unwrap();
    for (id, name, locked) in [("back", "Back door", false), ("side", "Side door", true)] {
        let caps = vec![Capability::bool("lock").writable(), Capability::bool("contact")];
        hub.insert_for_test(device(id, name, "lock", caps, json!({ "lock": locked, "contact": false })));
    }
    assert_eq!(asked("Are all the doors locked?"), "Back door: unlocked, closed.");

    // The rest of the sentence waits for the yes, and is not forgotten.
    let a = Assistant::default();
    let user = crate::auth::User { id: "u".into(), name: "Tom".into(), admin: false, guard: false };
    let say = async |text: &str| a.hear(&hub, &engine, Speaker { talk: "t", user: &user, ip: "", lang: "en", here: None }, text).await.unwrap();
    assert!(!say("Open the gate and turn on the kitchen light").await.choices.is_empty());
    assert!(hub.device("light-k").unwrap().state["on"] == false);
    let done = say("yes").await;
    assert!(done.choices.is_empty() && hub.device("light-k").unwrap().state["on"] == true, "{}", done.text);

    // A lamp that is nowhere yet and has no name of its own can be chosen.
    hub.insert_for_test(device("new", "Lamp", "light", vec![Capability::bool("on").writable()], json!({ "on": false })));
    assert!(say("Turn on the light").await.choices.contains(&"Lamp".to_string()));
    let done = say("Lamp").await;
    assert!(done.choices.is_empty() && hub.device("new").unwrap().state["on"] == true, "{}", done.text);
    hub.remove_device("new").await.unwrap();

    // At home is everywhere, and not only where the last question was about.
    let one = say("What is the temperature in the kitchen?").await.text;
    let all = say("What is the temperature at home?").await.text;
    assert!(all.len() > one.len(), "{one} / {all}");
}

#[tokio::test]
async fn the_floor_that_is_open_and_the_whole_home() {
    let (hub, engine) = home();
    let mut plan = hub.home().unwrap().home;
    let bath = json!({ "id": "b3", "type": "bathroom", "name": "Душевая", "anchor": { "x": 1, "y": 1 } });
    plan["levels"][1]["rooms"].as_array_mut().unwrap().push(bath);
    let mut spot = plan["levels"][1]["placements"][0].clone();
    (spot["id"], spot["deviceId"], spot["roomId"]) = (json!("p3"), json!("light-3"), json!("b3"));
    plan["levels"][1]["placements"].as_array_mut().unwrap().push(spot);
    hub.save_home(1, plan).unwrap();
    let on = || Capability::bool("on").writable();
    hub.insert_for_test(device("light-3", "Лампа", "light", vec![on()], json!({ "on": true })));
    hub.report("light-b", json!({ "on": true }).as_object().unwrap().clone());
    let user = crate::auth::User { id: "u".into(), name: "Tom".into(), admin: false, guard: false };
    let bot = Assistant::default();
    let say = async |here: Option<&str>, text: &str| {
        bot.hear(&hub, &engine, Speaker { talk: "t", user: &user, ip: "", lang: "en", here }, text).await.unwrap()
    };
    assert_eq!(say(Some("k"), "Turn off all the bathroom lights on this floor").await.devices, ["light-b"]);
    assert_eq!(say(Some("k"), "Turn on the lights in this room and in the bedroom").await.devices, ["light-s", "light-k"]);

    // An outlet that was asked about is not "everything", nor what the home draws.
    let watts = Capability::number("power", "W");
    hub.insert_for_test(device("desk", "Desk socket", "plug", vec![on(), watts.clone()], json!({ "on": true, "power": 40 })));
    hub.insert_for_test(device("grid", "Main meter", "meter", vec![watts], json!({ "power": 1200 })));
    assert!(say(None, "Is the desk socket on?").await.text.contains("Desk"));
    let all = say(None, "Turn off everything in this room").await;
    assert!(!all.choices.is_empty() && all.devices.is_empty(), "{} {:?}", all.text, all.devices);
    say(None, "Is the desk socket on?").await;
    assert_eq!(say(None, "How much power are we using?").await.text, "Right now 1200 W.");
    say(None, "Is the desk socket on?").await;
    assert!(say(None, "How much power is it using?").await.text.contains("40"));

    // Whatever else is said about the lights, it is an order.
    let asked = |text: &str| heard(&hub, &engine, text, &[]).join(" ");
    for text in ["Turn off all the lights that are on", "Выключи весь свет, который горит", "Turn off all lights which are on"]
    {
        assert_eq!(asked(text), asked("Turn off all the lights"), "{text}");
    }
    assert_eq!(asked("Turn off the TV that is in the living room"), "tv.on=false");
    assert!(!asked("Dim all the lights that are on to 40%").contains("light-l.on"), "the others stay off");
    assert!(asked("Which lights are on?").starts_with("On: "));

    let movie = json!({ "id": "m", "name": "Movie Night", "enabled": true, "triggers": [], "conditions": [],
        "actions": [{ "type": "command", "target": { "scope": "device", "id": "oven" }, "cap": "action", "value": "start" }] });
    engine.save(&serde_json::from_value(movie).unwrap()).unwrap();
    hub.insert_for_test(device("night", "Night Light", "light", vec![on()], json!({ "on": false })));
    assert_eq!([asked("Turn on Movie Night"), asked("Turn on the night light")], ["run Movie Night", "night.on=true"]);
    // A lamp that has more to its name is not what was said.
    let cinema = json!({ "id": "c", "name": "Cinema", "enabled": true, "triggers": [], "conditions": [],
        "actions": [{ "type": "command", "target": { "scope": "device", "id": "oven" }, "cap": "action", "value": "start" }] });
    engine.save(&serde_json::from_value(cinema).unwrap()).unwrap();
    hub.insert_for_test(device("cin", "Cinema Lamp", "light", vec![on(), Capability::bool("on_2").writable()], json!({ "on": false, "on_2": true })));
    assert_eq!([asked("Turn on Cinema"), asked("Turn on the cinema lamp")], ["run Cinema", "cin.on=true cin.on_2=true"]);
    hub.edit("cin", |d| d.name = "Cinema".into()).unwrap();
    assert!(asked("Turn on Cinema").starts_with("cin.on=true"), "this one is called so");
    // Where it is dark both lamps of a switch are lit, and one that is lit already is no reason to leave out the other.
    hub.edit("light-b", |d| {
        d.capabilities.push(Capability::bool("on_2").writable());
        d.state.extend([("on".to_string(), json!(true)), ("on_2".to_string(), json!(false))]);
    })
    .unwrap();
    assert_eq!(asked("В ванной темно"), "light-b.on_2=true");
    for text in ["How much are we using?", "How much are we using right now?"] {
        assert_eq!(asked(text), "Right now 1200 W.", "{text}");
    }
    for (text, at) in [
        ("Lower the blinds to 30 percent", 30),
        ("Опусти шторы до 30 процентов", 30),
        ("Опусти шторы до 20", 20),
        ("Close the blinds to 70 percent", 30),
        ("Close the blinds by 30 percent", 70),
        ("Lower the blinds", 0),
        ("Опусти шторы", 0),
        ("Close the blinds to 100 percent", 0),
    ] {
        assert_eq!(asked(text), format!("blind.position={at}"), "{text}");
    }

    // Each room is asked for its own.
    let air = |id: &str, name: &str, t: f64, h: f64| {
        let caps = vec![Capability::number("temperature", "°C"), Capability::number("humidity", "%")];
        hub.insert_for_test(device(id, name, "climate_sensor", caps, json!({ "temperature": t, "humidity": h })));
    };
    hub.remove_device("air-k").await.unwrap();
    air("one", "Кухня климат", 24., 60.);
    air("two", "Спальня климат", 19., 45.);
    for text in ["What is the kitchen temperature and the bedroom humidity?", "Какая температура на кухне и влажность в спальне?"]
    {
        let told = asked(text);
        assert!(told.contains("24") && told.contains("45") && !told.contains("60") && !told.contains("19"), "{text}: {told}");
    }
}

/// "Boiler room", "Room" and "Laundry" are the names the plan gives by itself.
#[tokio::test]
async fn rooms_that_are_called_like_things() {
    let (hub, engine) = home();
    let mut plan = hub.home().unwrap().home;
    let room = |id: &str, kind: &str, name: &str| json!({ "id": id, "type": kind, "name": name, "anchor": { "x": 1, "y": 1 } });
    plan["levels"][0]["rooms"][1]["name"] = json!("Living room");
    let more = [room("r", "other", "Room"), room("heat", "boiler", "Boiler room"), room("wash", "laundry", "Laundry")];
    plan["levels"][0]["rooms"].as_array_mut().unwrap().extend(more);
    let on = || Capability::bool("on").writable();
    let degrees = Capability::number("target_temperature", "°C").writable().range(30., 80.);
    for (id, kind, name, at) in [
        ("lamp-r", "light", "Lamp", "r"),
        ("lamp-h", "light", "Light", "heat"),
        ("lamp-w", "light", "Light", "wash"),
        ("vaillant", "boiler", "Vaillant", "heat"),
        ("miele", "washer", "Washer", "wash"),
    ] {
        let caps = match kind {
            "boiler" => vec![on(), degrees.clone(), Capability::number("water_temperature", "°C")],
            "washer" => vec![Capability::list("action", "action", &["start", "stop"]).writable(), Capability::number("remaining", "min")],
            _ => vec![on()],
        };
        let state = match kind {
            "boiler" => json!({ "on": true, "target_temperature": 50, "water_temperature": 48 }),
            "washer" => json!({ "status": "running", "remaining": 40 }),
            _ => json!({ "on": true }),
        };
        hub.insert_for_test(device(id, name, kind, caps, state));
        let mut spot = plan["levels"][1]["placements"][0].clone();
        (spot["id"], spot["deviceId"], spot["kind"], spot["roomId"]) = (json!(format!("p-{id}")), json!(id), json!(kind), json!(at));
        plan["levels"][0]["placements"].as_array_mut().unwrap().push(spot);
    }
    hub.save_home(1, plan).unwrap();
    let evening = json!({ "id": "e", "name": "Evening lights", "enabled": true, "triggers": [], "conditions": [],
        "actions": [{ "type": "command", "target": { "scope": "device", "id": "oven" }, "cap": "action", "value": "start" }] });
    engine.save(&serde_json::from_value(evening).unwrap()).unwrap();
    let asked = |text: &str| heard(&hub, &engine, text, &[]).join(" ");
    for (text, does) in [
        ("Turn off the light in the living room", "light-l.on=false lamp-l.on=false"),
        ("Turn off the light in the room", "lamp-r.on=false"),
        ("Turn off the boiler", "vaillant.on=false"),
        ("Turn off the light in the boiler room", "lamp-h.on=false"),
        ("Turn off the boiler light", "lamp-h.on=false"),
        ("Set the boiler to 55 degrees", "vaillant.target_temperature=55"),
        ("Make the boiler hotter", "vaillant.target_temperature=51"),
        ("Start the laundry", "miele.action=start"),
        ("Turn off the light in the laundry", "lamp-w.on=false"),
        ("Turn off everything in the laundry", "lamp-w.on=false"),
        ("Turn on the evening lights", "run Evening lights"),
        // What is wrong with a room is no question.
        ("The living room is too dark", "light-l.brightness=70"),
        ("It is too hot in the living room", "heat-l.target_temperature=20"),
    ] {
        assert_eq!(asked(text), does, "{text}");
    }
    for (text, told) in [
        ("When will the laundry be done?", "40"),
        ("How long will the laundry take?", "40"),
        ("How hot is the boiler?", "48"),
        ("What is the boiler temperature?", "48"),
        ("Is the boiler on?", "Vaillant"),
        ("What is on in the laundry?", "Light"),
        ("Turn on the lights in the evening", "automation"),
    ] {
        assert!(asked(text).contains(told), "{text}: {}", asked(text));
    }
    assert!(asked("Is it dark in the living room").contains("Люстра"), "that is one");
    let user = crate::auth::User { id: "u".into(), name: "Tom".into(), admin: false, guard: false };
    let here = Speaker { talk: "t", user: &user, ip: "", lang: "en", here: Some("liv") };
    assert_eq!(Assistant::default().hear(&hub, &engine, here, "Turn off the lights in this room").await.unwrap().devices, ["light-l", "lamp-l"]);
}

#[tokio::test]
async fn one_degree_after_the_other() {
    let (hub, engine) = home();
    let user = crate::auth::User { id: "u".into(), name: "Tom".into(), admin: false, guard: false };
    let sent = Arc::new(std::sync::Mutex::new(vec![]));
    hub.add_adapter(Arc::new(Slow(sent.clone())));
    let limit = (80. - 32.) / 1.8;
    let caps = vec![Capability::number("target_temperature", "°C").writable().range(5., limit)];
    hub.insert_for_test(Device { adapter: "slow".into(), ..device("cloud", "Cloudy", "thermostat", caps, json!({ "target_temperature": 22 })) });
    let bot = Assistant::default();
    let say = async |text: &str| {
        let done = bot.hear(&hub, &engine, Speaker { talk: "t", user: &user, ip: "", lang: "en", here: None }, text).await.unwrap();
        assert!(done.errors.is_empty(), "{text}: {:?}", done.errors);
    };
    let tells = |n: f64| hub.report("cloud", json!({ "target_temperature": n }).as_object().unwrap().clone());
    say("Set Cloudy to 24").await;
    tells(24.);
    say("Make Cloudy one degree lower").await;
    say("Make Cloudy one degree lower").await;
    tells(26.1);
    say("Make Cloudy one degree warmer").await;
    assert_eq!(*sent.lock().unwrap(), [24., 23., 22., limit], "up to the limit and not beyond it");
    // Off is what it still tells, though it is not what it was told last.
    let lamp = device("porch", "Porch lamp", "light", vec![Capability::bool("on").writable()], json!({ "on": false }));
    hub.insert_for_test(Device { adapter: "slow".into(), ..lamp });
    say("Turn on the porch lamp").await;
    say("Turn off the porch lamp").await;
    assert_eq!(sent.lock().unwrap()[4..], [1., 0.]);
}

#[tokio::test]
async fn two_rooms_with_numbers() {
    let (hub, engine) = home();
    let mut plan = serde_json::to_value(&hub.home().unwrap().home).unwrap();
    for (i, name) in ["Bedroom 1", "Bedroom 2"].into_iter().enumerate() {
        plan["levels"][0]["rooms"][i + 2]["name"] = json!(name);
        plan["levels"][0]["rooms"][i + 2]["type"] = json!("bedroom");
    }
    hub.save_home(1, plan).unwrap();
    hub.edit("heat-b", |d| d.kind = "light".into()).unwrap();
    for text in ["Turn off the lights in bedroom 1 and bedroom 2", "Turn off the lights in bedroom 1 and 2"] {
        let all = heard(&hub, &engine, text, &[]).join(" ");
        assert!(all.contains("light-b.on=false") && all.contains("heat-b.on=false"), "{text}: {all}");
    }
}

#[tokio::test]
async fn what_the_house_takes_is_not_what_comes_through_the_meter() {
    let (hub, engine) = home();
    let asked = || heard(&hub, &engine, "How much power is the house using?", &[]).concat();
    let add = |id: &str, name: &str, kind: &str, watts: i32| {
        hub.insert_for_test(device(id, name, kind, vec![Capability::number("power", "W")], json!({ "power": watts })));
    };
    let ids: Vec<String> = hub.devices().into_iter().map(|d| d.id).collect();
    for id in ids {
        hub.remove_device(&id).await.unwrap();
    }
    assert!(asked().starts_with("Nothing"));
    add("oven", "Oven", "oven", 1200);
    assert_eq!(asked(), "Right now 1200 W.");
    let iron = heard(&hub, &engine, "How much power is the iron drawing?", &[]).concat();
    assert_eq!(iron, "The whole home: Right now 1200 W.");
    assert_eq!(heard(&hub, &engine, "How much electricity are we using right now?", &[]).concat(), "Right now 1200 W.");
    hub.insert_for_test(device("counter", "Main meter", "meter", vec![Capability::number("energy", "kWh")], json!({ "energy": 40 })));
    assert!(asked().starts_with("Nothing"), "it only counts: {}", asked());
    hub.remove_device("counter").await.unwrap();
    add("grid", "Main meter", "meter", -1000);
    add("roof", "Solar panels", "solar", 3000);
    assert_eq!(asked(), "Right now 2000 W.");
    add("store", "Store", "battery", 500);
    assert_eq!(asked(), "Right now 1500 W.");
    assert!(heard(&hub, &engine, "How much power does the main meter show?", &[]).concat().contains("1000 W"));
    hub.set_online("roof", false);
    assert_eq!(asked(), "Solar panels: not reachable.");
    hub.set_online("grid", false);
    assert_eq!(asked(), "Main meter: not reachable.");
}

/// Two wishes in one breath, and words that say neither what nor when.
#[tokio::test]
async fn nothing_that_was_wished_for_gets_lost() {
    let (hub, engine) = home();
    let asked = |text: &str| heard(&hub, &engine, text, &[]).join(" ");
    let bye = "light-l.on=false light-s.on=false tv.on=false";
    for (text, more) in [
        ("I'm leaving, start the vacuum", "robot.action=start"),
        ("I'm leaving start the vacuum", "robot.action=start"),
        ("Good night and turn off the heating", "heat-b.on=false"),
        ("Я ухожу, запусти пылесос", "robot.action=start"),
    ] {
        let all = asked(text);
        assert!(bye.split(' ').chain([more]).all(|o| all.contains(o)), "{text}: {all}");
    }
    let first = asked("Start the vacuum, I'm leaving");
    assert!(first.starts_with("robot.action=start") && first.contains("tv.on=false"), "{first}");
    for text in ["I'm leaving, turn off the lights", "Turn off everything except the TV, I'm leaving", "We are leaving"] {
        let all = asked(text);
        assert!(all.contains("light-l.on=false") && !all.contains("understand") && !all.contains("Where"), "{text}: {all}");
        assert_eq!(all.contains("tv.on=false"), !text.contains("except"), "{text}: {all}");
    }
    let gate = asked("I'm leaving, open the gate");
    assert!(gate.contains("tv.on=false") && gate.ends_with("gate.action=open?"), "it asks first: {gate}");

    for text in [
        "Turn off the TV now",
        "Good evening, turn off the TV",
        "Turn the TV off right now",
        "Выключи сейчас телевизор",
        "Добрый вечер, выключи телевизор",
    ] {
        assert_eq!(asked(text), "tv.on=false", "{text}");
    }
    let everything = asked("Turn everything off now");
    assert!(everything.contains("light-l.on=false"), "{everything}");
    assert!(!asked("Good morning").contains("at once"), "that is no time");

    assert_eq!(asked("Good night"), bye, "in English on a Russian page");
    assert_eq!(asked("Is there a water leak?"), "There is no such device here.", "nobody asked about the tap");

    let sensor = vec![Capability::number("temperature", "°C"), Capability::number("humidity", "%")];
    hub.insert_for_test(device("air-2", "Датчик 2", "climate_sensor", sensor, json!({ "temperature": 22, "humidity": 45 })));
    hub.remove_device("air-k").await.unwrap();
    hub.remove_device("heat-l").await.unwrap();
    for text in [
        "What is the temperature and humidity?",
        "What is the temperature and what is the humidity?",
        "Temperature and humidity",
        "Какая температура и влажность?",
    ] {
        let all = asked(text);
        assert!(all.contains("22°") && all.contains("45 %") && all.find("22°") < all.find("45 %"), "{text}: {all}");
    }
    let sensor = vec![Capability::number("temperature", "°C"), Capability::number("humidity", "%")];
    hub.insert_for_test(device("yard", "Outdoor sensor", "climate_sensor", sensor, json!({ "temperature": 18, "humidity": 82 })));
    let out = asked("What is the temperature and humidity outside?");
    assert!(out.contains("weather") && out.contains("82 %"), "{out}");
    hub.remove_device("yard").await.unwrap();
    let both = asked("Who is home and what is the temperature?");
    assert!(both.contains("Nobody") && both.contains("22°"), "{both}");
}

/// A scene that is called like a goodbye, a goodbye that is a question, and whose watts are meant.
#[tokio::test]
async fn what_is_said_belongs_together() {
    let (hub, engine) = home();
    let asked = |text: &str| heard(&hub, &engine, text, &[]).join(" ");
    let night = json!({ "id": "n", "name": "Good Night", "enabled": true, "triggers": [], "conditions": [],
        "actions": [{ "type": "command", "target": { "scope": "device", "id": "light-l" }, "cap": "on", "value": false }] });
    engine.save(&serde_json::from_value(night).unwrap()).unwrap();
    for text in
        ["Run the Good Night scene", "Run Good Night", "Turn on the Good Night scene", "Turn on Good Night", "Switch on Good Night", "Good night"]
    {
        assert_eq!(asked(text), "run Good Night", "{text}");
    }
    assert_eq!(asked("Don't run Good Night"), "All right, nothing is changed.");
    // "Turn on Cinema", but the kitchen is a room.
    for (id, name) in [("c", "Кино"), ("k", "Kitchen")] {
        let scene = json!({ "id": id, "name": name, "enabled": true, "triggers": [], "conditions": [],
            "actions": [{ "type": "command", "target": { "scope": "device", "id": "tv" }, "cap": "on", "value": true }] });
        engine.save(&serde_json::from_value(scene).unwrap()).unwrap();
    }
    assert_eq!([asked("Включи Кино"), asked("Выключи Кино")].map(|a| a == "run Кино"), [true, false]);
    assert!(!asked("Turn on the kitchen").contains("run"));
    assert_eq!(asked("Start the vacuum good night"), "robot.action=start run Good Night");
    let pot = Capability { writable: true, ..Capability::list("action", "enum", &["water"]) };
    hub.insert_for_test(device("pot", "Flower pot", "planter", vec![pot], json!({})));
    let both = asked("Water the plants I'm leaving");
    assert!(both.contains("pot.") && both.contains("light-s.on=false"), "{both}");
    for text in ["We are leaving, turn off everything except the TV", "We are leaving turn off everything except the TV"] {
        let all = asked(text);
        assert!(all.contains("light-s.on=false") && !all.contains("tv."), "{text}: {all}");
    }
    assert_eq!([asked("Who is leaving"), asked("Кто ушёл")], ["Nobody is at home.", "Дома никого нет."]);

    let add = |id: &str, name: &str, kind: &str, caps: &[(&str, &str)], state: Value| {
        hub.insert_for_test(device(id, name, kind, caps.iter().map(|(c, unit)| Capability::number(c, unit)).collect(), state));
    };
    add("grid", "Main meter", "meter", &[("power", "W"), ("power_export", "W"), ("energy", "kWh")], json!({ "power": 900, "power_export": 0 }));
    add("roof", "Solar panels", "solar", &[("power", "W")], json!({ "power": 300 }));
    assert_eq!(asked("How many watts does the house use?"), "Right now 1200 W.");
    for text in ["How much power does this house use?", "Сколько потребляет этот дом?"] {
        assert_eq!(heard(&hub, &engine, text, &["light-l"]), heard(&hub, &engine, text, &[]), "{text}");
    }
    for text in ["How much power is it using?", "Сколько она потребляет?"] {
        let its = heard(&hub, &engine, text, &["light-l"]).concat();
        assert!(!its.contains("1200") && !its.contains("900"), "the lamp does not measure: {its}");
    }
    assert_eq!(heard(&hub, &engine, "How much power are we using?", &["light-l"]).concat(), "Right now 1200 W.");
    hub.edit("grid", |d| _ = d.state.remove("power")).unwrap();
    assert_eq!(asked("How much power is the house using?"), "Main meter: not reachable.", "nothing sold is not nothing bought");
    hub.edit("grid", |d| _ = d.state.insert("power_export".into(), json!(100))).unwrap();
    assert_eq!(asked("How much power is the house using?"), "Right now 200 W.");

    add("damp", "Датчик 2", "climate_sensor", &[("humidity", "%")], json!({ "humidity": 45 }));
    let each = asked("What is the temperature in the kitchen and the humidity in the living room?");
    assert!(each.contains("Кухня 21.5°") && !each.contains("20°"), "each in its own room: {each}");
}

#[tokio::test]
async fn numbers_with_letters_courtesies_and_another_day() {
    let (hub, engine) = home();
    let told = |text: &str| heard(&hub, &engine, text, &[]).join(" ");
    for (text, want) in [
        ("Выключи свет на 2-м этаже", told("Выключи свет на втором этаже")),
        ("Выключи свет на 2м этаже", told("Выключи свет на втором этаже")),
        ("Turn off the light on the 2nd floor", told("Turn off the light on the second floor")),
        ("Поставь термостат на 23С", told("Поставь термостат на 23 градуса")),
        ("Set the thermostat to 23C", told("Set the thermostat to 23 degrees")),
        ("Set the thermostat at 23c", told("Set the thermostat to 23 degrees")),
        ("Выключи телевизор, спасибо", told("Выключи телевизор")),
        ("Включи телевизор снова", told("Включи телевизор")),
        ("Turn the TV back on", told("Turn the TV on")),
        ("Turn off the TV again, thank you", told("Turn off the TV")),
        ("Какая температура была вчера на кухне?", "Я могу сказать только, как обстоят дела сейчас.".into()),
        ("What was the temperature in the kitchen last night?", "I can only tell what it is like right now.".into()),
        ("Был ли свет включен ночью?", "Я могу сказать только, как обстоят дела сейчас.".into()),
        ("Кто был дома вчера?", "Я могу сказать только, как обстоят дела сейчас.".into()),
        ("What will the temperature and humidity be tomorrow?", "weather+".into()),
    ] {
        assert_eq!(told(text), want, "{text}");
    }
    assert_eq!(told("Выключи свет на 2-м этаже"), "light-s.on=false");
    assert_eq!(told("Set the thermostat to 23C"), "heat-l.target_temperature=23");
    // What is called so is asked about now.
    hub.edit("lamp-l", |d| d.name = "Weekend lamp".into()).unwrap();
    assert_eq!(told("Is the weekend lamp on?"), "Weekend lamp (Гостиная): off.");
}

#[tokio::test]
async fn off_down_and_yes_in_other_words() {
    let (hub, engine) = home();
    let told = |text: &str| heard(&hub, &engine, text, &[]).join(" ");
    for (text, want) in [
        ("Shut off the TV", told("Turn off the TV")),
        ("Shut the TV off", told("Turn off the TV")),
        ("Shut down the TV", told("Turn off the TV")),
        ("Shut off all the lights", told("Turn off all the lights")),
        ("Shut off the water", told("Close the water")),
        ("Put the blinds down", "blind.position=0".into()),
        ("Pull the blinds down", "blind.position=0".into()),
        ("Blinds down", "blind.position=0".into()),
        ("Shut the blinds down", "blind.position=0".into()),
        ("Шторы вниз", "blind.position=0".into()),
        ("Put the blinds down a little", "blind.position=80".into()),
        ("Blinds a bit lower", "blind.position=80".into()),
        ("Put the blinds down by 30 percent", "blind.position=70".into()),
        ("Turn the volume down", told("Quieter")),
    ] {
        assert_eq!(told(text), want, "{text}");
    }
    hub.report("blind", Map::from_iter([("position".into(), json!(0))]));
    for text in ["Put the blinds up", "Put the blinds back up", "Шторы вверх"] {
        assert_eq!(told(text), "blind.position=100", "{text}");
    }
    // A letter behind a number may be a name too.
    hub.edit("lamp-l", |d| d.name = "Lamp 2C".into()).unwrap();
    assert_eq!(told("Turn on lamp 2C"), "lamp-l.on=true");

    let w = |code| words::ALL.iter().find(|w| w.code == code).unwrap();
    let yes = |code, asked: &str, said: &str| agrees(w(code), &split(said), &split(asked));
    for said in ["Да, открывай", "Да, открой дверь", "делай", "давай"] {
        assert!(yes("ru", "Открой дверь", said), "{said}");
    }
    for said in ["Yes, do it", "Yes, go ahead", "go ahead please", "Yes, open it"] {
        assert!(yes("en", "Open the door", said), "{said}");
    }
    assert!(!yes("ru", "Открой дверь", "Да, закрой") && !yes("ru", "Открой дверь", "не делай") && !yes("ru", "Включи всё", "да, выключай"));
    assert!(!yes("en", "Open the door", "don't do it") && !yes("en", "Open the door", "yes, but do it later"));
}

#[tokio::test]
async fn fahrenheit_last_night_and_one_place_outside() {
    let (hub, engine) = home();
    let told = |text: &str| heard(&hub, &engine, text, &[]).join(" ");
    for (text, want) in [
        ("Set the thermostat to 72F", "heat-l.target_temperature=22"),
        ("Set the thermostat to 73 degrees Fahrenheit", "heat-l.target_temperature=23"),
        ("Поставь термостат на 68 градусов по Фаренгейту", "heat-l.target_temperature=20"),
        ("How much electricity did we use last night?", "I can tell that for today, yesterday, a week, a month or a year."),
        ("Сколько воды ушло в среду?", "Это я знаю за сегодня, вчера, неделю, месяц или год."),
        ("How long did the washing machine take yesterday?", "I can only tell what it is like right now."),
    ] {
        assert_eq!(told(text), want, "{text}");
    }
    let now = hub.device("heat-l").unwrap().state["target_temperature"].as_f64().unwrap();
    for (text, by) in
        [("Lower the thermostat by 2°F", -1.), ("Raise the thermostat by 2°F", 1.), ("Lower the thermostat by 2 degrees Fahrenheit", -1.)]
    {
        assert_eq!(told(text), format!("heat-l.target_temperature={}", now + by), "{text}");
    }
    for text in [
        "How much electricity did we use in the last 24 hours?",
        "How much water was used in the last hour?",
        "Сколько электричества ушло за последние 3 часа?",
    ] {
        assert!(told(text).contains("yesterday") || told(text).contains("вчера"), "{text}: {}", told(text));
    }
    assert!(!told("How many kilowatt hours did we use?").contains("yesterday"), "{}", told("How many kilowatt hours did we use?"));
    assert_eq!(told("Turn the thermostat up by 4F"), format!("heat-l.target_temperature={}", now + 2.));

    let add = |id: &str, name: &str, kind: &str, adapter: &str, state: Value| {
        let caps = state.as_object().unwrap().keys().map(|c| Capability::number(c, "°C")).collect();
        hub.insert_for_test(Device { adapter: adapter.into(), ..device(id, name, kind, caps, state) });
    };
    add("yard", "Датчик на улице", "climate_sensor", "mqtt", json!({ "temperature": 8, "humidity": 80 }));
    for text in ["What is the temperature in the kitchen and the humidity outside?", "What is the outdoor humidity and the kitchen temperature?"] {
        let each = told(text);
        assert!(each.contains("Кухня 21.5°") && each.contains("80") && !each.contains("weather"), "{text}: {each}");
    }
    // A made-up station says nothing where a real thermometer hangs, unless somebody plays with it.
    add("show", "Station", "weather", "demo", json!({ "temperature": 6 }));
    let sky = |condition: &str| {
        hub.edit("show", |d| drop(d.state.insert("condition".into(), json!(condition)))).unwrap();
        World::read(&hub, &engine, None).unwrap()
    };
    let en = language(&split("weather"), "en");
    assert_eq!(sky("auto").weather(en, &hub, Some(0)).await, "8°.");
    assert_eq!(sky("snow").weather(en, &hub, Some(0)).await, "6°.");

    // The sensor of a window may be the only thermometer of a room.
    hub.edit("air-k", |d| drop(d.state.remove("temperature"))).unwrap();
    hub.edit("window", |d| {
        d.capabilities.push(Capability::number("temperature", "°C"));
        d.state.insert("temperature".into(), json!(19));
    })
    .unwrap();
    assert_eq!(told("What is the temperature in the kitchen?"), "Кухня 19°.");
}

#[tokio::test]
async fn a_name_said_in_full_lends_its_words_to_nothing_else() {
    let (hub, engine) = home();
    let told = |text: &str| heard(&hub, &engine, text, &[]).join(" ");
    let add = |id: &str, name: &str, kind: &str, state: Value| {
        let caps = state.as_object().unwrap().keys().map(|c| Capability::bool(c).writable()).collect();
        hub.insert_for_test(device(id, name, kind, caps, state));
    };
    add("bias", "Подсветка телевизора", "light", json!({ "on": true }));
    assert_eq!(told("Выключи подсветку телевизора"), "bias.on=false");
    assert_eq!(told("Выключи телевизор"), "tv.on=false");
    for (name, kind) in [("TV light", "light"), ("Гостиная TV light", "light"), ("TV light", "plug")] {
        hub.edit("bias", |d| (d.name, d.kind) = (name.into(), kind.into())).unwrap();
        assert_eq!(told("Turn off the TV light"), "bias.on=false", "{name}, {kind}");
        // What hangs on a socket may be either of the two.
        if kind == "light" {
            assert_eq!(told("Turn off the TV"), "tv.on=false", "{name}");
            assert_eq!(told("Turn off the TV and the TV light"), "tv.on=false bias.on=false", "{name}");
        }
    }

    // The room in its name has a word that says nothing by itself.
    let mut plan = hub.home().unwrap().home;
    plan["levels"][0]["rooms"][1]["name"] = json!("Living room");
    hub.save_home(hub.home().unwrap().rev, plan).unwrap();
    hub.edit("bias", |d| (d.name, d.kind) = ("Living room TV light".into(), "light".into())).unwrap();
    for text in ["Turn off the TV light in the living room", "Turn off the TV light", "Turn off the living room TV light"] {
        assert_eq!(told(text), "bias.on=false", "{text}");
    }

    // The hub makes a switch of the tap in a gas pipe.
    hub.edit("water", |d| d.name = "Water valve".into()).unwrap();
    add("gas", "Gas valve", "switch", json!({ "on": true }));
    for text in ["Close the gas valve", "Close the gas", "Turn off the gas", "Закрой газ", "Перекрой газовый кран"] {
        assert_eq!(told(text), "gas.on=false", "{text}");
    }
    for text in ["Close the water", "Close the water valve", "Turn off the water", "Закрой воду"] {
        assert_eq!(told(text), "water.on=false", "{text}");
    }
    assert!(told("Is the gas valve open?").contains("open"), "{}", told("Is the gas valve open?"));
    assert!(told("Close the valve").contains("Gas valve"), "{}", told("Close the valve"));
    add("detector", "Alarm", "gas_leak", json!({ "gas_leak": false }));
    assert!(told("Is the gas closed?").contains("open"), "{}", told("Is the gas closed?"));
    assert!(!told("Is there a gas leak?").contains("open"), "{}", told("Is there a gas leak?"));
    // One that does not answer is still one of the two.
    hub.edit("water", |d| d.online = false).unwrap();
    assert!(told("Open the valve").contains("Water valve"), "{}", told("Open the valve"));
    hub.edit("water", |d| (d.online, d.name) = (true, "Main water valve".into())).unwrap();
    add("pump", "Water pump", "plug", json!({ "on": true }));
    assert_eq!(told("Turn off the water valve"), "water.on=false");
    assert_eq!(told("Turn off the water pump"), "pump.on=false");
    hub.edit("gas", |d| d.name = "Газовый кран".into()).unwrap();
    for text in ["Закрой газовый кран", "Закрой газ", "Выключи газ", "Close the gas valve"] {
        assert_eq!(told(text), "gas.on=false", "{text}");
    }
    hub.remove_device("gas").await.unwrap();
    assert!(!told("Close the gas valve").contains("water"), "{}", told("Close the gas valve"));
}

#[test]
fn a_dimmer_that_only_tells_how_bright_it_is_is_on_while_it_shines() {
    let lamp = |n: i64| device("knx", "Lamp", "light", vec![Capability::number("brightness", "%").writable()], json!({ "brightness": n }));
    assert_eq!([is_on(&lamp(40)), is_on(&lamp(0))], [true, false]);
}

#[tokio::test]
async fn how_warm_it_is_inside_and_outside() {
    let (hub, engine) = home();
    let told = |text: &str| heard(&hub, &engine, text, &[]).join(" ");
    for text in [
        "What is the temperature in the kitchen and outside?",
        "What is the temperature outside and in the kitchen?",
        "What is the temperature inside and outside?",
        "What is the temperature at home and outside?",
        "Какая температура дома и на улице?",
        "Какая температура на улице и в кухне?",
    ] {
        let each = told(text);
        assert!(each.contains("weather") && (each.contains("21.5") || each.contains("21,5")), "{text}: {each}");
    }
    for text in ["Is it cold inside?", "Is it cold at home?", "Is it cold in the house?"] {
        assert!(!told(text).contains("weather") && told(text).contains("21"), "{text}: {}", told(text));
    }
    for text in ["Is it cold?", "Is it cold outside?", "Is it cold outside the house?", "На улице холодно?"] {
        assert_eq!(told(text), "weather", "{text}");
    }
    let both = told("What is the temperature and humidity inside and outside?");
    assert!(both.contains("21.5") && both.contains("weather"), "{both}");
    let yard = device("fence", "Датчик на улице", "climate_sensor", vec![Capability::number("temperature", "°C")], json!({ "temperature": 4 }));
    hub.insert_for_test(yard);
    for text in ["What is the temperature inside?", "Какая температура дома?", "What is the temperature inside and outside?"] {
        assert!(!told(text).contains("4°") && told(text).contains("21"), "{text}: {}", told(text));
    }
    hub.remove_device("fence").await.unwrap();
    for text in ["What is the temperature outside?", "What is the temperature outside the house?", "Какая температура на улице?"]
    {
        assert!(!told(text).contains("21"), "{text}: {}", told(text));
    }
}
