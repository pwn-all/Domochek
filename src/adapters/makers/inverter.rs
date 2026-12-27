//! Solar inverters with a battery and a meter behind one address, over Modbus TCP. A maker is a table of registers.
//!
//! In the hub power is + from the grid and + into the battery. What the registers say, and where they come from (evcc:
//! https://github.com/evcc-io/evcc, MIT):
//! - Huawei: grid + into the grid, battery + charging. “Solar Inverter Modbus Interface Definitions” V3.0 and issue 05; evcc.
//! - Sungrow: grid + into the grid (hybrids), + from the grid (string inverters); the battery has a size and a direction.
//!   “Communication Protocol of Residential Hybrid Inverter” V1.1.11; evcc; https://github.com/mkaiser/Sungrow-SHx-Inverter-Modbus-Home-Assistant
//! - Growatt: a register of its own for each direction. “Inverter Modbus RTU Protocol II” V1.39; evcc; https://github.com/0xAHA/Growatt_ModbusTCP
//! - GoodWe: grid + into the grid, battery + discharging. evcc; https://github.com/marcelblijleven/goodwe
//! - Solis: grid + into the grid; the battery has a size and a direction. “RS485 MODBUS Protocol” for hybrid inverters; evcc.
//! - Deye, Sunsynk: grid + from the grid, battery + discharging. evcc; https://github.com/kellerza/sunsynk
//! - Sigenergy: grid + from the grid, battery + charging. evcc; https://github.com/TypQxQ/Sigenergy-Local-Modbus
//! - Fox ESS: grid + into the grid, battery + discharging. evcc; https://github.com/nathanmarlor/foxess_modbus
//! - SMA: a register of its own for each direction. “SMA Modbus general” for the way numbers are kept; evcc; openWB; forum.iobroker.net/topic/85957
//! - Eastron: + from the grid. The Modbus document of the SDM630.
use super::{modbus::Modbus, *};
use Kept::*;

const EMPTY: &str = "The device has no values yet. Is Modbus TCP on, and is the unit number right?";

/// How a number is kept in the registers.
#[derive(Clone, Copy)]
pub enum Kept {
    U16,
    S16,
    U32,
    S32,
    /// U32 whose upper half is not the next register but the one after it.
    Apart,
    /// S32 whose negative side belongs to the register of the other direction.
    Up,
    U64,
    F32,
    /// How much, S32 with or without a sign; the register 33135 says which way.
    Solis,
    /// How much, in one register with or without a sign; the flow of energy (13000) and the current (13020) say which way.
    Sungrow,
}

/// Kind of the thing, capability, first register, what is in it, and the factor to the unit and the sign of the hub.
/// Rows for the same value are added up: several strings, or one register for each direction.
type Row = (&'static str, &'static str, u16, Kept, f64);

/// The first register, how many, and what must be in them.
type Fits = (u16, u16, fn(&[u16]) -> bool);

pub struct Table {
    /// Registers to look at first where another series has other things at the same place; an empty list if there are none.
    pub fits: Option<Fits>,
    /// Numbers of two and more registers begin with the low one.
    pub low_first: bool,
    pub rows: &'static [&'static [Row]],
}

impl Table {
    fn rows(&self) -> impl Iterator<Item = &'static Row> {
        self.rows.iter().flat_map(|some| some.iter())
    }
}

pub struct Inverter {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: &'static str,
    /// 3 for holding registers, 4 for input registers.
    pub function: u8,
    pub unit: u8,
    /// How long it wants to be left alone after it was connected, in ms.
    pub rest: u64,
    /// One for each series; the first that counts energy is the right one.
    pub tables: &'static [Table],
}

pub type Registers = HashMap<u16, u16>;

/// The letters in some registers, whether there are one or two in each.
pub fn letters(r: &[u16]) -> String {
    r.iter().flat_map(|r| r.to_be_bytes()).filter(u8::is_ascii_graphic).map(char::from).collect()
}

fn places((_, _, at, kept, _): &Row) -> Vec<u16> {
    let row = |n: u16| (0..n).map(|i| at + i);
    match kept {
        U16 | S16 => row(1).collect(),
        U32 | S32 | Up | F32 => row(2).collect(),
        U64 => row(4).collect(),
        Apart => vec![*at, at + 2],
        Solis => row(2).chain([33135]).collect(),
        Sungrow => row(1).chain([13000, 13020]).collect(),
    }
}

