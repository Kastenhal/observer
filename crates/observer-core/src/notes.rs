//! Notes as nodes: each note is a small plain dot on the canvas, placed where you held.
//!
//! Saved as the same JSON the JS prototype used (IndexedDB "observer", meta key "notes"),
//! so notes made in the old prototype show up in the Rust one.

use crate::groups::{self, Group};
use crate::sort::{self, Item};
use crate::Pt;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub id: String,
    pub x: f64,
    pub y: f64,
    #[serde(default)]
    pub text: String,
    /// Milliseconds since 1970, like JavaScript's Date.now().
    pub created: f64,
    pub updated: f64,
    /// The icon the person picked on the note's wheel (a Lucide name). None: Observer picks one
    /// from the note's words instead (see [`Note::shown_icon`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// What Observer pulled out of the note (see sort.rs). The text above is never changed by it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Item>,
    /// The text the items were made from; when the note changes, they are made again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sorted: Option<String>,
    /// Who sorted it: "claude" or "device".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sorted_by: Option<String>,
    /// The group it belongs to (see groups.rs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Aspects Claude found in this node (for the text in `sorted`). Empty: the device's own rules.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub found: Vec<crate::aspects::Found>,
    /// When it went to the trash. Observer never deletes: trashed notes are kept and can come back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trashed: Option<f64>,
    /// Pinned on the node wheel: gravity never moves it (it still pulls the others).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// Where it was made, if the phone said (Dec 17). Set once, never changed, kept on this device only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
}

/// A spot on Earth: degrees, and how sure the phone was (metres).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub lat: f64,
    pub lon: f64,
    #[serde(default)]
    pub acc: f64,
}

/// Finds nodes by their words (Dec 17): every word you type must appear in the node's text, its
/// items or the names of its aspects (any case, any order). Newest first.
pub fn search<'a>(list: &'a [Note], q: &str, extra: impl Fn(&Note) -> String) -> Vec<&'a Note> {
    let words: Vec<String> = q.split_whitespace().map(|w| w.to_lowercase()).collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<&Note> = list
        .iter()
        .filter(|n| n.trashed.is_none())
        .filter(|n| {
            let mut hay = n.text.to_lowercase();
            for it in &n.items {
                hay.push(' ');
                hay.push_str(&it.text.to_lowercase());
            }
            hay.push(' ');
            hay.push_str(&extra(n).to_lowercase());
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .collect();
    out.sort_by(|a, b| b.created.total_cmp(&a.created));
    out
}

impl Snap {
    /// Moves a node in this snapshot (gravity's drift isn't a change of yours).
    pub fn move_node(&mut self, id: &str, x: f64, y: f64) {
        if let Some(m) = self.list.iter_mut().find(|m| m.id == id) {
            (m.x, m.y) = (x, y);
        }
    }
}

impl Note {
    /// The icon to show: only one the person picked. Icons are optional (Markus, Dec 15), so Observer
    /// no longer picks one by itself. The bool says whether Observer chose it; always false for now.
    pub fn shown_icon(&self) -> Option<(&str, bool)> {
        self.icon.as_deref().map(|i| (i, false))
    }

    /// This node's aspects: Claude's when it found them for the current text, else the device's rules.
    /// Claude's aspects (when it read the current text) plus the device's own rules, each once.
    /// Both, so a person or place found one way in one node and the other way in another still
    /// connects (Markus, Dec 15: focus was missing nodes).
    pub fn aspects(&self) -> Vec<crate::aspects::Aspect> {
        let mut out: Vec<crate::aspects::Aspect> = Vec::new();
        if !self.found.is_empty() && self.sorted.as_deref() == Some(self.text.as_str()) {
            out = self
                .found
                .iter()
                .map(|f| crate::aspects::Aspect { key: crate::aspects::key_of(&f.name), name: f.name.clone(), kind: f.kind })
                .collect();
        }
        for a in crate::aspects::extract(&self.text) {
            // "the cafe" locally and "cafe" from Claude are the same thing.
            let bare = a.key.strip_prefix("the ").unwrap_or(&a.key).to_string();
            if !out.iter().any(|b| b.key == a.key || b.key.strip_prefix("the ").unwrap_or(&b.key) == bare) {
                out.push(a);
            }
        }
        out
    }

    /// The note's title: its first line that has words in it.
    pub fn title(&self) -> &str {
        self.text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("")
    }
}

/// Everything undo needs: the canvas notes, the trash and the groups, as they were.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snap {
    list: Vec<Note>,
    trash: Vec<Note>,
    groups: Vec<Group>,
    #[serde(default)]
    book: crate::aspects::Book,
    #[serde(default)]
    profile: crate::profile::Profile,
    #[serde(default)]
    settings: crate::settings::Settings,
}

