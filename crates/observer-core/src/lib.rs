//! Observer's logic, with no browser in it.
//!
//! Everything here is plain Rust: it builds and tests on any computer with `cargo test`, and the
//! same code runs inside the browser (compiled to WebAssembly by `observer-web`). Later it can run
//! inside a native app too, without a rewrite.
//!
//! - [`slots`]: the six numbered slots every wheel has, and what is plugged into them.
//! - [`geom`]: the hexagon's shape and which direction a flick points.
//! - [`wheel`]: the wheel's behavior: press, flick, lift, rest, pick, chain, back.
//! - [`space`]: spaces, moments (nodes), aspects, links, the still layout, Find.
//! - [`history`]: undo and redo, and how they are saved a little at a time.
//! - [`aspects`]: the device's own rules for spotting people, places and things in your words.
//! - [`sort`]: splitting words into sentences and naming each idea's part (Where, Did, Felt...).
//! - [`view`]: panning and zooming the canvas.

pub mod aspects;
pub mod blob;
pub mod geom;
pub mod history;
pub mod slots;
pub mod space;
pub mod sort;
pub mod view;
pub mod wheel;

/// A point or a vector on screen (CSS pixels) or on the canvas.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Pt {
    pub x: f64,
    pub y: f64,
}

impl Pt {
    pub const ZERO: Pt = Pt { x: 0.0, y: 0.0 };
    pub fn new(x: f64, y: f64) -> Self {
        Pt { x, y }
    }
    pub fn len(self) -> f64 {
        // Plain square root: hypot() is a slow software routine in WebAssembly.
        (self.x * self.x + self.y * self.y).sqrt()
    }
}

impl std::ops::Sub for Pt {
    type Output = Pt;
    fn sub(self, o: Pt) -> Pt {
        Pt::new(self.x - o.x, self.y - o.y)
    }
}
impl std::ops::Add for Pt {
    type Output = Pt;
    fn add(self, o: Pt) -> Pt {
        Pt::new(self.x + o.x, self.y + o.y)
    }
}
impl std::ops::Mul<f64> for Pt {
    type Output = Pt;
    fn mul(self, k: f64) -> Pt {
        Pt::new(self.x * k, self.y * k)
    }
}

/// The feel of the wheel. These are the fixed values Markus tuned in the JS prototype
/// (feel mode). There are no settings on screen for now; customization comes back later.
#[derive(Clone, Copy, Debug)]
pub struct Feel {
    /// Center to the middle of a slice's outer edge, in px.
    pub size: f64,
    /// Added on touch screens, so the thumb only covers the middle.
    pub touch_extra: f64,
    /// The middle (nothing lit), as a share of the size.
    pub hole_pct: f64,
    /// Gap between slices, in px.
    pub gap: f64,
    /// Hold still this long to open the wheel, in ms.
    pub hold_ms: f64,
    /// Moving more than this before the hold ends pans instead, in px.
    pub hold_move: f64,
    /// On an open wheel, a movement shorter than this is a tap, in px.
    pub flick_min: f64,
    /// A new wheel follows the finger this long before reading direction, in ms.
    pub lock_ms: f64,
    /// The pick shows this long before it acts, in ms.
    pub confirm_ms: f64,
    /// The opening animation, in ms (0 with Reduce Motion).
    pub open_ms: f64,
    /// Icon distance between the middle (0) and the edge (100).
    pub icon_pos: f64,
    pub icon_size: f64,
}

pub const FEEL: Feel = Feel {
    size: 84.0,
    touch_extra: 18.0,
    hole_pct: 27.0,
    gap: 3.0,
    hold_ms: 200.0,
    hold_move: 8.0,
    flick_min: 14.0,
    lock_ms: 200.0,
    confirm_ms: 60.0,
    open_ms: 90.0,
    icon_pos: 64.0,
    icon_size: 24.0,
};