/// `None` if it was not told or if the device marks it as missing.
pub fn number(r: &Registers, low_first: bool, at: u16, kept: Kept) -> Option<f64> {
    let words = |n: u16| (0..n).try_fold(0u64, |sum, i| Some(sum << 16 | *r.get(&(at + if low_first { n - 1 - i } else { i }))? as u64));
    let s16 = |v: u16| Some(v as i16).filter(|v| !matches!(*v, i16::MIN | i16::MAX)).map(f64::from);
    let s32 = || words(2).map(|v| v as i32).filter(|v| !matches!(*v, i32::MIN | i32::MAX)).map(f64::from);
    match kept {
        U16 => words(1).filter(|v| *v != 0xffff).map(|v| v as f64),
        S16 => s16(*r.get(&at)?),
        U32 => words(2).filter(|v| *v != 0xffff_ffff).map(|v| v as f64),
        // Without its upper half the number would be a far smaller one.
        Apart => Some((*r.get(&(at + 2))? as u32) << 16 | *r.get(&at)? as u32).filter(|v| *v != u32::MAX).map(f64::from),
        S32 => s32(),
        Up => s32().map(|v| v.max(0.)),
        U64 => words(4).filter(|v| *v != u64::MAX).map(|v| v as f64),
        // The largest number there is stands for a missing one.
        F32 => words(2).map(|v| f32::from_bits(v as u32) as f64).filter(|v| v.abs() < 1e30),
        Solis => match r.get(&33135)? {
            0 => s32().map(f64::abs),
            1 => s32().map(|v| -v.abs()),
            _ => None,
        },
        Sungrow => {
            let much = s16(*r.get(&at)?)?;
            let charging = r.get(&13000)? & 2 != 0 || s16(*r.get(&13020)?)? < 0. || much < 0.;
            Some(if charging { much.abs() } else { -much.abs() })
        }
    }
}

/// `known`: the devices that are here already.
fn things(link: &str, name: &str, table: &Table, r: &Registers, known: &[Device]) -> Vec<Thing> {
    let mut out = vec![];
    for (kind, what) in [("solar", "solar"), ("meter", "grid"), ("battery", "battery")] {
        // The registers name no serial number that all of them have, and there is one plant behind an address.
        let mut t = Thing::new(format!("{link}:{kind}"), format!("{name} {what}"), kind);
        let mut counts = false;
        for (cap, unit) in [("soc", "%"), ("power", "W"), ("energy", "kWh"), ("energy_export", "kWh")] {
            let rows: Vec<_> = table.rows().filter(|row| (row.0, row.1) == (kind, cap)).collect();
            let parts: Vec<_> = rows.iter().filter_map(|row| Some(number(r, table.low_first, row.2, row.3)? * row.4)).collect();
            // A string without panels may be missing, but one direction without the other would be wrong.
            let both = rows.iter().any(|row| row.4 < 0.) && rows.iter().any(|row| row.4 > 0.);
            let known = !parts.is_empty() && (!both || parts.len() == rows.len());
            let sum = (parts.iter().sum::<f64>() * 1000.).round() / 1000. + 0.;
            let value = match cap {
                // What sleeps has no value for its power, and the last one of the evening must not stay.
                "power" if parts.is_empty() && rows.iter().any(|row| r.contains_key(&row.2)) && (kind == "solar" || t.state.contains_key("soc")) => {
                    Some(0.)
                }
                // No home has a megawatt.
                "power" => known.then_some(sum).filter(|w| w.abs() < 1e6),
                "soc" => known.then_some(sum).filter(|p| (0. ..=100.).contains(p)),
                // Zero means that nothing is counted; the hub then does it by itself.
                _ => {
                    counts |= known;
                    known.then_some(sum).filter(|e| *e > 0.)
                }
            };
            t.says(Capability::number(cap, unit), json!(value));
        }
        // The registers of a meter and a battery are there without them, too, and full of zeros. One that has counted once may well be at zero.
        let there = kind == "solar" || !counts || t.state.values().any(|v| *v != 0.) || known.iter().any(|d| d.key == t.key);
        if there && !t.state.is_empty() {
            out.push(t);
        }
    }
    out
}

impl Inverter {
    fn unit(&self, link: &Link) -> Result<u8> {
        match link.get("unit") {
            "" => Ok(self.unit),
            typed => typed.parse().ok().filter(|u| *u > 0).context("The unit number is a number from 1 to 255."),
        }
    }

    async fn look(&self, link: &Link, at: usize, known: &[Device]) -> Result<Vec<Thing>> {
        let Some(table) = self.tables.get(at) else { return Ok(vec![]) };
        let unit = self.unit(link)?;
        let mut modbus = Modbus::open(link).await?;
        sleep(Duration::from_millis(self.rest)).await;
        if let Some((from, count, fits)) = table.fits
            && !fits(&lacking(modbus.registers(unit, self.function, from, count).await)?)
        {
            return Ok(vec![]);
        }
        let all: Vec<_> = table.rows().flat_map(places).collect();
        let r = modbus.gather(unit, self.function, all).await?;
        let mut list = things(&link.id, self.name, table, &r, known);
        list.iter_mut().for_each(|t| t.config.extend([("table".into(), json!(at))]));
        Ok(list)
    }
}