/// One change in the history: the notes as they were on the other side of it, what kind of
/// change it was (see [`step_label`]) and when it happened.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub snap: Snap,
    pub what: String,
    pub at: f64,
}

/// The icon and words the history list shows for a kind of change.
pub fn step_label(what: &str) -> (&'static str, &'static str) {
    match what {
        "new-note" => ("New page", "New node"),
        "write" => ("pen-line", "Changed a node"),
        "icon" => ("smile", "Changed an icon"),
        "move" => ("move", "Moved a node"),
        "group" => ("group", "Grouped notes"),
        "trash" => ("trash-2", "Trashed a node"),
        "new-group" => ("circle-dashed", "New group"),
        "trash-group" => ("trash-2", "Removed a group"),
        "aspect" => ("sparkles", "Changed an aspect"),
        "profile" => ("user", "Changed your profile"),
        "pin" => ("pin", "Pinned a node"),
        "unpin" => ("pin-off", "Unpinned a node"),
        "samples" => ("sparkles", "Added sample nodes"),
        "jots" => ("layers", "Added 400 nodes"),
        "setting" => ("settings", "Changed a setting"),
        _ => ("history", "Change"),
    }
}

/// Undo and redo (Markus, Dec 15: Undo upper left, Redo upper right on the main wheel), and the
/// history list behind them. Everything you do is a step: notes, writing, icons, moves, groups,
/// trash. Kept across reloads (meta key "history"), up to [`History::MAX`] steps.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    /// Done steps, oldest first. Each holds the notes as they were BEFORE it.
    pub undo: Vec<Step>,
    /// Undone steps, the next one to redo last. Each holds the notes as they were AFTER it.
    pub redo: Vec<Step>,
}

impl History {
    pub const MAX: usize = 300;

