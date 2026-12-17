//! Gravity (Markus, Dec 15): nodes that share aspects pull together, heavier nodes (more aspects)
//! pull harder, and a node about two things rests between them. Pure and deterministic: the web
//! layer calls [`step`] once a frame until [`at_rest`], then saves where everything landed.
//!
//! Units are world pixels. Only a gentle spring along shared aspects plus a short push apart, so
//! a node with no shared aspects never moves unless something lands on top of it.

/// One node in the simulation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
    /// 1 + how many aspects it has: heavier nodes pull the others more than they get pulled.
    pub mass: f64,
    /// Pinned, held, open or off screen: it pulls, but it doesn't move.
    pub fixed: bool,
}

impl Body {
    pub fn new(x: f64, y: f64, mass: f64, fixed: bool) -> Body {
        Body { x, y, vx: 0.0, vy: 0.0, mass: mass.max(1.0), fixed }
    }
}

/// Two nodes that share `w` aspects.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    pub a: usize,
    pub b: usize,
    pub w: f64,
}

/// How far apart linked nodes like to rest.
pub const REST_LEN: f64 = 90.0;
/// Spring strength per shared aspect.
pub const K_LINK: f64 = 0.012;
/// Push between nodes closer than this.
pub const PUSH_RANGE: f64 = 80.0;
pub const K_PUSH: f64 = 0.06;
/// A soft push between all nearby nodes, so different clusters keep some air between them.
pub const CHARGE: f64 = 1600.0;
pub const CHARGE_RANGE: f64 = 360.0;
/// Velocity kept each step (the rest is lost, so it glides to rest).
pub const DAMPING: f64 = 0.82;
/// Fastest a node moves in one step.
pub const MAX_SPEED: f64 = 4.0;
/// Below this speed everywhere, it's at rest.
pub const REST_SPEED: f64 = 0.03;

/// How much each step cools: forces fade from full strength to nothing over about 6 s at 60 fps,
/// so it always comes to rest instead of trembling where pulls and pushes disagree.
pub const COOLING: f64 = 0.986;
/// Below this warmth it stops.
pub const COLD: f64 = 0.03;