#[async_trait]
impl Maker for Inverter {
    fn about(&self) -> About {
        let unit = Need { optional: true, ..ask("unit", "Unit number (leave empty unless it was changed)") };
        About { id: self.id, name: self.name, cloud: false, kind: self.kind, needs: vec![host(), unit], mdns: None }
    }
    async fn list(&self, _: &Client, link: &Link) -> Result<Vec<Thing>> {
        let (mut found, mut trouble) = (vec![], None);
        for at in 0..self.tables.len() {
            match self.look(link, at, &[]).await {
                Ok(list) if list.iter().any(|t| t.state.contains_key("energy")) => return Ok(list),
                Ok(list) if found.is_empty() => found = list,
                Ok(_) => {}
                Err(e) => trouble = Some(e),
            }
        }
        match trouble {
            Some(e) if found.is_empty() => Err(e),
            _ => {
                ensure!(!found.is_empty(), EMPTY);
                Ok(found)
            }
        }
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let at = devices.iter().find_map(|d| d.config["table"].as_u64()).unwrap_or_default();
        let list = self.look(link, at as usize, devices).await?;
        if list.is_empty() { self.list(http, link).await } else { Ok(list) }
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!(GONE)
    }
    fn every(&self, _: usize) -> Duration {
        // Several questions each time, and the modules that answer them are slow.
        Duration::from_secs(10)
    }
}

pub const COMMON: Inverter = Inverter { id: "", name: "", kind: "solar", function: 3, unit: 1, rest: 0, tables: &[] };

pub const fn any(low_first: bool, rows: &'static [&'static [Row]]) -> Table {
    Table { fits: None, low_first, rows }
}
pub const fn some(low_first: bool, fits: Fits, rows: &'static [&'static [Row]]) -> Table {
    Table { fits: Some(fits), low_first, rows }
}

/// Of the hybrid inverters; the string inverters have others.
const SUNGROW_SH: &[Row] = &[
    ("solar", "power", 5016, U32, 1.),
    ("solar", "energy", 13002, U32, 0.1),
    ("meter", "power", 13009, S32, -1.),
    ("meter", "energy", 13036, U32, 0.1),
    ("meter", "energy_export", 13045, U32, 0.1),
    ("battery", "power", 13021, Sungrow, 1.),
    ("battery", "soc", 13022, U16, 0.1),
    ("battery", "energy", 13040, U32, 0.1),
    ("battery", "energy_export", 13026, U32, 0.1),
];
const SUNGROW_SG: &[Row] =
    &[("solar", "power", 5030, U32, 1.), ("solar", "energy", 5143, U32, 0.1), ("meter", "power", 5082, S32, 1.), ("meter", "energy", 5098, U32, 0.1)];

/// MIN TL-X and TL-XH, MOD XH. Never read 30000 and more here: the off-grid inverters start anew when asked for it.
const GROWATT_XH: &[Row] = &[
    ("solar", "power", 3001, U32, 0.1),
    ("solar", "energy", 3053, U32, 0.1),
    ("meter", "power", 3041, U32, 0.1),
    ("meter", "power", 3043, Up, -0.1),
    ("meter", "energy", 3069, U32, 0.1),
    ("meter", "energy_export", 3073, U32, 0.1),
    ("battery", "power", 3180, U32, 0.1),
    ("battery", "power", 3178, U32, -0.1),
    ("battery", "soc", 3171, U16, 1.),
    ("battery", "energy", 3131, U32, 0.1),
    ("battery", "energy_export", 3127, U32, 0.1),
];
/// SPH and SPA; the first two are those of MID, MAC and MAX, too.
const GROWATT_SPH: &[Row] = &[
    ("solar", "power", 1, U32, 0.1),
    ("solar", "energy", 91, U32, 0.1),
    ("meter", "power", 1021, U32, 0.1),
    ("meter", "power", 1029, Up, -0.1),
    ("meter", "energy", 1046, U32, 0.1),
    ("meter", "energy_export", 1050, U32, 0.1),
    ("battery", "power", 1011, U32, 0.1),
    ("battery", "power", 1009, U32, -0.1),
    ("battery", "soc", 1014, U16, 1.),
    ("battery", "energy", 1058, U32, 0.1),
    ("battery", "energy_export", 1054, U32, 0.1),
];
const GROWATT_STRING: &[Row] = &[("solar", "power", 35, U32, 0.1), ("solar", "energy", 55, U32, 0.1)];

/// ET, EH, BT and the like.
// shortcut: the newest ones count the grid at 36104 and 36120 and leave these at zero, so that the hub counts from the power; add them
// when somebody can say which models have both.
const GOODWE_ET: &[Row] = &[
    ("solar", "power", 35105, U32, 1.),
    ("solar", "power", 35109, U32, 1.),
    ("solar", "power", 35113, U32, 1.),
    ("solar", "power", 35117, U32, 1.),
    ("solar", "energy", 35191, U32, 0.1),
    ("meter", "power", 36025, S32, -1.),
    ("meter", "energy", 36017, F32, 0.001),
    ("meter", "energy_export", 36015, F32, 0.001),
    ("battery", "power", 35182, S32, -1.),
    ("battery", "soc", 37007, U16, 1.),
    ("battery", "energy", 35206, U32, 0.1),
    ("battery", "energy_export", 35209, U32, 0.1),
];
const GOODWE_DT: &[Row] = &[("solar", "power", 781, U16, 1.), ("solar", "energy", 786, U32, 0.1)];

