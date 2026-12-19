//! The wheel's behavior, as a state machine with no browser in it.
//!
//! - press and hold: the wheel opens (in the middle of the screen)
//! - slide: the slice in that direction lights up; back to the middle, nothing is lit
//! - let go: does what is lit. On a group, its wheel opens and waits for the next flick
//! - hold and let go without moving: the wheel stays open (resting). Flick again anywhere, tap a
//!   slice, or tap outside to close
//!
//! The point is muscle memory: six directions, each a separate flick. The thumb lifts between
//! flicks, and a follow-up flick needs no aiming: direction is read from wherever the thumb lands.
//!
//! The browser side feeds in pointer and key events and reads [`Effect`]s back out: what to draw,
//! what to say to screen readers, which action to run.

use crate::geom::{opposite, pt, sector, ANG, DIR_NAMES, KEYS};
use crate::slots::{build_wheel, Action, Cell, WheelDef};
use crate::{Feel, Pt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Closed,
    /// A pointer is down and steering.
    Gesture,
    /// Open, pointer up, waiting for a flick, tap or key.
    Resting,
    /// Picked; showing the pick for a moment before it acts.
    Done,
}

/// Where a press on an open wheel landed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Middle,
    Slice(usize),
    Outside,
}

/// One wheel in a chain.
#[derive(Clone, Debug)]
pub struct Level {
    pub def: WheelDef,
    /// The slice that opened this wheel (its opposite is Back).
    pub entry: Option<usize>,
    /// Where direction is measured from.
    pub anchor: Pt,
    /// Until then, the anchor follows the finger (a new wheel settles first).
    pub lock_until: f64,
    /// Joystick leash: how far the origin has been dragged behind the thumb.
    pub lead: Pt,
}

impl Level {
    pub fn back(&self) -> Option<usize> {
        self.entry.map(opposite)
    }
}

/// What the browser side should do, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Show the wheel layer.
    Opened,
    /// A new wheel on top: draw it; the one before steps back.
    Pushed,
    /// The top wheel goes away (forward in reverse); the one before comes back.
    Popped,
    /// All wheels gone. `silent`: reopening, so no announcement.
    Closed { silent: bool },
    /// Redraw the top wheel from the current state.
    Render,
    /// Tell screen readers what is open.
    Announce,
    /// The dot in the middle that copies the thumb: offset in px, or hidden.
    ThumbDot(Option<Pt>),
    /// The picked slice shows for a moment.
    Picked,
    /// Run an action. With a delay, close the wheel first when the delay ends.
    Run { action: Action, delay_ms: f64 },
    /// The wheel is resting: move keyboard focus onto it if a keyboard is in use.
    Rested,
    /// Move keyboard focus around the slices (+1 / -1).
    FocusStep(i32),
    Warn(String),
}

/// What a key press did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyOut {
    /// The wheel is closed: the key is the canvas's.
    Ignored,
    /// The wheel took it. `prevent`: stop the browser's default.
    Handled { prevent: bool },
}

pub struct Wheel {
    pub feel: Feel,
    pub stack: Vec<Level>,
    pub phase: Phase,
    /// The lit slice on the top wheel.
    pub lit: Option<usize>,
    /// Has the pointer left the middle since the gesture began.
    left: bool,
    /// This gesture started on an open wheel.
    flick: bool,
    tap_hit: Hit,
    /// The last direction pointed at an empty slot.
    aimed_empty: bool,
    pub touch: bool,
    pub keyboard: bool,
    /// Where the wheel is drawn on screen.
    pub center: Pt,
    pub reduce_motion: bool,
    fx: Vec<Effect>,
}

