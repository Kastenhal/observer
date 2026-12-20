//! The zoomed-out look (Markus, Dec 20): far away, an aspect's atom stops being circles and
//! dots and becomes part of one smooth, organic shape, the outline of all the aspects together.
//!
//! The shape is a metaball: each aspect adds a field r² / d² around its centre, and the outline
//! is where the summed field is 1. One aspect alone gives exactly its circle; aspects close
//! together flow into each other with a soft neck. The outline is traced with marching squares
//! and then rounded with Chaikin's corner cutting, so it reads as organic, not jagged.

use crate::Pt;
use std::collections::HashMap;

/// Grid step for tracing, in canvas units, and how many times corners are cut.
const STEP: f64 = 6.0;
const SMOOTH: usize = 4;

fn field(circles: &[(Pt, f64)], p: Pt) -> f64 {
    circles
        .iter()
        .map(|(c, r)| {
            let d2 = ((p.x - c.x).powi(2) + (p.y - c.y).powi(2)).max(1e-6);
            r * r / d2
        })
        .sum()
}

/// The closed outlines (one per separate piece) of the shape made by these circles.
pub fn outline(circles: &[(Pt, f64)]) -> Vec<Vec<Pt>> {
    if circles.is_empty() {
        return vec![];
    }
    let pad = circles.iter().map(|c| c.1).fold(0.0, f64::max) * 1.6 + STEP * 2.0;
    let x0 = circles.iter().map(|c| c.0.x).fold(f64::MAX, f64::min) - pad;
    let y0 = circles.iter().map(|c| c.0.y).fold(f64::MAX, f64::min) - pad;
    let x1 = circles.iter().map(|c| c.0.x).fold(f64::MIN, f64::max) + pad;
    let y1 = circles.iter().map(|c| c.0.y).fold(f64::MIN, f64::max) + pad;
    let (nx, ny) = (((x1 - x0) / STEP).ceil() as usize + 1, ((y1 - y0) / STEP).ceil() as usize + 1);
    let at = |i: usize, j: usize| Pt::new(x0 + i as f64 * STEP, y0 + j as f64 * STEP);
    let v: Vec<f64> = (0..ny).flat_map(|j| (0..nx).map(move |i| (i, j))).map(|(i, j)| field(circles, at(i, j)) - 1.0).collect();
    let val = |i: usize, j: usize| v[j * nx + i];
    // An edge of the grid: (i, j, horizontal?). Its crossing point, by linear interpolation.
    type Edge = (usize, usize, bool);
    let cross = |e: Edge| -> Pt {
        let (i, j, h) = e;
        let (a, b) = if h { (val(i, j), val(i + 1, j)) } else { (val(i, j), val(i, j + 1)) };
        let t = (a / (a - b)).clamp(0.0, 1.0);
        let p = at(i, j);
        if h { Pt::new(p.x + t * STEP, p.y) } else { Pt::new(p.x, p.y + t * STEP) }
    };
    let mut next: HashMap<Edge, Vec<Edge>> = HashMap::new();
    let mut link = |a: Edge, b: Edge| {
        next.entry(a).or_default().push(b);
        next.entry(b).or_default().push(a);
    };
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let inside = |x: usize, y: usize| val(x, y) >= 0.0;
            let case = (inside(i, j) as u8) | (inside(i + 1, j) as u8) << 1 | (inside(i + 1, j + 1) as u8) << 2 | (inside(i, j + 1) as u8) << 3;
            let (bottom, right, top, left) = ((i, j, true), (i + 1, j, false), (i, j + 1, true), (i, j, false));
            match case {
                0 | 15 => {}
                1 | 14 => link(left, bottom),
                2 | 13 => link(bottom, right),
                3 | 12 => link(left, right),
                4 | 11 => link(right, top),
                6 | 9 => link(bottom, top),
                7 | 8 => link(left, top),
                5 | 10 => {
                    // A saddle: the cell's middle decides which corners join.
                    let mid = field(circles, Pt::new(at(i, j).x + STEP / 2.0, at(i, j).y + STEP / 2.0)) >= 1.0;
                    if (case == 5) == mid {
                        link(left, top);
                        link(bottom, right);
                    } else {
                        link(left, bottom);
                        link(right, top);
                    }
                }
                _ => unreachable!(),
            }
        }
    }
    // Walk each loop once.
    let mut loops = Vec::new();
    let mut seen: std::collections::HashSet<Edge> = std::collections::HashSet::new();
    let mut starts: Vec<Edge> = next.keys().copied().collect();
    starts.sort();
    for s in starts {
        if seen.contains(&s) {
            continue;
        }
        let (mut prev, mut cur) = (s, s);
        let mut pts = Vec::new();
        loop {
            seen.insert(cur);
            pts.push(cross(cur));
            let Some(n) = next[&cur].iter().find(|n| **n != prev && !seen.contains(n)).copied() else { break };
            prev = cur;
            cur = n;
        }
        if pts.len() >= 3 {
            loops.push(smooth(pts));
        }
    }
    loops
}