/// Advances one step at warmth `alpha` (1 = just kicked, falls by [`COOLING`] each step).
/// Returns the fastest speed after it.
pub fn step(bodies: &mut [Body], links: &[Link], alpha: f64) -> f64 {
    let n = bodies.len();
    let mut f = vec![(0.0f64, 0.0f64); n];
    for l in links {
        if l.a >= n || l.b >= n || l.a == l.b {
            continue;
        }
        let (a, b) = (bodies[l.a], bodies[l.b]);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let d = (dx * dx + dy * dy).sqrt().max(0.01);
        // More shared aspects pull a little harder (not linearly, so one big hub doesn't crush).
        let s = K_LINK * l.w.sqrt() * (d - REST_LEN);
        let (ux, uy) = (dx / d, dy / d);
        let total = a.mass + b.mass;
        // The lighter node moves more: a's share is b's weight.
        f[l.a].0 += ux * s * 2.0 * b.mass / total;
        f[l.a].1 += uy * s * 2.0 * b.mass / total;
        f[l.b].0 -= ux * s * 2.0 * a.mass / total;
        f[l.b].1 -= uy * s * 2.0 * a.mass / total;
    }
    // Near (within NEAR): every pair exactly. Farther, up to CHARGE_RANGE, the soft charge comes from
    // each cell's total as if it sat at the cell's centre (the Barnes-Hut idea), so 1,000 nodes stay fast.
    const NEAR: f64 = CHARGE_RANGE / 3.0;
    let pair = |d: f64| K_PUSH * (PUSH_RANGE - d).max(0.0) + CHARGE / (d * d).max(400.0);
    let grid = Grid::new(bodies.iter().map(|b| crate::Pt::new(b.x, b.y)), NEAR);
    // Grace (Markus, Dec 16: they jittered fighting for room): strongly tied nodes, or ones moving
    // fast, pass through each other instead of shoving, so the short push only acts on slow strangers.
    let tight: std::collections::HashSet<(usize, usize)> = links.iter().filter(|l| l.w >= 4.0).map(|l| (l.a.min(l.b), l.a.max(l.b))).collect();
    const PASS_SPEED: f64 = 2.0;
    for i in 0..n {
        let a = bodies[i];
        for j in grid.near(crate::Pt::new(a.x, a.y)) {
            if j <= i {
                continue;
            }
            let b = bodies[j];
            if a.fixed && b.fixed {
                continue;
            }
            let (mut dx, mut dy) = (b.x - a.x, b.y - a.y);
            let mut d = (dx * dx + dy * dy).sqrt();
            if d >= CHARGE_RANGE {
                continue; // the 3x3 block around a cell holds all of NEAR and some farther: count those here too
            }
            if d < 0.01 {
                // Exactly on top: push apart along a fixed direction so it's deterministic.
                (dx, dy, d) = (1.0, 0.0, 1.0);
            }
            let quick = a.vx * a.vx + a.vy * a.vy > PASS_SPEED * PASS_SPEED || b.vx * b.vx + b.vy * b.vy > PASS_SPEED * PASS_SPEED;
            let s = if d < PUSH_RANGE && (quick || tight.contains(&(i, j))) { CHARGE / (d * d).max(400.0) } else { pair(d) };
            let (ux, uy) = (dx / d, dy / d);
            f[i].0 -= ux * s;
            f[i].1 -= uy * s;
            f[j].0 += ux * s;
            f[j].1 += uy * s;
        }
    }
    // Far field: per cell, how many bodies and their centre.
    let cells: std::collections::HashMap<(i64, i64), (f64, f64, f64)> = grid
        .cells
        .iter()
        .map(|(c, ix)| {
            let (sx, sy) = ix.iter().fold((0.0, 0.0), |(x, y), &i| (x + bodies[i].x, y + bodies[i].y));
            let m = ix.len() as f64;
            (*c, (sx / m, sy / m, m))
        })
        .collect();
    for (i, a) in bodies.iter().enumerate() {
        if a.fixed {
            continue;
        }
        let (cx, cy) = ((a.x / NEAR).floor() as i64, (a.y / NEAR).floor() as i64);
        for gx in -3..=3i64 {
            for gy in -3..=3i64 {
                if gx.abs() <= 1 && gy.abs() <= 1 {
                    continue; // done exactly above
                }
                let Some(&(x, y, m)) = cells.get(&(cx + gx, cy + gy)) else { continue };
                let (dx, dy) = (x - a.x, y - a.y);
                let d = (dx * dx + dy * dy).sqrt();
                if !(NEAR..CHARGE_RANGE).contains(&d) {
                    continue;
                }
                let s = m * CHARGE / (d * d);
                f[i].0 -= dx / d * s;
                f[i].1 -= dy / d * s;
            }
        }
    }
    let mut fastest: f64 = 0.0;
    for (b, (fx, fy)) in bodies.iter_mut().zip(f) {
        if b.fixed {
            b.vx = 0.0;
            b.vy = 0.0;
            continue;
        }
        b.vx = (b.vx + fx * alpha) * DAMPING;
        b.vy = (b.vy + fy * alpha) * DAMPING;
        let v = (b.vx * b.vx + b.vy * b.vy).sqrt();
        if v > MAX_SPEED {
            b.vx *= MAX_SPEED / v;
            b.vy *= MAX_SPEED / v;
        }
        // Cooling down, tiny back-and-forth is just noise: let it rest.
        if v < REST_SPEED * 0.5 || (alpha < 0.3 && v < 0.15) {
            b.vx = 0.0;
            b.vy = 0.0;
        }
        b.x += b.vx;
        b.y += b.vy;
        fastest = fastest.max(v.min(MAX_SPEED));
    }
    fastest
}

/// Always alive (Markus, Dec 16: "moving constantly, like Obsidian's graph view"): warmth never
/// falls below this, so the pulls stay gently at work.
pub const ALIVE: f64 = 0.06;

