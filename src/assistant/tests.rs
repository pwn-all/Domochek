use super::*;
use crate::{adapters::demo::Demo, db::Db};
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
    hub.insert_for_test(device("light-s", "Ночник", "light", lamp(), json!({ "on": true, "brightness": 20 })));
    let engine = Engine::new(hub.clone());
    let evening = json!({ "id": "a", "name": "Кино", "enabled": true, "triggers": [], "conditions": [],
        "actions": [{ "type": "command", "target": { "scope": "device", "id": "light-l" }, "cap": "on", "value": false }] });
    engine.save(&serde_json::from_value(evening).unwrap()).unwrap();
    let dinner = json!({ "id": "d", "name": "Ужин", "enabled": true, "triggers": [], "conditions": [],
        "actions": [{ "type": "command", "target": { "scope": "device", "id": "oven" }, "cap": "action", "value": "start" }] });
    engine.save(&serde_json::from_value(dinner).unwrap()).unwrap();
    (hub, engine)
}

/// Orders as "device.cap=value", otherwise what is answered.
fn heard(hub: &Hub, engine: &Engine, text: &str, about: &[&str]) -> Vec<String> {
    let said = split(text);
    let w = language(&said, "ru");
    let home = World::read(hub, engine, None).unwrap();
    let (mut place, mut about, mut out) = (vec![], about.iter().map(|s| s.to_string()).collect::<Vec<_>>(), vec![]);
    for part in clauses(w, &said) {
        match home.decide(w, &part, &about, &mut place) {
            Outcome::Do(orders, _) => {
                about = orders.iter().map(|o| o.id.clone()).collect();
                let mark = |o: &Order| if home.is_grave(o) { "?" } else { "" };
                out.extend(orders.iter().map(|o| format!("{}.{}={}{}", o.id, o.cap, o.value, mark(o)).replace('"', "")));
            }
            Outcome::Say(text, _) => out.push(text),
            Outcome::Run(a) => out.push(format!("run {}", a.name)),
            Outcome::Ask(text, choices, _) => out.push(format!("{text} {}", choices.join("|"))),
            Outcome::Weather => out.push("weather".into()),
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
        ("Свари кофе", "coffee.action=start"),
        ("запусти пылесос", "robot.action=start"),
        ("верни пылесос на базу", "robot.action=dock"),
        ("Открой входную дверь", "door.lock=false?"),
        ("Открой ворота", "gate.action=open?"),
        ("Закрой ворота", "gate.action=close"),
        ("включи духовку", "oven.action=start?"),
        ("Включи свет на кухне и выключи телевизор", "light-k.on=true tv.on=false"),
        ("выключи свет в гостиной, закрой шторы", "light-l.on=false lamp-l.on=false blind.position=0"),
        ("Turn off the lights on the first floor", "light-k.on=false light-b.on=false light-l.on=false lamp-l.on=false"),
        ("выключи свет на втором этаже", "light-s.on=false"),
        ("dim the light in the living room", "light-l.brightness=30"),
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
    hub.report("gas", json!({ "gas_leak": true }).as_object().unwrap().clone());
    assert_eq!(asked("нет ли утечки газа?"), "Тревога: Датчик.");
    assert_eq!(asked("is there a gas leak"), "Alarm: Датчик.");
    assert_eq!(asked("где включена посудомойка"), "Такого устройства там нет.", "what is not there is not “off”");
    hub.report("window", json!({ "contact": false }).as_object().unwrap().clone());
    assert_eq!(asked("Всё ли закрыто?"), "Всё закрыто.");
    hub.set_online("window", false);
    assert_eq!(asked("Всё ли закрыто?"), "Окно (Кухня): нет связи.", "a window that keeps silent is not a shut one");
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
        ("выключи розетку на кухне", "Что именно? Вытяжка|Розетка холодильника"),
        ("включи чайник", "Такого устройства там нет."),
        ("включи дрындулет", "lost"),
        ("не включай свет на кухне", "Хорошо"),
        ("выключи свет через десять минут", "Я выполняю команды сразу"),
        ("включай каждый вечер свет на кухне", "Я выполняю команды сразу"),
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
    assert_eq!(heard(&hub, &engine, "сделай ярче", &["light-l"]), ["light-l.brightness=70"], "what was talked about");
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
    // Neither the question mark nor the name of an automation gets round the yes.
    assert!(hear("a", "The gate open?").await.choices.is_empty(), "a question is no order");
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
}

#[tokio::test]
async fn what_was_used_and_what_is_felt() {
    let (hub, engine) = home();
    let day = |ago: u64| {
        let noon = (chrono::Local::now().date_naive() - chrono::Days::new(ago)).and_hms_opt(0, 0, 0).unwrap();
        noon.and_local_timezone(chrono::Local).unwrap().timestamp()
    };
    for (t, id, cap, n, cost) in [
        (day(0), "plug-k", "energy", 1.5, 0.45),
        (day(1), "plug-k", "energy", 3., 0.9),
        (day(0), "meter-w", "water", 0.24, 1.),
        (day(9), "meter-w", "water", 2., 8.),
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
        ("Сколько воды сегодня?", "", "Сегодня: 240 л, 1 EUR."),
        ("Сколько воды ушло за месяц?", "", "За месяц: 2,2 м³, 9 EUR."),
        ("How much water did we use today?", "", "Today: 240 L, 1 EUR."),
        ("Сколько газа за месяц?", "", "Таких показаний дома нет. Добавьте датчик."),
        ("Вода открыта?", "", "Кран: открыто."),
    ] {
        assert_eq!(heard(&hub, &engine, text, &[about]), [want], "{text}");
    }
    let cold = heard(&hub, &engine, "Мне холодно", &["light-k"]).join(" ");
    assert!(!cold.contains("light-k") && !cold.contains("lost"), "being cold is not about the lamp that was talked about: {cold}");
}
