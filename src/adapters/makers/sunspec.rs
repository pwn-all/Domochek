//! SunSpec over Modbus TCP, spoken by solar inverters, meters and batteries of many makers: https://github.com/sunspec/models
//! What a SolarEdge battery does stands in registers of its own: https://github.com/evcc-io/evcc (MIT) and
//! https://github.com/WillCodeForCats/solaredge-modbus-multi (Apache-2.0); its power is + while it is charged, as in the hub.
use super::{
    inverter::{
        Kept::{F32, U64},
        number,
    },
    modbus::Modbus,
    *,
};

const NOBODY: &str = "No SunSpec device answers. Switch on Modbus TCP in the inverter and check the unit number.";

pub struct SunSpec;

/// The registers of the battery in a SolarEdge inverter, in the list of models under this number.
// shortcut: only the first of two batteries, the second one is at 0xe274; give it a key of its own when somebody has two
const STORAGE: u16 = 0xe174;

/// Unit number, first register and how many of them belong to one model.
type Place = (u8, u16, u16);

/// The registers of one model from its number on, so that offsets are those of the published tables. Every value may be
/// marked as “not implemented”.
struct Model(Vec<u16>);

impl Model {
    fn u16(&self, at: usize) -> Option<f64> {
        self.0.get(at).filter(|v| **v != 0xffff).map(|v| *v as f64)
    }
    fn i16(&self, at: usize) -> Option<f64> {
        self.0.get(at).map(|v| *v as i16).filter(|v| *v != i16::MIN).map(f64::from)
    }
    fn u32(&self, at: usize) -> Option<u32> {
        Some((*self.0.get(at)? as u32) << 16 | *self.0.get(at + 1)? as u32)
    }
    /// A counter; zero means that nothing is counted.
    fn acc32(&self, at: usize) -> Option<f64> {
        self.u32(at).filter(|v| *v != 0).map(f64::from)
    }
    fn f32(&self, at: usize) -> Option<f64> {
        self.u32(at).map(f32::from_bits).filter(|v| v.is_finite()).map(f64::from)
    }
    /// raw × 10^(the scale factor at `sf`)
    fn scaled(&self, raw: Option<f64>, sf: usize) -> Option<f64> {
        let sf = self.i16(sf).filter(|sf| sf.abs() <= 10.)? as i32;
        // Dividing keeps 12.3 from becoming 12.300000000000001.
        Some(if sf < 0 { raw? / 10f64.powi(-sf) } else { raw? * 10f64.powi(sf) })
    }
    fn text(&self, at: usize, len: usize) -> Option<String> {
        let bytes: Vec<u8> = self.0.get(at..at + len)?.iter().flat_map(|r| r.to_be_bytes()).take_while(|b| *b != 0).collect();
        let text = String::from_utf8_lossy(&bytes).trim().to_string();
        (!text.is_empty()).then_some(text)
    }
}

/// The first common model is the one of the inverter; its meter may bear another name.
fn solaredge(models: &[(Place, Model)]) -> bool {
    models.iter().find(|(_, m)| m.0[0] == 1).and_then(|(_, m)| m.text(2, 16)).is_some_and(|maker| maker.starts_with("SolarEdge"))
}

