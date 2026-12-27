//! Victron GX devices (Venus OS) over Modbus TCP, the registers of the whole system:
//! https://github.com/victronenergy/dbus_modbustcp/blob/master/attributes.csv
use super::{modbus::Modbus, *};

pub struct Victron;

const SYSTEM: u8 = 100;
/// First register and count: PV on AC, grid by phase, battery, PV on DC.
const BLOCKS: [(u16, u16); 4] = [(808, 6), (820, 3), (840, 5), (850, 1)];

fn things(link: &str, [ac, grid, battery, dc]: &[Vec<u16>; 4]) -> Vec<Thing> {
    // The largest number there is stands for no value.
    let positive = |v: &u16| (*v != u16::MAX).then_some(*v as f64);
    let signed = |v: &u16| (*v as i16 != i16::MAX).then_some(*v as i16 as f64);
    let sum = |list: Vec<f64>| (!list.is_empty()).then(|| list.iter().sum::<f64>());
    let one = |i: usize, scale: f64| json!(battery.get(i).and_then(signed).map(|v| v / scale));
    // The notes give no serial number here, and there is one GX device behind an address.
    let new = |kind: &str, name: &str| Thing::new(format!("{link}:{kind}"), name, kind);
    let power = || Capability::number("power", "W");

    let mut sun = new("solar", "Victron solar");
    sun.says(power(), json!(sum(ac.iter().chain(dc).filter_map(positive).collect())));
    let mut meter = new("meter", "Victron grid");
    meter.says(power(), json!(sum(grid.iter().filter_map(signed).collect())));
    let mut b = new("battery", "Victron battery");
    if let Some(soc) = battery.get(3).filter(|v| **v <= 100) {
        b.says(Capability::number("soc", "%"), *soc);
        b.says(power(), one(2, 1.));
        b.says(Capability::number("voltage", "V"), json!(battery.first().and_then(positive).map(|v| v / 10.)));
        b.says(Capability::number("current", "A"), one(1, 10.));
        const STATUS: [&str; 3] = ["idle", "charging", "discharging"];
        b.says(Capability::list("status", "enum", &STATUS), json!(battery.get(4).and_then(|s| STATUS.get(*s as usize))));
    }
    [sun, meter, b].into_iter().filter(|t| !t.state.is_empty()).collect()
}

#[async_trait]
impl Maker for Victron {
    fn about(&self) -> About {
        About { id: "victron", name: "Victron", cloud: false, kind: "battery", needs: vec![host()], mdns: None }
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        let mut modbus = Modbus::open(link).await?;
        let mut blocks: [Vec<u16>; 4] = Default::default();
        for (block, (at, count)) in blocks.iter_mut().zip(BLOCKS) {
            *block = match modbus.read(SYSTEM, at, count).await {
                // What this home does not have.
                Err(e) if e.is::<modbus::Refused>() => vec![],
                said => said?,
            };
        }
        let list = things(&link.id, &blocks);
        ensure!(!list.is_empty(), "The device has no values yet. Is this the address of the GX device?");
        Ok(list)
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!(GONE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sun_grid_and_battery() {
        let neg = |v: i16| v as u16;
        let ac = [(808, 700), (809, 0xffff), (810, 0xffff), (811, 0xffff), (812, 0xffff), (813, 0xffff)];
        let grid = [(820, neg(-900)), (821, 100), (822, 0x7fff)];
        let battery = [(840, 523), (841, neg(-105)), (842, neg(-549)), (843, 76), (844, 2)];
        let (link, _) = modbus::tests::fake(100, [&ac[..], &grid, &battery].concat()).await;
        let list = Victron.list(&Client::new(), &link).await.unwrap();
        let said: Vec<_> = list.iter().map(|t| (t.key.as_str(), Value::Object(t.state.clone()))).collect();
        let battery = json!({"soc": 76, "power": -549.0, "voltage": 52.3, "current": -10.5, "status": "discharging"});
        assert_eq!(said, [("link:solar", json!({"power": 700.0})), ("link:meter", json!({"power": -800.0})), ("link:battery", battery)]);
        // It does not tell its power any more: the last one must not flow for ever.
        let quiet = things("link", &[vec![], vec![], vec![523, 0, 0x7fff, 76, 0], vec![]]).remove(0);
        assert!(matches!(&news(&list[2], &quiet)[..], [Change::Says { state, .. }] if state.get("power") == Some(&Value::Null)));
    }
}
