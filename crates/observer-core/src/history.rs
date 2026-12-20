//! Undo and redo over whole books (Dec 15 rule: everything is undoable, 200+ steps, kept across reloads).
//!
//! Why it is built like this (Dec 20, speed): the first version kept 240 full copies of the book and
//! saved all of them after every change. With 1,000 nodes that is 240,000 nodes written per tap
//! (over a second of work), read back on every launch, and well over 100 MB of memory on a phone.
//! But one step changes one or two nodes. So, like git, every node is kept once in a shared pool
//! under a fingerprint of its content, and a step is only the list of fingerprints it had, plus the
//! small rest of the book (spaces, aspect nodes, merges). Saving writes only what is new: the step
//! and the nodes it changed.

use crate::space::{Book, Fnv, Moment};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub const HIST_MAX: usize = 240;

/// One undo step: the book as it was, by reference into the pool.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Step {
    id: u64,
    what: String,
    at: f64,
    moments: Vec<u64>,
    trash: Vec<u64>,
    /// Everything else in the book (its moment lists are empty here).
    rest: Book,
}

/// What a save has to write and delete, as storage keys and JSON text. See [`Hist::changes`].
#[derive(Debug, Default)]
pub struct Changes {
    pub put: Vec<(String, String)>,
    pub delete: Vec<String>,
}

/// The list of steps, saved under [`INDEX_KEY`].
#[derive(Serialize, Deserialize)]
struct Index {
    past: Vec<u64>,
    future: Vec<u64>,
}

/// Every key this history saves starts with this, so storage can read them all in one go.
pub const KEY_PREFIX: &str = "h-";
pub const INDEX_KEY: &str = "h-index";

fn step_key(id: u64) -> String {
    format!("h-step-{id:016x}")
}

fn moment_key(h: u64) -> String {
    format!("h-m-{h:016x}")
}

#[derive(Clone, Debug, Default)]
pub struct Hist {
    past: Vec<Step>,
    future: Vec<Step>,
    /// Every node any step refers to, once, by fingerprint.
    pool: HashMap<u64, Moment>,
    seq: u64,
    /// Not yet saved: nodes and steps to write, keys to delete, and whether the list changed.
    new_moments: Vec<(u64, String)>,
    new_steps: Vec<u64>,
    gone: Vec<String>,
    index_dirty: bool,
    /// Steps dropped off the end since the pool was last swept.
    dropped: usize,
}

impl Hist {
    /// Keep `before` as the step that `what` can undo.
    pub fn record(&mut self, before: Book, what: &str, at: f64) {
        let s = self.snapshot(before, what, at);
        self.new_steps.push(s.id);
        self.past.push(s);
        if self.past.len() > HIST_MAX {
            let old = self.past.remove(0);
            self.forget(old.id);
            self.dropped += 1;
        }
        for s in std::mem::take(&mut self.future) {
            self.forget(s.id);
            self.dropped += 1;
        }
        self.index_dirty = true;
        if self.dropped >= 16 {
            self.sweep();
        }
    }

    /// Returns what was undone.
    pub fn undo(&mut self, book: &mut Book) -> Option<String> {
        let s = self.past.pop()?;
        let now = std::mem::replace(book, self.book_of(&s));
        let back = self.snapshot(now, &s.what, s.at);
        self.forget(s.id);
        self.new_steps.push(back.id);
        self.future.push(back);
        self.index_dirty = true;
        Some(s.what)
    }

    pub fn redo(&mut self, book: &mut Book) -> Option<String> {
        let s = self.future.pop()?;
        let now = std::mem::replace(book, self.book_of(&s));
        let back = self.snapshot(now, &s.what, s.at);
        self.forget(s.id);
        self.new_steps.push(back.id);
        self.past.push(back);
        self.index_dirty = true;
        Some(s.what)
    }

