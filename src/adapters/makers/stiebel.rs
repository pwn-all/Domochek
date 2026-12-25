//! Heat pumps of Stiebel Eltron and Tecalor behind an Internet Service Gateway (ISG), over Modbus TCP: “Modbus TCP/IP software extension for
//! Internet Service Gateway”, document 9095300000D. https://github.com/ThyMYthOS/python-stiebel-eltron (MIT) says which numbers mean
//! a sensor that is not there, and that the controller 551 is spoken to like a WPM.
use super::{modbus::Modbus, *};

const UNIT: u8 = 1;

/// Where a controller keeps things, by the numbers of the document. The numbers on the wire are smaller by one.
struct Pump {
    /// Temperatures and humidities of the room, the best one first.
    rooms: &'static [u16],
    humidity: &'static [u16],
    outdoor: u16,
    flow: u16,
    tank: u16,
    status: u16,
    /// The bit of the status that says that the compressor runs.
    runs: u16,
    fault: u16,
    /// What the heating and the hot water used: kWh, and the MWh in the register after it.
    used: [u16; 2],
    mode: u16,
    modes: &'static [(u16, &'static str)],
    /// The temperatures to keep: in comfort, in eco mode, and in the tank.
    comfort: u16,
    eco: u16,
    water: u16,
    hottest: f64,
}

const WPM: Pump = Pump {
    rooms: &[584, 503, 501],
    humidity: &[586, 505],
    outdoor: 507,
    flow: 515,
    tank: 522,
    status: 2501,
    runs: 6,
    fault: 2504,
    used: [3512, 3515],
    mode: 1501,
    // 5 makes hot water only, 1 not even that. The first one is written.
    modes: &[(5, "off"), (1, "off"), (2, "auto"), (3, "comfort"), (4, "eco")],
    comfort: 1502,
    eco: 1503,
    water: 1510,
    hottest: 60.,
};
/// Heat pumps with ventilation: LWZ and LWA.
const LWZ: Pump = Pump {
    rooms: &[1],
    humidity: &[3],
    outdoor: 7,
    flow: 12,
    tank: 16,
    status: 2001,
    runs: 1,
    fault: 2002,
    used: [3023, 3026],
    mode: 1001,
    modes: &[(5, "off"), (1, "off"), (11, "auto"), (3, "comfort"), (4, "eco")],
    comfort: 1002,
    eco: 1003,
    water: 1012,
    hottest: 55.,
};

fn pump(controller: u64) -> Result<Pump> {
    Ok(match controller {
        390 | 391 | 449 | 551 => WPM,
        103 | 104 => LWZ,
        _ => bail!("The hub does not know the controller of this heat pump yet."),
    })
}

/// `r` by the numbers of the document.
fn things(link: &str, controller: u64, r: &HashMap<u16, u16>) -> Result<Vec<Thing>> {
    let p = pump(controller)?;
    let word = |at: u16| r.get(&at).copied().filter(|v| *v != 0x8000);
    // −40 and less stand for a sensor that is not there.
    let tenths = |at: u16| word(at).map(|v| v as i16 as f64 / 10.).filter(|v| *v > -40.);
    let first = |all: &[u16]| json!(all.iter().find_map(|at| tenths(*at)));
    let used = |at: u16| json!(word(at).zip(word(at + 1)).map(|(kwh, mwh)| kwh as f64 + mwh as f64 * 1000.).filter(|e| *e > 0.));
    let n = Capability::number;
    let target = |max: f64| Capability { step: Some(0.5), ..n("target_temperature", "°C").writable().range(10., max) };

    let mut heat = Thing::new(format!("{link}:heating"), "Stiebel Eltron heating", "heat_pump");
    let mode = word(p.mode).and_then(|v| p.modes.iter().find(|m| m.0 == v)).map(|m| m.1);
    heat.says(Capability::list("mode", "enum", &["off", "auto", "comfort", "eco"]).writable(), json!(mode));
    let keeps = if mode == Some("eco") { p.eco } else { p.comfort };
    heat.says(target(30.), json!(tenths(keeps)));
    heat.says(n("temperature", "°C"), first(p.rooms));
    heat.says(n("humidity", "%"), first(p.humidity));
    let named = |cap: Capability, name: &str| Capability { name: Some(name.into()), ..cap };
    heat.says(named(n("outdoor_temperature", "°C"), "Outdoor temperature"), json!(tenths(p.outdoor)));
    heat.says(named(n("supply_temperature", "°C"), "Flow temperature"), json!(tenths(p.flow)));
    let status = word(p.status).map(|bits| match word(p.fault) {
        Some(1) => "error",
        _ if bits >> p.runs & 1 == 1 => "running",
        _ => "idle",
    });
    heat.says(Capability::list("status", "enum", &["idle", "running", "error"]), json!(status));
    heat.says(named(Capability::bool("compressor"), "Compressor"), json!(word(p.status).map(|bits| bits >> p.runs & 1 == 1)));
    heat.says(named(Capability::bool("failure"), "Fault"), json!(word(p.fault).map(|v| v == 1)));
    heat.says(n("energy", "kWh"), used(p.used[0]));

    let mut water = Thing::new(format!("{link}:water"), "Stiebel Eltron hot water", "boiler");
    water.says(n("water_temperature", "°C"), json!(tenths(p.tank)));
    water.says(target(p.hottest), json!(tenths(p.water)));
    water.says(n("energy", "kWh"), used(p.used[1]));

    let mut out = vec![heat, water];
    for (t, target) in out.iter_mut().zip([keeps, p.water]) {
        t.config.extend([("controller".into(), json!(controller)), ("target".into(), json!(target))]);
    }
    out.retain(|t| !t.state.is_empty());
    Ok(out)
}

