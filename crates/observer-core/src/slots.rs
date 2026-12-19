//! The wheel's slots: every feature in Observer plugs in here, one slot at a time.
//!
//! A wheel has six slots, numbered clockwise from the top. The numbers never change, on any wheel:
//! 1 up, 2 upper right, 3 lower right, 4 down, 5 lower left, 6 upper left.
//!
//! A slot is one of three things:
//! - empty: nothing in it yet. Fully disabled, like an empty slot in a game: drawn as an empty
//!   socket, never lit, picked or focused.
//! - an action: does one thing and closes the wheel.
//! - a group: opens its own wheel of six slots, nested as deep as you like.
//!
//! On a nested wheel the slot facing back the way you came is Back, so it can't hold a feature.
//! (Open a group from slot 2 and its slot 5 is Back.) Anything placed there is refused with a warning.
//!
//! A path is slot numbers joined by dots: "3.1" is slot 1 on the wheel that slot 3 opens.

use crate::geom::opposite;

/// What an action does. The browser side decides how; the logic only names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// A new note where the hold started.
    NewNote,
    /// Give the pressed note this icon (a Lucide name), or take it off if it already has it.
    SetIcon(&'static str),
    /// Move the pressed note to the trash (kept, and undoable).
    TrashNote,
    Undo,
    Redo,
    /// An empty group where the hold started (inside the group you held in, if any).
    NewGroup,
    /// Take away the group you held in. Its notes stay.
    TrashGroup,
    /// Open the history list.
    History,
    Find,
    /// Switch how the canvas lays notes out.
    SetView(ViewMode),
    /// Copy one part of the pressed node to the clipboard (copy.rs).
    Copy(crate::copy::Part),
    /// Settings: how nodes look as stars.
    /// Open your profile.
    Profile,
    /// Pin or unpin the pressed node: gravity leaves it where it is.
    Pin,
    /// Move this node: the next drag carries it, and it stays where you let go (pinned).
    MoveNote,
    /// Fill the space with sample nodes to try gravity (one Undo clears them).
    Samples,
    Jots,
    /// Dec 18 workshop: switch to space n (0-based, as listed).
    Space(u8),
    /// Make a new, empty space (name it, pick its icon).
    NewSpace,
    /// Give the current space this icon.
    SpaceIcon(&'static str),
    /// Turn the cause-and-effect layer on or off for the current space.
    ToggleCause,
    /// Add or take away the try-out data.
    ToggleSamples,
    /// Light up everything the pressed node links to.
    Connections,
    /// Draw a missed link yourself: tap the other node next.
    Link,
    /// Redo the layout of this space (pinned and hand-moved things stay).
    TidyUp,
    /// Aspect wheel (Dec 19): open its sheet.
    AspectOpen,
    /// Give the aspect another name.
    AspectRename,
    /// "Same as...": merge it into another aspect.
    AspectMerge,
    /// "Not an aspect": it stays a plain word.
    AspectRemove,
    /// What kind it is: 0 Person, 1 Place, 2 Activity, 3 Thing, 4 Topic.
    AspectKind(u8),
}

/// How the canvas lays notes out (Markus, Dec 15).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMode {
    /// Notes stay where you put them.
    Free,
    /// Notes sit in their day, inside months and years (days.rs).
    Days,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Feature {
    Action {
        name: String,
        icon: String,
        action: Action,
        /// Runs inside the release itself (a phone keyboard only opens there), skipping the picked flash.
        now: bool,
    },
    Group {
        name: String,
        icon: String,
        slots: Box<Slots>,
    },
}

impl Feature {
    pub fn name(&self) -> &str {
        match self {
            Feature::Action { name, .. } | Feature::Group { name, .. } => name,
        }
    }
}

/// Six slots. Index 0 is slot 1.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slots(pub [Option<Feature>; 6]);

/// One cell of a wheel as it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    /// Nothing here yet: fully disabled.
    Empty,
    /// Faces back the way you came.
    Back,
    Action { name: String, icon: String, action: Action, now: bool },
    Group { name: String, icon: String, slots: Box<Slots> },
}

