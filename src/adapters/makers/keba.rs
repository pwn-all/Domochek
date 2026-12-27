//! KEBA KeContact P30 over Modbus TCP:
//! https://a.storyblok.com/f/40131/x/44932c2bc8/kecontactp30modbustcp_pgen.pdf
use super::{modbus::Modbus, *};
use tokio::time::{Instant, sleep_until};

const UNIT: u8 = 255;

/// When a charger was last asked and last told something, and whether the hub has allowed it to charge.
#[derive(Default)]
struct Line {
    asked: Option<Instant>,
    told: Option<Instant>,
    on: Option<bool>,
}

pub struct Keba {
    /// The charger wants more than 0.5 s between questions and more than 5 s between orders.
    pauses: (Duration, Duration),
    // shortcut: all chargers wait for each other, one lock per address when a home has more than a few
    lines: tokio::sync::Mutex<HashMap<String, Line>>,
}
impl Default for Keba {
    fn default() -> Self {
        Self { pauses: (Duration::from_millis(550), Duration::from_millis(5100)), lines: Default::default() }
    }
}

async fn rest(since: Option<Instant>, pause: Duration) {
    if let Some(t) = since {
        sleep_until(t + pause).await;
    }
}

impl Keba {
    /// The values that start at these registers, two registers each, and what the hub last said about charging.
    async fn ask<const N: usize>(&self, link: &Link, registers: [u16; N]) -> Result<([u32; N], Option<bool>)> {
        let mut lines = self.lines.lock().await;
        let line = lines.entry(link.get("host").into()).or_default();
        let mut modbus = Modbus::open(link).await?;
        let mut out = [0; N];
        for (out, at) in out.iter_mut().zip(registers) {
            rest(line.asked, self.pauses.0).await;
            let said = modbus.read(UNIT, at, 2).await;
            line.asked = Some(Instant::now());
            let said = said?;
            *out = (said[0] as u32) << 16 | said[1] as u32;
        }
        // It charges, so somebody else has allowed it since the hub forbade it, and that lasts when the car is full. Right after an order it
        // only has not come to an end yet.
        let settled = line.on.is_none() || line.told.is_none_or(|t| t.elapsed() > 3 * self.pauses.1);
        if registers[0] == 1000 && matches!(out[0], 2 | 3) && settled {
            line.on = Some(true);
        }
        Ok((out, line.on))
    }
}

fn thing(link: &Link, [state, power, energy, limit]: [u32; 4], told: Option<bool>) -> Thing {
    let mut t = Thing::new(link.get("serial"), "KEBA P30", "ev_charger");
    t.model = Some("KeContact P30".into());
    let status = match state {
        0 | 1 => json!("idle"),
        2 => json!("ready"),
        3 => json!("charging"),
        4 => json!("error"),
        5 => json!("paused"),
        _ => Value::Null,
    };
    t.says(Capability::list("status", "enum", &["idle", "ready", "charging", "paused", "error"]), status);
    // Whether it may charge can be set but not read: what it does says it, or else the last order.
    let on = Capability::bool("on").writable();
    t.can(on.clone());
    t.says(on, json!(told));
    t.says(Capability::number("power", "W"), power as f64 / 1000.);
    t.says(Capability::number("energy", "kWh"), energy as f64 / 10_000.);
    let most = link.get("limit").parse::<f64>().unwrap_or(63_000.) / 1000.;
    let amps = Capability { name: Some("Current limit".into()), step: Some(1.), ..Capability::number("current_limit", "A") };
    t.says(amps.writable().range(6., most.clamp(6., 63.)), limit as f64 / 1000.);
    t
}

/// The register and what to write into it.
fn change(cap: &str, value: &Value) -> Result<(u16, u16)> {
    Ok(match cap {
        "on" => (5014, (value == true).into()),
        "current_limit" => (5004, (value.as_f64().context(GONE)?.clamp(6., 63.) * 1000.) as u16),
        _ => bail!(GONE),
    })
}