/// What the models of one unit are. Each device in it begins with a common model that names it.
fn things(link: &str, models: &[(Place, Model)]) -> Vec<Thing> {
    let commons = || models.iter().filter(|(_, m)| m.0[0] == 1);
    // SolarEdge counts what goes into the grid as positive.
    let reversed = solaredge(models);
    let mut out: Vec<(Thing, Vec<Place>)> = vec![];
    let mut who = None;
    for (place, m) in models {
        let kind = match m.0[0] {
            1 => {
                who = Some((place, m));
                continue;
            }
            101..=103 | 111..=113 => "solar",
            201..=204 => "meter",
            124 | 713 | 802 | STORAGE => "battery",
            _ => continue,
        };
        let text = |at, len| who.and_then(|(_, w)| w.text(at, len));
        let key = format!("{}:{kind}", text(50, 16).unwrap_or(link.into()));
        let i = out.iter().position(|(t, _)| t.key == key).unwrap_or_else(|| {
            let name = [text(2, 16), text(18, 16)].into_iter().flatten().collect::<Vec<_>>().join(" ");
            let mut t = Thing::new(key, if name.is_empty() { "SunSpec".into() } else { name }, kind);
            t.model = text(18, 16);
            let mut places: Vec<Place> = commons().next().map(|(p, _)| *p).into_iter().chain(who.map(|(p, _)| *p)).collect();
            places.dedup();
            out.push((t, places));
            out.len() - 1
        });
        let (t, places) = &mut out[i];
        places.push(*place);
        // The same thing may be told twice, as whole numbers and as fractions: the first one counts.
        let mut says = |cap: Capability, value: Value| {
            if t.state.get(&cap.id).is_none_or(Value::is_null) {
                t.says(cap, value)
            }
        };
        let kwh = |wh: Option<f64>| json!(wh.map(|v| v / 1000.));
        match m.0[0] {
            id @ (101..=103 | 111..=113) => {
                let (power, energy, state) = match id {
                    101..=103 => (m.scaled(m.i16(14), 15), m.scaled(m.acc32(24), 26), m.u16(38)),
                    _ => (m.f32(22), m.f32(32), m.u16(48)),
                };
                let status = match state.unwrap_or_default() as u16 {
                    1 | 2 | 3 | 8 => json!("idle"),
                    4..=6 => json!("running"),
                    7 => json!("error"),
                    _ => Value::Null,
                };
                // An inverter that sleeps may have no value for its power, and the last one of the evening must not stay.
                let power = power.or((status == "idle").then_some(0.));
                says(Capability::number("power", "W"), json!(power));
                says(Capability::number("energy", "kWh"), kwh(energy));
                says(Capability::list("status", "enum", &["idle", "running", "error"]), status);
            }
            201..=204 => {
                let power = m.scaled(m.i16(18), 22).map(|w| if reversed { 0. - w } else { w });
                says(Capability::number("power", "W"), json!(power));
                says(Capability::number("energy", "kWh"), kwh(m.scaled(m.acc32(46), 54)));
                says(Capability::number("energy_export", "kWh"), kwh(m.scaled(m.acc32(38), 54)));
            }
            STORAGE => {
                let r = (STORAGE..).zip(m.0[2..].iter().copied()).collect();
                let one = |at, kept| number(&r, true, at, kept);
                says(Capability::number("soc", "%"), json!(one(0xe184, F32).map(f64::round).filter(|p| (0. ..=100.).contains(p))));
                says(Capability::number("power", "W"), json!(one(STORAGE, F32).map(f64::round)));
                says(Capability::number("energy", "kWh"), kwh(one(0xe17a, U64).filter(|wh| *wh > 0.)));
                says(Capability::number("energy_export", "kWh"), kwh(one(0xe176, U64).filter(|wh| *wh > 0.)));
            }
            id => {
                let (soc, state) = match id {
                    124 => (m.scaled(m.u16(8), 22), m.u16(11)),
                    802 => (m.scaled(m.u16(11), 56), m.u16(16)),
                    _ => (m.scaled(m.u16(4), 8), None),
                };
                let status = match state.unwrap_or_default() as u16 {
                    3 => json!("discharging"),
                    4 => json!("charging"),
                    1 | 2 | 5 | 6 => json!("idle"),
                    _ => Value::Null,
                };
                // The model does not say which way its power is counted, its state does.
                let power = m.scaled(m.i16(47), 63).filter(|_| id == 802).and_then(|w| match status.as_str()? {
                    "charging" => Some(w.abs()),
                    "discharging" => Some(-w.abs()),
                    _ => Some(0.),
                });
                says(Capability::number("soc", "%"), json!(soc.filter(|p| (0. ..=100.).contains(p))));
                says(Capability::number("power", "W"), json!(power));
                says(Capability::list("status", "enum", &["idle", "charging", "discharging"]), status);
            }
        }
    }
    // The battery hangs on the inverter's own direct current: what the inverter gives out comes partly from it, and what it takes in
    // is sun as well. So the total of the inverter is no yield, and its watts are summed up instead.
    let stores: Vec<_> = out
        .iter()
        .filter_map(|(t, at)| {
            let sun = t.key.strip_suffix(":battery")?.to_string() + ":solar";
            Some((sun, t.state.contains_key("soc"), t.state.get("power").and_then(Value::as_f64), at.clone()))
        })
        // The others never tell the power of the battery.
        .filter(|(.., at)| models.iter().any(|(p, m)| [802, STORAGE].contains(&m.0[0]) && at.contains(p)))
        .collect();
    // Hybrid inverters have the battery model without a battery, too.
    out.retain(|(t, _)| !t.silent() && (t.kind != "battery" || t.state.contains_key("soc")));
    for (key, there, stored, at) in stores {
        let Some((sun, places)) = out.iter_mut().find(|(t, _)| t.key == key) else { continue };
        places.extend(at.iter().filter(|p| !places.contains(p)).cloned().collect::<Vec<_>>());
        // Some leave out which way it goes, are testing or do not know the charge right now: then the inverter keeps its own numbers. It is
        // asked again all the same.
        if !there || models.iter().any(|(p, m)| m.0[0] == 802 && !m.u16(16).is_some_and(|s| (1. ..=6.).contains(&s)) && at.contains(p)) {
            continue;
        }
        let given = sun.state.get("power").and_then(Value::as_f64);
        sun.knows(Capability::number("power", "W"), json!(given.zip(stored).map(|(given, stored)| (given + stored).max(0.))));
        sun.caps.retain(|c| c.id != "energy");
        sun.state.insert("energy".into(), Value::Null);
    }
    let placed = |(mut t, places): (Thing, Vec<Place>)| {
        t.config.insert("places".into(), json!(places));
        t
    };
    out.into_iter().map(placed).collect()
}

