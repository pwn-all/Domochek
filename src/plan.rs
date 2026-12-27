//! The home document as the hub checks it before saving. `Home` in web/src/lib/types.ts is the other half of
//! this contract. Most fields matter only to the browser, but a plan without them would leave it with a blank page.
#![allow(dead_code)]

use serde::Deserialize;
use std::collections::HashSet;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub levels: Vec<Level>,
    name: String,
    kind: String,
    north_deg: f64,
    roof: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Level {
    pub id: String,
    pub placements: Vec<Placement>,
    pub name: String,
    pub kind: String,
    elevation: f64,
    height: f64,
    walls: Vec<Wall>,
    openings: Vec<Opening>,
    pub rooms: Vec<Room>,
    items: Vec<Item>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Placement {
    pub device_id: Option<String>,
    pub kind: String,
    #[serde(default)]
    pub room_id: Option<String>,
    id: String,
    anchor: Anchor,
    rot: f64,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", rename_all_fields = "camelCase")]
enum Anchor {
    Wall { wall_id: String, offset: f64, height: f64, side: f64 },
    Point { x: f64, y: f64, height: f64, on: Option<String> },
}

#[derive(Debug, Deserialize)]
struct Pt {
    x: f64,
    y: f64,
}
#[derive(Debug, Deserialize)]
struct Wall {
    id: String,
    a: Pt,
    b: Pt,
    thickness: f64,
    #[serde(default)]
    fence: Option<f64>,
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Opening {
    id: String,
    wall_id: String,
    kind: String,
    offset: f64,
    width: f64,
    height: f64,
    sill: f64,
    side: Option<f64>,
    hinge: Option<f64>,
}
#[derive(Debug, Deserialize)]
pub struct Room {
    pub id: String,
    pub name: String,
    #[serde(rename = "type", default)]
    pub kind: String,
    anchor: Pt,
}
#[derive(Debug, Deserialize)]
struct Item {
    id: String,
    kind: String,
    x: f64,
    y: f64,
    rot: f64,
    w: f64,
    d: f64,
    h: f64,
}

impl Plan {
    /// The devices that hang or stand in the open. That they are in no room does not tell it: nobody may have named the room yet.
    pub fn outside(&self) -> HashSet<String> {
        let mut out = HashSet::new();
        for l in self.levels.iter().filter(|l| l.elevation >= 0.) {
            let open = |p: &&Placement| match &p.room_id {
                Some(id) => l.rooms.iter().any(|r| r.id == *id && r.kind == "terrace"),
                None => l.is_open(p),
            };
            out.extend(l.placements.iter().filter(open).filter_map(|p| p.device_id.clone()));
        }
        out
    }
}
impl Level {
    /// Outside, some way leads past all the walls.
    fn is_open(&self, p: &Placement) -> bool {
        let p = match &p.anchor {
            Anchor::Point { on: Some(_), .. } => return true,
            Anchor::Point { x, y, .. } => Pt { x: *x, y: *y },
            Anchor::Wall { wall_id, offset, side, .. } => {
                let Some(w) = self.walls.iter().find(|w| w.id == *wall_id).filter(|w| w.fence.is_none()) else { return true };
                // A front door belongs to what is behind it.
                if ["contact", "lock"].contains(&p.kind.as_str()) {
                    return false;
                }
                let (x, y) = (w.b.x - w.a.x, w.b.y - w.a.y);
                let (long, off) = (x.hypot(y).max(0.01), side.signum() * (w.thickness / 2. + 0.05));
                Pt { x: w.a.x + (x * offset + y * off) / long, y: w.a.y + (y * offset - x * off) / long }
            }
        };
        let walls: Vec<_> = self.walls.iter().filter(|w| w.fence.is_none()).collect();
        // A wall may end at the face of a thick one, and then it does not reach the middle of that.
        let reach = walls.iter().map(|w| w.thickness / 2.).fold(0., f64::max) + 0.02;
        // The way between the ends of two walls, whichever way they lie.
        let mut ends: Vec<f64> = walls.iter().flat_map(|w| [&w.a, &w.b]).map(|q| (q.y - p.y).atan2(q.x - p.x)).collect();
        ends.sort_by(f64::total_cmp);
        ends.extend(ends.first().map(|a| a + std::f64::consts::TAU));
        walls.is_empty()
            || ends.windows(2).any(|two| {
                let (dy, dx) = ((two[0] + two[1]) / 2.).sin_cos();
                !walls.iter().any(|w| {
                    let (ex, ey, ax, ay) = (w.b.x - w.a.x, w.b.y - w.a.y, w.a.x - p.x, w.a.y - p.y);
                    let across = dx * ey - dy * ex;
                    let (far, along) = ((ax * ey - ay * ex) / across, (ax * dy - ay * dx) / across);
                    // A little longer than drawn: a corner is no gap.
                    let more = (reach / ex.hypot(ey).max(0.01)).max(0.02);
                    across.abs() > 1e-9 && far >= 0. && (-more..=1. + more).contains(&along)
                })
            })
    }
}

/// A one-room plan with the given placements, each `(device, kind, room)`.
#[cfg(test)]
pub fn sample(placements: &[(&str, &str, &str)]) -> serde_json::Value {
    let list: Vec<_> = placements
        .iter()
        .map(|(device, kind, room)| {
            serde_json::json!({ "id": device, "deviceId": device, "kind": kind, "roomId": room, "rot": 0, "anchor": { "type": "point", "x": 1, "y": 1, "height": 0 } })
        })
        .collect();
    serde_json::json!({ "name": "Test", "kind": "house", "northDeg": 0, "roof": "flat", "levels": [{
        "id": "l", "name": "1", "kind": "floor", "elevation": 0, "height": 2.7, "openings": [], "items": [], "placements": list,
        "walls": [{ "id": "w", "a": { "x": 0, "y": 0 }, "b": { "x": 4, "y": 0 }, "thickness": 0.2 }],
        "rooms": [{ "id": "bed", "type": "bedroom", "name": "Bedroom", "anchor": { "x": 1, "y": 1 } }]
    }] })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_room_without_a_name_is_not_the_garden() {
        let wall =
            |id: &str, a: [f64; 2], b: [f64; 2]| json!({ "id": id, "a": { "x": a[0], "y": a[1] }, "b": { "x": b[0], "y": b[1] }, "thickness": 0.3 });
        let mut fence = wall("f", [-5., -5.], [20., -5.]);
        fence["fence"] = json!(1.8);
        let at = |id: &str, room: Option<&str>, anchor: serde_json::Value| json!({ "id": id, "deviceId": id, "kind": "climate_sensor", "roomId": room, "rot": 0, "anchor": anchor });
        let point = |x: f64, y: f64| json!({ "type": "point", "x": x, "y": y, "height": 1 });
        let hung = |wall: &str, side: f64| json!({ "type": "wall", "wallId": wall, "offset": 2, "height": 1, "side": side });
        // An L: five by four with a corner missing, and a second room behind `m`.
        let level = json!({ "id": "l", "name": "1", "kind": "floor", "elevation": 0, "height": 2.7, "openings": [], "items": [],
            "walls": [wall("n", [0., 0.], [8., 0.]), wall("e", [8., 0.], [8., 4.]), wall("i", [8., 4.], [4., 4.]), wall("j", [4., 4.], [4., 8.]),
                wall("s", [4., 8.], [0., 8.]), wall("w", [0., 8.], [0., 0.]), wall("m", [4., 0.], [4., 4.]), fence],
            "rooms": [{ "id": "t", "type": "terrace", "name": "Balcony", "anchor": { "x": 6, "y": 2 } }, { "id": "r", "type": "hall", "name": "Hall", "anchor": { "x": 2, "y": 2 } }],
            "placements": [at("nameless", None, point(2., 2.)), at("named", Some("r"), point(2., 2.)), at("balcony", Some("t"), point(6., 2.)), at("nook", None, point(5., 5.)),
                at("garden", None, point(2., -2.)), at("front", None, hung("n", 1.)), at("back", None, hung("n", -1.)), at("post", None, hung("f", 1.))] });
        let mut cellar = level.clone();
        cellar["elevation"] = json!(-2.7);
        for p in cellar["placements"].as_array_mut().unwrap() {
            p["deviceId"] = json!(format!("under {}", p["id"].as_str().unwrap()));
        }
        let plan: Plan =
            serde_json::from_value(json!({ "name": "", "kind": "house", "northDeg": 0, "roof": "flat", "levels": [cellar, level] })).unwrap();
        let mut out: Vec<_> = plan.outside().into_iter().collect();
        out.sort();
        assert_eq!(out, ["balcony", "front", "garden", "nook", "post"]);
        // Two metres are open in a yard of ten by ten, and none in a hall that is shut.
        let yard = |gap: f64| {
            let walls = [
                wall("n", [0., 0.], [10., 0.]),
                wall("a", [10., 0.], [10., 6.]),
                wall("b", [10., 6. + gap], [10., 10.]),
                wall("s", [10., 10.], [0., 10.]),
                wall("w", [0., 10.], [0., 0.]),
            ];
            let level = json!({ "id": "l", "name": "1", "kind": "floor", "elevation": 0, "height": 2.7, "openings": [], "items": [], "rooms": [], "walls": walls, "placements": [at("damp", None, point(1., 5.))] });
            serde_json::from_value::<Plan>(json!({ "name": "", "kind": "house", "northDeg": 0, "roof": "flat", "levels": [level] }))
                .unwrap()
                .outside()
                .len()
        };
        assert_eq!((yard(2.), yard(0.)), (1, 0));
        // A wall that ends at the face of a thick one closes a small room as well.
        let closet = [wall("n", [0., 0.], [2., 0.]), wall("e", [2., 0.15], [2., 2.]), wall("s", [2., 2.], [0., 2.]), wall("w", [0., 2.], [0., 0.])];
        let level = json!({ "id": "l", "name": "1", "kind": "floor", "elevation": 0, "height": 2.7, "openings": [], "items": [], "rooms": [], "walls": closet, "placements": [at("damp", None, point(1., 1.))] });
        let plan: Plan = serde_json::from_value(json!({ "name": "", "kind": "house", "northDeg": 0, "roof": "flat", "levels": [level] })).unwrap();
        assert!(plan.outside().is_empty());
    }
}