impl Cell {
    pub fn is_empty(&self) -> bool {
        matches!(self, Cell::Empty)
    }
    pub fn label(&self) -> &str {
        match self {
            Cell::Action { name, .. } | Cell::Group { name, .. } => name,
            Cell::Back => "Back",
            Cell::Empty => "",
        }
    }
}

/// A wheel ready to draw: a name (shown above it) and six cells.
#[derive(Clone, Debug, PartialEq)]
pub struct WheelDef {
    pub name: String,
    pub cells: [Cell; 6],
}

/// Turns slots into what the wheel draws. `from` is the slot index that opened this wheel, if nested.
/// Returns the wheel and any warnings (a feature placed on Back).
pub fn build_wheel(slots: &Slots, name: &str, from: Option<usize>) -> (WheelDef, Vec<String>) {
    let mut warnings = Vec::new();
    let cells = std::array::from_fn(|i| {
        let f = &slots.0[i];
        if from.map(opposite) == Some(i) {
            if let Some(f) = f {
                warnings.push(format!(
                    "Observer: slot {} under slot {} faces back, so it is Back and can't hold \"{}\".",
                    i + 1,
                    from.unwrap() + 1,
                    f.name()
                ));
            }
            return Cell::Back;
        }
        match f {
            None => Cell::Empty,
            Some(Feature::Action { name, icon, action, now }) => {
                Cell::Action { name: name.clone(), icon: icon.clone(), action: *action, now: *now }
            }
            Some(Feature::Group { name, icon, slots }) => {
                Cell::Group { name: name.clone(), icon: icon.clone(), slots: slots.clone() }
            }
        }
    });
    (WheelDef { name: name.to_string(), cells }, warnings)
}

fn parse_path(path: &str) -> Result<Vec<usize>, String> {
    let parts: Result<Vec<usize>, _> = path.split('.').map(|s| s.trim().parse::<usize>()).collect();
    match parts {
        Ok(p) if !p.is_empty() && p.iter().all(|n| (1..=6).contains(n)) => Ok(p.into_iter().map(|n| n - 1).collect()),
        _ => Err(format!("Slot path \"{path}\": use slot numbers 1 to 6 joined by dots.")),
    }
}

impl Slots {
    /// Puts a feature at a path like "3" or "3.1", making empty groups along the way.
    pub fn set(&mut self, path: &str, feature: Feature) -> Result<(), String> {
        let parts = parse_path(path)?;
        let (last, walk) = parts.split_last().unwrap();
        let mut at = self;
        for &n in walk {
            let slot = &mut at.0[n];
            if !matches!(slot, Some(Feature::Group { .. })) {
                *slot = Some(Feature::Group { name: String::new(), icon: String::new(), slots: Box::default() });
            }
            at = match slot {
                Some(Feature::Group { slots, .. }) => slots,
                _ => unreachable!(),
            };
        }
        at.0[*last] = Some(feature);
        Ok(())
    }

    /// Empties the slot at a path.
    pub fn clear(&mut self, path: &str) -> Result<(), String> {
        let parts = parse_path(path)?;
        let (last, walk) = parts.split_last().unwrap();
        let mut at = self;
        for &n in walk {
            at = match &mut at.0[n] {
                Some(Feature::Group { slots, .. }) => slots,
                _ => return Ok(()),
            };
        }
        at.0[*last] = None;
        Ok(())
    }
}

fn act(name: &str, icon: &str, action: Action) -> Feature {
    Feature::Action { name: name.into(), icon: icon.into(), action, now: false }
}

/// The same slots on every wheel where they fit (Markus: slot numbers never change meaning):
/// 1 New note, 2 Redo, 6 Undo (3 and 5 empty). Slot 4 (down) is History on the canvas and
/// Trash on a note or a group.
fn common() -> Slots {
    let mut s = Slots::default();
    s.set("1", Feature::Action { name: "New node".into(), icon: "New page".into(), action: Action::NewNote, now: true })
        .unwrap();
    // Undo on the left, Redo on the right (Markus, Dec 15). The hexagon has no flat sides, so they
    // take the upper corners: 6 (upper left) and 2 (upper right).
    s.set("6", act("Undo", "undo-2", Action::Undo)).unwrap();
    s.set("2", act("Redo", "redo-2", Action::Redo)).unwrap();
    // Slot 3 is empty again: groups were removed (Markus, Dec 15). Code kept in research/dropped/groups-rust.
    // Slot 5 was the View wheel (Free / Days) was removed (Markus, Dec 15: nothing about
    // days or time for now). Code kept in research/dropped/days-view-rust.
    s
}

