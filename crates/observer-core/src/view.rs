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
        let k = (self.k * f).clamp(MIN_ZOOM, MAX_ZOOM);
        let w = self.to_world(p);
        View { k, x: p.x - w.x * k, y: p.y - w.y * k }
    }

    /// Partway from `self` to `to`, with ease-out (fast start, gentle stop). `t` runs 0..=1.
    pub fn lerp(&self, to: &View, t: f64) -> View {
        let e = 1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3);
        View { x: self.x + (to.x - self.x) * e, y: self.y + (to.y - self.y) * e, k: self.k + (to.k - self.k) * e }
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
    fn the_wheel_sits_a_little_above_the_middle_on_an_upright_phone() {
        let vp = Viewport { left: 0.0, top: 0.0, width: 390.0, height: 844.0, page_width: 390.0 };
        assert_eq!(vp.wheel_center(), Pt::new(195.0, 844.0 * 0.44));
        let desk = Viewport { left: 0.0, top: 0.0, width: 1200.0, height: 800.0, page_width: 1200.0 };
        assert_eq!(desk.wheel_center(), Pt::new(600.0, 800.0 * 0.48));
    }
}
