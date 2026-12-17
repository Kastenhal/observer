//! The Days view (Markus picked option 3, Dec 15): notes sorted by the day they were made.
//! Each day is a small circle holding that day's notes, inside its month's outline, inside its
//! year's outline. Months sit like a calendar (7 columns, Monday first), two months across and six
//! down in a year, and years side by side, oldest on the left. Zoom out and days fold into months,
//! months into years. Nothing is stored: the layout comes from the notes' dates every time, so
//! your own placement in the Free view is never touched.
//!
//! Units are canvas units. Today's day sits at (0, 0).

use crate::Pt;

/// Space for one day.
pub const CELL: f64 = 96.0;
const MONTH_PAD: f64 = 24.0;
pub const MONTH_W: f64 = 7.0 * CELL + 2.0 * MONTH_PAD;
pub const MONTH_H: f64 = 6.0 * CELL + 2.0 * MONTH_PAD;
const MONTH_GAP: f64 = 48.0;
const YEAR_PAD: f64 = 48.0;
pub const YEAR_W: f64 = 2.0 * MONTH_W + MONTH_GAP + 2.0 * YEAR_PAD;
pub const YEAR_H: f64 = 6.0 * MONTH_H + 5.0 * MONTH_GAP + 2.0 * YEAR_PAD;
const YEAR_GAP: f64 = 160.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Day,
    Month,
    Year,
}

/// An outline: a box with round corners (a day is a circle: `r` is half its size).
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub level: Level,
    /// Top left corner, size, corner radius.
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub r: f64,
    /// The local day, month or year it stands for (days since 1970 for days; year*12+month0 for
    /// months; the year for years). For tests and the screen reader.
    pub key: i64,
}