/// The canvas wheel (press and hold on empty canvas).
pub fn canvas_slots() -> Slots {
    let mut s = common();
    // Find, down (Dec 17: find any node again). History moved into Settings.
    s.set("4", act("Find", "search", Action::Find)).unwrap();
    // Slot 3 empty: the View options (Days / Sky) were removed (Markus, Dec 17: only what has core
    // principles). Code kept in research/dropped/views-and-node-tools-rust.
    // Settings, lower left: 3 Samples (1 Sample nodes, 3 400 nodes; try-outs). Back is 2.
    // Stars and Days look were removed (Markus, Dec 16).
    let mut tries = Slots::default();
    tries.set("1", act("Sample nodes", "sparkles", Action::Samples)).unwrap();
    tries.set("3", act("400 nodes", "layers", Action::Jots)).unwrap();
    let mut settings = Slots::default();
    settings.set("1", act("History", "history", Action::History)).unwrap();
    settings.set("3", Feature::Group { name: "Samples".into(), icon: "flask-conical".into(), slots: Box::new(tries) }).unwrap();
    s.set("5", Feature::Group { name: "Settings".into(), icon: "settings".into(), slots: Box::new(settings) }).unwrap();
    s
}

/// A group's wheel (press and hold inside a group's outline). New note and New group land inside it.
pub fn group_slots() -> Slots {
    let mut s = common();
    s.set("4", act("Trash group", "trash-2", Action::TrashGroup)).unwrap();
    s
}

/// A note's own wheel (press and hold on a note). Slot 1: Icon, which opens five groups of five icons.
/// Slot 4 (bottom): Trash node (Markus, Dec 15).
pub fn note_slots() -> Slots {
    note_slots_with(|_| true)
}

/// A node's wheel: 1 Icon, 2 Copy (only the parts this node has), 4 Trash node.
pub fn note_slots_with(has: impl Fn(crate::copy::Part) -> bool) -> Slots {
    note_slots_for(has, false)
}

/// A node's wheel, with 3 = Pin, or Unpin when it's pinned (Markus, Dec 15: gravity).
pub fn note_slots_for(_has: impl Fn(crate::copy::Part) -> bool, _pinned: bool) -> Slots {
    // Only Trash (down) for now (Markus, Dec 17): Icon, Copy, Pin and Move had no core principle
    // and were removed. Nodes are never edited; Trash is how one goes (and it can come back).
    let mut s = Slots::default();
    s.set("4", Feature::Action { name: "Trash node".into(), icon: "trash-2".into(), action: Action::TrashNote, now: false }).unwrap();
    s
}

