//! Heat pumps of Lambda, over Modbus TCP: “Modbus-Protokoll”, version 1.2.
//! https://www.lambda-wp.com/fileadmin/userdaten/docs/downloads/regler/1_0_0_Modbusprotokoll_2026.pdf
//! Reading is allowed from the factory, everything is written with function 16. The document names no unit number: the first one
//! is taken, and what is not there is either refused or reads zero.
use super::{modbus::Modbus, *};
use std::ops::RangeInclusive;

const UNIT: u8 = 1;
/// The modules, by the thousands of their registers, how many there may be, and what is read of each.
const PUMP: (u16, u16, &[RangeInclusive<u16>]) = (1000, 5, &[0..=13, 20..=23, 44..=44]);
const TANK: (u16, u16, &[RangeInclusive<u16>]) = (2000, 5, &[0..=3, 7..=7, 50..=50]);
const CIRCUIT: (u16, u16, &[RangeInclusive<u16>]) = (5000, 12, &[0..=4, 6..=6, 51..=52]);
const OUTDOOR: u16 = 2;

/// Protection from frost and the summer leave the rooms alone as well. The first one is written.
const MODES: [(u16, &str); 6] = [(0, "off"), (5, "off"), (6, "off"), (2, "auto"), (3, "heat"), (4, "cool")];
const MODELS: [(u16, &str); 6] = [(1, "EU08L"), (2, "EU10L"), (3, "EU13L"), (4, "EU15L"), (5, "EU20L"), (9, "EU35L")];

fn things(link: &str, r: &HashMap<u16, u16>) -> Vec<Thing> {
    let word = |at: u16| r.get(&at).copied();
    let signed = |at: u16| word(at).map(|v| v as i16 as f64);
    // Zero is what a sensor that is not there would say, too.
    let tenths = |at: u16| signed(at).filter(|v| *v != 0.).map(|v| v / 10.);
    let there = |base: u16, places: &[u16]| places.iter().any(|p| word(base + p).is_some_and(|v| v != 0));
    let n = Capability::number;
    let named = |cap: Capability, name: &str| Capability { name: Some(name.into()), ..cap };
    let target = |min: f64, max: f64| Capability { step: Some(0.5), ..n("target_temperature", "°C").writable().range(min, max) };
    let count = |name: &str, i: u16| if i == 0 { name.to_string() } else { format!("{name} {}", i + 1) };
    let mut out = vec![];

    for (i, at) in (0..PUMP.1).map(|i| (i, PUMP.0 + i * 100)).filter(|(_, at)| there(*at, &[4, 5, 44])) {
        let mut t = Thing::new(format!("{link}:pump{i}"), count("Lambda", i), "heat_pump");
        t.model = word(at + 44).and_then(|v| MODELS.iter().find(|m| m.0 == v)).map(|m| format!("Lambda {}", m.1));
        let hundredths = |p: u16| json!(signed(at + p).map(|v| v / 100.));
        t.says(named(n("supply_temperature", "°C"), "Flow temperature"), hundredths(4));
        t.says(named(n("return_temperature", "°C"), "Return temperature"), hundredths(5));
        t.says(named(n("outdoor_temperature", "°C"), "Outdoor temperature"), json!(signed(OUTDOOR).map(|v| v / 10.)));
        let status = word(at + 2);
        t.says(named(Capability::bool("compressor"), "Compressor"), json!(status.map(|s| matches!(s, 5..=7 | 9 | 10))));
        t.says(named(Capability::bool("defrost"), "Defrosting"), json!(status.map(|s| s == 10)));
        t.says(named(Capability::bool("failure"), "Fault"), json!(word(at).map(|s| s >= 3)));
        let (heat, power) = (signed(at + 11).map(|v| v.abs() * 100.), signed(at + 12));
        t.says(n("power", "W"), json!(power));
        // The document gives its own efficiency no unit, so it is worked out.
        let cop = heat.zip(power).map(|(heat, power)| if power > 0. { (heat / power * 10.).round() / 10. } else { 0. });
        t.says(named(n("cop", ""), "Heat per electricity (COP)"), json!(cop));
        let used = word(at + 20).zip(word(at + 21)).map(|(high, low)| (high as u32) << 16 | low as u32);
        t.says(n("energy", "kWh"), json!(used.map(|wh| wh as f64 / 1000.)));
        out.push(t);
    }
    for (i, at) in (0..CIRCUIT.1).map(|i| (i, CIRCUIT.0 + i * 100)).filter(|(_, at)| there(*at, &[2, 4, 51])) {
        // The pump and the first circuit are one thing for whoever lives there.
        let mut own = Thing::new(format!("{link}:circuit{i}"), count("Heating circuit", i), "thermostat");
        let joined = i == 0 && !out.is_empty();
        let t = if joined { &mut out[0] } else { &mut own };
        let mode = word(at + 6).and_then(|v| MODES.iter().find(|m| m.0 == v)).map(|m| m.1);
        let cap = Capability::list("mode", "enum", &["off", "auto", "heat", "cool"]).writable();
        t.can(cap.clone());
        t.says(cap, json!(mode));
        let keeps = at + if mode == Some("cool") { 52 } else { 51 };
        t.says(target(15., 40.), json!(tenths(keeps)));
        t.says(n("temperature", "°C"), json!(tenths(at + 4)));
        if !joined {
            t.says(named(n("supply_temperature", "°C"), "Flow temperature"), json!(tenths(at + 2)));
        }
        t.config.extend([("mode".into(), json!(at + 6)), ("target_temperature".into(), json!(keeps))]);
        if !joined {
            out.push(own);
        }
    }
    for (i, at) in (0..TANK.1).map(|i| (i, TANK.0 + i * 100)).filter(|(_, at)| there(*at, &[2, 3, 50])) {
        let mut t = Thing::new(format!("{link}:water{i}"), count("Lambda hot water", i), "boiler");
        t.says(n("water_temperature", "°C"), json!(tenths(at + 2)));
        t.says(target(25., 65.), json!(tenths(at + 50)));
        // Either asked for here, or already at it.
        let boost = word(at + 7).map(|v| v == 1 || word(at + 1) == Some(9));
        t.says(named(Capability::bool("hot_water_boost").writable(), "More hot water"), json!(boost));
        t.config.extend([("target_temperature".into(), json!(at + 50)), ("hot_water_boost".into(), json!(at + 7))]);
        out.push(t);
    }
    out
}