/// Finds the models of one unit that `things` understands.
async fn walk(modbus: &mut Modbus, unit: u8) -> Result<Vec<Place>> {
    let mut at = None;
    for base in [40000, 0, 50000] {
        if modbus.read(unit, base, 2).await.is_ok_and(|said| said == [0x5375, 0x6e53]) {
            at = Some(base + 2);
            break;
        }
    }
    let mut at: u16 = at.context(NOBODY)?;
    let mut places = vec![];
    for _ in 0..64 {
        // Number and length one by one: some devices have no length for the end of the list.
        let id = match modbus.read(unit, at, 1).await {
            Err(e) if e.is::<modbus::Refused>() => break,
            said => said?[0],
        };
        if id == 0xffff {
            break;
        }
        let len = modbus.read(unit, at.saturating_add(1), 1).await?[0];
        if (id, len) == (0, 0) {
            break;
        }
        if matches!(id, 1 | 101..=103 | 111..=113 | 124 | 201..=204 | 713 | 802) {
            // One question gets at most 125 registers, and nothing further away is of interest.
            places.push((unit, at, len.saturating_add(2).min(125)));
        }
        let Some(next) = at.checked_add(2).and_then(|at| at.checked_add(len)) else { break };
        at = next;
    }
    Ok(places)
}

async fn fetch(modbus: &mut Modbus, places: Vec<Place>) -> Result<Vec<(Place, Model)>> {
    let mut models = vec![];
    for (unit, at, count) in places {
        let said = modbus.read(unit, at, count).await?;
        // Registers outside of the models get the head of one.
        models.push(((unit, at, count), Model(if at == STORAGE { [&[STORAGE, count], &said[..]].concat() } else { said })));
    }
    Ok(models)
}