/// The register, by its number in the document, and what to write into it.
fn change(device: &Device, cap: &str, value: &Value) -> Result<(u16, u16)> {
    let p = pump(device.config["controller"].as_u64().unwrap_or_default())?;
    Ok(match cap {
        "mode" => (p.mode, p.modes.iter().find(|m| value == m.1).context(GONE)?.0),
        "target_temperature" => {
            let at = [p.comfort, p.eco, p.water].into_iter().find(|at| device.config["target"] == *at).context(GONE)?;
            let most = if at == p.water { p.hottest } else { 30. };
            (at, (value.as_f64().context(GONE)?.clamp(10., most) * 10.).round() as u16)
        }
        _ => bail!(GONE),
    })
}

pub struct Stiebel;

#[async_trait]
impl Maker for Stiebel {
    fn about(&self) -> About {
        About { id: "stiebel", name: "Stiebel Eltron", cloud: false, kind: "heat_pump", needs: vec![host()], mdns: None }
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        let mut modbus = Modbus::open(link).await?;
        let controller = modbus.registers(UNIT, 4, 5001, 1).await?[0] as u64;
        let p = pump(controller)?;
        let measured = [p.outdoor, p.flow, p.tank, p.status, p.fault, p.used[0], p.used[0] + 1, p.used[1], p.used[1] + 1];
        let measured = measured.iter().chain(p.rooms).chain(p.humidity).map(|at| at - 1);
        let mut r = modbus.gather(UNIT, 4, measured).await?;
        r.extend(modbus.gather(UNIT, 3, [p.mode, p.comfort, p.eco, p.water].map(|at| at - 1)).await?);
        let list = things(&link.id, controller, &r.into_iter().map(|(at, v)| (at + 1, v)).collect())?;
        ensure!(!list.is_empty(), "The heat pump has no values yet. Try again in a minute.");
        Ok(list)
    }
    async fn command(&self, _: &Client, link: &Link, device: &Device, cap: &str, value: &Value) -> Result<()> {
        let (at, value) = change(device, cap, value)?;
        Modbus::open(link).await?.write(UNIT, at - 1, value).await
    }
    fn every(&self, _: usize) -> Duration {
        // Nothing here changes quickly, and the gateway is a small computer.
        Duration::from_secs(30)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::makers::tests::added;

    #[tokio::test]
    async fn a_heat_pump_is_read_and_set() {
        let measured = [(506, -35i16 as u16), (514, 342), (521, 487), (500, 0x8000), (502, 0xfe70), (583, 214), (585, 0x8000), (504, 455)];
        let more = [(2500, 1 << 6 | 1 << 4), (2503, 0), (3511, 640), (3512, 7), (3514, 0x8000), (3515, 1), (5001, 390)];
        let (link, asked) = modbus::tests::fake(1, [(1500, 4), (1501, 215), (1502, 190), (1509, 500)].into_iter().chain(measured).chain(more)).await;
        let list = Stiebel.list(&Client::new(), &link).await.unwrap();
        let heat = json!({"mode": "eco", "target_temperature": 19.0, "temperature": 21.4, "humidity": 45.5, "outdoor_temperature": -3.5,
            "supply_temperature": 34.2, "status": "running", "compressor": true, "failure": false, "energy": 7640.0});
        assert_eq!((list[0].key.as_str(), list[0].kind.as_str(), Value::Object(list[0].state.clone())), ("link:heating", "heat_pump", heat));
        assert_eq!(
            (list[1].key.as_str(), list[1].kind.as_str(), Value::Object(list[1].state.clone())),
            ("link:water", "boiler", json!({"water_temperature": 48.7, "target_temperature": 50.0}))
        );

        // In eco mode the temperature of the eco mode is set, and “off” still leaves hot water.
        let (heat, water) = (added(&list[0]), added(&list[1]));
        for (d, cap, value, wire) in [
            (&heat, "target_temperature", json!(18.5), (6, 1502, 185)),
            (&heat, "mode", json!("off"), (6, 1500, 5)),
            (&water, "target_temperature", json!(80), (6, 1509, 600)),
        ] {
            Stiebel.command(&Client::new(), &link, d, cap, &value).await.unwrap();
            assert_eq!(asked.lock().unwrap().last().map(|(f, at, v, _)| (*f, *at, *v)), Some(wire));
        }
        assert!(change(&heat, "mode", &json!("party")).is_err());
    }

    #[test]
    fn a_pump_with_ventilation_keeps_things_elsewhere() {
        let r = HashMap::from([
            (1, 223),
            (3, 480),
            (7, -600i16 as u16),
            (16, 512),
            (1001, 11),
            (1002, 210),
            (2001, 1 << 1),
            (2002, 1),
            (3023, 12),
            (3024, 3),
        ]);
        let list = things("l", 104, &r).unwrap();
        let heat = json!({"mode": "auto", "target_temperature": 21.0, "temperature": 22.3, "humidity": 48.0, "status": "error", "compressor": true, "failure": true,
            "energy": 3012.0});
        assert_eq!(Value::Object(list[0].state.clone()), heat);
        assert_eq!(change(&added(&list[0]), "mode", &json!("auto")).unwrap(), (1001, 11));
        assert!(things("l", 7, &r).is_err());
    }
}