const SOLIS_HYBRID: &[Row] = &[
    ("solar", "power", 33057, U32, 1.),
    ("solar", "energy", 33029, U32, 1.),
    ("meter", "power", 33263, S32, -1.),
    ("meter", "energy", 33283, U32, 0.01),
    ("meter", "energy_export", 33285, U32, 0.01),
    ("battery", "power", 33149, Solis, 1.),
    ("battery", "soc", 33139, U16, 1.),
    ("battery", "energy", 33161, U32, 1.),
    ("battery", "energy_export", 33165, U32, 1.),
];
const SOLIS_STRING: &[Row] = &[
    ("solar", "power", 3004, U32, 1.),
    ("solar", "energy", 3008, U32, 1.),
    ("meter", "power", 3262, S32, -1.),
    ("meter", "energy", 3282, U32, 0.01),
];

const DEYE_SINGLE: &[Row] = &[
    ("solar", "power", 186, U16, 1.),
    ("solar", "power", 187, U16, 1.),
    ("solar", "power", 188, U16, 1.),
    ("solar", "power", 189, U16, 1.),
    ("solar", "energy", 96, U32, 0.1),
    ("meter", "energy", 78, Apart, 0.1),
    ("meter", "energy_export", 81, U32, 0.1),
    ("battery", "power", 190, S16, -1.),
    ("battery", "soc", 184, U16, 1.),
    ("battery", "energy", 72, U32, 0.1),
    ("battery", "energy_export", 74, U32, 0.1),
];
// shortcut: high voltage with firmware 1098 counts whole kWh here, so that its totals come out ten times too small; ask the owner for the
// firmware when one of them turns up.
const DEYE_THREE: &[Row] = &[
    ("solar", "energy", 534, U32, 0.1),
    ("meter", "power", 625, S16, 1.),
    ("meter", "energy", 522, U32, 0.1),
    ("meter", "energy_export", 524, U32, 0.1),
    ("battery", "soc", 588, U16, 1.),
    ("battery", "energy", 516, U32, 0.1),
    ("battery", "energy_export", 518, U32, 0.1),
];
const DEYE_LOW: &[Row] = &[
    ("solar", "power", 672, U16, 1.),
    ("solar", "power", 673, U16, 1.),
    ("solar", "power", 674, U16, 1.),
    ("solar", "power", 675, U16, 1.),
    ("battery", "power", 590, S16, -1.),
    ("battery", "power", 595, S16, -1.),
];
const DEYE_HIGH: &[Row] = &[
    ("solar", "power", 672, U16, 10.),
    ("solar", "power", 673, U16, 10.),
    ("solar", "power", 674, U16, 10.),
    ("solar", "power", 675, U16, 10.),
    ("battery", "power", 590, S16, -10.),
    ("battery", "power", 595, S16, -10.),
];
const DEYE_STRING: &[Row] = &[("solar", "power", 86, U32, 0.1), ("solar", "energy", 63, U32, 0.1)];

const FOX: &[Row] = &[
    ("solar", "power", 31002, S16, 1.),
    ("solar", "power", 31005, S16, 1.),
    ("solar", "energy", 32000, U32, 0.1),
    ("meter", "energy", 32012, U32, 0.1),
    ("meter", "energy_export", 32009, U32, 0.1),
    ("battery", "energy", 32003, U32, 0.1),
    ("battery", "energy_export", 32006, U32, 0.1),
];
const FOX_H1: &[Row] = &[("meter", "power", 31014, S16, -1.), ("battery", "power", 31022, S16, -1.), ("battery", "soc", 31024, U16, 1.)];
const FOX_H3: &[Row] = &[
    ("meter", "power", 31026, S16, -1.),
    ("meter", "power", 31027, S16, -1.),
    ("meter", "power", 31028, S16, -1.),
    ("battery", "power", 31036, S16, -1.),
    ("battery", "soc", 31038, U16, 1.),
];
/// H3 Pro and H3 Smart.
// shortcut: an H3 Pro with manager firmware before 1.22 counts in 0.1 kWh, so that its totals come out ten times too small; read the
// version when one of them turns up.
const FOX_PRO: &[Row] = &[
    ("solar", "power", 39279, S32, 1.),
    ("solar", "power", 39281, S32, 1.),
    ("solar", "power", 39283, S32, 1.),
    ("solar", "power", 39285, S32, 1.),
    ("solar", "power", 39287, S32, 1.),
    ("solar", "power", 39289, S32, 1.),
    ("solar", "energy", 39601, U32, 0.01),
    ("meter", "power", 38814, S32, -0.1),
    ("meter", "energy", 39617, U32, 0.01),
    ("meter", "energy_export", 39613, U32, 0.01),
    ("battery", "power", 39237, S32, -1.),
    ("battery", "soc", 37612, U16, 1.),
    ("battery", "energy", 39605, U32, 0.01),
    ("battery", "energy_export", 39609, U32, 0.01),
];

