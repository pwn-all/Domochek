//! The home document as the hub checks it before saving. `Home` in web/src/lib/types.ts is the other half of
//! this contract. Most fields matter only to the browser, but a plan without them would leave it with a blank page.
#![allow(dead_code)]

use serde::Deserialize;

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