    /// Steps, oldest first: (what, when).
    pub fn steps(&self) -> Vec<(&str, f64)> {
        self.past.iter().map(|s| (s.what.as_str(), s.at)).collect()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    /// Go back to just before step `i` (0 = the oldest kept).
    pub fn back_to(&mut self, i: usize, book: &mut Book) {
        while self.past.len() > i {
            if self.undo(book).is_none() {
                break;
            }
        }
    }

    /// Steps made in this session before the saved history finished loading go after the saved ones.
    pub fn after(mut older: Hist, mut newer: Hist) -> Hist {
        older.pool.extend(newer.pool.drain());
        older.new_moments.append(&mut newer.new_moments);
        older.new_steps.append(&mut newer.new_steps);
        older.gone.append(&mut newer.gone);
        if !newer.past.is_empty() {
            for s in std::mem::take(&mut older.future) {
                older.gone.push(step_key(s.id));
            }
            older.future = newer.future;
        }
        older.past.append(&mut newer.past);
        while older.past.len() > HIST_MAX {
            let old = older.past.remove(0);
            older.gone.push(step_key(old.id));
        }
        older.seq = older.seq.max(newer.seq);
        older.index_dirty = true;
        older.sweep();
        older
    }

    /// Everything to save since the last call: new nodes and steps, the step list, keys to delete.
    pub fn changes(&mut self) -> Changes {
        let mut c = Changes { delete: std::mem::take(&mut self.gone), ..Default::default() };
        for (h, json) in self.new_moments.drain(..) {
            c.put.push((moment_key(h), json));
        }
        let all: HashMap<u64, &Step> = self.past.iter().chain(&self.future).map(|s| (s.id, s)).collect();
        for id in self.new_steps.drain(..) {
            if let Some(s) = all.get(&id) {
                c.put.push((step_key(id), serde_json::to_string(s).unwrap_or_default()));
            }
        }
        if std::mem::take(&mut self.index_dirty) {
            let ix = Index { past: self.past.iter().map(|s| s.id).collect(), future: self.future.iter().map(|s| s.id).collect() };
            c.put.push((INDEX_KEY.into(), serde_json::to_string(&ix).unwrap_or_default()));
        }
        c
    }

    /// Rebuild a saved history from what [`Hist::changes`] wrote: every (key, JSON) under [`KEY_PREFIX`].
    /// Anything unreadable or missing is left out rather than failing the whole history.
    pub fn load(saved: Vec<(String, String)>) -> Hist {
        let mut h = Hist::default();
        let mut steps: HashMap<u64, Step> = HashMap::new();
        let mut index: Option<Index> = None;
        for (k, json) in saved {
            if k == INDEX_KEY {
                index = serde_json::from_str(&json).ok();
            } else if let Some(hex) = k.strip_prefix("h-m-") {
                if let (Ok(f), Ok(m)) = (u64::from_str_radix(hex, 16), serde_json::from_str::<Moment>(&json)) {
                    h.pool.insert(f, m);
                }
            } else if let Some(hex) = k.strip_prefix("h-step-") {
                if let (Ok(id), Ok(s)) = (u64::from_str_radix(hex, 16), serde_json::from_str::<Step>(&json)) {
                    steps.insert(id, s);
                }
            }
        }
        let Some(ix) = index else { return h };
        let whole = |s: &Step, pool: &HashMap<u64, Moment>| s.moments.iter().chain(&s.trash).all(|f| pool.contains_key(f));
        for id in ix.past {
            if let Some(s) = steps.remove(&id).filter(|s| whole(s, &h.pool)) {
                h.past.push(s);
            }
        }
        for id in ix.future {
            if let Some(s) = steps.remove(&id).filter(|s| whole(s, &h.pool)) {
                h.future.push(s);
            }
        }
        h.seq = h.past.iter().chain(&h.future).map(|s| s.id & 0x3ff).max().unwrap_or(0);
        // Steps no list mentions (a save cut short) are cleaned away.
        h.gone.extend(steps.keys().map(|id| step_key(*id)));
        h.sweep();
        h
    }

    /// The first history kept everything in one value: bring it over once.
    pub fn from_whole_books(past: Vec<(Book, String, f64)>, future: Vec<(Book, String, f64)>) -> Hist {
        let mut h = Hist::default();
        for (b, what, at) in past {
            let s = h.snapshot(b, &what, at);
            h.new_steps.push(s.id);
            h.past.push(s);
        }
        for (b, what, at) in future {
            let s = h.snapshot(b, &what, at);
            h.new_steps.push(s.id);
            h.future.push(s);
        }
        h.past.drain(..h.past.len().saturating_sub(HIST_MAX));
        h.index_dirty = true;
        h
    }

    fn snapshot(&mut self, mut book: Book, what: &str, at: f64) -> Step {
        let moments = std::mem::take(&mut book.moments).into_iter().map(|m| self.keep(m)).collect();
        let trash = std::mem::take(&mut book.trash).into_iter().map(|m| self.keep(m)).collect();
        self.seq += 1;
        // Unique without a counter that must be saved: the time, plus a sequence for steps in the same millisecond.
        let id = ((at.max(0.0) as u64) << 10) | (self.seq & 0x3ff);
        Step { id, what: what.into(), at, moments, trash, rest: book }
    }

    /// Put a node in the pool (once) and give its fingerprint.
    fn keep(&mut self, m: Moment) -> u64 {
        let json = serde_json::to_string(&m).unwrap_or_default();
        let f = Fnv::new().add(json.as_bytes()).get();
        if let std::collections::hash_map::Entry::Vacant(e) = self.pool.entry(f) {
            e.insert(m);
            self.new_moments.push((f, json));
        }
        f
    }

    fn book_of(&self, s: &Step) -> Book {
        let get = |f: &u64| self.pool.get(f).cloned();
        let mut b = s.rest.clone();
        b.moments = s.moments.iter().filter_map(get).collect();
        b.trash = s.trash.iter().filter_map(get).collect();
        b
    }

    fn forget(&mut self, id: u64) {
        self.new_steps.retain(|s| *s != id);
        self.gone.push(step_key(id));
    }

    /// Let go of nodes no step refers to any more.
    fn sweep(&mut self) {
        self.dropped = 0;
        let used: HashSet<u64> = self.past.iter().chain(&self.future).flat_map(|s| s.moments.iter().chain(&s.trash)).copied().collect();
        let unused: Vec<u64> = self.pool.keys().filter(|f| !used.contains(f)).copied().collect();
        for f in unused {
            self.pool.remove(&f);
            self.gone.push(moment_key(f));
        }
        self.new_moments.retain(|(f, _)| used.contains(f));
    }
}
