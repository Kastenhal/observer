//! The view: where the canvas sits on screen. Screen = canvas * k + (x, y).

use crate::Pt;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub x: f64,
    pub y: f64,
    pub k: f64,
}

pub const MIN_ZOOM: f64 = 0.06;
pub const MAX_ZOOM: f64 = 3.0;
/// How long the view takes to slide somewhere, in ms.
pub const SLIDE_MS: f64 = 320.0;

/// The visible part of the page (on phones, the part the keyboard and browser bars leave).
#[derive(Clone, Copy, Debug)]
pub struct Viewport {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    /// The page width (innerWidth), which tells a phone held upright apart.
    pub page_width: f64,
}

impl Viewport {
    /// Where the wheel is drawn: the middle of what you can see, lifted a little. On a phone the
    /// bottom of the screen is where your hand and the browser bar are, so true center looks low.
    pub fn wheel_center(&self) -> Pt {
        let lift = if self.height > self.page_width { 0.44 } else { 0.48 };
        Pt::new(self.left + self.width / 2.0, self.top + self.height * lift)
    }
}

impl View {
    pub fn to_world(&self, p: Pt) -> Pt {
        Pt::new((p.x - self.x) / self.k, (p.y - self.y) / self.k)
    }

    /// Zoom by `f` keeping screen point `p` still.
    pub fn zoom_at(&self, p: Pt, f: f64) -> View {
        self.zoom_at_min(p, f, MIN_ZOOM)
    }

    /// Same, with its own farthest zoom (the timeline goes out to whole months).
    pub fn zoom_at_min(&self, p: Pt, f: f64, min: f64) -> View {
        let k = (self.k * f).clamp(min, MAX_ZOOM);
        let w = self.to_world(p);
        View { k, x: p.x - w.x * k, y: p.y - w.y * k }
    }

    /// Slide to a note and zoom so the space around it fits the screen. The note lands where the
    /// wheel opens, so the wheel sits around it.
    pub fn focus_on(note: Pt, vp: &Viewport) -> View {
        let c = vp.wheel_center();
        let k = ((0.7 * vp.width.min(vp.height)) / 240.0).clamp(1.0, 2.5);
        View { k, x: c.x - note.x * k, y: c.y - note.y * k }
    }

    /// Partway from `self` to `to`, with ease-out (fast start, gentle stop). `t` runs 0..=1.
    pub fn lerp(&self, to: &View, t: f64) -> View {
        let e = 1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3);
        View { x: self.x + (to.x - self.x) * e, y: self.y + (to.y - self.y) * e, k: self.k + (to.k - self.k) * e }
    }

    pub fn is_valid(&self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.k.is_finite() && self.k > 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_keeps_the_point_under_the_cursor() {
        let v = View { x: 100.0, y: 50.0, k: 1.0 };
        let p = Pt::new(300.0, 200.0);
        let before = v.to_world(p);
        let after = v.zoom_at(p, 1.7).to_world(p);
        assert!((before - after).len() < 1e-9);
    }

    #[test]
    fn focus_puts_the_note_at_the_wheel() {
        let vp = Viewport { left: 0.0, top: 0.0, width: 390.0, height: 844.0, page_width: 390.0 };
        let v = View::focus_on(Pt::new(40.0, 80.0), &vp);
        let on_screen = Pt::new(40.0 * v.k + v.x, 80.0 * v.k + v.y);
        assert!((on_screen - vp.wheel_center()).len() < 1e-9);
    }
}