/// The main wheel (Dec 18 workshop): 1 New node, 3 Spaces, 4 Find, 6 Undo and history.
/// Slots 2 and 5 stay free on purpose. Redo and Settings live inside Undo and history.
/// `spaces` = (name, icon) in order; the Spaces wheel lists up to five, then "New space".
pub fn main_slots(spaces: &[(String, String)], cause_on: bool, samples_on: bool) -> Slots {
    let mut s = Slots::default();
    s.set("1", Feature::Action { name: "New node".into(), icon: "plus".into(), action: Action::NewNote, now: true }).unwrap();
    s.set("4", Feature::Action { name: "Find".into(), icon: "search".into(), action: Action::Find, now: true }).unwrap();
    // Spaces opens from slot 3, so its Back is slot 6; spaces fill 1, 2, 3, 4, 5.
    let mut sp = Slots::default();
    let free = [0usize, 1, 2, 3, 4];
    for (n, i) in free.iter().enumerate() {
        let path = (i + 1).to_string();
        if let Some((name, icon)) = spaces.get(n) {
            sp.set(&path, act(name, icon, Action::Space(n as u8))).unwrap();
        } else {
            sp.set(&path, Feature::Action { name: "New space".into(), icon: "plus".into(), action: Action::NewSpace, now: true }).unwrap();
            break;
        }
    }
    s.set("3", Feature::Group { name: "Spaces".into(), icon: "orbit".into(), slots: Box::new(sp) }).unwrap();
    // Undo and history opens from slot 6 (Back is 3): flick up-left twice = Undo.
    let mut h = Slots::default();
    h.set("6", act("Undo", "undo-2", Action::Undo)).unwrap();
    h.set("2", act("Redo", "redo-2", Action::Redo)).unwrap();
    h.set("4", act("History", "history", Action::History)).unwrap();
    // Settings opens from slot 5 (Back is 2).
    let mut set = Slots::default();
    let mut icons = Slots::default();
    for (i, ic) in ["sun", "feather", "flame", "moon", "mountain"].iter().enumerate() {
        // Space icon opens from slot 1 (Back is 4): icons in 2, 3, 5, 6, 1... skip Back.
        let slot = [2, 3, 5, 6, 1][i];
        let _ = icons.set(&slot.to_string(), act(&format!("Icon: {ic}"), ic, Action::SpaceIcon(ic)));
    }
    set.set("1", Feature::Group { name: "Space icon".into(), icon: "star".into(), slots: Box::new(icons) }).unwrap();
    set.set("3", act(if cause_on { "Cause links: on" } else { "Cause links: off" }, "git-fork", Action::ToggleCause)).unwrap();
    set.set("5", act(if samples_on { "Remove samples" } else { "Add samples" }, "flask-conical", Action::ToggleSamples)).unwrap();
    set.set("4", act("Tidy up", "layers", Action::TidyUp)).unwrap();
    h.set("5", Feature::Group { name: "Settings".into(), icon: "settings".into(), slots: Box::new(set) }).unwrap();
    s.set("6", Feature::Group { name: "Undo and history".into(), icon: "history".into(), slots: Box::new(h) }).unwrap();
    s
}

/// A node's wheel (Dec 18): 1 Connections, 2 empty, 3 Link, 4 Trash, 5 Pin.
/// No Edit: life nodes are snapshots (world nodes are revised from the open node).
pub fn moment_slots(world: bool, pinned: bool) -> Slots {
    let mut s = Slots::default();
    s.set("1", act("Connections", "waypoints", Action::Connections)).unwrap();
    let _ = world; // slot 2 stays empty: "How does this fit?" removed (Markus, Dec 19)
    s.set("3", act("Link", "link", Action::Link)).unwrap();
    s.set("4", act("Trash", "trash-2", Action::TrashNote)).unwrap();
    s.set("5", act(if pinned { "Unpin" } else { "Pin" }, if pinned { "pin-off" } else { "pin" }, Action::Pin)).unwrap();
    s
}