/// A slow, gentle wander for every free node (a few pixels a second), each on its own phase, so
/// the space breathes instead of freezing. `t` is milliseconds.
pub fn drift(bodies: &mut [Body], t: f64) {
    for (i, b) in bodies.iter_mut().enumerate() {
        if b.fixed {
            continue;
        }
        let ph = i as f64 * 2.399;
        b.vx += 0.007 * (t * 0.00031 + ph).sin();
        b.vy += 0.007 * (t * 0.00025 + ph * 1.7).cos();
    }
}

pub fn at_rest(fastest: f64, alpha: f64) -> bool {
    fastest < REST_SPEED || alpha < COLD
}

/// Runs until rest (or `max` steps). For Reduce Motion: jump straight to where it settles.
pub fn settle(bodies: &mut [Body], links: &[Link], max: usize) -> usize {
    let mut alpha = 1.0;
    for i in 0..max {
        if at_rest(step(bodies, links, alpha), alpha) && i > 2 {
            return i + 1;
        }
        alpha *= COOLING;
    }
    max
}

/// Links from each node's aspect keys: one link per pair sharing any, weighted by how many.
pub fn links_from(keys: &[Vec<String>]) -> Vec<Link> {
    // Index by aspect instead of comparing every pair (1,000 nodes = 500,000 pairs).
    // An aspect shared by many nodes links each one to a few neighbours in the list only,
    // a chain that still pulls them together without thousands of springs.
    const ALL_PAIRS_UP_TO: usize = 12;
    const CHAIN: usize = 3;
    let mut by: std::collections::HashMap<&str, Vec<usize>> = Default::default();
    for (i, ks) in keys.iter().enumerate() {
        for k in ks {
            let v = by.entry(k.as_str()).or_default();
            if v.last() != Some(&i) {
                v.push(i);
            }
        }
    }
    let mut w: std::collections::HashMap<(usize, usize), f64> = Default::default();
    for v in by.values() {
        for x in 0..v.len() {
            let reach = if v.len() <= ALL_PAIRS_UP_TO { v.len() } else { (x + 1 + CHAIN).min(v.len()) };
            for y in (x + 1)..reach {
                *w.entry((v[x], v[y])).or_default() += 1.0;
            }
        }
    }
    let mut out: Vec<Link> = w.into_iter().map(|((a, b), w)| Link { a, b, w }).collect();
    out.sort_by(|p, q| (p.a, p.b).cmp(&(q.a, q.b)));
    out
}

/// Points bucketed into square cells, to find near ones without checking every pair.
pub struct Grid {
    cell: f64,
    pub cells: std::collections::HashMap<(i64, i64), Vec<usize>>,
}

impl Grid {
    pub fn new(pts: impl Iterator<Item = crate::Pt>, cell: f64) -> Grid {
        let mut cells: std::collections::HashMap<(i64, i64), Vec<usize>> = Default::default();
        for (i, p) in pts.enumerate() {
            cells.entry(((p.x / cell).floor() as i64, (p.y / cell).floor() as i64)).or_default().push(i);
        }
        Grid { cell, cells }
    }
    /// Indexes in this point's cell and the 8 around it.
    pub fn near(&self, p: crate::Pt) -> impl Iterator<Item = usize> + '_ {
        let (cx, cy) = ((p.x / self.cell).floor() as i64, (p.y / self.cell).floor() as i64);
        (-1..=1).flat_map(move |dx| (-1..=1).map(move |dy| (cx + dx, cy + dy))).filter_map(|c| self.cells.get(&c)).flatten().copied()
    }
}

/// Clusters as they are right now (Markus, Dec 15: shapes form naturally as things find balance):
/// nodes closer than `reach` to each other, chained. Each cluster is a list of indexes.
pub fn clusters(pts: &[crate::Pt], reach: f64) -> Vec<Vec<usize>> {
    clusters_by(pts, &vec![Some(String::new()); pts.len()], reach)
}