impl Shape {
    pub fn contains(&self, p: Pt) -> bool {
        if self.level == Level::Day {
            return (p - self.center()).len() <= self.r;
        }
        p.x >= self.x && p.x <= self.x + self.w && p.y >= self.y && p.y <= self.y + self.h
    }
    pub fn center(&self) -> Pt {
        Pt::new(self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// Where each note goes.
    pub pos: Vec<(String, Pt)>,
    /// Years first, then months, then days (the order to draw them in).
    pub shapes: Vec<Shape>,
}

impl Layout {
    /// The smallest outline holding a point (tap to zoom to it).
    pub fn shape_at(&self, p: Pt) -> Option<&Shape> {
        self.shapes.iter().rev().find(|s| s.contains(p))
    }
}

/// Days since 1970-01-01 to (year, month 1..=12, day 1..=31). (Howard Hinnant's civil_from_days.)
pub fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// (year, month, day) to days since 1970-01-01.
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Monday = 0 .. Sunday = 6.
fn weekday(z: i64) -> i64 {
    (z + 3).rem_euclid(7) // 1970-01-01 was a Thursday
}

fn month_origin(y: i64, m: u32, y0: i64) -> Pt {
    let i = (m - 1) as f64;
    let yx = (y - y0) as f64 * (YEAR_W + YEAR_GAP);
    Pt::new(yx + YEAR_PAD + (i % 2.0) * (MONTH_W + MONTH_GAP), YEAR_PAD + (i / 2.0).floor() * (MONTH_H + MONTH_GAP))
}

fn day_center(z: i64, y0: i64) -> Pt {
    let (y, m, d) = civil(z);
    let first = days_from_civil(y, m, 1);
    let idx = weekday(first) + (d as i64 - 1);
    let o = month_origin(y, m, y0);
    Pt::new(o.x + MONTH_PAD + (idx % 7) as f64 * CELL + CELL / 2.0, o.y + MONTH_PAD + (idx / 7) as f64 * CELL + CELL / 2.0)
}

/// Lays out notes given as (id, local day number, time made). `today` is today's local day number.
pub fn layout(notes: &[(String, i64, f64)], today: i64) -> Layout {
    let mut by_day: std::collections::BTreeMap<i64, Vec<(f64, &str)>> = Default::default();
    for (id, z, t) in notes {
        by_day.entry(*z).or_default().push((*t, id.as_str()));
    }
    let y0 = by_day.keys().next().map(|z| civil(*z).0).unwrap_or(civil(today).0).min(civil(today).0);
    let origin = day_center(today, y0);
    let shift = |p: Pt| p - origin;

    let mut out = Layout::default();
    let mut years: Vec<i64> = Vec::new();
    let mut months: Vec<(i64, u32)> = Vec::new();
    let mut days: Vec<Shape> = Vec::new();
    for (z, list) in by_day.iter_mut() {
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (y, m, _) = civil(*z);
        if !years.contains(&y) {
            years.push(y);
        }
        if !months.contains(&(y, m)) {
            months.push((y, m));
        }
        let c = shift(day_center(*z, y0));
        // One note sits in the middle. More go on rings around it (6, 12, 18...), in the order made.
        let n = list.len();
        let mut ring_r: f64 = 0.0;
        let (mut placed, mut j) = (0usize, 1usize);
        while placed < n {
            let on_ring = if n == 1 { 1 } else { (6 * j).min(n - placed) };
            let r = if n == 1 { 0.0 } else { (18.0 * j as f64).min(CELL / 2.0 - 12.0) };
            ring_r = ring_r.max(r);
            for s in 0..on_ring {
                let a = s as f64 / on_ring as f64 * std::f64::consts::TAU - std::f64::consts::FRAC_PI_2;
                out.pos.push((list[placed + s].1.to_string(), c + Pt::new(a.cos(), a.sin()) * r));
            }
            placed += on_ring;
            j += 1;
        }
        let r = (ring_r + 14.0).min(CELL / 2.0 - 2.0);
        days.push(Shape { level: Level::Day, x: c.x - r, y: c.y - r, w: 2.0 * r, h: 2.0 * r, r, key: *z });
    }
    // Today's year shows even before anything is written in it.
    let ty = civil(today).0;
    if !years.contains(&ty) {
        years.push(ty);
    }
    years.sort();
    for y in years {
        let o = shift(Pt::new((y - y0) as f64 * (YEAR_W + YEAR_GAP), 0.0));
        out.shapes.push(Shape { level: Level::Year, x: o.x, y: o.y, w: YEAR_W, h: YEAR_H, r: 96.0, key: y });
    }
    for (y, m) in months {
        let o = shift(month_origin(y, m, y0));
        out.shapes.push(Shape { level: Level::Month, x: o.x, y: o.y, w: MONTH_W, h: MONTH_H, r: 64.0, key: y * 12 + m as i64 - 1 });
    }
    out.shapes.extend(days);
    out
}

/// The day stream (Markus, Dec 16: "days as a way to scroll"): the oldest day at the top (y = 0),
/// each later day below it, today at the bottom. A day only ever grows downward, so nothing above
/// it moves. Each day is a band of its nodes in the order they were
/// made, left to right, wrapping after [`STREAM_COLS`]. Days with nothing said are left out. Only
/// the dates decide where a node sits, so nothing ever shuffles. Each band is a `Level::Day` shape
/// (key = its day); its top-left is where the date goes.
pub const STREAM_COLS: usize = 5;
pub const STREAM_STEP: f64 = 64.0;
pub const STREAM_HEAD: f64 = 40.0;
pub const STREAM_FOOT: f64 = 28.0;
pub const STREAM_W: f64 = (STREAM_COLS as f64 - 1.0) * STREAM_STEP;

/// Constellation look: a day's band height (kept for reference).
pub const CONST_H: f64 = 150.0;
/// Spine (Markus picked 3, Dec 17): how tall a day's 24 hours are along the spine.
pub const SPINE_SPAN: f64 = 220.0;

fn jitter(id: &str) -> f64 {
    let mut h: u32 = 2_166_136_261;
    for b in id.bytes() {
        h = (h ^ b as u32).wrapping_mul(16_777_619);
    }
    (h % 10_000) as f64 / 10_000.0
}

/// Horizontal timeline (Markus, Dec 17: "make the timeline horizontal"): how wide a day's 24 hours
/// are along the line, the margin around them, and how far nodes reach above and below it.
pub const DAY_W: f64 = 360.0;
pub const DAY_MARGIN: f64 = 40.0;
pub const DAY_TOTAL: f64 = DAY_W + DAY_MARGIN;
pub const NODE_GAP: f64 = 28.0;
pub const NODE_SPREAD: f64 = 300.0;
pub const DAY_HALF_H: f64 = NODE_GAP + NODE_SPREAD + 32.0;

/// The day stream as a horizontal timeline. One quiet line runs left to right, a mark where each
/// day starts; a day's nodes sit above and below it, in turn, further right for later in the day.
/// Notes are (id, local day, time made, hour 0..24). The oldest day is on the left, today on the
/// right; every day is the same width and a node's spot depends only on itself and the nodes made
/// before it that day, so nothing ever moves after it lands (principle 14).
pub fn stream_look(notes: &[(String, i64, f64, f64)], today: i64) -> Layout {
    let mut by_day: std::collections::BTreeMap<i64, Vec<(f64, &str, f64)>> = Default::default();
    for (id, z, t, hr) in notes {
        by_day.entry((*z).min(today)).or_default().push((*t, id.as_str(), hr.clamp(0.0, 24.0)));
    }
    let mut out = Layout::default();
    let mut left = 0.0;
    for (z, list) in by_day.iter_mut() {
        list.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(b.1)));
        for (i, (_, id, hr)) in list.iter().enumerate() {
            let side = if i % 2 == 0 { -1.0 } else { 1.0 };
            let x = left + DAY_MARGIN / 2.0 + hr / 24.0 * DAY_W;
            let y = side * (NODE_GAP + jitter(id) * NODE_SPREAD);
            out.pos.push((id.to_string(), Pt::new(x, y)));
        }
        out.shapes.push(Shape { level: Level::Day, x: left, y: -DAY_HALF_H, w: DAY_TOTAL, h: DAY_HALF_H * 2.0, r: 0.0, key: *z });
        left += DAY_TOTAL;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_round_trip() {
        assert_eq!(civil(0), (1970, 1, 1));
        let z = days_from_civil(2026, 12, 15);
        assert_eq!(civil(z), (2026, 12, 15));
        assert_eq!(weekday(z), 1); // a Tuesday
        assert_eq!(civil(days_from_civil(2024, 2, 29)), (2024, 2, 29));
    }

    #[test]
    fn today_is_at_the_middle_and_days_nest_in_months_and_years() {
        let today = days_from_civil(2026, 12, 15);
        let notes = vec![
            ("a".to_string(), today, 1.0),
            ("b".to_string(), today, 2.0),
            ("c".to_string(), today - 1, 3.0),
            ("d".to_string(), days_from_civil(2025, 3, 2), 4.0),
        ];
        let l = layout(&notes, today);
        let pos = |id: &str| l.pos.iter().find(|p| p.0 == id).unwrap().1;
        // two notes today sit around (0,0), yesterday is one cell to the left
        assert!((pos("a") - Pt::ZERO).len() < CELL / 2.0 && (pos("b") - Pt::ZERO).len() < CELL / 2.0);
        assert!(pos("a") != pos("b"));
        assert!((pos("c") - Pt::new(-CELL, 0.0)).len() < 1e-9);
        // 2025 is a whole year to the left, side by side
        assert!(pos("d").x < -YEAR_W + CELL * 7.0);
        let years: Vec<i64> = l.shapes.iter().filter(|s| s.level == Level::Year).map(|s| s.key).collect();
        assert_eq!(years, vec![2025, 2026]);
        assert_eq!(l.shapes.iter().filter(|s| s.level == Level::Month).count(), 2);
        assert_eq!(l.shapes.iter().filter(|s| s.level == Level::Day).count(), 3);
        // the smallest outline under a note is its day, and every day sits inside its month and year
        assert_eq!(l.shape_at(pos("a")).unwrap().level, Level::Day);
        for d in l.shapes.iter().filter(|s| s.level == Level::Day) {
            let c = d.center();
            assert!(l.shapes.iter().any(|s| s.level == Level::Month && s.contains(c)));
            assert!(l.shapes.iter().any(|s| s.level == Level::Year && s.contains(c)));
        }
    }

    #[test]
    fn a_busy_day_stays_inside_its_circle() {
        let today = 20_000;
        let notes: Vec<(String, i64, f64)> = (0..30).map(|i| (format!("n{i}"), today, i as f64)).collect();
        let l = layout(&notes, today);
        let day = l.shapes.iter().find(|s| s.level == Level::Day).unwrap();
        assert!(day.r <= CELL / 2.0);
        assert!(l.pos.iter().all(|(_, p)| (*p - day.center()).len() <= day.r));
    }

    #[test]
    fn the_day_stream_keeps_earlier_days_still() {
        let n = |id: &str, z: i64, t: f64, h: f64| (id.to_string(), z, t, h);
        let base = vec![n("a", 9, 1.0, 9.0), n("b", 9, 2.0, 15.0), n("c", 10, 3.0, 8.0)];
        let mut more = base.clone();
        for i in 0..12 {
            more.push(n(&format!("x{i}"), 10, 4.0 + i as f64, 10.0 + i as f64));
        }
        let (a, b) = (stream_look(&base, 10), stream_look(&more, 10));
        let at = |l: &Layout, id: &str| l.pos.iter().find(|(i, _)| i == id).unwrap().1;
        assert_eq!(at(&a, "a"), at(&b, "a"));
        assert_eq!(at(&a, "b"), at(&b, "b"));
        assert!(at(&b, "c").x > a.shapes[0].x + a.shapes[0].w - 0.1, "today right of yesterday");
        assert!(b.pos.iter().all(|(_, p)| p.y.abs() >= NODE_GAP && p.y.abs() <= DAY_HALF_H), "nodes above and below the line");
    }
}
