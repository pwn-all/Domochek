//! Anker SOLIX over Modbus TCP: home batteries (Solarbank Max and 4, XE, Power Dock, X1), meters, the smart plug, the V1 charger.
//! “Modbus Protocol” of the X1, of Solarbank and XE, and of the V1 charger, each V1.0.0, https://support.ankersolix.com;
//! https://github.com/anker-charging/ha-anker-solix-modbus (MIT) for the plug and the meters; https://github.com/evcc-io/evcc (MIT) for the
//! order of the registers in the X1, which its document does not mention.
//! Anker says: grid + from the grid, as in the hub; battery + discharging, the other way round.
use super::{
    inverter::{
        COMMON, Inverter,
        Kept::{S32, U16, U32},
        letters, some,
    },
    modbus::Modbus,
    *,
};

const UNIT: u8 = 1;

/// Its text begins with the second letter: “1XH-…”.
fn x1(r: &[u16]) -> bool {
    letters(r).starts_with("1X") || letters(r).starts_with("X1")
}

const BATTERY: Inverter = Inverter {
    id: "anker",
    name: "Anker SOLIX",
    function: 4,
    unit: UNIT,
    tables: &[
        // Its totals are left out: whether they are in 0.01 or 0.1 kWh depends on the firmware. The hub counts from the power.
        some(
            true,
            (10090, 10, x1),
            &[&[
                ("solar", "power", 10183, S32, 1.),
                ("meter", "power", 10644, S32, 1.),
                ("battery", "power", 10008, S32, -1.),
                ("battery", "soc", 10014, U16, 1.),
            ]],
        ),
        some(
            false,
            (10090, 10, |r| !x1(r)),
            &[&[
                ("solar", "power", 10002, S32, 1.),
                // Of inverters that are not Anker's.
                ("solar", "power", 10004, S32, 1.),
                ("solar", "energy", 10018, U32, 0.1),
                ("meter", "power", 10012, S32, 1.),
                ("meter", "energy", 10030, U32, 0.1),
                ("meter", "energy_export", 10034, U32, 0.1),
                ("battery", "power", 10008, S32, -1.),
                ("battery", "soc", 10014, U16, 1.),
                ("battery", "energy", 10262, U32, 0.1),
                ("battery", "energy_export", 10264, U32, 0.1),
            ]],
        ),
        // The X1 has its meter at the same place, with the halves the other way round.
        some(
            false,
            (10090, 10, |r| !x1(r)),
            &[&[("meter", "power", 10644, S32, 1.), ("meter", "energy", 10656, U32, 0.1), ("meter", "energy_export", 10664, U32, 0.1)]],
        ),
    ],
    ..COMMON
};

/// Its document does not say which half of a number comes first, but the greatest current, which is never above 32 A, shows it.
/// Without that: read the wrong way round, every number here is absurdly large.
fn number(two: &[u16], most: &[u16]) -> Option<f64> {
    let [a, b] = *two else { return None };
    let whole = |high: u16, low: u16| (high as u32) << 16 | low as u32;
    Some(match most {
        [1..=32, 0] => whole(b, a),
        [0, 1..=32] => whole(a, b),
        _ => whole(a, b).min(whole(b, a)),
    } as f64)
}

/// `now` are the registers from 20068 to 20097.
fn charger(serial: &str, most: &[u16], now: &[u16], limit: Option<&u16>) -> Thing {
    let mut t = Thing::new(serial, "Anker SOLIX V1", "ev_charger");
    t.model = Some("SOLIX V1 Smart EV Charger".into());
    t.config.insert("charger".into(), json!(true));
    let (status, on) = match now.get(29) {
        Some(0) => (json!("idle"), Value::Null),
        Some(1 | 5 | 6) => (json!("ready"), Value::Null),
        Some(2) => (json!("charging"), json!(true)),
        Some(3) => (json!("paused"), json!(false)),
        // The car does not want any more.
        Some(4) => (json!("ready"), json!(true)),
        Some(7) => (json!("idle"), json!(false)),
        Some(8) => (json!("error"), Value::Null),
        _ => (Value::Null, Value::Null),
    };
    t.says(Capability::list("status", "enum", &["idle", "ready", "charging", "paused", "error"]), status);
    // Charging is started and stopped by an order; only some states tell which one was the last.
    t.can(Capability::bool("on").writable());
    t.says(Capability::bool("on").writable(), on);
    t.says(Capability::number("power", "W"), json!(now.get(..2).and_then(|n| number(n, most))));
    // It counts one charge at a time, and the hub adds them up.
    t.says(Capability::number("energy", "kWh"), json!(now.get(16..18).and_then(|n| number(n, most)).map(|wh| wh / 1000.)));
    let most = number(most, most).filter(|a| (6. ..=32.).contains(a)).unwrap_or(16.);
    let amps = Capability { name: Some("Current limit".into()), step: Some(1.), ..Capability::number("current_limit", "A") };
    t.says(amps.writable().range(6., most), json!(limit.map(|a| *a as f64 / 10.)));
    t
}