    /// Call after a change, with the notes as they were before it.
    pub fn record(&mut self, before: Snap, what: &str, at: f64) {
        self.undo.push(Step { snap: before, what: what.to_string(), at });
        if self.undo.len() > Self::MAX {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn undo(&mut self, notes: &mut Notes) -> bool {
        let Some(s) = self.undo.pop() else { return false };
        self.redo.push(Step { snap: notes.snap(), what: s.what, at: s.at });
        notes.restore(s.snap);
        true
    }

    pub fn redo(&mut self, notes: &mut Notes) -> bool {
        let Some(s) = self.redo.pop() else { return false };
        self.undo.push(Step { snap: notes.snap(), what: s.what, at: s.at });
        notes.restore(s.snap);
        true
    }

    /// Every step, oldest first, with whether it is done (false: undone, waiting for redo).
    pub fn entries(&self) -> Vec<(&str, f64, bool)> {
        let done = self.undo.iter().map(|s| (s.what.as_str(), s.at, true));
        let undone = self.redo.iter().rev().map(|s| (s.what.as_str(), s.at, false));
        done.chain(undone).collect()
    }

    /// How many steps are done now (0: everything undone).
    pub fn position(&self) -> usize {
        self.undo.len()
    }

    /// Goes back or forward to the point where `to` steps are done. Nothing is lost: steps after
    /// it can still be redone, until you change something.
    pub fn jump(&mut self, to: usize, notes: &mut Notes) -> bool {
        let mut moved = false;
        while self.undo.len() > to && self.undo(notes) {
            moved = true;
        }
        while self.undo.len() < to && self.redo(notes) {
            moved = true;
        }
        moved
    }
}

#[derive(Clone, Debug, Default)]
pub struct Notes {
    pub list: Vec<Note>,
    /// Trashed notes, newest last. Saved apart from the canvas (meta key "trash").
    pub trash: Vec<Note>,
    /// Groups (meta key "groups").
    pub groups: Vec<Group>,
    /// Aspects and what you decided about them (meta key "book").
    pub book: crate::aspects::Book,
    /// Your profile (meta key "profile"): on this device only.
    pub profile: crate::profile::Profile,
    /// Settings (meta key "settings"), undoable like the rest.
    pub settings: crate::settings::Settings,
    /// The note whose editor is open.
    pub open: Option<String>,
    /// Where each id sits in `list`, so finding a note doesn't scan 1,000 of them. Rebuilt when
    /// the list was replaced or changed length (checked by its address and length).
    ix: std::cell::RefCell<(usize, usize, std::collections::HashMap<String, usize>)>,
}

/// What closing a note did.
#[derive(Debug, PartialEq)]
pub enum Closed {
    Nothing,
    Kept(String),
    /// Nothing was written, so there is no note.
    Removed(String),
}

impl Notes {
    fn find(&self, id: &str) -> Option<usize> {
        let key = (self.list.as_ptr() as usize, self.list.len());
        {
            let ix = self.ix.borrow();
            if (ix.0, ix.1) == key {
                if let Some(&i) = ix.2.get(id) {
                    if self.list.get(i).is_some_and(|n| n.id == id) {
                        return Some(i);
                    }
                } else if !self.list.iter().any(|n| n.id == id) {
                    return None; // really not here (a scan, but misses are rare)
                }
            }
        }
        let map = self.list.iter().enumerate().map(|(i, n)| (n.id.clone(), i)).collect();
        *self.ix.borrow_mut() = (key.0, key.1, map);
        self.list.iter().position(|n| n.id == id)
    }
    pub fn get(&self, id: &str) -> Option<&Note> {
        self.find(id).map(|i| &self.list[i])
    }
    pub fn get_mut(&mut self, id: &str) -> Option<&mut Note> {
        self.find(id).map(move |i| &mut self.list[i])
    }

    /// A new note at a canvas point, opened for writing. Whole pixels, like the JS version.
    /// Where a node was made. Only once: a place already there is never replaced.
    pub fn set_place(&mut self, id: &str, place: Place) -> bool {
        match self.list.iter_mut().find(|n| n.id == id) {
            Some(n) if n.place.is_none() => {
                n.place = Some(place);
                true
            }
            _ => false,
        }
    }

    pub fn create(&mut self, id: String, x: f64, y: f64, now: f64) -> &Note {
        self.list.push(Note { id: id.clone(), x: x.round(), y: y.round(), text: String::new(), created: now, updated: now, icon: None, items: Vec::new(), sorted: None, sorted_by: None, trashed: None, group: None, found: Vec::new(), pinned: false, place: None });
        self.open = Some(id);
        self.list.last().unwrap()
    }

    pub fn write(&mut self, id: &str, text: &str, now: f64) {
        if let Some(n) = self.get_mut(id) {
            n.text = text.to_string();
            n.updated = now;
        }
    }

    /// Sets a note's icon. Picking the icon it already has takes it off.
    /// Pins or unpins a node. Returns the new state.
    pub fn toggle_pin(&mut self, id: &str) -> Option<bool> {
        let n = self.get_mut(id)?;
        n.pinned = !n.pinned;
        Some(n.pinned)
    }

    /// Adds the sample nodes (samples.rs) scattered around `centre`, all in one go.
    pub fn add_samples(&mut self, ids: impl Iterator<Item = String>, centre: crate::Pt, now: f64) -> usize {
        let texts = crate::samples::TEXTS;
        let spots = crate::samples::scatter(texts.len(), centre);
        let mut n = 0;
        for ((id, text), p) in ids.zip(texts.iter()).zip(spots) {
            // Spread over the last week and a half (9 h apart), so the day stream has days to scroll.
            let t = now - (texts.len() - n) as f64 * 9.0 * 3_600_000.0;
            self.create(id.clone(), p.x, p.y, t);
            if let Some(note) = self.get_mut(&id) {
                note.text = text.to_string();
            }
            n += 1;
        }
        self.open = None; // create() opens each one for writing; samples are already written
        n
    }

    /// Stress test: many one-line jots spread wide around `centre`, already written, none open.
    pub fn add_jots(&mut self, ids: impl Iterator<Item = String>, n: usize, centre: crate::Pt, now: f64) -> usize {
        let texts = crate::samples::jots(n);
        let spots = crate::samples::scatter(n, centre).into_iter().map(|p| crate::Pt::new((centre.x + (p.x - centre.x) * 0.6).round(), (centre.y + (p.y - centre.y) * 0.6).round()));
        let mut k = 0;
        for ((id, text), p) in ids.zip(texts).zip(spots) {
            self.create(id.clone(), p.x, p.y, now - (n - k) as f64 * 50.0 * 60_000.0); // about two weeks
            if let Some(note) = self.get_mut(&id) {
                note.text = text;
            }
            k += 1;
        }
        self.open = None;
        k
    }

    pub fn set_icon(&mut self, id: &str, icon: &str, now: f64) {
        if let Some(n) = self.get_mut(id) {
            n.icon = if n.icon.as_deref() == Some(icon) { None } else { Some(icon.to_string()) };
            n.updated = now;
        }
    }

    pub fn snap(&self) -> Snap {
        Snap { list: self.list.clone(), trash: self.trash.clone(), groups: self.groups.clone(), book: self.book.clone(), profile: self.profile.clone(), settings: self.settings.clone() }
    }

    pub fn restore(&mut self, s: Snap) {
        self.list = s.list;
        self.trash = s.trash;
        self.groups = s.groups;
        self.book = s.book;
        self.profile = s.profile;
        self.settings = s.settings;
        self.open = None;
    }

    /* ---------- groups ---------- */

    pub fn group(&self, gid: &str) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == gid)
    }