#[async_trait]
impl Maker for Keba {
    fn about(&self) -> About {
        About { id: "keba", name: "KEBA P30", cloud: false, kind: "ev_charger", needs: vec![host()], mdns: None }
    }
    async fn connect(&self, _: &Client, link: &Link) -> Result<Step> {
        let ([serial, limit], _) = self.ask(link, [1014, 1110]).await?;
        Ok(Step::Done(Map::from_iter([("serial".into(), json!(serial.to_string())), ("limit".into(), json!(limit.to_string()))])))
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        let (said, told) = self.ask(link, [1000, 1020, 1036, 1100]).await?;
        Ok(vec![thing(link, said, told)])
    }
    async fn command(&self, _: &Client, link: &Link, _: &Device, cap: &str, value: &Value) -> Result<()> {
        let (at, value) = change(cap, value)?;
        let mut lines = self.lines.lock().await;
        let line = lines.entry(link.get("host").into()).or_default();
        rest(line.told, self.pauses.1).await;
        rest(line.asked, self.pauses.0).await;
        let said = Modbus::open(link).await?.write(UNIT, at, value).await;
        line.told = Some(Instant::now());
        line.asked = line.told;
        said?;
        if at == 5014 {
            line.on = Some(value == 1);
        }
        Ok(())
    }
    fn tells(&self) -> Option<&'static str> {
        Some("serial")
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(10)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_charger_is_read_and_told_with_pauses() {
        let two = |at: u16, v: u32| [(at, (v >> 16) as u16), (at + 1, v as u16)];
        let values = [(1000, 5), (1014, 15017355), (1020, 7_360_000), (1036, 1_523_000), (1100, 16_000), (1110, 32_000)];
        let (mut link, asked) = modbus::tests::fake(255, values.into_iter().flat_map(|(at, v)| two(at, v))).await;
        let keba = Keba { pauses: (Duration::from_millis(30), Duration::from_millis(150)), ..Default::default() };
        let http = Client::new();
        let Step::Done(keys) = keba.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys = keys;
        let t = keba.list(&http, &link).await.unwrap().remove(0);
        assert_eq!(t.key, "15017355");
        assert_eq!(Value::Object(t.state.clone()), json!({"status": "paused", "power": 7360.0, "energy": 152.3, "current_limit": 16.0}));
        assert!(t.caps.iter().any(|c| c.id == "on" && c.writable) && t.caps.iter().any(|c| c.id == "current_limit" && c.max == Some(32.)));

        let d = json!({"id": "d", "name": "", "kind": "", "adapter": "keba", "capabilities": []});
        let d: Device = serde_json::from_value(d).unwrap();
        keba.command(&http, &link, &d, "on", &json!(false)).await.unwrap();
        keba.command(&http, &link, &d, "current_limit", &json!(10)).await.unwrap();
        assert_eq!(keba.list(&http, &link).await.unwrap()[0].state["on"], false, "the state does not tell, the last order does");
        let asked = asked.lock().unwrap();
        assert_eq!(asked[6..8].iter().map(|(f, at, v, _)| (*f, *at, *v)).collect::<Vec<_>>(), [(6, 5014, 0), (6, 5004, 10_000)]);
        assert!(asked.windows(2).all(|w| w[1].3 - w[0].3 >= Duration::from_millis(30)));
        assert!(asked[7].3 - asked[6].3 >= Duration::from_millis(150));
    }

    #[tokio::test]
    async fn whoever_lets_it_charge_again_is_believed() {
        let two = |at: u16, v: u32| [(at, (v >> 16) as u16), (at + 1, v as u16)];
        let (link, _) = modbus::tests::fake(255, [1000, 1020, 1036, 1100].into_iter().flat_map(|at| two(at, 3))).await;
        let keba = Keba { pauses: Default::default(), ..Default::default() };
        keba.lines.lock().await.insert(link.get("host").into(), Line { on: Some(false), ..Default::default() });
        keba.list(&Client::new(), &link).await.unwrap();
        assert_eq!(keba.lines.lock().await[link.get("host")].on, Some(true));
        // The car takes a while to stop.
        let keba = Keba { pauses: (Duration::ZERO, Duration::from_secs(5)), ..Default::default() };
        keba.lines.lock().await.insert(link.get("host").into(), Line { on: Some(false), told: Some(Instant::now()), ..Default::default() });
        assert_eq!(keba.list(&Client::new(), &link).await.unwrap()[0].state["on"], false);
    }

    #[test]
    fn every_state_of_a_charger() {
        let link = Link::default();
        for (code, status) in
            [(0, Some("idle")), (1, Some("idle")), (2, Some("ready")), (3, Some("charging")), (4, Some("error")), (5, Some("paused")), (9, None)]
        {
            assert_eq!(thing(&link, [code, 0, 0, 0], None).state.get("status").and_then(Value::as_str), status, "{code}");
        }
        assert_eq!((change("on", &json!(true)).unwrap(), change("current_limit", &json!(99)).unwrap()), ((5014, 1), (5004, 63_000)));
        assert!(change("dance", &json!(1)).is_err() && change("current_limit", &json!("much")).is_err());
    }
}
