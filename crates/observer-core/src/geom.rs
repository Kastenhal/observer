//! The hexagon: six slices, picked by direction.
//!
//! Slice index 0..6 is slot 1..6, clockwise from the top:
//!
//! ```text
//!            1
//!       6         2
//!       5         3
//!            4
//! ```

use crate::Pt;

/// The middle angle of each slice, in degrees (screen y points down).
pub const ANG: [f64; 6] = [-90.0, -30.0, 30.0, 90.0, 150.0, 210.0];
/// Spoken direction of each slice, for screen readers.
pub const DIR_NAMES: [&str; 6] = ["up", "up-right", "down-right", "down", "down-left", "up-left"];
/// Keys that pick a direction directly: W E D S A Q.
pub const KEYS: [&str; 6] = ["w", "e", "d", "s", "a", "q"];

pub fn rad(d: f64) -> f64 {
    d.to_radians()
}

/// The point `r` away from `c` in direction `deg`.
pub fn pt(c: Pt, deg: f64, r: f64) -> Pt {
    Pt::new(c.x + r * rad(deg).cos(), c.y + r * rad(deg).sin())
}

/// Which slice a vector points into.
pub fn sector(v: Pt) -> usize {
    let deg = v.y.atan2(v.x).to_degrees() + 90.0;
    (((deg / 60.0).round() as i64 % 6 + 6) % 6) as usize
}

/// The slice opposite slice `i` (on a nested wheel, that's Back).
pub fn opposite(i: usize) -> usize {
    (i + 3) % 6
}

/// The outline of slice `i` as an SVG path around (cx, cy). `inset` pulls both straight sides in,
/// so slices have real see-through gaps between them.
pub fn wedge_d(i: usize, big_r: f64, r: f64, inset: f64, cx: f64, cy: f64) -> String {
    let a = ANG[i];
    let o = Pt::new(cx, cy);
    let side_a = |p: Pt| pt(p, a + 60.0, inset);
    let side_b = |p: Pt| pt(p, a - 60.0, inset);
    let k = 1.0 / rad(30.0).cos(); // middle of an edge -> corner
    let pts = [
        side_a(pt(o, a - 30.0, r * k)),
        side_a(pt(o, a - 30.0, big_r * k)),
        side_b(pt(o, a + 30.0, big_r * k)),
        side_b(pt(o, a + 30.0, r * k)),
    ];
    let f = |p: &Pt| format!("{:.1},{:.1}", p.x, p.y);
    format!("M{} Z", pts.iter().map(f).collect::<Vec<_>>().join(" L"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directions_map_to_slots() {
        assert_eq!(sector(Pt::new(0.0, -10.0)), 0); // up -> slot 1
        assert_eq!(sector(Pt::new(10.0, -6.0)), 1); // upper right -> slot 2
        assert_eq!(sector(Pt::new(10.0, 6.0)), 2); // lower right -> slot 3
        assert_eq!(sector(Pt::new(0.0, 10.0)), 3); // down -> slot 4
        assert_eq!(sector(Pt::new(-10.0, 6.0)), 4); // lower left -> slot 5
        assert_eq!(sector(Pt::new(-10.0, -6.0)), 5); // upper left -> slot 6
    }

    #[test]
    fn every_slice_is_sixty_degrees_wide() {
        // Just inside each slice's edges still picks that slice.
        for i in 0..6 {
            for off in [-29.0, 0.0, 29.0] {
                let v = pt(Pt::ZERO, ANG[i] + off, 50.0);
                assert_eq!(sector(v), i, "slice {i}, offset {off}");
            }
        }
    }

    #[test]
    fn opposite_is_back() {
        assert_eq!(opposite(1), 4); // open from slot 2, slot 5 is Back
        assert_eq!(opposite(3), 0);
    }
}