    /// Whether a group (or one of its parents) is `gid`.
    fn in_group<'a>(&'a self, mut g: Option<&'a str>, gid: &str) -> bool {
        let mut hops = 0;
        while let Some(id) = g {
            if id == gid {
                return true;
            }
            g = self.group(id).and_then(|x| x.parent.as_deref());
            hops += 1;
            if hops > 64 {
                break;
            }
        }
        false
    }

    /// The points of every note inside a group, nested groups included.
    pub fn group_notes(&self, gid: &str) -> Vec<Pt> {
        self.notes_without(gid, None)
    }

    fn notes_without(&self, gid: &str, skip: Option<&str>) -> Vec<Pt> {
        self.list
            .iter()
            .filter(|n| Some(n.id.as_str()) != skip && self.in_group(n.group.as_deref(), gid))
            .map(|n| Pt::new(n.x, n.y))
            .collect()
    }

    /// The points a group's outline goes around: its notes, the spots of empty groups inside it,
    /// or, when it holds nothing at all, its own spot.
    pub fn group_points(&self, gid: &str) -> Vec<Pt> {
        self.points_without(gid, None)
    }

    fn points_without(&self, gid: &str, skip: Option<&str>) -> Vec<Pt> {
        let mut pts = self.notes_without(gid, skip);
        for g in &self.groups {
            if g.id != gid && self.in_group(Some(g.id.as_str()), gid) && self.notes_without(&g.id, skip).is_empty() {
                pts.push(Pt::new(g.x, g.y));
            }
        }
        if pts.is_empty() {
            if let Some(g) = self.group(gid) {
                pts.push(Pt::new(g.x, g.y));
            }
        }
        pts
    }

    /// How far a group's outline reaches past its points, in screen pixels: 22 around notes, 40
    /// for an empty group (so there is room to drop a note in), 12 more for each group inside.
    pub fn reach(&self, gid: &str) -> f64 {
        let inner = self.groups.iter().filter(|g| g.parent.as_deref() == Some(gid)).map(|g| self.reach(&g.id) + 12.0).fold(0.0, f64::max);
        let own: f64 = if self.group_notes(gid).is_empty() { 40.0 } else { 22.0 };
        own.max(inner)
    }

    /// The innermost group whose outline holds the point. `k` is the zoom (outlines keep their
    /// size on screen).
    pub fn group_at(&self, p: Pt, k: f64, skip_note: Option<&str>) -> Option<String> {
        let mut best: Option<(usize, String)> = None;
        for g in &self.groups {
            let pts = self.points_without(&g.id, skip_note);
            if groups::dist_to_hull(p, &groups::hull(&pts)) <= self.reach(&g.id) / k {
                let depth = self.depth(&g.id);
                if best.as_ref().is_none_or(|(d, _)| depth > *d) {
                    best = Some((depth, g.id.clone()));
                }
            }
        }
        best.map(|(_, id)| id)
    }

    fn depth(&self, gid: &str) -> usize {
        let mut d = 0;
        let mut g = self.group(gid).and_then(|x| x.parent.clone());
        while let Some(id) = g {
            d += 1;
            g = self.group(&id).and_then(|x| x.parent.clone());
            if d > 64 {
                break;
            }
        }
        d
    }

    /// Outer groups first (for drawing), with how far each outline reaches.
    pub fn groups_outer_first(&self) -> Vec<(String, f64)> {
        let mut gs: Vec<(usize, String)> = self.groups.iter().map(|g| (self.depth(&g.id), g.id.clone())).collect();
        gs.sort_by_key(|(d, _)| *d);
        gs.into_iter().map(|(_, id)| {
            let r = self.reach(&id);
            (id, r)
        }).collect()
    }

    /// An empty group at a point, inside `parent` if given (New group on the wheel).
    pub fn new_group(&mut self, id: String, at: Pt, parent: Option<String>) {
        self.groups.push(Group { id, parent, x: at.x.round(), y: at.y.round() });
    }

    /// Takes a group away. What was inside it (notes and groups) stays, in the group around it.
    pub fn remove_group(&mut self, gid: &str) -> bool {
        let Some(g) = self.group(gid).cloned() else { return false };
        for n in self.list.iter_mut().filter(|n| n.group.as_deref() == Some(gid)) {
            n.group = g.parent.clone();
        }
        for s in self.groups.iter_mut().filter(|s| s.parent.as_deref() == Some(gid)) {
            s.parent = g.parent.clone();
        }
        self.groups.retain(|x| x.id != gid);
        self.tidy_groups();
        true
    }

    /// A dragged note lands at `at`. On another note: the two make a new group (inside that note's
    /// group, if it has one). Inside a group's outline: it joins that group. Anywhere else: it
    /// leaves its group. Groups stay even when empty.
    pub fn drop_note(&mut self, id: &str, at: Pt, on_note: Option<&str>, in_group: Option<String>, new_gid: String, now: f64) {
        // Onto a note that is already in a group: just join that group. (Making a new group inside
        // it each time stacked outline on outline: Markus, Dec 15. Groups inside groups come from
        // New group on a group's wheel instead.)
        let target = on_note.filter(|t| *t != id).and_then(|t| self.get(t)).map(|t| (t.id.clone(), t.group.clone()));
        let (target_group, in_group) = match target {
            Some((_, Some(g))) => (None, Some(g)),
            Some((tid, None)) => (Some((tid, None)), in_group),
            None => (None, in_group),
        };
        let Some(n) = self.get_mut(id) else { return };
        n.x = at.x.round();
        n.y = at.y.round();
        n.updated = now;
        match target_group {
            Some((tid, parent)) => {
                self.groups.push(Group { id: new_gid.clone(), parent, x: at.x, y: at.y });
                for nid in [id, tid.as_str()] {
                    if let Some(m) = self.get_mut(nid) {
                        m.group = Some(new_gid.clone());
                    }
                }
            }
            None => {
                if let Some(n) = self.get_mut(id) {
                    n.group = in_group;
                }
            }
        }
        self.tidy_groups();
    }

    /// Repairs groups stacked inside a group with exactly the same notes (made by an earlier build):
    /// the inner one goes, its notes stay in the outer one. Returns how many were removed.
    pub fn merge_stacked_groups(&mut self) -> usize {
        let mut removed = 0;
        loop {
            let stacked = self.groups.iter().find(|g| {
                let Some(parent) = g.parent.as_deref() else { return false };
                let mine = self.group_notes(&g.id);
                !mine.is_empty() && mine.len() == self.group_notes(parent).len()
            });
            let Some(g) = stacked.map(|g| g.id.clone()) else { break };
            self.remove_group(&g);
            removed += 1;
            if removed > 500 {
                break;
            }
        }
        removed
    }

    /// Keeps each group's spot in the middle of its notes, and clears links to groups that are gone.
    /// A group whose notes all left keeps the spot it had, so it stays where you'd look for it.
    pub fn tidy_groups(&mut self) {
        let ids: Vec<String> = self.groups.iter().map(|g| g.id.clone()).collect();
        for n in self.list.iter_mut() {
            if n.group.as_ref().is_some_and(|g| !ids.contains(g)) {
                n.group = None;
            }
        }
        for gid in &ids {
            let pts = self.group_notes(gid);
            if pts.is_empty() {
                continue;
            }
            let c = pts.iter().fold(Pt::ZERO, |a, p| a + *p) * (1.0 / pts.len() as f64);
            if let Some(g) = self.groups.iter_mut().find(|g| &g.id == gid) {
                g.x = c.x.round();
                g.y = c.y.round();
            }
        }
        let snapshot = self.groups.clone();
        for g in self.groups.iter_mut() {
            if g.parent.as_ref().is_some_and(|p| !snapshot.iter().any(|x| &x.id == p)) {
                g.parent = None;
            }
        }
    }

    /// Moves a note off the canvas into the trash.
    pub fn trash(&mut self, id: &str, now: f64) -> bool {
        let Some(at) = self.list.iter().position(|n| n.id == id) else { return false };
        let mut n = self.list.remove(at);
        n.trashed = Some(now);
        self.trash.push(n);
        self.tidy_groups();
        if self.open.as_deref() == Some(id) {
            self.open = None;
        }
        true
    }

    /// Brings the most recently trashed note back where it was. Returns its id.
    pub fn restore_last(&mut self) -> Option<String> {
        let mut n = self.trash.pop()?;
        n.trashed = None;
        if n.group.as_ref().is_some_and(|g| !self.groups.iter().any(|x| &x.id == g)) {
            n.group = None; // its group was removed while it was away
        }
        let id = n.id.clone();
        self.list.push(n);
        Some(id)
    }

    /// The note's text if its items are missing or out of date.
    pub fn needs_sort(&self, id: &str) -> Option<String> {
        let n = self.get(id)?;
        (!n.text.trim().is_empty() && n.sorted.as_deref() != Some(n.text.as_str())).then(|| n.text.clone())
    }

    /// New items from Observer for the text they were made from. Ignored if the note changed since.
    /// Items you edited are kept; Observer's old ones are replaced.
    pub fn set_items(&mut self, id: &str, from: &str, items: Vec<Item>, by: &str) -> bool {
        let Some(n) = self.get_mut(id) else { return false };
        if n.text != from {
            return false;
        }
        n.items.retain(|i| i.yours);
        n.items.extend(items);
        if by != "claude" {
            n.found.clear(); // Claude's aspects were for older words
        }
        n.sorted = Some(from.to_string());
        n.sorted_by = Some(by.to_string());
        true
    }

    /// Claude's aspects for the text they were found in. Ignored if the node changed since.
    pub fn set_found(&mut self, id: &str, from: &str, found: Vec<crate::aspects::Found>) -> bool {
        let Some(n) = self.get_mut(id) else { return false };
        if n.text != from {
            return false;
        }
        n.found = found;
        true
    }

    /// The rough on-device split, right away (Claude's may replace it a moment later).
    pub fn sort_here(&mut self, id: &str) -> Option<String> {
        let text = self.needs_sort(id)?;
        self.set_items(id, &text, sort::local(&text), "device");
        Some(text)
    }

    /// You rewrote an item: from now on it is yours.
    pub fn edit_item(&mut self, id: &str, i: usize, text: &str, now: f64) {
        if let Some(it) = self.get_mut(id).and_then(|n| n.items.get_mut(i)) {
            it.text = text.to_string();
            it.yours = true;
        }
        if let Some(n) = self.get_mut(id) {
            n.updated = now;
        }
    }

    pub fn remove_item(&mut self, id: &str, i: usize, now: f64) {
        if let Some(n) = self.get_mut(id) {
            if i < n.items.len() {
                n.items.remove(i);
                n.updated = now;
            }
        }
    }

    /// Closes the open note. An empty note is removed.
    pub fn close(&mut self) -> Closed {
        let Some(id) = self.open.take() else { return Closed::Nothing };
        match self.get(&id) {
            Some(n) if n.text.trim().is_empty() => {
                self.list.retain(|n| n.id != id);
                Closed::Removed(id)
            }
            Some(_) => Closed::Kept(id),
            None => Closed::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_finds_every_word_newest_first_and_place_is_set_once() {
        let mut n = Notes::default();
        n.create("a".into(), 0.0, 0.0, 1.0);
        n.create("b".into(), 0.0, 0.0, 2.0);
        n.create("c".into(), 0.0, 0.0, 3.0);
        n.list[0].text = "Coffee with Anna at the park".into();
        n.list[1].text = "Ran in the PARK".into();
        n.list[2].text = "Call mum".into();
        let ids = |v: Vec<&Note>| v.iter().map(|x| x.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(search(&n.list, "park", |_| String::new())), vec!["b", "a"]);
        assert_eq!(ids(search(&n.list, "anna park", |_| String::new())), vec!["a"]);
        assert_eq!(ids(search(&n.list, "family", |x| if x.id == "c" { "Family".into() } else { String::new() })), vec!["c"]);
        assert!(search(&n.list, "  ", |_| String::new()).is_empty());
        assert!(n.set_place("a", Place { lat: 1.0, lon: 2.0, acc: 10.0 }));
        assert!(!n.set_place("a", Place { lat: 9.0, lon: 9.0, acc: 1.0 }));
        assert_eq!(n.get("a").unwrap().place.as_ref().unwrap().lat, 1.0);
    }

    #[test]
    fn empty_note_is_removed_on_close() {
        let mut n = Notes::default();
        n.create("a".into(), 10.4, 20.6, 1.0);
        assert_eq!(n.get("a").unwrap().x, 10.0);
        assert_eq!(n.close(), Closed::Removed("a".into()));
        assert!(n.list.is_empty());
    }

    #[test]
    fn written_note_stays() {
        let mut n = Notes::default();
        n.create("a".into(), 0.0, 0.0, 1.0);
        n.write("a", "milk", 2.0);
        assert_eq!(n.close(), Closed::Kept("a".into()));
        assert_eq!(n.get("a").unwrap().updated, 2.0);
    }

    #[test]
    fn items_follow_the_text_and_keep_your_edits() {
        let mut n = Notes::default();
        n.create("a".into(), 0.0, 0.0, 1.0);
        n.write("a", "Went to the lake. Felt calm", 2.0);
        assert_eq!(n.sort_here("a").as_deref(), Some("Went to the lake. Felt calm"));
        assert_eq!(n.get("a").unwrap().items.len(), 2);
        assert!(n.needs_sort("a").is_none());
        n.edit_item("a", 1, "Calm and happy", 3.0);
        n.write("a", "Went to the lake. Felt calm. Need to buy bread", 4.0);
        assert!(n.sort_here("a").is_some());
        let items = &n.get("a").unwrap().items;
        assert_eq!(items.len(), 4); // your edited item + 3 new ones from Observer
        assert!(items[0].yours && items[0].text == "Calm and happy");
        // an answer for older text is ignored
        assert!(!n.set_items("a", "Went to the lake", vec![], "claude"));
        n.remove_item("a", 0, 5.0);
        assert_eq!(n.get("a").unwrap().items.len(), 3);
    }

    #[test]
    fn title_is_the_first_line_with_words() {
        let mut n = Notes::default();
        n.create("a".into(), 0.0, 0.0, 1.0);
        n.write("a", "\n  Call mom  \nabout Sunday", 2.0);
        assert_eq!(n.get("a").unwrap().title(), "Call mom");
    }

    #[test]
    fn picking_the_same_icon_again_takes_it_off() {
        let mut n = Notes::default();
        n.create("a".into(), 0.0, 0.0, 1.0);
        n.set_icon("a", "user", 2.0);
        assert_eq!(n.get("a").unwrap().icon.as_deref(), Some("user"));
        n.set_icon("a", "user", 3.0);
        assert_eq!(n.get("a").unwrap().icon, None);
    }

    fn three() -> Notes {
        let mut n = Notes::default();
        for (id, x) in [("a", 0.0), ("b", 100.0), ("c", 400.0)] {
            n.create(id.into(), x, 0.0, 1.0);
            n.write(id, id, 1.0);
            n.close();
        }
        n
    }

    #[test]
    fn dropping_on_a_note_groups_and_dragging_out_ungroups() {
        let mut n = three();
        n.drop_note("a", Pt::new(95.0, 5.0), Some("b"), None, "g1".into(), 2.0);
        assert_eq!(n.groups.len(), 1);
        assert_eq!(n.get("a").unwrap().group.as_deref(), Some("g1"));
        assert_eq!(n.get("b").unwrap().group.as_deref(), Some("g1"));
        // inside the outline: c joins
        let g = n.group_at(Pt::new(100.0, 20.0), 1.0, Some("c"));
        assert_eq!(g.as_deref(), Some("g1"));
        n.drop_note("c", Pt::new(100.0, 20.0), None, g, "x".into(), 3.0);
        assert_eq!(n.get("c").unwrap().group.as_deref(), Some("g1"));
        // out again: a leaves, the group keeps b and c
        n.drop_note("a", Pt::new(-300.0, 0.0), None, None, "x".into(), 4.0);
        assert_eq!(n.get("a").unwrap().group, None);
        assert_eq!(n.groups.len(), 1);
        // c and b leave too: the group stays, empty, where its notes were
        n.drop_note("c", Pt::new(600.0, 0.0), None, None, "x".into(), 5.0);
        n.drop_note("b", Pt::new(900.0, 0.0), None, None, "x".into(), 6.0);
        assert_eq!(n.groups.len(), 1);
        assert_eq!(n.group_points("g1"), vec![Pt::new(100.0, 0.0)]);
        assert_eq!(n.reach("g1"), 40.0);
        // a note dropped into the empty outline joins it
        let g = n.group_at(Pt::new(120.0, 10.0), 1.0, Some("a"));
        assert_eq!(g.as_deref(), Some("g1"));
        // and trashing the group keeps its notes
        n.drop_note("a", Pt::new(120.0, 10.0), None, g, "x".into(), 7.0);
        assert!(n.remove_group("g1"));
        assert!(n.groups.is_empty() && n.get("a").unwrap().group.is_none() && n.get("a").is_some());
    }

    #[test]
    fn groups_nest() {
        let mut n = three();
        n.drop_note("a", Pt::new(95.0, 5.0), Some("b"), None, "g1".into(), 2.0);
        n.drop_note("c", Pt::new(100.0, 30.0), None, Some("g1".into()), "x".into(), 3.0);
        // c dropped on b, inside g1: it just stays in g1, no outline stacked on outline
        n.drop_note("c", Pt::new(102.0, 2.0), Some("b"), Some("g1".into()), "gX".into(), 4.0);
        assert_eq!(n.groups.len(), 1);
        assert_eq!(n.get("c").unwrap().group.as_deref(), Some("g1"));
        // a group inside g1 (as New group on g1's wheel makes it), then c and b join it
        n.new_group("g2".into(), Pt::new(100.0, 0.0), Some("g1".into()));
        n.drop_note("c", Pt::new(102.0, 2.0), None, Some("g2".into()), "x".into(), 4.5);
        n.drop_note("b", Pt::new(100.0, 0.0), None, Some("g2".into()), "x".into(), 4.6);
        assert_eq!(n.group_points("g1").len(), 3);
        assert_eq!(n.group_at(Pt::new(101.0, 1.0), 1.0, None).as_deref(), Some("g2"));
        // stacked groups with the same notes get repaired
        let mut m = n.clone();
        m.drop_note("a", Pt::new(98.0, 1.0), None, Some("g2".into()), "x".into(), 4.7);
        assert_eq!(m.merge_stacked_groups(), 1);
        assert!(m.group("g2").is_none() && m.get("a").unwrap().group.as_deref() == Some("g1"));
        assert_eq!(n.reach("g1"), 34.0);
        // an empty group inside g1, made from the wheel
        n.new_group("g3".into(), Pt::new(60.0, 60.0), Some("g1".into()));
        assert_eq!(n.group_at(Pt::new(70.0, 65.0), 1.0, None).as_deref(), Some("g3"));
        assert_eq!(n.reach("g1"), 52.0);
        assert!(n.group_points("g1").contains(&Pt::new(60.0, 60.0)));
    }

    #[test]
    fn undo_and_redo_step_through_changes() {
        let mut n = Notes::default();
        let mut h = History::default();
        let before = n.snap();
        n.create("a".into(), 0.0, 0.0, 1.0);
        n.write("a", "milk", 2.0);
        n.close();
        h.record(before, "new-note", 1.0);
        let before = n.snap();
        n.trash("a", 3.0);
        h.record(before, "trash", 3.0);
        assert!(h.undo(&mut n));
        assert!(n.get("a").is_some() && n.trash.is_empty()); // trash undone
        assert!(h.undo(&mut n));
        assert!(n.list.is_empty()); // creating undone
        assert!(!h.undo(&mut n));
        assert!(h.redo(&mut n) && h.redo(&mut n));
        assert!(n.get("a").is_none() && n.trash.len() == 1);
        assert!(!h.redo(&mut n));
        // a new change clears redo
        h.undo(&mut n);
        let before = n.snap();
        n.set_icon("a", "user", 4.0);
        h.record(before, "icon", 4.0);
        assert!(!h.redo(&mut n));
        // the list, and jumping back and forth in it
        assert_eq!(h.entries().iter().map(|e| (e.0, e.2)).collect::<Vec<_>>(), vec![("new-note", true), ("icon", true)]);
        assert!(h.jump(0, &mut n));
        assert!(n.list.is_empty() && h.position() == 0);
        assert_eq!(h.entries().iter().map(|e| e.2).collect::<Vec<_>>(), vec![false, false]);
        assert!(h.jump(2, &mut n));
        assert_eq!(n.get("a").unwrap().icon.as_deref(), Some("user"));
        // kept across reloads
        let json = serde_json::to_string(&h).unwrap();
        let back: History = serde_json::from_str(&json).unwrap();
        assert_eq!(back, h);
    }

    #[test]
    fn icons_are_optional() {
        let mut n = Notes::default();
        n.create("a".into(), 0.0, 0.0, 1.0);
        n.write("a", "Gym at 6", 2.0);
        assert_eq!(n.get("a").unwrap().shown_icon(), None); // no icon unless you pick one
        n.set_icon("a", "dumbbell", 3.0);
        assert_eq!(n.get("a").unwrap().shown_icon(), Some(("dumbbell", false)));
    }

    #[test]
    fn trash_keeps_the_note_and_undo_brings_it_back() {
        let mut n = Notes::default();
        n.create("a".into(), 5.0, 6.0, 1.0);
        n.write("a", "milk", 2.0);
        assert!(n.trash("a", 3.0));
        assert!(n.get("a").is_none() && n.open.is_none());
        assert_eq!(n.trash[0].trashed, Some(3.0));
        assert_eq!(n.restore_last().as_deref(), Some("a"));
        let a = n.get("a").unwrap();
        assert_eq!((a.x, a.y, a.text.as_str(), a.trashed), (5.0, 6.0, "milk", None));
        assert!(n.restore_last().is_none());
    }

    #[test]
    fn reads_notes_saved_by_the_js_prototype() {
        let js = r#"[{"id":"m4x1abcde","x":120,"y":-40,"text":"hello","created":1765770000000,"updated":1765770001000}]"#;
        let list: Vec<Note> = serde_json::from_str(js).unwrap();
        assert_eq!(list[0].text, "hello");
        assert_eq!(list[0].x, 120.0);
    }
}