/// The register and what to write into it.
fn change(device: &Device, cap: &str, value: &Value) -> Result<(u16, u16)> {
    let at = device.config[cap].as_u64().and_then(|at| u16::try_from(at).ok()).context(GONE)?;
    let new = match cap {
        "mode" => MODES.iter().find(|m| value == m.1).context(GONE)?.0,
        "hot_water_boost" => (value == true).into(),
        _ => {
            // The owner may call the tank something else, but its registers stay.
            let (min, max) = if at >= TANK.0 && at < CIRCUIT.0 { (25., 65.) } else { (15., 40.) };
            (value.as_f64().context(GONE)?.clamp(min, max) * 10.).round() as u16
        }
    };
    Ok((at, new))
}

pub struct Lambda;

#[async_trait]
impl Maker for Lambda {
    fn about(&self) -> About {
        About { id: "lambda", name: "Lambda", cloud: false, kind: "heat_pump", needs: vec![host()], mdns: None }
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        let mut modbus = Modbus::open(link).await?;
        let mut r = modbus.gather(UNIT, 3, [OUTDOOR]).await?;
        for (base, most, parts) in [PUMP, TANK, CIRCUIT] {
            for i in 0..most {
                let some = modbus.gather(UNIT, 3, parts.iter().cloned().flatten().map(|p| base + i * 100 + p)).await;
                // They are numbered without gaps. An answer that was lost says nothing about whether there is one.
                match some? {
                    some if some.values().all(|v| *v == 0) => break,
                    some => r.extend(some),
                }
            }
        }
        let list = things(&link.id, &r);
        ensure!(!list.is_empty(), "The heat pump has no values yet. Try again in a minute.");
        Ok(list)
    }
    async fn command(&self, _: &Client, link: &Link, device: &Device, cap: &str, value: &Value) -> Result<()> {
        let (at, value) = change(device, cap, value)?;
        Modbus::open(link).await?.write16(UNIT, at, value).await
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(30)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::makers::tests::added;

    /// A module with zeros where the test says nothing.
    fn module(base: u16, parts: &[RangeInclusive<u16>], says: &[(u16, i32)]) -> Vec<(u16, u16)> {
        let value = |p: u16| says.iter().find(|s| s.0 == p).map_or(0, |s| s.1 as u16);
        parts.iter().cloned().flatten().map(|p| (base + p, value(p))).collect()
    }

    #[tokio::test]
    async fn a_pump_its_circuits_and_a_tank() {
        let pump = [(2, 7), (3, 1), (4, 3450), (5, 2980), (11, 62), (12, 1550), (20, 1), (21, 34464), (44, 3)];
        let house = [
            vec![(OUTDOOR, -35i16 as u16)],
            module(1000, PUMP.2, &pump),
            module(1100, PUMP.2, &[]),
            module(2000, TANK.2, &[(2, 481), (3, 402), (50, 500)]),
            module(5000, CIRCUIT.2, &[(2, 341), (4, 214), (6, 2), (51, 215), (52, 240)]),
            module(5100, CIRCUIT.2, &[(2, 250), (6, 4), (51, 210), (52, 240)]),
        ];
        let (link, asked) = modbus::tests::fake(1, house.concat()).await;
        let list = Lambda.list(&Client::new(), &link).await.unwrap();
        let short: Vec<_> = list.iter().map(|t| (t.key.as_str(), t.kind.as_str(), Value::Object(t.state.clone()))).collect();
        let pump = json!({"supply_temperature": 34.5, "return_temperature": 29.8, "outdoor_temperature": -3.5, "compressor": true, "defrost": false,
            "failure": false, "power": 1550.0, "cop": 4.0, "energy": 100.0, "mode": "auto", "target_temperature": 21.5, "temperature": 21.4});
        let upstairs = json!({"mode": "cool", "target_temperature": 24.0, "supply_temperature": 25.0});
        let tank = json!({"water_temperature": 48.1, "target_temperature": 50.0, "hot_water_boost": false});
        let expected = [("link:pump0", "heat_pump", pump), ("link:circuit1", "thermostat", upstairs), ("link:water0", "boiler", tank)];
        assert_eq!(short, expected);
        assert_eq!((list[0].model.as_deref(), list[1].name.as_str()), (Some("Lambda EU13L"), "Heating circuit 2"));

        let mut all: Vec<Device> = list.iter().map(added).collect();
        all[2].kind = "other".into();
        for (d, cap, value, wire) in [
            (0, "mode", json!("off"), (16, 5006, 0)),
            (0, "target_temperature", json!(20.5), (16, 5051, 205)),
            (1, "target_temperature", json!(80), (16, 5152, 400)),
            (2, "target_temperature", json!(20), (16, 2050, 250)),
            (2, "target_temperature", json!(55), (16, 2050, 550)),
            (2, "hot_water_boost", json!(true), (16, 2007, 1)),
        ] {
            Lambda.command(&Client::new(), &link, &all[d], cap, &value).await.unwrap();
            assert_eq!(asked.lock().unwrap().last().map(|(f, at, v, _)| (*f, *at, *v)), Some(wire));
        }
        assert!(change(&all[0], "mode", &json!("party")).is_err() && change(&all[0], "hot_water_boost", &json!(true)).is_err());
    }

    #[test]
    fn a_fault_a_defrosting_and_a_mode_of_the_installer() {
        let r = HashMap::from([(1000, 4), (1002, 10), (1004, 2500), (1011, 0), (1012, 0), (5002, 250), (5006, 1)]);
        let list = things("l", &r);
        let state = json!({"supply_temperature": 25.0, "compressor": true, "defrost": true, "failure": true, "power": 0.0, "cop": 0.0});
        assert_eq!((list.len(), Value::Object(list[0].state.clone())), (1, state));
        assert!(list[0].caps.iter().any(|c| c.id == "mode"));
    }
}