impl Wheel {
    pub fn new(feel: Feel) -> Self {
        Wheel {
            feel,
            stack: Vec::new(),
            phase: Phase::Closed,
            lit: None,
            left: false,
            flick: false,
            tap_hit: Hit::Outside,
            aimed_empty: false,
            touch: false,
            keyboard: false,
            center: Pt::ZERO,
            reduce_motion: false,
            fx: Vec::new(),
        }
    }

    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.fx)
    }
    pub fn is_open(&self) -> bool {
        self.phase != Phase::Closed
    }
    pub fn top(&self) -> Option<&Level> {
        self.stack.last()
    }

    /// Center to the middle of a slice's outer edge.
    pub fn size(&self) -> f64 {
        self.feel.size + if self.touch { self.feel.touch_extra } else { 0.0 }
    }
    /// The middle, where nothing is lit.
    pub fn hole(&self) -> f64 {
        (self.size() * self.feel.hole_pct / 100.0).max(10.0)
    }
    /// Center to the farthest corner.
    pub fn outer(&self) -> f64 {
        self.size() * 1.16
    }
    fn leash(&self) -> f64 {
        self.hole() + 8.0
    }

    /// The name above the wheel: what is lit, or the wheel's own name.
    pub fn tag(&self) -> (String, bool) {
        let Some(f) = self.top() else { return (String::new(), true) };
        match self.lit.map(|i| &f.def.cells[i]) {
            Some(c) if !c.is_empty() => (c.label().to_string(), false),
            _ => (f.def.name.clone(), true),
        }
    }

    /// What screen readers hear when a wheel opens.
    pub fn announcement(&self) -> String {
        let Some(f) = self.top() else { return "Wheel closed".into() };
        let used: Vec<String> = f
            .def
            .cells
            .iter()
            .enumerate()
            .filter(|(_, c)| matches!(c, Cell::Action { .. } | Cell::Group { .. }))
            .map(|(i, c)| format!("{}: {}", DIR_NAMES[i], c.label()))
            .collect();
        let name = if f.def.name.is_empty() { String::new() } else { format!("{}. ", f.def.name) };
        name + &if used.is_empty() { "Wheel open. All slots are empty.".to_string() } else { used.join(", ") }
    }

    fn set_anchor(&mut self, p: Pt) {
        if let Some(f) = self.stack.last_mut() {
            f.anchor = p;
            f.lead = Pt::ZERO;
        }
    }

    /* ---------- open and close ---------- */

    pub fn open(&mut self, p: Pt, def: WheelDef, resting: bool, touch: bool, keyboard: bool, now: f64) {
        self.close(true);
        self.touch = touch;
        self.keyboard = keyboard;
        self.phase = if resting { Phase::Resting } else { Phase::Gesture };
        self.fx.push(Effect::Opened);
        self.push(def, None, p, now);
        self.stack[0].lock_until = 0.0;
        if resting {
            self.rest();
        }
    }

    pub fn close(&mut self, silent: bool) {
        if self.phase == Phase::Closed && self.stack.is_empty() {
            return;
        }
        self.stack.clear();
        self.phase = Phase::Closed;
        self.lit = None;
        self.aimed_empty = false;
        self.flick = false;
        self.keyboard = false;
        self.fx.push(Effect::Closed { silent });
    }

    fn push(&mut self, def: WheelDef, entry: Option<usize>, anchor: Pt, now: f64) {
        self.stack.push(Level { def, entry, anchor, lock_until: now + self.feel.lock_ms, lead: Pt::ZERO });
        self.lit = None;
        self.left = false;
        self.fx.push(Effect::Pushed);
        self.fx.push(Effect::Announce);
        self.fx.push(Effect::Render);
    }

    /// Open a group's wheel, one step out in its direction.
    fn push_group(&mut self, i: usize, now: f64) {
        let Some(Cell::Group { name, slots, .. }) = self.top().map(|f| f.def.cells[i].clone()) else { return };
        let (def, warnings) = build_wheel(&slots, &name, Some(i));
        self.fx.extend(warnings.into_iter().map(Effect::Warn));
        let anchor = pt(self.center, ANG[i], self.size() * 0.9);
        self.push(def, Some(i), anchor, now);
    }

    fn pop(&mut self, anchor: Pt, now: f64) {
        if self.stack.len() < 2 {
            return;
        }
        self.stack.pop();
        self.fx.push(Effect::Popped);
        let lock = now + self.feel.lock_ms;
        self.set_anchor(anchor);
        if let Some(f) = self.stack.last_mut() {
            f.lock_until = lock;
        }
        self.lit = None;
        self.left = false;
        self.fx.push(Effect::Announce);
        self.fx.push(Effect::Render);
    }

    fn rest(&mut self) {
        self.phase = Phase::Resting;
        self.lit = None;
        // When resting, the drawing and the anchor agree, so taps hit what they show.
        self.set_anchor(self.center);
        self.fx.push(Effect::ThumbDot(None));
        self.fx.push(Effect::Render);
        self.fx.push(Effect::Rested);
    }

    /* ---------- the gesture ---------- */

    pub fn pointer_move(&mut self, p: Pt, now: f64) {
        if self.phase != Phase::Gesture {
            return;
        }
        let (anchor, lock_until, lead) = match self.top() {
            Some(f) => (f.anchor, f.lock_until, f.lead),
            None => return,
        };
        if now < lock_until {
            // A new wheel settles under the finger first.
            self.set_anchor(p);
            self.fx.push(Effect::Render);
            self.fx.push(Effect::ThumbDot(Some(Pt::ZERO)));
            return;
        }
        // Joystick leash: past the leash, the origin is dragged along behind the thumb, so the
        // moment the thumb turns back the dot moves too. No dead travel to undo.
        let mut v = p - anchor - lead;
        let mut d = v.len();
        let leash = self.leash();
        if d > leash {
            let k = 1.0 - leash / d;
            if let Some(f) = self.stack.last_mut() {
                f.lead = f.lead + v * k;
            }
            v = v * (1.0 - k);
            d = leash;
        }
        // The dot stays in the middle ring and follows the thumb 1:1 in scale to the edge.
        let max = (self.hole() - 4.0).max(8.0);
        self.fx.push(Effect::ThumbDot(Some(v * (max / leash))));
        // A follow-up flick needs only a short, quick movement; the first one keeps the full middle.
        let threshold = if self.flick { self.hole().min(self.feel.flick_min) } else { self.hole() };
        if d < threshold {
            self.aimed_empty = false;
            self.lit = None;
            self.fx.push(Effect::Render);
            return;
        }
        self.left = true;
        let i = sector(v);
        let empty = self.top().map(|f| f.def.cells[i].is_empty()).unwrap_or(true);
        self.aimed_empty = empty;
        // An empty slot does nothing: the same as the middle.
        self.lit = if empty { None } else { Some(i) };
        self.fx.push(Effect::Render);
    }

    pub fn release(&mut self, now: f64) {
        if self.phase != Phase::Gesture {
            return;
        }
        let was_flick = self.flick;
        let empty = self.aimed_empty && self.lit.is_none();
        self.aimed_empty = false;
        if self.flick {
            self.flick = false;
            if !self.left {
                // Barely moved: a tap, which works like tapping on a resting wheel.
                self.phase = Phase::Resting;
                self.set_anchor(self.center);
                self.fx.push(Effect::ThumbDot(None));
                self.lit = None;
                match self.tap_hit {
                    Hit::Slice(i) => self.choose(i, now),
                    Hit::Middle => self.fx.push(Effect::Render),
                    Hit::Outside => self.close(false),
                }
                return;
            }
        }
        let cell = match (self.lit, self.top()) {
            (Some(i), Some(f)) => Some((i, f.def.cells[i].clone())),
            _ => None,
        };
        match cell {
            Some((i, Cell::Action { .. })) => return self.choose(i, now),
            Some((i, Cell::Group { .. })) => {
                // Letting go on a group opens it, one step out in that direction, and waits.
                self.push_group(i, now);
                return self.rest();
            }
            Some((_, Cell::Back)) => {
                self.pop(self.center, now);
                return self.rest();
            }
            _ => {}
        }
        if empty {
            // Aimed at an empty slot: nothing happens.
            return if was_flick { self.rest() } else { self.close(false) };
        }
        if !self.left && self.lit.is_none() {
            return self.rest(); // held still and let go: stays open
        }
        self.close(false); // came back to the middle: cancels
    }

    pub fn choose(&mut self, i: usize, now: f64) {
        let Some(cell) = self.top().map(|f| f.def.cells[i].clone()) else { return };
        match cell {
            Cell::Empty => {
                if self.phase == Phase::Resting {
                    self.fx.push(Effect::Render);
                }
            }
            Cell::Back => {
                self.pop(self.center, now);
                self.rest();
            }
            Cell::Group { .. } => {
                self.push_group(i, now);
                self.rest();
            }
            Cell::Action { action, now: true, .. } => {
                // e.g. a new note: its phone keyboard must open inside this release.
                self.close(false);
                self.fx.push(Effect::Run { action, delay_ms: 0.0 });
            }
            Cell::Action { action, .. } => {
                self.lit = Some(i);
                self.phase = Phase::Done;
                self.fx.push(Effect::Render);
                self.fx.push(Effect::Picked);
                let delay = if self.reduce_motion { 0.0 } else { self.feel.confirm_ms };
                self.fx.push(Effect::Run { action, delay_ms: delay });
            }
        }
    }

    /* ---------- input while the wheel is open ---------- */

    pub fn hit(&self, p: Pt) -> Hit {
        let v = p - self.center;
        let d = v.len();
        if d < self.hole() {
            Hit::Middle
        } else if d > self.outer() + 8.0 {
            Hit::Outside
        } else {
            Hit::Slice(sector(v))
        }
    }

    /// Every press on an open wheel starts a new flick from wherever you pressed. The wheel stays
    /// where it is drawn; direction comes from your thumb. A press that does not move is a tap.
    pub fn press_resting(&mut self, p: Pt, touch: bool) -> bool {
        if self.phase != Phase::Resting {
            return false;
        }
        self.tap_hit = self.hit(p);
        self.touch = touch;
        self.set_anchor(p);
        if let Some(f) = self.stack.last_mut() {
            f.lock_until = 0.0;
        }
        self.phase = Phase::Gesture;
        self.flick = true;
        self.left = false;
        self.lit = None;
        self.fx.push(Effect::Render);
        true
    }

    /// A mouse moving over a resting wheel lights what it is over.
    pub fn hover(&mut self, p: Pt) {
        if self.phase != Phase::Resting {
            return;
        }
        let i = match (self.hit(p), self.top()) {
            (Hit::Slice(i), Some(f)) if !f.def.cells[i].is_empty() => Some(i),
            _ => None,
        };
        if i != self.lit {
            self.lit = i;
            self.fx.push(Effect::Render);
        }
    }

    /// Keyboard focus landed on a slice.
    pub fn focused(&mut self, i: Option<usize>) {
        if self.phase == Phase::Resting && i != self.lit {
            self.lit = i;
            self.fx.push(Effect::Render);
        }
    }

    pub fn cancel(&mut self) {
        if self.phase == Phase::Gesture {
            self.close(false);
        }
    }

    /// Keyboards and screen readers: Tab or arrows move around, Enter picks, Esc closes,
    /// Backspace goes back, and Q W E / A S D pick a direction directly.
    pub fn key(&mut self, key: &str, shift: bool, focus_inside: bool, now: f64) -> KeyOut {
        let k = key.to_lowercase();
        match self.phase {
            Phase::Closed => return KeyOut::Ignored,
            Phase::Done => return KeyOut::Handled { prevent: true },
            _ => {}
        }
        if k == "escape" {
            self.close(false);
            return KeyOut::Handled { prevent: true };
        }
        if k == "backspace" {
            if self.stack.len() > 1 {
                self.pop(self.center, now);
                self.rest();
            } else {
                self.close(false);
            }
            return KeyOut::Handled { prevent: true };
        }
        if self.phase == Phase::Resting && ["arrowright", "arrowdown", "arrowleft", "arrowup", "tab"].contains(&k.as_str()) {
            let back = k == "arrowleft" || k == "arrowup" || (k == "tab" && shift);
            self.fx.push(Effect::FocusStep(if back { -1 } else { 1 }));
            return KeyOut::Handled { prevent: true };
        }
        if (k == "enter" || k == " ") && focus_inside {
            return KeyOut::Handled { prevent: false }; // the focused button handles it
        }
        if let Some(i) = KEYS.iter().position(|x| *x == k) {
            self.keyboard = true;
            if self.phase != Phase::Resting {
                self.rest();
            }
            self.choose(i, now);
            return KeyOut::Handled { prevent: true };
        }
        KeyOut::Handled { prevent: false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slots::{main_slots, Feature, Slots};
    use crate::FEEL;

    const C: Pt = Pt { x: 200.0, y: 400.0 };

    fn wheel() -> Wheel {
        let mut w = Wheel::new(FEEL);
        w.center = C;
        w
    }
    fn canvas() -> WheelDef {
        // The real main wheel, with slot 4 (Find) emptied: these tests need an empty slot.
        let mut s = main_slots(&[("Life".into(), "sun".into())], false, false);
        s.0[3] = None;
        build_wheel(&s, "", None).0
    }
    fn ran(fx: &[Effect]) -> Option<Action> {
        fx.iter().find_map(|e| match e {
            Effect::Run { action, .. } => Some(*action),
            _ => None,
        })
    }

    /// Press at `from`, hold, slide by `by`, lift. The first move comes after the settle time.
    fn flick(w: &mut Wheel, from: Pt, by: Pt) -> Vec<Effect> {
        w.pointer_move(from + by * 0.5, 1000.0);
        w.pointer_move(from + by, 1001.0);
        w.release(1002.0);
        w.take_effects()
    }

    #[test]
    fn hold_and_flick_up_makes_a_new_note() {
        let mut w = wheel();
        let p = Pt::new(50.0, 700.0); // the thumb can be anywhere: the wheel is drawn in the middle
        w.open(p, canvas(), false, true, false, 0.0);
        let fx = flick(&mut w, p, Pt::new(0.0, -60.0));
        assert_eq!(ran(&fx), Some(Action::NewNote));
        assert!(!w.is_open());
    }

    #[test]
    fn flick_at_an_empty_slot_does_nothing() {
        let mut w = wheel();
        w.open(C, canvas(), false, true, false, 0.0);
        let fx = flick(&mut w, C, Pt::new(0.0, 60.0)); // slot 4, empty
        assert_eq!(ran(&fx), None);
        assert!(!w.is_open(), "first gesture toward an empty slot closes");
    }

    #[test]
    fn hold_still_and_lift_keeps_it_open_then_a_second_flick_picks() {
        let mut w = wheel();
        w.open(C, canvas(), false, false, false, 0.0);
        w.release(500.0);
        assert_eq!(w.phase, Phase::Resting);
        // A second flick anywhere on the screen, no aiming.
        let p = Pt::new(20.0, 20.0);
        assert!(w.press_resting(p, true));
        let fx = flick(&mut w, p, Pt::new(0.0, -20.0)); // short is enough after the first
        assert_eq!(ran(&fx), Some(Action::NewNote));
    }

    #[test]
    fn a_resting_wheel_stays_open_after_flicking_at_empty() {
        let mut w = wheel();
        w.open(C, canvas(), true, false, false, 0.0);
        w.press_resting(C, true);
        let fx = flick(&mut w, C, Pt::new(0.0, 50.0));
        assert_eq!(ran(&fx), None);
        assert_eq!(w.phase, Phase::Resting);
    }

    #[test]
    fn back_to_the_middle_cancels() {
        let mut w = wheel();
        w.open(C, canvas(), false, false, false, 0.0);
        w.pointer_move(C + Pt::new(0.0, -60.0), 1000.0);
        assert_eq!(w.lit, Some(0));
        w.pointer_move(C, 1001.0);
        w.release(1002.0);
        assert_eq!(ran(&w.take_effects()), None);
        assert!(!w.is_open());
    }

    #[test]
    fn tap_outside_closes_and_tap_on_a_slice_picks() {
        let mut w = wheel();
        w.open(C, canvas(), true, false, false, 0.0);
        w.press_resting(Pt::new(0.0, 0.0), false);
        w.release(10.0);
        assert!(!w.is_open());

        w.open(C, canvas(), true, false, false, 0.0);
        w.take_effects();
        w.press_resting(C + Pt::new(0.0, -60.0), false); // on slot 1
        w.release(10.0);
        assert_eq!(ran(&w.take_effects()), Some(Action::NewNote));
    }

    #[test]
    fn groups_chain_and_back_returns() {
        let mut s = Slots::default();
        s.set("2.1", Feature::Action { name: "Inside".into(), icon: "plus".into(), action: Action::NewNote, now: false })
            .unwrap();
        let (def, _) = build_wheel(&s, "", None);
        let mut w = wheel();
        w.open(C, def, false, true, false, 0.0);
        flick(&mut w, C, Pt::new(60.0, -35.0)); // slot 2: a group
        assert_eq!(w.stack.len(), 2);
        assert_eq!(w.phase, Phase::Resting);
        assert_eq!(w.top().unwrap().back(), Some(4));
        // Flick into Back (slot 5).
        w.press_resting(C, true);
        flick(&mut w, C, Pt::new(-60.0, 35.0));
        assert_eq!(w.stack.len(), 1);
        // Into the group again and pick inside: shows the pick, then runs.
        w.press_resting(C, true);
        flick(&mut w, C, Pt::new(60.0, -35.0));
        w.press_resting(C, true);
        let fx = flick(&mut w, C, Pt::new(0.0, -60.0));
        assert!(fx.contains(&Effect::Run { action: Action::NewNote, delay_ms: FEEL.confirm_ms }));
        assert_eq!(w.phase, Phase::Done);
    }

    #[test]
    fn keys_pick_directions() {
        let mut w = wheel();
        w.open(C, canvas(), true, false, true, 0.0);
        assert_eq!(w.key("s", false, false, 0.0), KeyOut::Handled { prevent: true }); // down: empty
        assert!(w.is_open());
        w.key("w", false, false, 0.0);
        assert_eq!(ran(&w.take_effects()), Some(Action::NewNote));
        assert_eq!(w.key("w", false, false, 0.0), KeyOut::Ignored);
    }

    #[test]
    fn the_leash_means_no_dead_travel() {
        let mut w = wheel();
        w.open(C, canvas(), false, false, false, 0.0);
        w.pointer_move(C + Pt::new(0.0, -300.0), 1000.0); // far past the leash
        assert_eq!(w.lit, Some(0));
        // Turning back a little is enough to leave the slice: the origin came along.
        w.pointer_move(C + Pt::new(0.0, -300.0 + w.leash() + 1.0), 1001.0);
        assert_eq!(w.lit, None);
    }
}