/// With a battery. What such an inverter gave out in all (30513) came partly from the battery, so that it is no yield.
const SMA_HYBRID: &[Row] = &[
    ("solar", "power", 30773, S32, 1.),
    ("solar", "power", 30961, S32, 1.),
    ("solar", "power", 30967, S32, 1.),
    ("meter", "power", 30865, S32, 1.),
    ("meter", "power", 30867, S32, -1.),
    ("meter", "energy", 30581, U32, 0.001),
    ("meter", "energy_export", 30583, U32, 0.001),
    ("battery", "power", 31393, S32, 1.),
    ("battery", "power", 31395, S32, -1.),
    ("battery", "soc", 30845, U32, 1.),
    ("battery", "energy", 31397, U64, 0.001),
    ("battery", "energy_export", 31401, U64, 0.001),
];
const SMA_STRING: &[Row] = &[("solar", "power", 30775, S32, 1.), ("solar", "energy", 30513, U64, 0.001)];

fn h1(r: &[u16]) -> bool {
    ["H1", "AC1", "P1", "AIO-H1", "AIO-AC1"].iter().any(|start| letters(r).starts_with(start))
}
/// KH inverters keep other things in the same registers.
fn h3(r: &[u16]) -> bool {
    !letters(r).is_empty() && !letters(r).starts_with("KH") && !h1(r)
}

/// Answers nothing in the first second.
pub const HUAWEI: Inverter = Inverter {
    id: "huawei",
    name: "Huawei",
    rest: 1000,
    tables: &[any(
        false,
        &[&[
            ("solar", "power", 32064, S32, 1.),
            ("solar", "energy", 32108, U32, 0.01),
            ("meter", "power", 37113, S32, -1.),
            ("meter", "energy", 37121, S32, 0.01),
            ("meter", "energy_export", 37119, S32, 0.01),
            ("battery", "power", 37765, S32, 1.),
            ("battery", "soc", 37760, U16, 0.1),
            ("battery", "energy", 37780, U32, 0.01),
            ("battery", "energy_export", 37782, U32, 0.01),
        ]],
    )],
    ..COMMON
};
pub const SUNGROW: Inverter =
    Inverter { id: "sungrow", name: "Sungrow", function: 4, tables: &[any(true, &[SUNGROW_SH]), any(true, &[SUNGROW_SG])], ..COMMON };
pub const GROWATT: Inverter = Inverter {
    id: "growatt",
    name: "Growatt",
    function: 4,
    tables: &[any(false, &[GROWATT_XH]), any(false, &[GROWATT_SPH]), any(false, &[GROWATT_STRING])],
    ..COMMON
};
pub const GOODWE: Inverter =
    Inverter { id: "goodwe", name: "GoodWe", unit: 247, tables: &[any(false, &[GOODWE_ET]), any(false, &[GOODWE_DT])], ..COMMON };
pub const SOLIS: Inverter =
    Inverter { id: "solis", name: "Solis", function: 4, tables: &[any(false, &[SOLIS_HYBRID]), any(false, &[SOLIS_STRING])], ..COMMON };