#[async_trait]
impl Maker for SunSpec {
    fn about(&self) -> About {
        // Several, because a meter may answer under a number of its own at the address of the inverter.
        let unit = Need { optional: true, ..ask("unit", "Unit number, or several with commas (1 if empty)") };
        About { id: "sunspec", name: "SunSpec Modbus", cloud: false, kind: "solar", needs: vec![host(), unit], mdns: None }
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        let units = match link.get("unit") {
            "" => vec![1],
            typed => typed
                .split(',')
                .map(|u| u.trim().parse().ok().filter(|u| *u > 0))
                .collect::<Option<Vec<u8>>>()
                .context("Enter unit numbers from 1 to 255 with commas between them.")?,
        };
        let mut modbus = Modbus::open(link).await?;
        let (mut out, mut trouble) = (vec![], None);
        for unit in units {
            let models = async {
                let places = walk(&mut modbus, unit).await?;
                let mut models = fetch(&mut modbus, places).await?;
                if solaredge(&models) {
                    // Next to the name of the inverter, not to that of its meter.
                    let storage = lacking(fetch(&mut modbus, vec![(unit, STORAGE, 18)]).await)?;
                    models.splice(1..1, storage);
                }
                Ok(models)
            };
            match models.await {
                Ok(models) => out.extend(things(&link.id, &models)),
                Err(e) => trouble = Some(e),
            }
        }
        match trouble {
            Some(e) if out.is_empty() => Err(e),
            _ => Ok(out),
        }
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let mut out = vec![];
        let mut modbus = Modbus::open(link).await?;
        for d in devices {
            let places = serde_json::from_value(d.config["places"].clone()).unwrap_or_default();
            let Ok(models) = fetch(&mut modbus, places).await else { break };
            out.extend(things(&link.id, &models).into_iter().find(|t| t.key == d.key));
        }
        drop(modbus);
        // After an update of the inverter the models may be elsewhere.
        if out.len() < devices.len() { self.list(http, link).await } else { Ok(out) }
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!(GONE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A model of this length with some of its registers; the others are “not implemented”.
    fn model(id: u16, len: u16, set: &[(usize, u16)]) -> Vec<u16> {
        let mut m = vec![0xffff; len as usize + 2];
        (m[0], m[1]) = (id, len);
        set.iter().for_each(|(at, v)| m[*at] = *v);
        m
    }
    fn common(maker: &str, name: &str, serial: &str) -> Vec<u16> {
        let mut m = vec![0; 68];
        (m[0], m[1]) = (1, 66);
        for (at, text) in [(2, maker), (18, name), (50, serial)] {
            for (i, two) in text.as_bytes().chunks(2).enumerate() {
                m[at + i] = u16::from_be_bytes([two[0], *two.get(1).unwrap_or(&0)]);
            }
        }
        m
    }
    fn neg(v: i16) -> u16 {
        v as u16
    }

    #[tokio::test]
    async fn the_battery_of_a_solaredge_inverter() {
        let list =
            [vec![0x5375, 0x6e53], common("SolarEdge", "SE8K", "7E99"), model(103, 50, &[(14, 5000), (15, 0), (38, 4)]), vec![0xffff]].concat();
        // The low half first.
        let float = |at: u16, v: f32| [(at, v.to_bits() as u16), (at + 1, (v.to_bits() >> 16) as u16)];
        let battery = |power, charge| {
            let mut r: HashMap<u16, u16> = (STORAGE..STORAGE + 18).map(|at| (at, 0)).collect();
            r.extend(float(STORAGE, power).into_iter().chain(float(0xe184, charge)).chain([(0xe176, 5000), (0xe17a, 4464), (0xe17b, 1)]));
            (40000..).zip(list.clone()).chain(r).collect::<Vec<_>>()
        };
        let http = Client::new();
        let (link, _) = modbus::tests::fake(1, battery(-1499.7, 62.4)).await;
        let found = SunSpec.list(&http, &link).await.unwrap();
        let t = found.iter().find(|t| t.key == "7E99:battery").unwrap();
        let state = json!({"soc": 62.0, "power": -1500.0, "energy": 70.0, "energy_export": 5.0});
        assert_eq!((t.name.as_str(), Value::Object(t.state.clone())), ("SolarEdge SE8K", state));
        let again = SunSpec.read(&http, &link, &[crate::adapters::makers::tests::added(t)]).await.unwrap();
        assert_eq!((again.len(), &again[0].state), (1, &t.state));
        // 1500 of the 5000 W come from the battery, now and later. The version before did not know that it had to ask for it.
        let sun = found.iter().find(|t| t.key == "7E99:solar").unwrap();
        assert_eq!((&sun.state["power"], &sun.state["energy"], sun.caps.iter().any(|c| c.id == "energy")), (&json!(3500.0), &Value::Null, false));
        let mut d = crate::adapters::makers::tests::added(sun);
        assert_eq!(SunSpec.read(&http, &link, &[d.clone()]).await.unwrap()[0].state, sun.state);
        d.config = json!({"models": [[1, 40002, 68], [1, 40070, 52]]});
        let again = SunSpec.read(&http, &link, &[d]).await.unwrap();
        assert_eq!(again.iter().find(|t| t.key == "7E99:solar").unwrap().state, sun.state);
        // For a moment it does not say what the battery does: then nobody knows about the sun, and it is asked again.
        let (link, _) = modbus::tests::fake(1, battery(f32::MIN, 62.4)).await;
        let found = SunSpec.list(&http, &link).await.unwrap();
        let dim = found.iter().find(|t| t.key == "7E99:solar").unwrap();
        assert_eq!((&dim.state["power"], dim.caps.iter().any(|c| c.id == "energy"), &dim.config), (&Value::Null, false, &sun.config));
        // Without a battery there are numbers that mean nothing.
        let (link, _) = modbus::tests::fake(1, battery(f32::MIN, f32::MIN)).await;
        assert_eq!(SunSpec.list(&http, &link).await.unwrap().iter().map(|t| t.key.as_str()).collect::<Vec<_>>(), ["7E99:solar"]);
    }

    #[tokio::test]
    async fn a_hybrid_inverter_and_its_meter() {
        let inverter = model(103, 50, &[(14, 3214), (15, neg(-1)), (24, 1), (25, 0x86a0), (26, 1), (38, 4)]);
        let storage = model(124, 24, &[(8, 5550), (11, 3), (22, neg(-2))]);
        let grid = [(18, neg(-512)), (22, 0), (38, 0), (39, 5000), (46, 1), (47, 0), (54, 0)];
        let list = [
            vec![0x5375, 0x6e53],
            common("SolarEdge", "SE5K", "7E1234"),
            inverter,
            model(120, 26, &[]),
            storage,
            common("WattNode", "WNC-3Y", "4001"),
            model(203, 105, &grid),
            // The end of the list, without a length.
            vec![0xffff],
        ]
        .concat();
        let registers = list.into_iter().enumerate().map(|(i, v)| (40000 + i as u16, v));
        let (mut link, asked) = modbus::tests::fake(3, registers).await;
        let http = Client::new();
        assert_eq!(SunSpec.list(&http, &link).await.unwrap_err().to_string(), NOBODY);
        link.answers.insert("unit".into(), json!("3, 9"));
        let list = SunSpec.list(&http, &link).await.unwrap();
        let said: Vec<_> = list.iter().map(|t| (t.key.as_str(), t.name.as_str(), t.kind.as_str(), Value::Object(t.state.clone()))).collect();
        assert_eq!(
            said,
            [
                ("7E1234:solar", "SolarEdge SE5K", "solar", json!({"power": 321.4, "energy": 1000.0, "status": "running"})),
                ("7E1234:battery", "SolarEdge SE5K", "battery", json!({"soc": 55.5, "status": "discharging"})),
                ("4001:meter", "WattNode WNC-3Y", "meter", json!({"power": 512.0, "energy": 65.536, "energy_export": 5.0})),
            ]
        );

        // Later only the registers of the added devices are read; the sign of the meter stays.
        let device = |t: &Thing| {
            let d = json!({"id": "d", "name": "", "kind": t.kind, "adapter": "sunspec", "key": t.key, "config": t.config, "capabilities": []});
            serde_json::from_value::<Device>(d).unwrap()
        };
        let mut meter = device(&list[2]);
        asked.lock().unwrap().clear();
        let again = SunSpec.read(&http, &link, &[meter.clone()]).await.unwrap();
        assert_eq!((again.len(), &again[0].state, asked.lock().unwrap().len()), (1, &list[2].state, 3));
        // What was moved is found again.
        meter.config = json!({"places": [[3, 40000, 68]]});
        assert!(SunSpec.read(&http, &link, &[meter]).await.unwrap().iter().any(|t| t.key == "4001:meter"));
    }

    #[test]
    fn fractions_batteries_and_missing_values() {
        let of = |models: Vec<Vec<u16>>| {
            let models: Vec<_> = models.into_iter().enumerate().map(|(i, m)| ((1, i as u16, m.len() as u16), Model(m))).collect();
            things("link", &models)
        };
        let float = |at: usize, v: f32| [(at, (v.to_bits() >> 16) as u16), (at + 1, v.to_bits() as u16)];
        let values = [&float(22, 1500.5)[..], &float(32, 2_000_000.)].concat();
        let t = of(vec![common("Fronius", "Symo", ""), model(113, 60, &values)]).remove(0);
        assert_eq!((t.key.as_str(), Value::Object(t.state)), ("link:solar", json!({"power": 1500.5, "energy": 2000.0, "status": null})));

        let bank = |state| model(802, 62, &[(11, 80), (56, 0), (16, state), (47, 1200), (63, 0)]);
        let power = |state| of(vec![bank(state)]).remove(0).state["power"].clone();
        assert_eq!((power(3), power(4), power(6)), (json!(-1200.0), json!(1200.0), json!(0.0)));
        // A battery that never says which way it goes leaves the inverter its own numbers.
        let own = |state| of(vec![model(113, 60, &values), bank(state)]).remove(0).state;
        assert_eq!((own(4)["power"].clone(), own(4)["energy"].clone()), (json!(2700.5), Value::Null));
        assert_eq!((own(0xffff)["power"].clone(), own(0xffff)["energy"].clone()), (json!(1500.5), json!(2000.0)));
        let asked = |state| of(vec![model(113, 60, &values), bank(state)]).remove(0).config["places"].clone();
        assert_eq!(asked(0xffff), asked(4), "it may have been silent for a moment");
        assert_eq!(own(7)["power"], 1500.5, "it is testing");
        let unsure = model(802, 62, &[(56, 0), (16, 4), (47, 1200), (63, 0)]);
        let mut sun = of(vec![model(113, 60, &values), unsure]);
        assert_eq!((sun.len(), sun.remove(0).config["places"].clone()), (1, asked(4)), "it does not know its charge for a moment");

        // Asleep: no value for the power, and no battery behind the battery model.
        let night = model(101, 50, &[(14, 0x8000), (15, 0), (24, 0), (25, 0), (38, 2)]);
        let list = of(vec![night, model(124, 24, &[(11, 1)]), model(203, 20, &[]), vec![802, 0]]);
        assert_eq!((list.len(), Value::Object(list[0].state.clone())), (1, json!({"power": 0.0, "status": "idle"})));
    }
}