/// An aspect's wheel (press and hold on an aspect, Dec 19): 1 Open, 2 Rename, 3 Same as…,
/// 4 Not an aspect, 5 Kind (Person, Place, Activity, Thing, Topic; Back is 2).
pub fn aspect_slots(kind: usize) -> Slots {
    let mut s = Slots::default();
    s.set("1", act("Open", "book-open", Action::AspectOpen)).unwrap();
    s.set("2", Feature::Action { name: "Rename".into(), icon: "pencil".into(), action: Action::AspectRename, now: true }).unwrap();
    s.set("3", act("Same as…", "layers", Action::AspectMerge)).unwrap();
    s.set("4", act("Not an aspect", "x", Action::AspectRemove)).unwrap();
    let mut k = Slots::default();
    let kinds = [("Person", "user"), ("Place", "map-pin"), ("Activity", "dumbbell"), ("Thing", "box"), ("Topic", "hash")];
    for (i, (name, icon)) in kinds.iter().enumerate() {
        let slot = [1, 3, 4, 5, 6][i];
        let label = if i == kind { format!("{name} (now)") } else { (*name).to_string() };
        k.set(&slot.to_string(), act(&label, icon, Action::AspectKind(i as u8))).unwrap();
    }
    s.set("5", Feature::Group { name: "Kind".into(), icon: "tag".into(), slots: Box::new(k) }).unwrap();
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aspect_wheel_has_five_slots_and_kinds() {
        let (w, warn) = build_wheel(&aspect_slots(0), "", None);
        assert!(warn.is_empty(), "{warn:?}");
        let labels: Vec<&str> = w.cells.iter().map(Cell::label).collect();
        assert_eq!(labels, vec!["Open", "Rename", "Same as…", "Not an aspect", "Kind", ""]);
    }

    fn act(name: &str) -> Feature {
        Feature::Action { name: name.into(), icon: "Page".into(), action: Action::NewNote, now: false }
    }

    #[test]
    fn canvas_wheel_has_new_note_up_undo_left_redo_right() {
        let (w, warn) = build_wheel(&canvas_slots(), "", None);
        assert!(warn.is_empty());
        let labels: Vec<&str> = w.cells.iter().map(Cell::label).collect();
        assert_eq!(labels, vec!["New node", "Redo", "", "Find", "Settings", "Undo"]);
        let (g, _) = build_wheel(&group_slots(), "Group", None);
        assert_eq!(g.cells[3].label(), "Trash group");
    }

    #[test]
    fn nested_wheel_refuses_its_back_slot() {
        let mut s = Slots::default();
        s.set("2.1", act("Inside")).unwrap();
        s.set("2.5", act("Hidden")).unwrap(); // slot 5 faces back from slot 2
        let Some(Feature::Group { slots, .. }) = &s.0[1] else { panic!("group expected") };
        let (w, warn) = build_wheel(slots, "", Some(1));
        assert_eq!(w.cells[4], Cell::Back);
        assert_eq!(warn.len(), 1);
        assert_eq!(w.cells[0].label(), "Inside");
    }

    #[test]
    fn workshop_wheels() {
        let sp = vec![("Life".to_string(), "sun".to_string()), ("Sela".to_string(), "feather".to_string())];
        let (w, warn) = build_wheel(&main_slots(&sp, false, true), "", None);
        assert!(warn.is_empty());
        let labels: Vec<&str> = w.cells.iter().map(Cell::label).collect();
        assert_eq!(labels, vec!["New node", "", "Spaces", "Find", "", "Undo and history"], "two slots free on purpose");
        let Cell::Group { slots, .. } = &w.cells[2] else { panic!() };
        let (sw, warn) = build_wheel(slots, "Spaces", Some(2));
        assert!(warn.is_empty());
        let l: Vec<&str> = sw.cells.iter().map(Cell::label).collect();
        assert_eq!(l, vec!["Life", "Sela", "New space", "", "", "Back"]);
        let Cell::Group { slots, .. } = &w.cells[5] else { panic!() };
        let (hw, warn) = build_wheel(slots, "", Some(5));
        assert!(warn.is_empty(), "{warn:?}");
        assert_eq!(hw.cells[5].label(), "Undo", "flick up-left twice to undo");
        let Cell::Group { slots, .. } = &hw.cells[4] else { panic!() };
        let (st, warn) = build_wheel(slots, "", Some(4));
        assert!(warn.is_empty(), "{warn:?}");
        let Cell::Group { slots, .. } = &st.cells[0] else { panic!() };
        let (ic, warn) = build_wheel(slots, "", Some(0));
        assert!(warn.is_empty(), "{warn:?}");
        assert_eq!(ic.cells.iter().filter(|c| matches!(c, Cell::Action { .. })).count(), 5);
        let (n, _) = build_wheel(&moment_slots(false, false), "", None);
        assert!(n.cells[1].is_empty(), "slot 2 is empty");
        let (n, _) = build_wheel(&moment_slots(true, true), "", None);
        assert!(n.cells[1].is_empty(), "How does this fit? was removed");
        assert_eq!(n.cells[4].label(), "Unpin");
    }

    #[test]
    fn paths_are_checked() {
        let mut s = Slots::default();
        assert!(s.set("7", act("x")).is_err());
        assert!(s.set("1.0", act("x")).is_err());
        assert!(s.set("", act("x")).is_err());
        s.set("3", act("x")).unwrap();
        s.clear("3").unwrap();
        assert_eq!(s, Slots::default());
    }
}
