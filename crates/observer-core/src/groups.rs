//! Groups (Markus, Dec 15, option 3): a faint outline drawn around notes that belong together.
//! Drop a note onto a note to make a group of the two; drop it inside a group's outline to join
//! it; drag it out to leave. Groups can nest: dropping onto a note that is already in a group makes
//! a smaller group inside it. Groups are things of their own (Markus, Dec 15 rework): they can be
//! made empty from the wheel, stay when their last note leaves, and go only when you trash them.
//!
//! This file holds the geometry: which group a point is in, and the outline's shape.

use crate::Pt;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    /// The group this one sits inside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Where the group sits: the middle of its notes, kept when it has none.
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
}

/// Convex hull (counter-clockwise), for drawing and hit tests. One or two points come back as they are.
pub fn hull(points: &[Pt]) -> Vec<Pt> {
    let mut p: Vec<Pt> = points.to_vec();
    p.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    p.dedup_by(|a, b| (a.x - b.x).abs() < 1e-9 && (a.y - b.y).abs() < 1e-9);
    if p.len() < 3 {
        return p;
    }
    let cross = |o: Pt, a: Pt, b: Pt| (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x);
    let mut lower: Vec<Pt> = Vec::new();
    for &q in &p {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], q) <= 0.0 {
            lower.pop();
        }
        lower.push(q);
    }
    let mut upper: Vec<Pt> = Vec::new();
    for &q in p.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], q) <= 0.0 {
            upper.pop();
        }
        upper.push(q);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn seg_dist(p: Pt, a: Pt, b: Pt) -> f64 {
    let ab = b - a;
    let l2 = ab.x * ab.x + ab.y * ab.y;
    if l2 == 0.0 {
        return (p - a).len();
    }
    let t = (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / l2).clamp(0.0, 1.0);
    (p - (a + ab * t)).len()
}

/// How far a point is outside a hull (0 when inside).
pub fn dist_to_hull(p: Pt, h: &[Pt]) -> f64 {
    match h.len() {
        0 => f64::INFINITY,
        1 => (p - h[0]).len(),
        2 => seg_dist(p, h[0], h[1]),
        n => {
            let inside = (0..n).all(|i| {
                let (a, b) = (h[i], h[(i + 1) % n]);
                (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x) >= 0.0
            });
            if inside {
                0.0
            } else {
                (0..n).map(|i| seg_dist(p, h[i], h[(i + 1) % n])).fold(f64::INFINITY, f64::min)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hull_and_distance() {
        let pts = [Pt::new(0.0, 0.0), Pt::new(10.0, 0.0), Pt::new(10.0, 10.0), Pt::new(0.0, 10.0), Pt::new(5.0, 5.0)];
        let h = hull(&pts);
        assert_eq!(h.len(), 4);
        assert_eq!(dist_to_hull(Pt::new(5.0, 5.0), &h), 0.0);
        assert!((dist_to_hull(Pt::new(15.0, 5.0), &h) - 5.0).abs() < 1e-9);
        let two = hull(&[Pt::new(0.0, 0.0), Pt::new(10.0, 0.0)]);
        assert!((dist_to_hull(Pt::new(5.0, 3.0), &two) - 3.0).abs() < 1e-9);
    }
}