/// Clusters by what each node is mostly about (`main`, its biggest aspect) and where it is:
/// nodes about the same thing that are near each other make one shape. A node about nothing
/// shared is a shape of its own.
pub fn clusters_by(pts: &[crate::Pt], main: &[Option<String>], reach: f64) -> Vec<Vec<usize>> {
    let n = pts.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn root(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    let grid = Grid::new(pts.iter().copied(), reach);
    for i in 0..n {
        for j in grid.near(pts[i]).filter(|&j| j > i).collect::<Vec<_>>() {
            let same = match (main.get(i).and_then(|m| m.as_ref()), main.get(j).and_then(|m| m.as_ref())) {
                (Some(a), Some(b)) => a == b,
                // Nodes with no aspect share nothing: they stay single dots, never a cluster (Markus, Dec 15).
                (None, None) => false,
                _ => false,
            };
            if same && (pts[i] - pts[j]).len() < reach {
                let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                if a != b {
                    parent[a] = b;
                }
            }
        }
    }
    let mut groups: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for i in 0..n {
        let r = root(&mut parent, i);
        groups.entry(r).or_default().push(i);
    }
    groups.into_values().collect()
}

/// How many links run between each pair of clusters: (cluster a, cluster b, links).
/// Clusters by what they're about, not by how close they happen to be (Markus, Dec 16: shapes
/// flickered as nodes drifted in and out of reach). Same main aspect = same cluster; none = alone.
/// Stable while things move, and cheap: worked out once when the links change.
pub fn groups_by_key(main: &[Option<String>]) -> Vec<Vec<usize>> {
    let mut by: std::collections::BTreeMap<&str, Vec<usize>> = Default::default();
    let mut out = Vec::new();
    for (i, m) in main.iter().enumerate() {
        match m {
            Some(k) => by.entry(k.as_str()).or_default().push(i),
            None => out.push(vec![i]),
        }
    }
    out.extend(by.into_values());
    out.sort();
    out
}

/// Only each cluster's strongest tie (a calm web, not a tangle): from all bonds, keep for every
/// cluster the one it shares most links with.
pub fn strongest_bonds(all: &[(usize, usize, usize)]) -> Vec<(usize, usize, usize)> {
    let mut best: std::collections::HashMap<usize, (usize, usize, usize)> = Default::default();
    for &(a, b, n) in all {
        for g in [a, b] {
            let e = best.entry(g).or_insert((a, b, n));
            if n > e.2 {
                *e = (a, b, n);
            }
        }
    }
    let mut out: Vec<(usize, usize, usize)> = best.into_values().collect();
    out.sort();
    out.dedup();
    out
}

pub fn bonds(groups: &[Vec<usize>], links: &[Link]) -> Vec<(usize, usize, usize)> {
    let mut of = std::collections::HashMap::new();
    for (g, members) in groups.iter().enumerate() {
        for &i in members {
            of.insert(i, g);
        }
    }
    let mut count: std::collections::BTreeMap<(usize, usize), usize> = Default::default();
    for l in links {
        if let (Some(&a), Some(&b)) = (of.get(&l.a), of.get(&l.b)) {
            if a != b {
                *count.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
    }
    count.into_iter().map(|((a, b), c)| (a, b, c)).collect()
}

/// How far zoomed out it is, 0 (nodes) to 1 (only shapes), from the zoom `k`.
pub fn melt(k: f64) -> f64 {
    let t = ((MELT_FROM - k) / (MELT_FROM - MELT_FULL)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// Zoomed out farther still, every shape merges into one (Markus, Dec 15): 0 apart, 1 one shape.
pub fn unify(k: f64) -> f64 {
    let t = ((UNIFY_FROM - k) / (UNIFY_FROM - UNIFY_FULL)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// Cluster outlines stay as you zoom in (Markus, Dec 16: close-up stars mean nothing without them),
/// fading only when you're very close: 1 up to OUTLINE_FROM, 0 from OUTLINE_GONE.
pub fn outline(k: f64) -> f64 {
    let t = ((OUTLINE_GONE - k) / (OUTLINE_GONE - OUTLINE_FROM)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
pub const OUTLINE_FROM: f64 = 1.6;
pub const OUTLINE_GONE: f64 = 2.6;
/// Loose ideas sit in their own circle this far beside everything else (Markus, Dec 16).
pub const LOOSE_GAP: f64 = 180.0;
pub const UNIFY_FROM: f64 = 0.13;
pub const UNIFY_FULL: f64 = 0.08;

/// Nodes start melting into their cluster's shape below this zoom...
pub const MELT_FROM: f64 = 0.34;
/// ...and are only shapes below this one.
pub const MELT_FULL: f64 = 0.24;
/// Nodes closer than this (canvas px) belong to the same shape.
pub const CLUSTER_REACH: f64 = 130.0;


/// Room kept between two clusters' shapes (world px), and how far a node's shape reaches around it.
pub const ISLAND_GAP: f64 = 40.0;
pub fn shape_pad(n: usize, k: f64) -> f64 {
    (20.0 + 6.0 * (n as f64).sqrt()).max(4.0 / k)
}

/// Islands (Markus, Dec 15: "this looks messy"): clusters push each other apart as wholes, so their
/// shapes sit side by side and never overlap; the smaller one gives way more. Loose nodes (sharing no
/// aspect) drift towards `anchor`, one quiet cloud off to the side. Returns the biggest move.
pub fn islands(bodies: &mut [Body], groups: &[Vec<usize>], loose: &[bool], anchor: Option<crate::Pt>, alpha: f64) -> f64 {
    // Clusters are by aspect now (one loose cloud too), so the cloud is an island like the rest.
    let big: Vec<&Vec<usize>> = groups.iter().filter(|g| g.len() >= 2).collect();
    let info: Vec<(f64, f64, f64, f64)> = big
        .iter()
        .map(|g| {
            let n = g.len() as f64;
            let (cx, cy) = g.iter().fold((0.0, 0.0), |(x, y), &i| (x + bodies[i].x / n, y + bodies[i].y / n));
            let r = g.iter().map(|&i| ((bodies[i].x - cx).powi(2) + (bodies[i].y - cy).powi(2)).sqrt()).fold(0.0, f64::max);
            (cx, cy, r + shape_pad(g.len(), 1.0), n)
        })
        .collect();
    let mut disp = vec![(0.0f64, 0.0f64); big.len()];
    for a in 0..big.len() {
        for b in (a + 1)..big.len() {
            let (ax, ay, ar, an) = info[a];
            let (bx, by, br, bn) = info[b];
            let (mut dx, mut dy) = (bx - ax, by - ay);
            let mut d = (dx * dx + dy * dy).sqrt();
            let want = ar + br + ISLAND_GAP;
            if d >= want {
                continue;
            }
            if d < 0.01 {
                (dx, dy, d) = (1.0, 0.0, 1.0);
            }
            let push = (want - d) * 0.3 * alpha.clamp(0.08, 1.0);
            let (ux, uy) = (dx / d, dy / d);
            disp[a].0 -= ux * push * bn / (an + bn);
            disp[a].1 -= uy * push * bn / (an + bn);
            disp[b].0 += ux * push * an / (an + bn);
            disp[b].1 += uy * push * an / (an + bn);
        }
    }
    let mut most: f64 = 0.0;
    for (g, (mut dx, mut dy)) in big.iter().zip(disp) {
        let len = (dx * dx + dy * dy).sqrt();
        if len > 10.0 {
            (dx, dy) = (dx * 10.0 / len, dy * 10.0 / len);
        }
        for &i in g.iter() {
            if !bodies[i].fixed {
                bodies[i].x += dx;
                bodies[i].y += dy;
            }
        }
        most = most.max(len.min(10.0));
    }
    if let Some(c) = anchor {
        for (i, b) in bodies.iter_mut().enumerate() {
            if b.fixed || !loose.get(i).copied().unwrap_or(false) {
                continue;
            }
            let (dx, dy) = (c.x - b.x, c.y - b.y);
            let d = (dx * dx + dy * dy).sqrt().max(0.01);
            // Moved straight (not by speed): it gets there even as everything cools.
            let s = (d * 0.03).min(6.0) * alpha.clamp(0.15, 1.0);
            b.x += dx / d * s;
            b.y += dy / d * s;
            most = most.max(s.min(d));
        }
    }
    most
}

/// Reduce Motion: jump to where gravity and the islands rest, with clusters worked out every few steps.
pub fn settle_islands(bodies: &mut [Body], links: &[Link], main: &[Option<String>], loose: &[bool], max: usize) -> usize {
    let mut alpha = 1.0;
    let mut groups = Vec::new();
    let mut anchor = None;
    for i in 0..max {
        if i % 8 == 0 {
            let pts: Vec<crate::Pt> = bodies.iter().map(|b| crate::Pt::new(b.x, b.y)).collect();
            let _ = pts;
            groups = groups_by_key(main);
            anchor = loose_anchor(bodies, loose);
        }
        let v = step(bodies, links, alpha).max(islands(bodies, &groups, loose, anchor, alpha));
        if at_rest(v, alpha) && i > 2 {
            return i + 1;
        }
        alpha *= COOLING;
    }
    max
}

/// Where the loose nodes gather: their own circle, to the right of everything that shares an aspect.
pub fn loose_anchor(bodies: &[Body], loose: &[bool]) -> Option<crate::Pt> {
    let tied: Vec<&Body> = bodies.iter().zip(loose).filter(|(_, l)| !**l).map(|(b, _)| b).collect();
    if tied.is_empty() || tied.len() == bodies.len() {
        return None;
    }
    let right = tied.iter().map(|b| b.x).fold(f64::MIN, f64::max);
    let y = tied.iter().map(|b| b.y).sum::<f64>() / tied.len() as f64;
    let n_loose = loose.iter().filter(|l| **l).count() as f64;
    Some(crate::Pt::new(right + LOOSE_GAP + 14.0 * n_loose.sqrt(), y))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(a: &Body, b: &Body) -> f64 {
        ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
    }

    #[test]
    fn two_people_make_two_clusters_and_a_bridge_rests_between() {
        // 0-2 about Anna, 3-5 about Jonas, 6 about both. Scattered.
        let keys: Vec<Vec<String>> = [
            vec!["anna"], vec!["anna"], vec!["anna"], vec!["jonas"], vec!["jonas"], vec!["jonas"], vec!["anna", "jonas"],
        ]
        .iter()
        .map(|v| v.iter().map(|s| s.to_string()).collect())
        .collect();
        let start = [(-400.0, -300.0), (300.0, 250.0), (-200.0, 400.0), (500.0, -400.0), (-500.0, 100.0), (200.0, -100.0), (0.0, 600.0)];
        let mut b: Vec<Body> = start.iter().zip(&keys).map(|(&(x, y), k)| Body::new(x, y, 1.0 + k.len() as f64, false)).collect();
        let links = links_from(&keys);
        let steps = settle(&mut b, &links, 5000);
        assert!(steps < 5000, "comes to rest");
        let centre = |r: std::ops::Range<usize>| {
            let n = r.len() as f64;
            let (sx, sy) = r.fold((0.0, 0.0), |(x, y), i| (x + b[i].x, y + b[i].y));
            Body::new(sx / n, sy / n, 1.0, false)
        };
        let (ca, cj) = (centre(0..3), centre(3..6));
        for i in 0..3 {
            assert!(d(&b[i], &ca) < 80.0, "Anna nodes cluster");
            assert!(d(&b[i + 3], &cj) < 80.0, "Jonas nodes cluster");
        }
        // The bridge is nearer the middle of the two than either cluster's far side.
        let mid = Body::new((ca.x + cj.x) / 2.0, (ca.y + cj.y) / 2.0, 1.0, false);
        assert!(d(&b[6], &mid) < d(&ca, &cj) / 2.0 + 1.0, "bridge rests between");
        // Nothing sits on top of anything.
        for i in 0..7 {
            for j in (i + 1)..7 {
                assert!(d(&b[i], &b[j]) > 20.0);
            }
        }
    }

    #[test]
    fn fixed_and_unlinked_nodes_stay_put() {
        let keys: Vec<Vec<String>> = vec![vec!["x".into()], vec!["x".into()], vec![]];
        let mut b = vec![Body::new(0.0, 0.0, 2.0, true), Body::new(260.0, 0.0, 2.0, false), Body::new(-900.0, 900.0, 1.0, false)];
        settle(&mut b, &links_from(&keys), 5000);
        assert_eq!((b[0].x, b[0].y), (0.0, 0.0), "pinned doesn't move");
        assert!((b[1].x - REST_LEN).abs() < 25.0, "follows the pinned one: {}", b[1].x);
        assert_eq!((b[2].x, b[2].y), (-900.0, 900.0), "no shared aspects: never moves");
    }

    #[test]
    fn the_samples_settle_quickly() {
        let keys: Vec<Vec<String>> = crate::samples::TEXTS.iter().map(|t| crate::aspects::extract(t).into_iter().map(|a| a.key).collect()).collect();
        let pts = crate::samples::scatter(keys.len(), crate::Pt::new(0.0, 0.0));
        let mut b: Vec<Body> = pts.iter().zip(&keys).map(|(p, k)| Body::new(p.x, p.y, 1.0 + k.len() as f64, false)).collect();
        let steps = settle(&mut b, &links_from(&keys), 5000);
        println!("samples settle in {steps} steps");
        assert!(steps < 900, "settles within ~15 s at 60 fps: {steps}");
    }

    #[test]
    fn islands_push_overlapping_clusters_apart_and_gather_loose_nodes() {
        // two clusters on top of each other, two loose nodes
        let mut b: Vec<Body> = [(0.0, 0.0), (20.0, 0.0), (10.0, 10.0), (15.0, 5.0), (300.0, 0.0), (-300.0, 0.0)].iter().map(|&(x, y)| Body::new(x, y, 1.0, false)).collect();
        let groups = vec![vec![0, 1], vec![2, 3], vec![4, 5]];
        let loose = [false, false, false, false, true, true];
        let anchor = loose_anchor(&b, &loose).unwrap();
        for _ in 0..400 {
            islands(&mut b, &groups[..2], &loose, Some(anchor), 1.0);
            for x in b.iter_mut() {
                x.x += x.vx;
                x.y += x.vy;
                x.vx *= 0.8;
                x.vy *= 0.8;
            }
        }
        let c = |g: &[usize]| (g.iter().map(|&i| b[i].x).sum::<f64>() / g.len() as f64, g.iter().map(|&i| b[i].y).sum::<f64>() / g.len() as f64);
        let (a, bb) = (c(&groups[0]), c(&groups[1]));
        assert!(((a.0 - bb.0).powi(2) + (a.1 - bb.1).powi(2)).sqrt() > 2.0 * shape_pad(2, 1.0) + ISLAND_GAP - 5.0);
        assert!((b[4].x - anchor.x).abs() < 30.0 && (b[5].x - anchor.x).abs() < 30.0, "loose gathered: {} {}", b[4].x, b[5].x);
    }

    #[test]
    fn clusters_and_bonds() {
        use crate::Pt;
        let pts = [Pt::new(0.0, 0.0), Pt::new(80.0, 0.0), Pt::new(160.0, 0.0), Pt::new(1000.0, 0.0), Pt::new(1090.0, 0.0)];
        let g = clusters(&pts, CLUSTER_REACH);
        assert_eq!(g, vec![vec![0, 1, 2], vec![3, 4]]);
        let b = bonds(&g, &[Link { a: 0, b: 3, w: 1.0 }, Link { a: 2, b: 4, w: 1.0 }, Link { a: 0, b: 1, w: 1.0 }]);
        assert_eq!(b, vec![(0, 1, 2)]);
        assert_eq!(melt(1.0), 0.0);
        assert_eq!(melt(0.1), 1.0);
        assert!(melt(0.3) > 0.0 && melt(0.3) < 1.0);
        let main = [Some("anna".to_string()), Some("anna".into()), Some("jonas".into()), None, None];
        // No aspect: single dots, never a cluster (Markus, Dec 15).
        assert_eq!(clusters_by(&pts, &main, CLUSTER_REACH), vec![vec![0, 1], vec![2], vec![3], vec![4]]);
    }

    #[test]
    fn heavier_pulls_harder() {
        let mut b = vec![Body::new(0.0, 0.0, 5.0, false), Body::new(400.0, 0.0, 1.0, false)];
        settle(&mut b, &[Link { a: 0, b: 1, w: 1.0 }], 5000);
        let (heavy, light) = (b[0].x, 400.0 - b[1].x);
        assert!(heavy < light / 1.3, "the heavy one moved less: {heavy} vs {light}");
    }
}