/// Chaikin's corner cutting on a closed loop: each pass rounds every corner a little more.
fn smooth(mut pts: Vec<Pt>) -> Vec<Pt> {
    for _ in 0..SMOOTH {
        let n = pts.len();
        let mut out = Vec::with_capacity(n * 2);
        for k in 0..n {
            let (a, b) = (pts[k], pts[(k + 1) % n]);
            out.push(a * 0.75 + b * 0.25);
            out.push(a * 0.25 + b * 0.75);
        }
        pts = out;
    }
    pts
}

/// Does this outline reach into the box from `lo` to `hi` (canvas units)? Only shapes on screen
/// are drawn (Markus, Dec 20).
pub fn on_screen(l: &[Pt], lo: Pt, hi: Pt) -> bool {
    let (mut a, mut b) = (Pt::new(f64::MAX, f64::MAX), Pt::new(f64::MIN, f64::MIN));
    for p in l {
        a = Pt::new(a.x.min(p.x), a.y.min(p.y));
        b = Pt::new(b.x.max(p.x), b.y.max(p.y));
    }
    a.x <= hi.x && b.x >= lo.x && a.y <= hi.y && b.y >= lo.y
}

/// The outlines (of these) that are on screen, as one SVG path (closed), rounded to whole canvas units.
pub fn svg_path<'a>(loops: impl IntoIterator<Item = &'a Vec<Pt>>) -> String {
    let mut d = String::new();
    for l in loops {
        let mut last = (i64::MIN, i64::MIN);
        for p in l {
            let q = (p.x.round() as i64, p.y.round() as i64);
            if q == last {
                continue; // the same whole unit as the point before: no need to send it
            }
            d += &format!("{}{} {}", if last.0 == i64::MIN { "M" } else { "L" }, q.0, q.1);
            last = q;
        }
        d += "Z";
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn radius_spread(l: &[Pt], c: Pt) -> (f64, f64) {
        let d: Vec<f64> = l.iter().map(|p| (*p - c).len()).collect();
        (d.iter().cloned().fold(f64::MAX, f64::min), d.iter().cloned().fold(0.0, f64::max))
    }

    #[test]
    fn one_aspect_is_a_round_circle() {
        let c = Pt::new(100.0, 50.0);
        let loops = outline(&[(c, 60.0)]);
        assert_eq!(loops.len(), 1);
        let (lo, hi) = radius_spread(&loops[0], c);
        assert!(lo > 55.0 && hi < 61.0, "{lo} {hi}");
    }

    #[test]
    fn near_aspects_flow_into_one_shape_far_ones_stay_apart() {
        let near = outline(&[(Pt::new(0.0, 0.0), 60.0), (Pt::new(150.0, 0.0), 60.0)]);
        assert_eq!(near.len(), 1, "close atoms melt together");
        // The neck between them is narrower than the atoms (an organic waist, not a sausage).
        let mid: Vec<f64> = near[0].iter().filter(|p| (p.x - 75.0).abs() < 4.0).map(|p| p.y.abs()).collect();
        assert!(!mid.is_empty() && mid.iter().all(|y| *y < 60.0));
        let far = outline(&[(Pt::new(0.0, 0.0), 60.0), (Pt::new(600.0, 0.0), 60.0)]);
        assert_eq!(far.len(), 2, "far atoms stay their own shapes");
        assert!(outline(&[]).is_empty());
        assert!(svg_path(&far).matches('Z').count() == 2);
        // Only what is on screen: the box around the left atom sees one shape, not the right one.
        let (lo, hi) = (Pt::new(-100.0, -100.0), Pt::new(100.0, 100.0));
        assert_eq!(svg_path(far.iter().filter(|l| on_screen(l, lo, hi))).matches('Z').count(), 1);
    }
}