/// `now` are the registers from 30029 to 30037.
fn plug(serial: &str, now: &[u16]) -> Thing {
    let mut t = Thing::new(serial, "Anker SOLIX plug", "plug");
    t.model = Some("SOLIX Smart Plug".into());
    let n = |at: usize, by: f64| json!(now.get(at).filter(|v| **v != u16::MAX).map(|v| *v as f64 / by));
    t.says(Capability::bool("on").writable(), json!(now.first().filter(|v| **v < 2).map(|v| *v == 1)));
    t.says(Capability::number("power", "W"), n(1, 10.));
    t.says(Capability::number("voltage", "V"), n(2, 10.));
    t.says(Capability::number("current", "A"), n(3, 100.));
    let wh = now.get(4..6).map(|w| (w[0] as u32) << 16 | w[1] as u32).filter(|v| *v != u32::MAX);
    t.says(Capability::number("energy", "kWh"), json!(wh.map(|v| v as f64 / 1000.)));
    t.says(Capability::number("temperature", "°C"), json!(now.get(8).map(|v| *v as i16 as f64 / 10.).filter(|c| c.abs() < 150.)));
    t
}

/// The register and what to write into it.
fn change(kind: &str, cap: &str, value: &Value) -> Result<(u16, u16)> {
    let on = value == true;
    Ok(match (kind, cap) {
        ("plug", "on") => (30047, on.into()),
        ("ev_charger", "on") => (21000, if on { 1 } else { 2 }),
        ("ev_charger", "current_limit") => (21001, (value.as_f64().context(GONE)?.clamp(6., 32.) * 10.) as u16),
        _ => bail!(GONE),
    })
}

/// What a charger or a plug says; anything else refuses to answer or has no serial number there.
async fn single(link: &Link, kind: &str) -> Result<Vec<Thing>> {
    let mut modbus = Modbus::open(link).await?;
    let serial = letters(&modbus.registers(UNIT, 4, if kind == "plug" { 30005 } else { 20011 }, 12).await?);
    ensure!(!serial.is_empty(), GONE);
    if kind == "plug" {
        return Ok(vec![plug(&serial, &modbus.registers(UNIT, 4, 30029, 9).await?)]);
    }
    let most = lacking(modbus.registers(UNIT, 4, 20039, 2).await)?;
    let now = modbus.registers(UNIT, 4, 20068, 30).await?;
    let limit = lacking(modbus.read(UNIT, 21001, 1).await)?;
    Ok(vec![charger(&serial, &most, &now, limit.first())])
}

pub struct Anker;