/// The first register says what it is.
pub const DEYE: Inverter = Inverter {
    id: "deye",
    name: "Deye",
    tables: &[
        some(true, (0, 1, |r| matches!(r, [0x0003 | 0x0103 | 0x0104])), &[DEYE_SINGLE, &[("meter", "power", 169, S16, 1.)]]),
        // 16 kW
        some(true, (0, 1, |r| r == [0x0200]), &[DEYE_SINGLE, &[("meter", "power", 169, S16, 10.)]]),
        some(true, (0, 1, |r| matches!(r, [0x0005 | 0x0500])), &[DEYE_THREE, DEYE_LOW]),
        some(true, (0, 1, |r| matches!(r, [0x0006 | 0x0601 | 0x0602])), &[DEYE_THREE, DEYE_HIGH]),
        some(true, (0, 1, |r| r == [0x0002]), &[DEYE_STRING]),
    ],
    ..COMMON
};
pub const SIGENERGY: Inverter = Inverter {
    id: "sigenergy",
    name: "Sigenergy",
    unit: 247,
    tables: &[any(
        false,
        &[&[
            ("solar", "power", 30035, S32, 1.),
            ("solar", "energy", 30088, U64, 0.01),
            ("meter", "power", 30005, S32, 1.),
            ("meter", "energy", 30216, U64, 0.01),
            ("meter", "energy_export", 30220, U64, 0.01),
            ("battery", "power", 30037, S32, 1.),
            ("battery", "soc", 30014, U16, 0.1),
            ("battery", "energy", 30200, U64, 0.01),
            ("battery", "energy_export", 30204, U64, 0.01),
        ]],
    )],
    ..COMMON
};
/// The first registers hold the name of the model.
pub const FOXESS: Inverter = Inverter {
    id: "foxess",
    name: "Fox ESS",
    unit: 247,
    tables: &[some(false, (30000, 15, h1), &[FOX, FOX_H1]), some(false, (30000, 15, h3), &[FOX_PRO]), some(false, (30000, 15, h3), &[FOX, FOX_H3])],
    ..COMMON
};
pub const SMA: Inverter = Inverter { id: "sma", name: "SMA", unit: 3, tables: &[any(false, &[SMA_HYBRID]), any(false, &[SMA_STRING])], ..COMMON };
/// Behind a gateway from RS485 to Modbus TCP.
pub const EASTRON: Inverter = Inverter {
    id: "eastron",
    name: "Eastron",
    kind: "meter",
    function: 4,
    tables: &[any(false, &[&[("meter", "power", 0x34, F32, 1.), ("meter", "energy", 0x48, F32, 1.), ("meter", "energy_export", 0x4a, F32, 1.)]])],
    ..COMMON
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::makers::tests::added;

    /// Function, first register and number of registers of each question, and what came of them all.
    async fn read(maker: &Inverter, registers: Vec<(u16, u16)>) -> (Value, Vec<Thing>, Link) {
        let (link, asked) = modbus::tests::fake(maker.unit, registers).await;
        let list = maker.list(&Client::new(), &link).await.unwrap();
        assert!(asked.lock().unwrap().iter().all(|q| q.0 == maker.function));
        let said = list.iter().map(|t| (t.key.replace("link:", ""), Value::Object(t.state.clone())));
        (Value::Object(said.collect()), list, link)
    }
    /// Numbers of two registers each.
    fn wide(low_first: bool, list: &[(u16, i32)]) -> Vec<(u16, u16)> {
        let halves = |v: i32| if low_first { [v as u16, (v >> 16) as u16] } else { [(v >> 16) as u16, v as u16] };
        list.iter().flat_map(|(at, v)| (*at..).zip(halves(*v))).collect()
    }
    /// Everything is 0 but these.
    fn zeros(ranges: &[std::ops::Range<u16>], set: Vec<(u16, u16)>) -> Vec<(u16, u16)> {
        ranges.iter().cloned().flatten().map(|at| (at, 0)).chain(set).collect()
    }
    fn neg(v: i16) -> u16 {
        v as u16
    }

    // In each of these the sun gives 5000 W, 1500 W go into the battery and 2000 W into the grid, unless it says otherwise.
    fn noon() -> Value {
        json!({"solar": {"power": 5000.0, "energy": 100.0}, "meter": {"power": -2000.0, "energy": 20.0, "energy_export": 30.0},
            "battery": {"power": 1500.0, "soc": 55.0, "energy": 4.0, "energy_export": 3.0}})
    }

    #[tokio::test]
    async fn huawei() {
        let maker = Inverter { rest: 0, ..HUAWEI };
        let list = [(32064, 5000), (32108, 10000), (37113, 2000), (37119, 3000), (37121, 2000), (37765, 1500), (37780, 400), (37782, 300)];
        let (said, list, link) = read(&maker, [wide(false, &list), vec![(37760, 550)]].concat()).await;
        assert_eq!(said, noon());
        assert_eq!(list[2].name, "Huawei battery");
        let again = maker.read(&Client::new(), &link, &[added(&list[0])]).await.unwrap();
        assert_eq!(again.len(), 3);
        // Asleep, without a battery and without a meter.
        let (said, ..) = read(&maker, zeros(&[37113..37123, 37760..37784], wide(false, &[(32064, i32::MAX), (32108, 10000)]))).await;
        assert_eq!(said, json!({"solar": {"power": 0.0, "energy": 100.0}}));
    }

    #[tokio::test]
    async fn sungrow() {
        let list = [(5016, 5000), (13002, 1000), (13009, 2000), (13036, 200), (13045, 300), (13040, 40), (13026, 30)];
        let with = |battery: [(u16, u16); 4]| [wide(true, &list), battery.to_vec()].concat();
        // The size alone, with the direction in the flow; and with a sign of its own.
        assert_eq!(read(&SUNGROW, with([(13000, 0b10), (13020, 30), (13021, 1500), (13022, 550)])).await.0, noon());
        assert_eq!(read(&SUNGROW, with([(13000, 0), (13020, neg(-30)), (13021, neg(-1500)), (13022, 550)])).await.0, noon());
        let (said, ..) = read(&SUNGROW, with([(13000, 0b100), (13020, 30), (13021, 1500), (13022, 550)])).await;
        assert_eq!(said["battery"]["power"], -1500.0);
        // A string inverter has one register in common with the others.
        let (said, list, _) = read(&SUNGROW, wide(true, &[(5016, 5100), (5030, 5000), (5143, 1000), (5082, -2000), (5098, 200)])).await;
        assert_eq!(said, json!({"solar": {"power": 5000.0, "energy": 100.0}, "meter": {"power": -2000.0, "energy": 20.0}}));
        assert_eq!(list[0].config["table"], 1);
    }

    #[tokio::test]
    async fn growatt() {
        let sph = [(1, 50000), (91, 1000), (1021, 0), (1029, 20000), (1046, 200), (1050, 300), (1011, 15000), (1009, 0), (1058, 40), (1054, 30)];
        assert_eq!(read(&GROWATT, [wide(false, &sph), vec![(1014, 55)]].concat()).await.0, noon());
        // Some count what comes from the grid as a negative export, too.
        let xh = [(3001, 0), (3053, 1000), (3041, 9000), (3043, -9000), (3069, 200), (3073, 300), (3180, 0), (3178, 4000), (3131, 40), (3127, 30)];
        let (said, ..) = read(&GROWATT, [wide(false, &xh), vec![(3171, 55)]].concat()).await;
        assert_eq!((&said["meter"]["power"], &said["battery"]["power"], &said["solar"]["power"]), (&json!(900.0), &json!(-400.0), &json!(0.0)));
        assert_eq!(read(&GROWATT, wide(false, &[(35, 50000), (55, 1000)])).await.0, json!({"solar": {"power": 5000.0, "energy": 100.0}}));
    }

    #[tokio::test]
    async fn goodwe() {
        let list = [(35105, 3000), (35109, 2000), (35113, -1), (35117, -1), (35191, 1000), (36025, 2000), (35182, -1500), (35206, 40), (35209, 30)];
        let floats = [(36017, 20000f32.to_bits() as i32), (36015, 30000f32.to_bits() as i32)];
        assert_eq!(read(&GOODWE, [wide(false, &list), wide(false, &floats), vec![(37007, 55)]].concat()).await.0, noon());
        let (said, ..) = read(&GOODWE, [wide(false, &[(786, 1000)]), vec![(781, 5000)]].concat()).await;
        assert_eq!(said, json!({"solar": {"power": 5000.0, "energy": 100.0}}));
    }

    #[tokio::test]
    async fn solis() {
        let list = |battery| [(33057, 5000), (33029, 100), (33263, 2000), (33283, 2000), (33285, 3000), (33149, battery), (33161, 4), (33165, 3)];
        for size in [1500, -1500] {
            assert_eq!(read(&SOLIS, [wide(false, &list(size)), vec![(33135, 0), (33139, 55)]].concat()).await.0, noon());
            let (said, ..) = read(&SOLIS, [wide(false, &list(size)), vec![(33135, 1), (33139, 55)]].concat()).await;
            assert_eq!(said["battery"]["power"], -1500.0);
        }
        let (said, ..) = read(&SOLIS, wide(false, &[(3004, 5000), (3008, 100), (3262, 2000), (3282, 2000)])).await;
        assert_eq!(said, json!({"solar": {"power": 5000.0, "energy": 100.0}, "meter": {"power": -2000.0, "energy": 20.0}}));
    }

    #[tokio::test]
    async fn deye() {
        let single = |kind, grid| {
            let wide = wide(true, &[(96, 1000), (81, 300), (72, 40), (74, 30)]);
            let one = [(0, kind), (186, 3000), (187, 2000), (188, 0), (189, 0), (169, grid), (78, 200), (80, 0), (190, neg(-1500)), (184, 55)];
            [wide, one.to_vec()].concat()
        };
        assert_eq!(read(&DEYE, single(3, neg(-2000))).await.0, noon());
        assert_eq!(read(&DEYE, single(0x200, neg(-200))).await.0, noon());
        // The lower half of the meter alone may be all ones.
        let (a, b) = (Registers::from([(78, 0xffff), (80, 0)]), Registers::from([(78, 0), (80, 1), (79, 9)]));
        assert_eq!((number(&a, true, 78, Apart), number(&b, true, 78, Apart)), (Some(65535.), Some(65536.)));
        let three = |kind, sun, battery| {
            let wide = wide(true, &[(534, 1000), (522, 200), (524, 300), (516, 40), (518, 30)]);
            let one = [(0, kind), (672, sun), (673, 0), (674, 0), (675, 0), (625, neg(-2000)), (590, battery), (595, 0), (588, 55)];
            [wide, one.to_vec()].concat()
        };
        assert_eq!(read(&DEYE, three(5, 5000, neg(-1500))).await.0, noon());
        assert_eq!(read(&DEYE, three(6, 500, neg(-150))).await.0, noon());
        // An unknown one is left alone.
        let (link, _) = modbus::tests::fake(1, three(9, 5000, 0)).await;
        assert_eq!(DEYE.list(&Client::new(), &link).await.unwrap_err().to_string(), EMPTY);
    }

    #[tokio::test]
    async fn sigenergy() {
        let long = [(30088, 10000), (30216, 2000), (30220, 3000), (30200, 400), (30204, 300)]
            .map(|(at, v)| [(at, 0), (at + 1, 0), (at + 2, 0), (at + 3, v)]);
        let list = wide(false, &[(30035, 5000), (30005, -2000), (30037, 1500)]);
        assert_eq!(read(&SIGENERGY, [list, long.concat(), vec![(30014, 550)]].concat()).await.0, noon());
    }

    #[tokio::test]
    async fn fox() {
        // One letter in each register, or two.
        let name = |name: &str| (30000..30015).zip(name.bytes().map(u16::from).chain(std::iter::repeat(0))).collect::<Vec<_>>();
        let totals = wide(false, &[(32000, 1000), (32012, 200), (32009, 300), (32003, 40), (32006, 30)]);
        let sun = vec![(31002, 3000), (31005, 2000)];
        let h1 = vec![(31014, 2000), (31022, neg(-1500)), (31024, 55)];
        assert_eq!(read(&FOXESS, [name("H1-5.0-E"), sun.clone(), h1, totals.clone()].concat()).await.0, noon());
        let h3 = vec![(31026, 700), (31027, 800), (31028, 500), (31036, neg(-1500)), (31038, 55)];
        assert_eq!(read(&FOXESS, [name(" H3-10.0"), sun, h3, totals].concat()).await.0, noon());
        let pro = [(39279, 2000), (39281, 3000), (39283, 0), (39285, 0), (39287, 0), (39289, 0), (38814, 20000), (39237, -1500)];
        let counts = [(39601, 10000), (39617, 2000), (39613, 3000), (39605, 400), (39609, 300)];
        let smart = [name("H3-12.0-Smart"), wide(false, &pro), wide(false, &counts), vec![(37612, 55)]].concat();
        assert_eq!(read(&FOXESS, smart).await.0, noon());
    }

    #[tokio::test]
    async fn sma() {
        let watts = [(30773, 3000), (30961, 2000), (30967, i32::MIN), (30865, 0), (30867, 2000), (31393, 1500), (31395, 0), (30845, 55)];
        let list = wide(false, &[&watts[..], &[(30581, 20000), (30583, 30000)]].concat());
        let long = [(31397, 4000), (31401, 3000)].map(|(at, v)| [(at, 0), (at + 1, 0), (at + 2, 0), (at + 3, v)]).concat();
        let (mut said, ..) = read(&SMA, [list, long].concat()).await;
        // It has no counter for the sun alone.
        said["solar"]["energy"] = json!(100.0);
        assert_eq!(said, noon());
        let string = [wide(false, &[(30773, 5100), (30775, 5000)]), vec![(30513, 0), (30514, 0), (30515, 1), (30516, 34464)]].concat();
        assert_eq!(read(&SMA, string).await.0, json!({"solar": {"power": 5000.0, "energy": 100.0}}));
    }

    #[tokio::test]
    async fn eastron_and_a_unit_number() {
        let floats = [(0x34, -2000f32), (0x48, 20.), (0x4a, 30.)].map(|(at, v)| (at, v.to_bits() as i32));
        let (link, _) = modbus::tests::fake(7, wide(false, &floats)).await;
        let at = |unit: &str| Link { keys: Map::from_iter([("unit".into(), json!(unit))]), ..link.clone() };
        let list = EASTRON.list(&Client::new(), &at("7")).await.unwrap();
        assert_eq!(Value::Object(list[0].state.clone()), noon()["meter"]);
        assert_eq!(EASTRON.list(&Client::new(), &at("")).await.unwrap_err().to_string(), EMPTY);
        assert!(EASTRON.list(&Client::new(), &at("300")).await.unwrap_err().to_string().contains("from 1 to 255"));
    }

    /// Half of a pair would be wrong, and a number that cannot be is not told.
    #[test]
    fn what_is_missing_is_left_out() {
        let state = |maker: &Inverter, r: Vec<(u16, u16)>| things("l", "", &maker.tables[0], &r.into_iter().collect(), &[]);
        let list = state(&SMA, wide(false, &[(30865, 700), (30581, 20000)]));
        assert_eq!(Value::Object(list[0].state.clone()), json!({"energy": 20.0}));
        // Nothing flows through it at the moment, but it is there.
        let zeros = |known: &[Device]| {
            things("l", "", &SMA.tables[0], &wide(false, &[(30865, 0), (30867, 0), (30581, 0), (30583, 0)]).into_iter().collect(), known)
        };
        let meter: Device = serde_json::from_value(
            json!({"id": "m", "name": "", "kind": "meter", "adapter": "sma", "key": "l:meter", "capabilities": [], "online": true, "state": {}}),
        )
        .unwrap();
        assert!(zeros(&[]).is_empty());
        assert_eq!(Value::Object(zeros(&[meter])[0].state.clone()), json!({"power": 0.0}));
        let list = state(&SIGENERGY, [wide(false, &[(30005, 500 << 16)]), vec![(30014, 1010)]].concat());
        assert!(list.is_empty());
    }
}
