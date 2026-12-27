//! Position of the sun, for "at sunset" automations. Accurate to a fraction of a degree.

/// Altitude above the horizon in degrees at unix second `t`.
pub fn altitude(t: i64, lat: f64, lon: f64) -> f64 {
    let d = t as f64 / 86_400.0 - 10_957.5; // days since J2000.0
    let g = (357.529 + 0.985_600_28 * d).to_radians();
    let l = (280.459 + 0.985_647_36 * d + 1.915 * g.sin() + 0.020 * (2.0 * g).sin()).to_radians();
    let e = (23.439 - 0.000_000_36 * d).to_radians();
    let ra = (e.cos() * l.sin()).atan2(l.cos());
    let dec = (e.sin() * l.sin()).asin();
    let sidereal = (280.460_618_37 + 360.985_647_366_29 * d + lon).to_radians();
    let (lat, h) = (lat.to_radians(), sidereal - ra);
    (lat.sin() * dec.sin() + lat.cos() * dec.cos() * h.cos()).asin().to_degrees()
}

/// The sun's upper edge touches the horizon at this altitude, refraction included.
pub const HORIZON: f64 = -0.833;

/// Did the sun rise (true) or set (false) in the minute before `t`?
pub fn crossing(t: i64, lat: f64, lon: f64) -> Option<bool> {
    let (before, now) = (altitude(t - 60, lat, lon) > HORIZON, altitude(t, lat, lon) > HORIZON);
    (before != now).then_some(now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_published_times_for_berlin() {
        // 2026-06-21: sunrise 04:43, sunset 21:33 CEST (UTC+2).
        let midnight = 1_781_992_800; // 2026-06-21 00:00 CEST
        let events: Vec<_> = (0..1440).filter_map(|m| crossing(midnight + m * 60, 52.52, 13.405).map(|up| (m, up))).collect();
        assert_eq!(events.len(), 2, "{events:?}");
        assert!((events[0].0 - (4 * 60 + 43)).abs() <= 2 && events[0].1, "{events:?}");
        assert!((events[1].0 - (21 * 60 + 33)).abs() <= 2 && !events[1].1, "{events:?}");
    }
}