#[async_trait]
impl Maker for Anker {
    fn about(&self) -> About {
        let service = Some("_anker_power._udp.local.");
        About { id: "anker", name: "Anker SOLIX", cloud: false, kind: "battery", needs: vec![host()], mdns: service }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        for kind in ["ev_charger", "plug"] {
            if let Ok(list) = single(link, kind).await {
                return Ok(list);
            }
        }
        BATTERY.list(http, link).await
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        // Batteries have a place in the table, chargers and plugs a serial number.
        if devices.iter().any(|d| d.config["table"].is_number()) { BATTERY.read(http, link, devices).await } else { self.list(http, link).await }
    }
    async fn command(&self, _: &Client, link: &Link, device: &Device, cap: &str, value: &Value) -> Result<()> {
        // The owner may have given the device another kind.
        let kind =
            if device.config["charger"] == true || device.capabilities.iter().any(|c| c.id == "current_limit") { "ev_charger" } else { "plug" };
        let (at, value) = change(kind, cap, value)?;
        Modbus::open(link).await?.write(UNIT, at, value).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::makers::tests::added;

    type Said = Vec<(String, Value)>;
    async fn read(registers: Vec<(u16, u16)>) -> (Said, Vec<Thing>, Link, modbus::tests::Asked) {
        let (link, asked) = modbus::tests::fake(1, registers).await;
        let list = Anker.list(&Client::new(), &link).await.unwrap();
        (list.iter().map(|t| (t.key.clone(), Value::Object(t.state.clone()))).collect(), list, link, asked)
    }
    /// The high half first.
    fn two(at: u16, v: i32) -> [(u16, u16); 2] {
        [(at, (v >> 16) as u16), (at + 1, v as u16)]
    }
    fn text(at: u16, len: u16, text: &str) -> impl Iterator<Item = (u16, u16)> {
        let mut bytes = text.as_bytes().to_vec();
        bytes.resize(2 * len as usize, 0);
        (at..).zip(bytes.chunks(2).map(|b| u16::from_be_bytes([b[0], b[1]])).collect::<Vec<_>>())
    }

    #[tokio::test]
    async fn a_battery_gives_and_an_x1_takes() {
        let values =
            [(10002, 1200), (10004, 300), (10008, 850), (10012, -2350), (10018, 12345), (10030, 100), (10034, 999), (10262, 505), (10264, 404)];
        let registers = values.into_iter().flat_map(|(at, v)| two(at, v)).chain([(10014, 71)]).collect();
        let (said, list, link, _) = read(registers).await;
        let battery = json!({"power": -850.0, "soc": 71.0, "energy": 50.5, "energy_export": 40.4});
        assert_eq!(said[0], ("link:solar".into(), json!({"power": 1500.0, "energy": 1234.5})));
        assert_eq!(said[1], ("link:meter".into(), json!({"power": -2350.0, "energy": 10.0, "energy_export": 99.9})));
        assert_eq!(said[2], ("link:battery".into(), battery));
        let again = Anker.read(&Client::new(), &link, &[added(&list[2])]).await.unwrap();
        assert_eq!(again[2].state, list[2].state);

        // The low half first, and what other models have elsewhere is not looked at.
        let x1 = [(10183, 4100), (10644, -70000), (10008, -3000), (10002, 5), (10018, 77), (10656, 1234), (10664, 9)];
        let registers = x1.into_iter().flat_map(|(at, v)| [(at, v as u16), (at + 1, (v >> 16) as u16)]);
        let (said, ..) = read(registers.chain([(10014, 40)]).chain(text(10090, 10, "1XH-K5S-")).collect()).await;
        assert_eq!(said[0].1, json!({"power": 4100.0}));
        assert_eq!(said[1].1, json!({"power": -70000.0}));
        assert_eq!(said[2].1, json!({"power": 3000.0, "soc": 40.0}));
    }

    #[tokio::test]
    async fn a_charger_and_a_plug_are_read_and_told() {
        let mut registers: Vec<_> = (20068..20098).map(|at| (at, 0)).chain(text(20011, 12, "AEV0123456789")).chain(two(20039, 32)).collect();
        registers.extend(two(20068, 7300).into_iter().chain(two(20084, 12500)).chain([(20097, 2), (21001, 160)]));
        let (said, list, link, asked) = read(registers).await;
        let state = json!({"status": "charging", "on": true, "power": 7300.0, "energy": 12.5, "current_limit": 16.0});
        assert_eq!(said, [("AEV0123456789".into(), state)]);
        assert!(list[0].caps.iter().any(|c| c.id == "current_limit" && c.max == Some(32.)));
        let d = added(&list[0]);
        Anker.command(&Client::new(), &link, &d, "on", &json!(false)).await.unwrap();
        Anker.command(&Client::new(), &link, &d, "current_limit", &json!(10)).await.unwrap();
        let last = |n: usize| asked.lock().unwrap().iter().rev().take(n).map(|(f, at, v, _)| (*f, *at, *v)).collect::<Vec<_>>();
        assert_eq!(last(2), [(6, 21001, 100), (6, 21000, 2)]);

        let now = [1, 455, 2301, 20, 0, 6789, 0, 0, 312];
        let (said, list, link, asked) = read((30029..).zip(now).chain(text(30005, 12, "APL42")).collect()).await;
        let state = json!({"on": true, "power": 45.5, "voltage": 230.1, "current": 0.2, "energy": 6.789, "temperature": 31.2});
        assert_eq!(said, [("APL42".into(), state)]);
        Anker.command(&Client::new(), &link, &added(&list[0]), "on", &json!(false)).await.unwrap();
        assert_eq!(asked.lock().unwrap().last().map(|(f, at, v, _)| (*f, *at, *v)), Some((6, 30047, 0)));
    }

    #[test]
    fn every_state_of_a_charger_and_the_order_of_its_halves() {
        for (code, status, on) in [
            (0, json!("idle"), None),
            (1, json!("ready"), None),
            (5, json!("ready"), None),
            (6, json!("ready"), None),
            (2, json!("charging"), Some(true)),
            (3, json!("paused"), Some(false)),
            (4, json!("ready"), Some(true)),
            (7, json!("idle"), Some(false)),
            (8, json!("error"), None),
            (99, Value::Null, None),
        ] {
            let mut now = [0; 30];
            now[29] = code;
            let t = charger("S", &[0, 32], &now, None);
            assert_eq!((t.state.get("status").cloned().unwrap_or_default(), t.state.get("on").and_then(Value::as_bool)), (status, on), "{code}");
        }
        assert_eq!(
            (number(&[7300, 0], &[32, 0]), number(&[0, 7300], &[0, 32]), number(&[0, 7300], &[9, 9]), number(&[1], &[0, 32])),
            (Some(7300.), Some(7300.), Some(7300.), None)
        );
        assert!(change("plug", "current_limit", &json!(10)).is_err());
    }
}
