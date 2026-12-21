//! The app as workshopped with Markus on Dec 18: spaces, moments, aspects, links, a still layout, Find.
//!
//! "Nodes are loose thoughts; Observer connects loose thoughts."
//!
//! - A [`Space`] is its own canvas: your life, or a world you are building (like the story Sela).
//! - A [`Moment`] is one node: your words, a creation time that never changes, a spot on the canvas.
//!   Life moments are snapshots and are never edited. World moments can be revised, and stay one node
//!   with stacked versions.
//! - Observer splits a moment into idea segments ([`segments`]) and finds the aspects each one
//!   mentions (people, places, things...). Aspects come only from your words, never from guesses.
//! - An aspect mentioned twice in a space becomes an aspect node ([`Anchor`]): a fixed spot that
//!   moments settle near. Layout is "a static chain of thoughts": a moment settles once ([`Book::settle`])
//!   and then never moves, unless you move or pin it.
//! - Links have two layers ([`LinkKind`]): shared aspects, and cause and effect. In life, cause links
//!   come only from your own "because". In worlds Observer may point them out too. Never writes for you.
//!
//! Everything here is plain Rust with tests; the browser side (observer-web) only draws it.

use crate::aspects::{self, AKind, Found};
use crate::Pt;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub use crate::history::Hist;

pub const LIFE: &str = "life";
/// At most this many spaces (the Spaces wheel has five slots besides Back).
pub const MAX_SPACES: usize = 5;
/// An aspect becomes its own node once it comes up this many times in a space.
pub const ANCHOR_AT: usize = 2;
/// The still layout (see "layout: electron shells" in Book).
/// The current layout rules: 4 = electron shells, spaced out (Dec 20). Saves from before get one Tidy up.
pub const LAYOUT: u32 = 7;
/// The golden angle: the search spiral that finds a free spot for a new aspect.
const GOLDEN: f64 = 2.399_963_229_728_653;
/// Shell 1 sits this far from its aspect; each next shell this much further out.
const SHELL_R1: f64 = 42.0;
const SHELL_STEP: f64 = 34.0;
/// How far past its outermost thought an atom reaches in the zoomed-out shape.
const ATOM_PAD: f64 = 24.0;
/// The least room between two thoughts.
const SEAT_GAP: f64 = 22.0;
/// Gaps between two aspects' room: small when they share thoughts, wide when they share none.
const GAP_NEAR: f64 = 60.0;
const GAP_FAR: f64 = 120.0;

/// The radius of shell n (1 = innermost).
pub fn shell_radius(n: usize) -> f64 {
    SHELL_R1 + SHELL_STEP * (n.max(1) - 1) as f64
}

/// How many thoughts shell n holds: 2, 8, 18, 32 ... (2n², like electrons).
fn shell_holds(n: usize) -> usize {
    2 * n * n
}

/// Which shell a thought wants, by how much it is about its aspect: the share of its ideas that
/// name the aspect, split between every aspect it names. All about it = shell 1.
fn shell_for(relevance: f64) -> usize {
    match relevance {
        r if r >= 0.75 => 1,
        r if r >= 0.4 => 2,
        _ => 3,
    }
}

/// The room an aspect keeps: the shells its thoughts need now, with space to grow by half,
/// and never less than the three shells relevance can ask for, so atoms don't overlap.
fn reach(n: usize) -> f64 {
    let want = (n.max(2) as f64 * 1.5).ceil() as usize;
    let (mut shells, mut held) = (3, shell_holds(1) + shell_holds(2) + shell_holds(3));
    while held < want {
        shells += 1;
        held += shell_holds(shells);
    }
    shell_radius(shells) + 10.0
}
/// Icons a space can wear (line icons, Lucide names).
pub const SPACE_ICONS: &[&str] = &["sun", "feather", "flame", "moon", "mountain", "waves", "leaf", "compass", "castle", "book-open", "globe", "shell"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SpaceKind {
    /// Your days. Moments are snapshots; cause links only from your own words.
    #[default]
    Life,
    /// A world you build. Moments can be revised (versions); Observer may point out causes.
    World,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Space {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub kind: SpaceKind,
    /// The cause-and-effect layer: on by default in worlds, off in life.
    pub cause: bool,
    /// Where you last looked in this space (x, y, zoom).
    #[serde(default)]
    pub view: Option<(f64, f64, f64)>,
    /// Where thoughts with no aspect gather (set once).
    #[serde(default)]
    pub loose: Option<(f64, f64)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Version {
    pub text: String,
    pub at: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Moment {
    pub id: String,
    pub space: String,
    /// When you made it (ms since 1970). Locked: nothing ever changes it.
    pub created: f64,
    /// Your words (in a world: the latest version).
    pub text: String,
    /// Earlier versions, oldest first (worlds only).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub versions: Vec<Version>,
    pub x: f64,
    pub y: f64,
    /// Settled already: its spot is final.
    #[serde(default)]
    pub placed: bool,
    /// Pinned, or moved by hand: it stays exactly here (it still gets links).
    #[serde(default)]
    pub pinned: bool,
    /// You have opened it since Observer caught its ideas (the quiet count goes away).
    #[serde(default)]
    pub seen: bool,
    /// Made by talking: the original audio is kept with it.
    #[serde(default)]
    pub recording: bool,
    /// Aspects named for it from outside the text (sample data, or Claude later), each checked against the words.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub given: Vec<Found>,
    /// Links you drew yourself (ids of other moments).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<String>,
    /// Causes Observer pointed out in a world (ids of moments this one follows from).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub causes: Vec<String>,
    /// A scene pulled out of a life moment: that moment's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Part of the try-out data (one switch takes it all away again).
    #[serde(default)]
    pub sample: bool,
    /// The aspect it settled with (its key); the spoke at rest goes there. Set once, by settle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<String>,
}

impl Moment {
    pub fn pos(&self) -> Pt {
        Pt::new(self.x, self.y)
    }
    /// Every version's words, newest last.
    pub fn all_versions(&self) -> Vec<&str> {
        self.versions.iter().map(|v| v.text.as_str()).chain(std::iter::once(self.text.as_str())).collect()
    }
}

/// An aspect node: a person, place, thing... that came up at least twice in a space. It gets a spot
/// once and keeps it, so moments about it gather around it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub space: String,
    pub key: String,
    pub name: String,
    pub kind: AKind,
    pub x: f64,
    pub y: f64,
    /// You moved it by hand: Tidy up leaves it where it is.
    #[serde(default)]
    pub moved: bool,
}

impl Anchor {
    pub fn pos(&self) -> Pt {
        Pt::new(self.x, self.y)
    }
}

/// One idea Observer caught in a moment, with the aspects it mentions.
#[derive(Clone, Debug, PartialEq)]
pub struct Seg {
    pub text: String,
    pub aspects: Vec<Asp>,
    /// What the line is doing: Where, Did, Felt, Thought or To-do (word list, Dec 19).
    pub part: crate::sort::Kind,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Asp {
    pub key: String,
    pub name: String,
    pub kind: AKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LinkKind {
    /// Both mention this aspect (its key).
    Aspect(String),
    /// This moment follows from the other (Observer's, worlds only, or your "because").
    CauseFrom,
    /// The other follows from this one.
    CauseTo,
    /// You drew it.
    Yours,
    /// A scene pulled from a life moment, or the life moment it came from.
    Scene,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub other: String,
    pub kind: LinkKind,
    /// The segment of this moment it comes from, if any.
    pub seg: Option<usize>,
    /// Your words said so ("because"): not Observer's suggestion.
    pub yours: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Book {
    pub spaces: Vec<Space>,
    pub moments: Vec<Moment>,
    #[serde(default)]
    pub anchors: Vec<Anchor>,
    #[serde(default)]
    pub trash: Vec<Moment>,
    pub current: String,
    /// Your corrections, remembered forever (undoable): "this is the same as that" ...
    #[serde(default)]
    pub merged: Vec<Merge>,
    /// ... and "this is not an aspect" (space, key). Observer never brings it back.
    #[serde(default)]
    pub removed: Vec<(String, String)>,
    /// Which layout rules the saved positions follow; older saves are tidied once (see LAYOUT).
    #[serde(default)]
    pub layout: u32,
}

/* ---------- reading each moment once (Dec 20, speed) ----------
Reading a moment (splitting it into ideas, finding its aspects) is the slowest thing Observer
does, and drawing a space asked for it again for every moment, every time anything changed:
with 1,000 nodes that was over a second per tap. What a moment's reading depends on is small and
known: its words, the aspects named for it, and its space's aspect nodes, merges and removals.
So each reading is kept under a fingerprint of exactly those, and only read again when one of
them changes. Every copy of a book (undo history) shares the same readings. */

thread_local! {
    /// Readings of moments, by fingerprint of everything a reading depends on. Every book shares it
    /// (undo history, reloads): same inputs, same answer.
    static MEMO: std::cell::RefCell<HashMap<u64, std::rc::Rc<Vec<Seg>>>> = std::cell::RefCell::new(HashMap::new());
}

/// Above this many kept readings, start over (old ones are for words no longer on the canvas).
const MEMO_MAX: usize = 20_000;

/// The aspects of a reading, each once, in the order they first come up.
fn unique_aspects(segs: &[Seg]) -> Vec<Asp> {
    let mut out: Vec<Asp> = Vec::new();
    for a in segs.iter().flat_map(|s| &s.aspects) {
        if !out.iter().any(|b| b.key == a.key) {
            out.push(a.clone());
        }
    }
    out
}

/// Words that say WHEN something happened ("Sunday", "June", "the weekend"). Never aspects
/// (Dec 20, Markus): when is a node's time, not what it is about. A person called June stays.
const WHEN: &[&str] = &[
    "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "weekend", "weekday", "today", "tonight",
    "tomorrow", "yesterday", "january", "february", "march", "april", "june", "july", "august", "september",
    "october", "november", "december", "spring", "summer", "autumn", "winter",
];

fn is_when(key: &str) -> bool {
    WHEN.contains(&key.trim_start_matches("the ").trim_end_matches('s'))
}

/// How many of a thought's sentences are about an aspect: the ones that name it, and for a
/// person, the ones after it that only say he, she or they ("Coffee with Jonas. He is nervous.").
fn sentences_about(text: &str, asps: &[Asp], key: &str) -> usize {
    let words = |t: &str| t.split(|c: char| !c.is_alphanumeric() && c != '\'').map(str::to_lowercase).filter(|w| !w.is_empty()).collect::<Vec<_>>();
    let names = |ws: &[String], a: &Asp| {
        let k = words(&a.key);
        !k.is_empty() && ws.windows(k.len()).any(|w| w.iter().zip(&k).all(|(x, y)| x == y || x.strip_suffix("'s") == Some(y)))
    };
    let mut last_person: Option<&str> = None;
    let mut n = 0;
    for sentence in text.split(['.', '!', '?', '\n']).filter(|t| !t.trim().is_empty()) {
        let ws = words(sentence);
        let people: Vec<&Asp> = asps.iter().filter(|a| a.kind == AKind::Person && names(&ws, a)).collect();
        let refers = people.is_empty() && last_person == Some(key) && ws.iter().any(|w| PRONOUNS.contains(&w.as_str()));
        if refers || asps.iter().any(|a| a.key == key && names(&ws, a)) {
            n += 1;
        }
        if let Some(p) = people.last() {
            last_person = Some(&p.key);
        }
    }
    n
}

const PRONOUNS: &[&str] = &["he", "she", "they", "him", "her", "them", "his", "hers", "their"];

/// FNV-1a: a small, fast hash that gives the same answer on every device and every build.
pub(crate) struct Fnv(u64);

impl Fnv {
    pub(crate) fn new() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
    pub(crate) fn add(&mut self, bytes: &[u8]) -> &mut Self {
        for b in bytes {
            self.0 = (self.0 ^ *b as u64).wrapping_mul(0x0100_0000_01b3);
        }
        // A separator, so "ab"+"c" and "a"+"bc" differ.
        self.0 = (self.0 ^ 0xff).wrapping_mul(0x0100_0000_01b3);
        self
    }
    pub(crate) fn get(&self) -> u64 {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Merge {
    pub space: String,
    pub from: String,
    pub into: String,
}

/* ---------- words ---------- */

/// Words the device's rules may catch that are never aspects (capitalised starters, adjectives).
const NOT_ASPECTS: &[&str] = &[
    "because", "feeling", "feel", "felt", "thought", "idea", "stuff", "honestly", "year", "at", "after", "before", "when", "then", "so", "but", "and", "later", "today", "yesterday", "tomorrow",
    "i", "we", "elder", "younger", "older", "first", "last", "next", "other", "same", "whole", "only", "maybe", "also", "still",
    "coffee", "long", "short", "bad", "good", "great", "nice", "lunch", "dinner", "breakfast", "morning", "evening", "night", "home",
    "just", "really", "finally", "again", "everything", "nothing", "something", "everyone", "someone",
];

/* ---------- which words become aspects (Dec 19) ----------
Root cause (Markus: "stones don't make sense as aspects; job and work should be one"):
the rules matched surface words, with no test for "would you ever open this?" and no
idea that two words mean one thing. Now:
1. THE ASPECT TEST: specific (a named person, a named place, your own job, a named story
   element) + it recurs (an aspect node needs two mentions) + something you'd look up.
   Generic common nouns (stones, tyre, coffee) stay plain words inside nodes.
2. ONE THING, ONE ASPECT: words that mean the same merge (work, job, shift, office);
   plurals and "the" collapse in akey(). Embeddings on the device later.
3. YOUR CORRECTIONS STICK: Merge and Remove on the aspect sheet are remembered. */

/// Words that mean one thing: (key, shown name, kind, words).
const ALIASES: &[(&str, &str, AKind, &[&str])] = &[
    ("work", "Work", AKind::Topic, &["work", "job", "shift", "office", "boss", "career", "workplace", "coworker", "colleague"]),
    ("mum", "Mum", AKind::Person, &["mum", "mom", "mother", "mama", "mam", "mummy", "mommy"]),
    ("dad", "Dad", AKind::Person, &["dad", "father", "papa", "daddy"]),
    ("running", "Running", AKind::Activity, &["run", "running", "jog", "jogging"]),
    ("drawing", "Drawing", AKind::Activity, &["sketch", "sketching", "drawing", "draw", "doodling"]),
    ("sleep", "Sleep", AKind::Topic, &["sleep", "slept", "insomnia", "nap"]),
    ("gym", "Gym", AKind::Place, &["gym", "fitness studio"]),
    ("money", "Money", AKind::Topic, &["money", "rent", "budget", "salary", "savings", "debt"]),
    ("health", "Health", AKind::Topic, &["health", "doctor", "illness"]),
];
/// People you'd name by role.
const KIN: &[&str] = &[
    "mum", "dad", "sister", "brother", "grandma", "grandpa", "granny", "nan", "wife", "husband", "partner",
    "boyfriend", "girlfriend", "son", "daughter", "aunt", "uncle", "cousin", "niece", "nephew", "baby", "kid", "kids",
];
/// Places people go back to by their common name.
const PLACES: &[&str] = &[
    "gym", "harbour", "harbor", "beach", "office", "park", "garden", "church", "school", "university", "cafe",
    "pub", "library", "lake", "river", "forest", "market", "studio", "pool", "airport", "hospital", "farm",
    "cabin", "allotment", "village", "castle", "vault", "temple", "keep", "city",
];

/// The one key and name for a word that has synonyms ("job" -> work / Work).
pub fn canon(key: &str) -> Option<(&'static str, &'static str, AKind)> {
    ALIASES.iter().find(|(k, _, _, words)| *k == key || words.contains(&key)).map(|(k, n, kind, _)| (*k, *n, *kind))
}

/// All the words that count as saying this aspect.
fn words_for(key: &str) -> Vec<&str> {
    match ALIASES.iter().find(|(k, ..)| *k == key) {
        Some((_, _, _, w)) => w.to_vec(),
        None => vec![key],
    }
}

/// Is it written like a name somewhere in the text (capital letter, not just starting the sentence)?
fn written_as_name(text: &str, key: &str) -> bool {
    let toks: Vec<&str> = text.split_whitespace().collect();
    let first = key.split_whitespace().last().unwrap_or(key);
    toks.iter().enumerate().any(|(i, t)| {
        let w = t.trim_matches(|c: char| !c.is_alphanumeric()).replace("'s", "");
        let sentence_start = i == 0 || toks[i - 1].ends_with(['.', '!', '?']);
        singular(&w.to_lowercase()) == first && w.chars().next().is_some_and(|c| c.is_uppercase()) && !sentence_start
    })
}

/// The aspect test: specific, and something you'd look up.
fn worth_aspect(key: &str, kind: AKind, text: &str) -> bool {
    if canon(key).is_some() {
        return true;
    }
    let low = format!(" {} ", text.to_lowercase());
    match kind {
        AKind::Person => written_as_name(text, key) || KIN.contains(&key),
        AKind::Place => written_as_name(text, key) || PLACES.contains(&key) || low.contains(&format!("'s {key}")),
        AKind::Activity => true,
        AKind::Thing => written_as_name(text, key) || low.contains(&format!(" my {key}")) || low.contains(&format!(" our {key}")),
        AKind::Topic => written_as_name(text, key),
    }
}

/// A key that matches across moments: lowercase, no "the", no "'s", singular-ish.
pub fn akey(name: &str) -> String {
    let mut k = name.trim().to_lowercase();
    for p in ["the ", "a ", "an ", "my ", "our "] {
        if let Some(r) = k.strip_prefix(p) {
            k = r.to_string();
        }
    }
    if let Some(r) = k.strip_suffix("'s") {
        k = r.to_string();
    }
    let k: Vec<String> = k.split_whitespace().map(singular).collect();
    k.join(" ")
}

fn singular(w: &str) -> String {
    let w = w.trim_matches(|c: char| !c.is_alphanumeric() && c != '-');
    if w.len() > 4 && w.ends_with('s') && !["ss", "us", "is", "as", "os", "ys"].iter().any(|e| w.ends_with(e)) {
        w[..w.len() - 1].to_string()
    } else {
        w.to_string()
    }
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '-'))
        .filter(|w| !w.is_empty())
        .map(|w| singular(&w.to_lowercase().replace("'s", "")))
        .collect()
}

/// Does `text` say this aspect (whole words)?
pub fn says(text: &str, key: &str) -> bool {
    let need: Vec<&str> = key.split_whitespace().collect();
    if need.is_empty() {
        return false;
    }
    let have = words(text);
    have.windows(need.len()).any(|w| w.iter().zip(&need).all(|(a, b)| a == b))
}

/// How an aspect's name is shown: capitalised like a name ("mum" -> "Mum",
/// "the harbour" -> "Harbour", "the Order" stays "The Order").
pub fn shown(name: &str) -> String {
    let n = name.trim();
    let (lead, rest) = match n.split_once(' ') {
        Some((t, r)) if t.eq_ignore_ascii_case("the") => (r.chars().next().is_some_and(|c| c.is_uppercase()), r),
        _ => (false, n),
    };
    const SMALL: &[&str] = &["of", "and", "the", "in", "on", "at", "to", "a", "an", "for", "de", "van", "von"];
    let words: Vec<String> = rest
        .split_whitespace()
        .enumerate()
        .map(|(i, w)| {
            if i > 0 && SMALL.contains(&w) {
                return w.to_string();
            }
            let mut cs = w.chars();
            cs.next().map(|f| f.to_uppercase().collect::<String>() + cs.as_str()).unwrap_or_default()
        })
        .collect();
    let body = words.join(" ");
    if lead { format!("The {body}") } else { body }
}

/// An idea reads as a sentence: it ends with a full stop unless it already ends with one.
fn punctuate(s: String) -> String {
    let t = s.trim_end_matches([',', ';', ':', '-', ' ']).to_string();
    match t.chars().last() {
        None => t,
        Some(c) if matches!(c, '.' | '!' | '?' | '\u{2026}' | '"' | '\u{201d}' | ')') => t,
        Some(_) => t + ".",
    }
}

/* ---------- splitting a ramble into ideas ----------
How people talk when they jot (research, Dec 18): a new idea is flagged by a cue
phrase ("anyway", "oh and", "another thing", "by the way"), a time shift
("tomorrow", "this morning"), or a turn to intent ("I need to", "remind me").
A sentence that starts by pointing back ("it", "that", "she", "because") carries
the same idea on. Voice transcripts often have no full stops, so cues matter more
than punctuation. Fillers ("um", "uh", "you know") are left out of the idea, never
out of the original. Later a model can add tone and pauses. */

/// Cues that open a new idea wherever they appear.
const CUE_ANY: &[&str] = &[
    "anyway", "anyways", "oh and", "oh also", "oh yeah and", "another thing", "the other thing",
    "speaking of", "on another note", "on a different note", "by the way", "other than that",
    "besides that", "and then", "after that", "side note", "random thought", "remind me",
    "don't forget", "dont forget", "note to self", "unrelated but", "also random",
];
/// Cues that open a new idea only after a pause (a comma, or "and / but / so"): intent, a time shift,
/// or a turn inward ("I feel", "honestly", "I was thinking").
const CUE_SOFT: &[&str] = &[
    "also", "then i", "then we", "later", "afterwards", "meanwhile", "plus", "on top of that",
    "okay so", "ok so", "alright so", "so yeah", "and yeah", "i need to", "i have to", "i gotta",
    "i should", "i want to", "i wanna", "need to", "have to", "i'm thinking", "i was thinking",
    "i wonder", "i feel", "i'm feeling", "i felt", "honestly", "tomorrow", "tonight",
    "this morning", "this afternoon", "this evening", "yesterday", "last night", "next week",
    "earlier today", "later today", "at work", "at home",
];
/// Words a pause sounds like in a transcript.
const PAUSE_WORDS: &[&str] = &["and", "but", "so", "then", "um", "uh", "like", "okay", "ok", "yeah", "anyway"];
/// A sentence that starts like this carries the idea before it on.
const CARRY_ON: &[&str] = &[
    "it", "it's", "its", "that", "that's", "this", "which", "because", "cause", "'cause", "he", "he's",
    "she", "she's", "they", "they're", "there", "though", "plus it", "so it", "but it", "but he",
    "but she", "but they", "and it", "and he", "and she", "and they", "and that", "which", "still",
    "even", "especially", "probably", "maybe because",
];
const FILLERS: &[&str] = &["um", "umm", "uh", "uhh", "uhm", "erm", "er", "hmm", "mm"];
const LEAD_TRIM: &[&str] = &[
    "oh yeah and", "oh and", "oh also", "okay so", "ok so", "alright so", "so yeah",
    "and yeah", "anyway", "anyways", "and also", "and", "but anyway", "so", "oh", "yeah", "okay", "ok",
    "also", "by the way", "on another note", "on a different note", "other than that", "side note",
    "random thought", "unrelated but", "like",
];
const TAIL_TRIM: &[&str] = &[
    "and yeah", "so yeah", "or whatever", "and stuff", "and everything", "you know", "and", "but", "so",
    "or", "like", "yeah", "anyway",
];

fn plain(w: &str) -> String {
    w.replace('\u{2019}', "'").trim_matches(|c: char| !(c.is_alphanumeric() || c == '\'')).to_lowercase()
}

fn starts_with_phrase(toks: &[String], phrase: &str) -> bool {
    let p: Vec<&str> = phrase.split(' ').collect();
    toks.len() >= p.len() && toks.iter().zip(&p).all(|(a, b)| a == b)
}

/// Tidy one idea: no fillers, no dangling joiners, first letter up.
fn tidy(words: &[&str]) -> String {
    let mut w: Vec<&str> = words.iter().copied().filter(|t| !FILLERS.contains(&plain(t).as_str())).collect();
    // "you know," and "I mean," as fillers in the middle.
    let mut i = 0;
    while i + 1 < w.len() {
        let pair = format!("{} {}", plain(w[i]), plain(w[i + 1]));
        if (pair == "you know" || pair == "i mean") && w[i + 1].ends_with(',') {
            w.drain(i..i + 2);
        } else {
            i += 1;
        }
    }
    loop {
        let low: Vec<String> = w.iter().map(|t| plain(t)).collect();
        let Some(p) = LEAD_TRIM.iter().find(|p| starts_with_phrase(&low, p)) else { break };
        let n = p.split(' ').count();
        if n >= w.len() {
            break;
        }
        w.drain(..n);
    }
    loop {
        let low: Vec<String> = w.iter().rev().map(|t| plain(t)).collect();
        let Some(p) = TAIL_TRIM.iter().find(|p| {
            let rev: Vec<&str> = p.split(' ').rev().collect();
            low.len() > rev.len() && low.iter().zip(&rev).all(|(a, b)| a == b)
        }) else {
            break;
        };
        let n = p.split(' ').count();
        w.truncate(w.len() - n);
    }
    let mut s = w.join(" ");
    s = s.trim_matches(|c: char| c == ',' || c == ';' || c == '-' || c.is_whitespace()).to_string();
    let mut cs = s.chars();
    match cs.next() {
        Some(f) => f.to_uppercase().collect::<String>() + cs.as_str(),
        None => s,
    }
}

/// One ramble, split into ideas. Each idea is tidied; the original text is never changed.
pub fn segments(text: &str) -> Vec<String> {
    // (words, opened by a cue or a new line)
    let mut pieces: Vec<(Vec<&str>, bool)> = Vec::new();
    for line in text.split('\n') {
        let toks: Vec<&str> = line.split_whitespace().collect();
        let low: Vec<String> = toks.iter().map(|t| plain(t)).collect();
        let mut cur: Vec<&str> = Vec::new();
        let mut hard = true;
        let mut i = 0;
        while i < toks.len() {
            let real = cur.iter().filter(|t| !FILLERS.contains(&plain(t).as_str())).count();
            if real >= 3 {
                let prev = cur.last().copied().unwrap_or("");
                let paused = prev.ends_with(',') || PAUSE_WORDS.contains(&plain(prev).as_str());
                let rest = &low[i..];
                let cue = CUE_ANY.iter().any(|p| starts_with_phrase(rest, p))
                    || (paused && CUE_SOFT.iter().any(|p| starts_with_phrase(rest, p)));
                if cue {
                    pieces.push((std::mem::take(&mut cur), hard));
                    hard = true;
                }
            }
            cur.push(toks[i]);
            let t = toks[i];
            if t.ends_with(['.', '!', '?', ';']) || t.ends_with(".\"") || t.ends_with("?\"") {
                pieces.push((std::mem::take(&mut cur), hard));
                hard = false;
            }
            i += 1;
        }
        if !cur.is_empty() {
            pieces.push((cur, hard));
        }
    }
    // Join what carries on: tiny bits, and sentences that point back.
    let mut out: Vec<String> = Vec::new();
    for (words, hard) in pieces {
        let idea = tidy(&words);
        if idea.is_empty() {
            continue;
        }
        let n = idea.split_whitespace().count();
        let low: Vec<String> = words.iter().map(|t| plain(t)).filter(|t| !FILLERS.contains(&t.as_str())).collect();
        let carries = !hard && CARRY_ON.iter().any(|p| starts_with_phrase(&low, p));
        if let Some(prev) = out.last_mut() {
            if n < 3 || carries {
                let joint = if prev.ends_with(['.', '!', '?']) { " " } else { ", " };
                let body = if joint == ", " {
                    let mut cs = idea.chars();
                    cs.next().map(|f| f.to_lowercase().collect::<String>() + cs.as_str()).unwrap_or_default()
                } else {
                    idea.clone()
                };
                prev.push_str(joint);
                prev.push_str(&body);
                continue;
            }
        }
        out.push(idea);
    }
    out.into_iter().map(punctuate).collect()
}

/* ---------- the book ---------- */

/// A node saved by the prototype before the workshop build (IndexedDB meta key "notes"). Only read
/// once, the first time a device opens this build, to bring those nodes into Life.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct OldNote {
    pub id: String,
    #[serde(default)]
    pub text: String,
    pub created: f64,
    #[serde(default)]
    pub found: Vec<Found>,
    #[serde(default)]
    pub trashed: Option<f64>,
}

impl Book {
    /// A first book: the earlier prototype's nodes (oldest first, trashed and empty ones left out)
    /// settled into Life, then the samples.
    pub fn from_old_notes(old: Vec<OldNote>, now: f64) -> Book {
        let mut b = Book::new();
        let mut old: Vec<OldNote> = old.into_iter().filter(|n| !n.text.trim().is_empty() && n.trashed.is_none()).collect();
        old.sort_by(|a, b| a.created.total_cmp(&b.created));
        for n in old {
            b.moments.push(Moment {
                id: n.id.clone(),
                space: LIFE.into(),
                created: n.created,
                text: n.text.trim().to_string(),
                versions: Vec::new(),
                x: 0.0,
                y: 0.0,
                placed: false,
                pinned: false,
                seen: true,
                recording: false,
                given: n.found,
                links: Vec::new(),
                causes: Vec::new(),
                from: None,
                home: None,
                sample: false,
            });
            b.settle(&n.id);
        }
        b.add_samples(now);
        b
    }

    pub fn new() -> Self {
        Book { spaces: vec![Space { id: LIFE.into(), name: "Life".into(), icon: "sun".into(), kind: SpaceKind::Life, cause: false, view: None, loose: None }], current: LIFE.into(), layout: LAYOUT, ..Default::default() }
    }

    pub fn space(&self, id: &str) -> Option<&Space> {
        self.spaces.iter().find(|s| s.id == id)
    }
    pub fn space_mut(&mut self, id: &str) -> Option<&mut Space> {
        self.spaces.iter_mut().find(|s| s.id == id)
    }
    pub fn here(&self) -> &Space {
        self.space(&self.current).or(self.spaces.first()).expect("a space")
    }
    pub fn get(&self, id: &str) -> Option<&Moment> {
        self.moments.iter().find(|m| m.id == id)
    }
    pub fn get_mut(&mut self, id: &str) -> Option<&mut Moment> {
        self.moments.iter_mut().find(|m| m.id == id)
    }
    pub fn in_space<'a>(&'a self, space: &'a str) -> impl Iterator<Item = &'a Moment> + 'a {
        self.moments.iter().filter(move |m| m.space == space)
    }
    pub fn anchors_in<'a>(&'a self, space: &'a str) -> impl Iterator<Item = &'a Anchor> + 'a {
        self.anchors.iter().filter(move |a| a.space == space)
    }
    pub fn anchor(&self, space: &str, key: &str) -> Option<&Anchor> {
        self.anchors.iter().find(|a| a.space == space && a.key == key)
    }

    /// A new space (a world), empty, up to [`MAX_SPACES`]. Returns its id.
    pub fn add_space(&mut self, id: String, name: &str, icon: &str) -> Option<String> {
        if self.spaces.len() >= MAX_SPACES {
            return None;
        }
        let name = name.trim();
        let name = if name.is_empty() { "Untitled" } else { name };
        self.spaces.push(Space { id: id.clone(), name: name.chars().take(40).collect(), icon: icon.into(), kind: SpaceKind::World, cause: true, view: None, loose: None });
        Some(id)
    }

    /// The ideas Observer caught in a moment, each with the aspects it mentions.
    pub fn segs(&self, m: &Moment) -> Vec<Seg> {
        self.reading(m).as_ref().clone()
    }

    /// The fingerprint of what [`Book::read`] looks at in a space: its aspect nodes, merges, removals.
    fn context_key(&self, space: &str) -> u64 {
        let mut h = Fnv::new();
        h.add(space.as_bytes());
        for a in self.anchors_in(space) {
            h.add(a.key.as_bytes()).add(a.name.as_bytes()).add(a.kind.label().as_bytes());
        }
        for g in self.merged.iter().filter(|g| g.space == space) {
            h.add(g.from.as_bytes()).add(g.into.as_bytes());
        }
        for (_, k) in self.removed.iter().filter(|(sp, _)| sp == space) {
            h.add(k.as_bytes());
        }
        h.get()
    }

    /// A moment's reading, read once and then kept (see [`MEMO`]).
    fn reading(&self, m: &Moment) -> std::rc::Rc<Vec<Seg>> {
        self.reading_in(m, self.context_key(&m.space))
    }

    /// The same, for many moments of one space: `ctx` is [`Book::context_key`] of the moment's space.
    fn reading_in(&self, m: &Moment, ctx: u64) -> std::rc::Rc<Vec<Seg>> {
        let mut h = Fnv(ctx);
        h.add(m.text.as_bytes());
        for f in &m.given {
            h.add(f.name.as_bytes()).add(f.kind.label().as_bytes());
        }
        let key = h.get();
        if let Some(r) = MEMO.with(|c| c.borrow().get(&key).cloned()) {
            return r;
        }
        let r = std::rc::Rc::new(self.read(m));
        MEMO.with(|c| {
            let mut memo = c.borrow_mut();
            if memo.len() >= MEMO_MAX {
                memo.clear();
            }
            memo.insert(key, r.clone());
        });
        r
    }

    /// Every aspect each moment of a space mentions, by moment id (one reading pass).
    fn aspects_by_moment<'a>(&'a self, space: &'a str) -> HashMap<&'a str, Vec<Asp>> {
        let ctx = self.context_key(space);
        self.in_space(space).map(|m| (m.id.as_str(), unique_aspects(&self.reading_in(m, ctx)))).collect()
    }

    /// Read a moment from scratch: split it into ideas and find the aspects each one mentions.
    fn read(&self, m: &Moment) -> Vec<Seg> {
        let known: Vec<&Anchor> = self.anchors_in(&m.space).collect();
        let texts = segments(&m.text);
        let mut segs: Vec<Seg> = texts.into_iter().map(|t| Seg { part: crate::sort::classify(&t), text: t, aspects: Vec::new() }).collect();
        if segs.is_empty() {
            return segs;
        }
        let space = m.space.clone();
        let add = |s: &mut Seg, a: Asp| {
            // Feelings are not aspects (word list, Dec 19); old saves may still name one.
            if crate::sort::EMOTIONS.contains(&a.key.as_str()) {
                return;
            }
            // One thing, one aspect: synonyms first, then your merges.
            let mut a = match canon(&a.key) {
                Some((k, n, kind)) => Asp { key: k.into(), name: n.into(), kind },
                None => a,
            };
            for _ in 0..8 {
                let Some(mg) = self.merged.iter().find(|g| g.space == space && g.from == a.key) else { break };
                a.key = mg.into.clone();
                if let Some(t) = self.anchor(&space, &mg.into) {
                    a.name = t.name.clone();
                    a.kind = t.kind;
                }
            }
            if self.removed.iter().any(|(sp, k)| *sp == space && *k == a.key) || (a.kind != AKind::Person && is_when(&a.key)) {
                return;
            }
            // An aspect node's name and kind win (you may have renamed it or changed its kind).
            if let Some(t) = self.anchor(&space, &a.key) {
                a.name = t.name.clone();
                a.kind = t.kind;
            }
            if a.key.len() >= 2 && !s.aspects.iter().any(|b| b.key == a.key) {
                s.aspects.push(a);
            }
        };
        // Named for it (samples, later Claude): kept only where its words say so.
        for f in &m.given {
            let key = akey(&f.name);
            let mut placed = false;
            for s in segs.iter_mut() {
                if says(&s.text, &key) && worth_aspect(&key, f.kind, &s.text) {
                    add(s, Asp { key: key.clone(), name: shown(&f.name), kind: f.kind });
                    placed = true;
                }
            }
            let _ = placed; // never assumed: a name the words don't say is left out
        }
        for s in segs.iter_mut() {
            // Aspects this space already knows, wherever the words say them.
            for a in &known {
                if words_for(&a.key).iter().any(|w| says(&s.text, w)) || self.merged.iter().any(|g| g.space == m.space && g.into == a.key && says(&s.text, &g.from)) {
                    add(s, Asp { key: a.key.clone(), name: shown(&a.name), kind: a.kind });
                }
            }
            // Names and places the device's own rules find.
            for a in aspects::extract(&s.text) {
                let key = akey(&a.name);
                if NOT_ASPECTS.contains(&key.as_str()) {
                    continue;
                }
                // A single capitalised word that only starts the sentence ("Quick test...") is usually not a name.
                let first = s.text.split_whitespace().next().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).unwrap_or("");
                if !a.name.contains(' ') && first == a.name && !s.text[first.len()..].contains(&a.name) {
                    continue;
                }
                if !worth_aspect(&key, a.kind, &s.text) {
                    continue;
                }
                add(s, Asp { key, name: shown(&a.name), kind: a.kind });
            }
            // Words with a known meaning ("job", "jogging") even when no rule named them.
            for (k, n, kind, words) in ALIASES {
                if words.iter().any(|w| says(&s.text, w)) {
                    add(s, Asp { key: (*k).into(), name: (*n).into(), kind: *kind });
                }
            }
        }
        segs
    }

    /// Every aspect a moment mentions, once.
    pub fn aspects_of(&self, m: &Moment) -> Vec<Asp> {
        unique_aspects(&self.reading(m))
    }

    /// The aspect a thought lives with: the one it settled with, if that still has a node.
    pub fn home_of(&self, m: &Moment) -> Option<&Anchor> {
        m.home.as_deref().and_then(|k| self.anchor(&m.space, k))
    }

    /// Where a thought should live: of the aspects it names that have a node, the one you
    /// mention least (the most specific; a tie goes to the one named first).
    fn pick_home(&self, m: &Moment) -> Option<String> {
        let asps: Vec<Asp> = self.aspects_of(m).into_iter().filter(|a| self.anchor(&m.space, &a.key).is_some()).collect();
        let text = m.text.to_lowercase();
        let named_at = |a: &Asp| text.find(a.key.as_str()).unwrap_or(usize::MAX);
        asps.iter()
            .min_by_key(|a| (std::cmp::Reverse(sentences_about(&m.text, &asps, &a.key)), named_at(a)))
            .map(|a| a.key.clone())
    }

    /// Bring saves made under older layout rules in line, once (pinned and hand-moved stay).
    pub fn upgrade_layout(&mut self) {
        if self.layout >= LAYOUT {
            return;
        }
        let spaces: Vec<String> = self.spaces.iter().map(|s| s.id.clone()).collect();
        for sp in spaces {
            self.tidy_layout(&sp);
        }
        self.layout = LAYOUT;
    }

    /// Which moments mention each aspect, per key, in a space.
    pub fn mentions(&self, space: &str) -> HashMap<String, Vec<String>> {
        let mut out: HashMap<String, Vec<String>> = HashMap::new();
        let ctx = self.context_key(space);
        for m in self.in_space(space) {
            for a in unique_aspects(&self.reading_in(m, ctx)) {
                out.entry(a.key).or_default().push(m.id.clone());
            }
        }
        out
    }

    /* ---------- layout: electron shells (Dec 20, Markus: "each node is an electron, aspects
    are atoms, relevancy is what separates the shells") ----------
    What you need when you look at a space: (1) see what your life or world is made of at a
    glance, (2) see which parts belong together, (3) see how much each thought is about its
    aspect, (4) nothing ever shifts under you.
    - ONE HOME (Dec 20, Markus: a harbour/Jonas/Sunday thought landed on Sunday): a thought
      lives with what it is mainly about: (1) the aspect most of its sentences are about,
      counting "he/she/they" right after a person as that person; (2) on a tie, the one you
      named first, since people lead with what they mean to talk about. Days, months and
      seasons are never aspects at all (see WHEN): when is the node's time.
    - SHELLS: around its aspect (the nucleus) a thought takes a seat on a ring. Relevance (the
      share of its ideas that name the aspect, split between every aspect it names) picks the
      ring: all about it = shell 1, shared with one more = shell 2, with several = shell 3.
      Shell n holds 2n² thoughts (2, 8, 18, 32); a full shell sends the thought one ring out.
      On its ring it takes the free seat facing its other aspects, so it leans toward them.
      A new thought takes a free seat and never pushes an older one.
    - LINES at rest: faint shell rings plus one short spoke from each thought to its nucleus.
      Its other aspects show when you open it (Connections).
    - DISTANCE MEANS SOMETHING: aspects that share thoughts sit side by side with a small gap;
      aspects that share nothing keep a wide gap. Each keeps room for its shells to grow.
    - LOOSE THOUGHTS (no aspect) sit on shells around an empty spot below the landmarks.
    Same standing rules: each thing settles once and stays still; zoom never moves anything;
    pinned or hand-moved things never move. Tidy up redoes a whole space, undoable. */

    /// A spiral out from `around` (same answer every time): the first point `ok` accepts.
    fn spiral(around: Pt, ok: impl Fn(Pt) -> bool) -> Pt {
        for i in 0..6000 {
            let r = (i as f64).sqrt() * 10.0;
            let a = i as f64 * GOLDEN;
            let p = Pt::new((around.x + r * a.cos()).round(), (around.y + r * a.sin()).round());
            if ok(p) {
                return p;
            }
        }
        around
    }

    /// Where a new aspect goes: touching the aspects it shares thoughts with, a wide gap from the
    /// rest, with room for its shells.
    fn place_anchor(&self, space: &str, key: &str, mentions: &HashMap<String, Vec<String>>, skip: &str) -> Pt {
        let mine: HashSet<&String> = mentions.get(key).map(|v| v.iter().collect()).unwrap_or_default();
        let count = |k: &str| mentions.get(k).map_or(0, |v| v.len());
        let me = reach(count(key));
        // (where, how far it must stay, how many thoughts it shares with this one)
        let others: Vec<(Pt, f64, usize)> = self
            .anchors_in(space)
            .filter(|b| b.key != key)
            .map(|b| {
                let shared = mentions.get(&b.key).map_or(0, |v| v.iter().filter(|i| mine.contains(i)).count());
                (b.pos(), me + reach(count(&b.key)) + if shared > 0 { GAP_NEAR } else { GAP_FAR }, shared)
            })
            .collect();
        let near: Vec<(Pt, f64)> = others.iter().filter(|o| o.2 > 0).map(|o| (o.0, o.2 as f64)).collect();
        let target = if !near.is_empty() {
            let w: f64 = near.iter().map(|(_, w)| w).sum();
            near.iter().fold(Pt::ZERO, |acc, (p, wt)| acc + *p * (*wt / w))
        } else if !others.is_empty() {
            centroid(&others.iter().map(|o| o.0).collect::<Vec<_>>())
        } else {
            // The first landmark: where its thoughts are, or the middle of an empty space.
            let pts: Vec<Pt> = mine.iter().filter_map(|i| self.get(i)).filter(|o| o.placed && o.id != skip).map(|o| o.pos()).collect();
            if pts.is_empty() { Pt::ZERO } else { centroid(&pts) }
        };
        // Never on a thought. Its own loose thoughts are the exception: they move to it right after.
        let theirs: Vec<Pt> = self.in_space(space).filter(|m| m.placed && m.id != skip && !(mine.contains(&m.id) && m.home.is_none() && !m.pinned)).map(|m| m.pos()).collect();
        Self::spiral(target, |p| others.iter().all(|(o, d, _)| (*o - p).len() >= *d) && theirs.iter().all(|o| (*o - p).len() >= SHELL_R1))
    }

    /// Move an aspect by hand: its thoughts come with it (pinned ones stay), like a nucleus
    /// and its electrons.
    pub fn move_anchor(&mut self, space: &str, key: &str, to: Pt) {
        let Some(a) = self.anchors.iter_mut().find(|a| a.space == space && a.key == key) else { return };
        a.moved = true;
        let d = to - a.pos();
        self.shift_anchor(space, key, d);
    }

    /// While you drag an aspect, the others make way: any aspect whose shells it touches moves
    /// straight out of the way with its thoughts, and so on down the line. Run it on the layout
    /// from before the drag each time, so they spring back once you pass (Dec 21, Markus: "alive
    /// when you move them, settle when you let go"). Pinned thoughts stay.
    pub fn make_room(&mut self, space: &str, key: &str) {
        let mentions = self.mentions(space);
        let r = |k: &str| reach(mentions.get(k).map_or(0, |v| v.len()));
        let Some(start) = self.anchor(space, key).map(|a| a.pos()) else { return };
        let keys: Vec<String> = self.anchors_in(space).map(|a| a.key.clone()).collect();
        // Settle overlaps pair by pair: the dragged one never gives way; of two others, the one
        // further from it does (so the push ripples outward).
        for _ in 0..60 {
            let mut changed = false;
            for i in 0..keys.len() {
                for j in i + 1..keys.len() {
                    let (pa, pb) = (self.anchor(space, &keys[i]).unwrap().pos(), self.anchor(space, &keys[j]).unwrap().pos());
                    let need = r(&keys[i]) + r(&keys[j]);
                    let d = (pa - pb).len();
                    if d >= need - 0.5 {
                        continue;
                    }
                    let a_moves = keys[j] == *key || (keys[i] != *key && (pa - start).len() > (pb - start).len());
                    let (mover, from, to) = if a_moves { (&keys[i], pb, pa) } else { (&keys[j], pa, pb) };
                    let gap = to - from;
                    let dir = if d > 0.01 { gap * (1.0 / d) } else { Pt::new(1.0, 0.0) };
                    self.shift_anchor(space, mover, dir * (need - d + 1.0));
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    fn shift_anchor(&mut self, space: &str, key: &str, d: Pt) {
        let d = Pt::new(d.x.round(), d.y.round());
        if let Some(a) = self.anchors.iter_mut().find(|a| a.space == space && a.key == key) {
            a.x += d.x;
            a.y += d.y;
        }
        for m in self.moments.iter_mut().filter(|m| m.space == space && m.home.as_deref() == Some(key) && !m.pinned) {
            m.x += d.x;
            m.y += d.y;
        }
    }

    /// Where a dropped aspect ends up: the nearest spot to where you let go with room for its
    /// shells and every other aspect's shells, and no other thought inside its first shell.
    pub fn drop_anchor(&mut self, space: &str, key: &str) {
        let Some(at) = self.anchor(space, key).map(|a| a.pos()) else { return };
        let mentions = self.mentions(space);
        let r = |k: &str| reach(mentions.get(k).map_or(0, |v| v.len()));
        let others: Vec<(Pt, f64)> = self.anchors_in(space).filter(|b| b.key != key).map(|b| (b.pos(), r(key) + r(&b.key))).collect();
        let theirs: Vec<Pt> = self.in_space(space).filter(|m| m.placed && m.home.as_deref() != Some(key)).map(|m| m.pos()).collect();
        let to = Self::spiral(at, |p| others.iter().all(|(o, d)| (*o - p).len() >= *d) && theirs.iter().all(|o| (*o - p).len() >= SHELL_R1));
        self.move_anchor(space, key, to);
    }

    /// Let a thought go back to its shell (Dec 21, Markus: let go of a thought that isn't pinned,
    /// or unpin one, and it snaps back): seated again around its home, or with the loose ones.
    pub fn unpin(&mut self, id: &str) {
        let Some(m) = self.get_mut(id) else { return };
        m.pinned = false;
        m.placed = false;
        let space = m.space.clone();
        self.settle(id);
        self.reseat(&space);
    }

    /// Where a dropped pinned thought ends up: the nearest spot to where you let go that is not
    /// on an aspect or another thought. It stays there (pinned).
    pub fn drop_moment(&mut self, id: &str) {
        let Some(m) = self.get(id) else { return };
        let (space, at) = (m.space.clone(), m.pos());
        let anchors: Vec<Pt> = self.anchors_in(&space).map(|a| a.pos()).collect();
        let others: Vec<Pt> = self.in_space(&space).filter(|o| o.id != id && o.placed).map(|o| o.pos()).collect();
        let to = Self::spiral(at, |p| anchors.iter().all(|o| (*o - p).len() >= SHELL_R1 - 1.0) && others.iter().all(|o| (*o - p).len() >= SEAT_GAP));
        let m = self.get_mut(id).unwrap();
        m.x = to.x;
        m.y = to.y;
        m.pinned = true;
    }

    /// The one spot where thoughts with no aspect gather (fixed once per space, once there are landmarks).
    fn loose_spot(&mut self, space: &str) -> Pt {
        if let Some((x, y)) = self.space(space).and_then(|s| s.loose) {
            return Pt::new(x, y);
        }
        let mentions = self.mentions(space);
        let all: Vec<(Pt, f64)> = self.anchors_in(space).map(|a| (a.pos(), reach(mentions.get(&a.key).map_or(0, |v| v.len())))).collect();
        if all.is_empty() {
            return Pt::ZERO;
        }
        let c = centroid(&all.iter().map(|a| a.0).collect::<Vec<_>>());
        let low = all.iter().map(|(p, r)| p.y + r).fold(f64::MIN, f64::max);
        let p = Pt::new(c.x.round(), (low + GAP_FAR).round());
        if let Some(s) = self.space_mut(space) {
            s.loose = Some((p.x, p.y));
        }
        p
    }

    /// Redo the layout of a whole space on request. The most mentioned aspect goes first, then
    /// always the one most tied to those already placed, so related ones end up side by side.
    /// Pinned thoughts and aspects you moved stay put.
    pub fn tidy_layout(&mut self, space: &str) {
        let mentions = self.mentions(space);
        let old: Vec<Anchor> = self.anchors.iter().filter(|a| a.space == space).cloned().collect();
        self.anchors.retain(|a| a.space != space || a.moved);
        for m in self.moments.iter_mut().filter(|m| m.space == space && !m.pinned) {
            m.placed = false;
        }
        if let Some(s) = self.space_mut(space) {
            s.loose = None;
        }
        let mut todo: Vec<String> = mentions.iter().filter(|(_, v)| v.len() >= ANCHOR_AT).map(|(k, _)| k.clone()).collect();
        todo.sort();
        while !todo.is_empty() {
            let placed: Vec<&String> = self.anchors_in(space).map(|a| &a.key).collect();
            let tie = |k: &String| -> usize {
                let mine: HashSet<&String> = mentions[k].iter().collect();
                placed.iter().map(|p| mentions.get(*p).map_or(0, |v| v.iter().filter(|i| mine.contains(i)).count())).sum()
            };
            let (i, _) = todo.iter().enumerate().max_by(|(_, a), (_, b)| (tie(a), mentions[*a].len()).cmp(&(tie(b), mentions[*b].len())).then(b.cmp(a))).unwrap();
            let key = todo.remove(i);
            if self.anchor(space, &key).is_some() {
                continue;
            }
            let Some(o) = old.iter().find(|a| a.key == key).cloned().or_else(|| {
                let id = mentions.get(&key)?.first()?;
                let m = self.get(id)?;
                self.aspects_of(m).into_iter().find(|a| a.key == key).map(|a| Anchor { space: space.into(), key: a.key, name: a.name, kind: a.kind, x: 0.0, y: 0.0, moved: false })
            }) else {
                continue;
            };
            let at = self.place_anchor(space, &key, &mentions, "");
            self.anchors.push(Anchor { x: at.x, y: at.y, moved: false, ..o });
        }
        // Hand-moved aspects stay where you put them, unless that is inside another's shells.
        let moved: Vec<String> = self.anchors_in(space).filter(|a| a.moved).map(|a| a.key.clone()).collect();
        for k in moved {
            self.drop_anchor(space, &k);
        }
        let mut ids: Vec<(f64, String)> = self.in_space(space).filter(|m| !m.placed).map(|m| (m.created, m.id.clone())).collect();
        ids.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, id) in ids {
            self.settle(&id);
        }
    }

    /// Settle a thought once (see the layout note above): a seat on a shell of its home aspect,
    /// or on the loose shells. An aspect mentioned for the second time gets its own node
    /// first. Pinned thoughts stay put. Returns where it settled.
    pub fn settle(&mut self, id: &str) -> Option<Pt> {
        let m = self.get(id)?.clone();
        let space = m.space.clone();
        let mentions = self.mentions(&space);
        // New aspect nodes, for aspects that now come up often enough.
        for a in self.aspects_of(&m) {
            let ids = mentions.get(&a.key).cloned().unwrap_or_default();
            if ids.len() < ANCHOR_AT || self.anchor(&space, &a.key).is_some() {
                continue;
            }
            let at = self.place_anchor(&space, &a.key, &mentions, id);
            self.anchors.push(Anchor { space: space.clone(), key: a.key.clone(), name: a.name.clone(), kind: a.kind, x: at.x, y: at.y, moved: false });
            // Thoughts that waited loose for this aspect now have a home: they settle there (once).
            for o in ids.iter().filter(|o| *o != id) {
                if self.get(o).is_some_and(|o| o.placed && o.home.is_none() && !o.pinned) {
                    self.get_mut(o).unwrap().placed = false;
                    self.settle(o);
                }
            }
        }
        if m.pinned {
            if let Some(mm) = self.get_mut(id) {
                mm.placed = true;
            }
            return Some(m.pos());
        }
        let key = self.pick_home(&m);
        self.seat_with(id, key)
    }

    /// Seat every seated thought of a space again around its home, oldest first, keeping its
    /// home and shell. Runs live while you drag, so thoughts turn to face their other aspects
    /// and close up gaps on their shells (Dec 21, Markus). Pinned and loose thoughts stay.
    pub fn reseat(&mut self, space: &str) {
        let mut ids: Vec<(f64, String, String)> = self
            .in_space(space)
            .filter(|m| m.placed && !m.pinned)
            .filter_map(|m| m.home.clone().filter(|k| self.anchor(space, k).is_some()).map(|k| (m.created, m.id.clone(), k)))
            .collect();
        ids.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, id, _) in &ids {
            self.get_mut(id).unwrap().placed = false;
        }
        for (_, id, k) in ids {
            self.seat_with(&id, Some(k));
        }
    }

    fn seat_with(&mut self, id: &str, key: Option<String>) -> Option<Pt> {
        let m = self.get(id)?.clone();
        let space = m.space.clone();
        let centre_of = |k: &str| self.anchor(&space, k).map(|a| a.pos());
        let others: Vec<Pt> = self.aspects_of(&m).iter().filter(|a| Some(&a.key) != key.as_ref()).filter_map(|a| centre_of(&a.key)).collect();
        let centre = match key.as_deref().and_then(centre_of) {
            Some(home) => home,
            None => self.loose_spot(&space),
        };
        let toward = (!others.is_empty()).then(|| centroid(&others));
        let shell = shell_for(key.as_deref().map_or(1.0, |k| self.relevance(&m, k)));
        let home = self.seat(&space, id, centre, shell, toward);
        let mm = self.get_mut(id)?;
        mm.x = home.x;
        mm.y = home.y;
        mm.placed = true;
        mm.home = key;
        Some(home)
    }

    /// How much a thought is about one aspect (0..1): the share of its ideas that name it,
    /// split between every aspect the thought names.
    fn relevance(&self, m: &Moment, key: &str) -> f64 {
        let segs = self.reading(m);
        if segs.is_empty() {
            return 1.0;
        }
        let about = segs.iter().filter(|s| s.aspects.iter().any(|a| a.key == key)).count() as f64 / segs.len() as f64;
        about / unique_aspects(&segs).len().max(1) as f64
    }

    /// A free seat on shell `shell` around `centre`, or further out when it is full. Shell n has
    /// 2n² evenly spaced seats; with `toward`, the free one facing it, else the first from the top.
    fn seat(&self, space: &str, skip: &str, centre: Pt, shell: usize, toward: Option<Pt>) -> Pt {
        let others: Vec<Pt> = self.in_space(space).filter(|m| m.id != skip && m.placed).map(|m| m.pos()).collect();
        let anchors: Vec<Pt> = self.anchors_in(space).map(|a| a.pos()).collect();
        let free = |p: Pt| others.iter().all(|o| (*o - p).len() >= SEAT_GAP) && anchors.iter().all(|o| (*o - p).len() >= SHELL_R1 - 1.0);
        for n in shell..shell + 40 {
            let (r, k) = (shell_radius(n), shell_holds(n));
            // Each shell turns a little, so seats don't line up ring to ring.
            let turn = n as f64 * 0.5;
            let seats = (0..k).map(|i| {
                let a = -std::f64::consts::FRAC_PI_2 + turn + i as f64 * std::f64::consts::TAU / k as f64;
                Pt::new((centre.x + r * a.cos()).round(), (centre.y + r * a.sin()).round())
            });
            let pick = match toward {
                Some(t) => seats.filter(|p| free(*p)).min_by(|a, b| (*a - t).len().total_cmp(&(*b - t).len())),
                None => seats.into_iter().find(|p| free(*p)),
            };
            if let Some(p) = pick {
                return p;
            }
        }
        centre
    }

    /// Each aspect's atom as one circle (its centre, out to its outermost thought), for the
    /// zoomed-out shape (blob.rs).
    pub fn atoms(&self, space: &str) -> Vec<(Pt, f64)> {
        self.anchors_in(space)
            .map(|a| {
                let far = self.in_space(space).filter(|m| m.home.as_deref() == Some(&a.key)).map(|m| (m.pos() - a.pos()).len()).fold(0.0, f64::max);
                (a.pos(), far.max(SHELL_R1) + ATOM_PAD)
            })
            .collect()
    }

    /// The shell rings to draw: for each aspect, every ring out to its outermost thought.
    pub fn shells(&self, space: &str) -> Vec<(Pt, f64)> {
        let mut out = Vec::new();
        for a in self.anchors_in(space) {
            // Rings reach its seated thoughts; one you moved away by hand doesn't stretch them.
            let far = self.in_space(space).filter(|m| m.home.as_deref() == Some(&a.key) && !m.pinned).map(|m| (m.pos() - a.pos()).len()).fold(0.0, f64::max);
            if far <= 0.0 {
                continue;
            }
            let outer = ((far - SHELL_R1) / SHELL_STEP).round().max(0.0) as usize + 1;
            out.extend((1..=outer).map(|n| (a.pos(), shell_radius(n))));
        }
        out
    }

    /// Aspect nodes nothing mentions any more (after a trash) go away.
    /// Bring aspect nodes in line with today's rules and your corrections: drop the ones that no
    /// longer pass, add the ones that now come up twice (placed where their moments are).
    pub fn refresh_anchors(&mut self) {
        self.tidy_anchors();
        let spaces: Vec<String> = self.spaces.iter().map(|s| s.id.clone()).collect();
        for sp in spaces {
            let mut men: Vec<(String, Vec<String>)> = self.mentions(&sp).into_iter().filter(|(_, ids)| ids.len() >= ANCHOR_AT).collect();
            men.sort();
            for (key, ids) in men {
                if self.anchor(&sp, &key).is_some() {
                    continue;
                }
                let Some(a) = ids.iter().filter_map(|i| self.get(i)).flat_map(|m| self.aspects_of(m)).find(|a| a.key == key) else { continue };
                let pts: Vec<Pt> = ids.iter().filter_map(|i| self.get(i)).filter(|o| o.placed).map(|o| o.pos()).collect();
                if pts.is_empty() {
                    continue;
                }
                let mentions = self.mentions(&sp);
                let at = self.place_anchor(&sp, &key, &mentions, "");
                self.anchors.push(Anchor { space: sp.clone(), key, name: a.name, kind: a.kind, x: at.x, y: at.y, moved: false });
            }
        }
    }

    pub fn tidy_anchors(&mut self) {
        let mut keep: HashSet<(String, String)> = HashSet::new();
        let spaces: Vec<String> = self.spaces.iter().map(|s| s.id.clone()).collect();
        for s in &spaces {
            for (k, ids) in self.mentions(s) {
                if ids.len() >= ANCHOR_AT {
                    keep.insert((s.clone(), k));
                }
            }
        }
        self.anchors.retain(|a| keep.contains(&(a.space.clone(), a.key.clone())));
    }

    /// The aspect keys a "because" clause names: the words after it.
    fn because_keys(&self, m: &Moment, seg: &Seg, world: bool) -> Vec<String> {
        let lower = seg.text.to_lowercase();
        let leads: &[&str] = if world { &["because of ", "because ", "since ", "after ", "so "] } else { &["because of ", "because "] };
        let Some(at) = leads.iter().filter_map(|l| lower.find(l).map(|i| i + l.len())).min() else { return Vec::new() };
        let clause = &seg.text[at.min(seg.text.len())..];
        let _ = m;
        seg.aspects.iter().filter(|a| words_for(&a.key).iter().any(|w| says(clause, w))).map(|a| a.key.clone()).collect()
    }

    /// Everything a moment links to. Aspect links per segment; cause links if the space has them on;
    /// links you drew; and scenes pulled from life.
    pub fn links(&self, id: &str) -> Vec<Link> {
        let Some(m) = self.get(id) else { return Vec::new() };
        let Some(space) = self.space(&m.space) else { return Vec::new() };
        let world = space.kind == SpaceKind::World;
        let mut out: Vec<Link> = Vec::new();
        let push = |l: Link, out: &mut Vec<Link>| {
            if l.other != id && !out.iter().any(|o| o.other == l.other && o.kind == l.kind) {
                out.push(l);
            }
        };
        let segs = self.reading(m);
        let asp = self.aspects_by_moment(&m.space);
        let others: Vec<(&Moment, &Vec<Asp>)> = self.in_space(&m.space).filter(|o| o.id != id).map(|o| (o, &asp[o.id.as_str()])).collect();
        for (i, s) in segs.iter().enumerate() {
            for a in &s.aspects {
                for (o, oa) in &others {
                    if oa.iter().any(|b| b.key == a.key) {
                        push(Link { other: o.id.clone(), kind: LinkKind::Aspect(a.key.clone()), seg: Some(i), yours: false }, &mut out);
                    }
                }
            }
        }
        if space.cause {
            // Your own "because" (life and worlds): the newest earlier moment about what you named.
            for (i, s) in segs.iter().enumerate() {
                let keys = self.because_keys(m, s, world);
                if keys.is_empty() {
                    continue;
                }
                let cause = others
                    .iter()
                    .filter(|(o, oa)| o.created < m.created && oa.iter().any(|b| keys.contains(&b.key)))
                    .max_by(|a, b| a.0.created.total_cmp(&b.0.created));
                if let Some((o, _)) = cause {
                    push(Link { other: o.id.clone(), kind: LinkKind::CauseFrom, seg: Some(i), yours: true }, &mut out);
                }
            }
            // Moments whose "because" points at this one.
            for (o, _) in &others {
                if o.created <= m.created {
                    continue;
                }
                for s in self.reading(o).iter() {
                    let keys = self.because_keys(o, s, world);
                    if keys.is_empty() {
                        continue;
                    }
                    let best = self
                        .in_space(&m.space)
                        .filter(|c| c.id != o.id && c.created < o.created && asp[c.id.as_str()].iter().any(|b| keys.contains(&b.key)))
                        .max_by(|a, b| a.created.total_cmp(&b.created));
                    if best.is_some_and(|b| b.id == id) {
                        push(Link { other: o.id.clone(), kind: LinkKind::CauseTo, seg: None, yours: true }, &mut out);
                    }
                }
            }
            // Observer's suggestions: worlds only, never in life.
            if world {
                for c in &m.causes {
                    push(Link { other: c.clone(), kind: LinkKind::CauseFrom, seg: None, yours: false }, &mut out);
                }
                for (o, _) in &others {
                    if o.causes.iter().any(|c| c == id) {
                        push(Link { other: o.id.clone(), kind: LinkKind::CauseTo, seg: None, yours: false }, &mut out);
                    }
                }
            }
        }
        for o in &m.links {
            push(Link { other: o.clone(), kind: LinkKind::Yours, seg: None, yours: true }, &mut out);
        }
        for o in self.moments.iter().filter(|o| o.links.iter().any(|l| l == id)) {
            push(Link { other: o.id.clone(), kind: LinkKind::Yours, seg: None, yours: true }, &mut out);
        }
        if let Some(f) = &m.from {
            push(Link { other: f.clone(), kind: LinkKind::Scene, seg: None, yours: false }, &mut out);
        }
        for o in self.moments.iter().filter(|o| o.from.as_deref() == Some(id)) {
            push(Link { other: o.id.clone(), kind: LinkKind::Scene, seg: None, yours: false }, &mut out);
        }
        // Links must point at moments that still exist.
        let ids: HashSet<&str> = self.moments.iter().map(|o| o.id.as_str()).collect();
        out.retain(|l| ids.contains(l.other.as_str()));
        out
    }

    /// Draw a link yourself (Link on the node wheel). False if it was there already or is to itself.
    pub fn link(&mut self, a: &str, b: &str) -> bool {
        if a == b || self.get(b).is_none() {
            return false;
        }
        let have = self.get(a).is_some_and(|m| m.links.iter().any(|l| l == b)) || self.get(b).is_some_and(|m| m.links.iter().any(|l| l == a));
        if have {
            return false;
        }
        match self.get_mut(a) {
            Some(m) => {
                m.links.push(b.to_string());
                true
            }
            None => false,
        }
    }

    /// A life moment that mentions a world (its name, or "scene" when there is one world) gives that
    /// world a scene: the segment, kept in the day node too, linked both ways. Returns the new ids.
    pub fn pull_scenes(&mut self, id: &str, mut new_id: impl FnMut() -> String, now: f64) -> Vec<String> {
        let Some(m) = self.get(id).cloned() else { return Vec::new() };
        if self.space(&m.space).is_none_or(|s| s.kind != SpaceKind::Life) {
            return Vec::new();
        }
        let worlds: Vec<Space> = self.spaces.iter().filter(|s| s.kind == SpaceKind::World).cloned().collect();
        let mut made = Vec::new();
        for seg in segments(&m.text) {
            let lower = seg.to_lowercase();
            let named = worlds.iter().find(|w| says(&seg, &akey(&w.name)));
            let world = named.or_else(|| if worlds.len() == 1 && lower.contains("scene") { worlds.first() } else { None });
            let Some(w) = world else { continue };
            if self.moments.iter().any(|o| o.space == w.id && o.from.as_deref() == Some(id) && o.text == seg) {
                continue;
            }
            let nid = new_id();
            self.moments.push(Moment {
                id: nid.clone(),
                space: w.id.clone(),
                created: now,
                text: seg.clone(),
                versions: Vec::new(),
                x: 0.0,
                y: 0.0,
                placed: false,
                pinned: false,
                seen: false,
                recording: false,
                given: m.given.clone(),
                links: Vec::new(),
                causes: Vec::new(),
                from: Some(id.to_string()),
                home: None,
                sample: m.sample,
            });
            self.settle(&nid);
            made.push(nid);
        }
        made
    }

    /// Revise a world moment: the old words become a version underneath. Life moments never change.
    pub fn revise(&mut self, id: &str, text: &str, now: f64) -> bool {
        let world = self.get(id).and_then(|m| self.space(&m.space)).is_some_and(|s| s.kind == SpaceKind::World);
        let Some(m) = self.get_mut(id) else { return false };
        let text = text.trim();
        if !world || text.is_empty() || text == m.text {
            return false;
        }
        let old = std::mem::replace(&mut m.text, text.to_string());
        m.versions.push(Version { text: old, at: now });
        m.seen = false;
        true
    }

    /// Trash a moment (kept; undo brings it back).
    pub fn trash(&mut self, id: &str) -> bool {
        let Some(i) = self.moments.iter().position(|m| m.id == id) else { return false };
        let m = self.moments.remove(i);
        self.trash.push(m);
        self.tidy_anchors();
        true
    }

    /// Find (Dec 18): every word you type appears in the moment (any version) or its aspects.
    /// Searches the spaces given (the current one, plus any added as tags). Newest first.
    pub fn find(&self, q: &str, spaces: &[String]) -> Vec<String> {
        let want: Vec<String> = q.split_whitespace().map(|w| w.to_lowercase()).collect();
        let mut hits: Vec<&Moment> = self
            .moments
            .iter()
            .filter(|m| spaces.contains(&m.space))
            .filter(|m| {
                if want.is_empty() {
                    return true;
                }
                let mut hay = m.all_versions().join(" ").to_lowercase();
                for a in self.aspects_of(m) {
                    hay.push(' ');
                    hay.push_str(&a.name.to_lowercase());
                }
                want.iter().all(|w| hay.contains(w.as_str()))
            })
            .collect();
        hits.sort_by(|a, b| b.created.total_cmp(&a.created));
        hits.into_iter().map(|m| m.id.clone()).collect()
    }

    /// The moments that mention an aspect in a space, newest first.
    pub fn about(&self, space: &str, key: &str) -> Vec<String> {
        let mut v: Vec<&Moment> = self.in_space(space).filter(|m| self.aspects_of(m).iter().any(|a| a.key == key)).collect();
        v.sort_by(|a, b| b.created.total_cmp(&a.created));
        v.into_iter().map(|m| m.id.clone()).collect()
    }

    /// "These are the same": every mention of `from` now counts as `into`. Remembered.
    pub fn merge_aspect(&mut self, space: &str, from: &str, into: &str) {
        if from == into {
            return;
        }
        self.merged.retain(|g| !(g.space == space && g.from == from));
        for g in self.merged.iter_mut().filter(|g| g.space == space && g.into == from) {
            g.into = into.to_string();
        }
        self.merged.push(Merge { space: space.into(), from: from.into(), into: into.into() });
        self.removed.retain(|(sp, k)| !(sp == space && k == into));
        self.refresh_anchors();
    }

    /// Your name for an aspect (its key stays, so every mention still finds it).
    pub fn rename_aspect(&mut self, space: &str, key: &str, name: &str) -> bool {
        let name = name.trim();
        match self.anchors.iter_mut().find(|a| a.space == space && a.key == key) {
            Some(a) if !name.is_empty() => {
                a.name = name.chars().take(40).collect();
                true
            }
            _ => false,
        }
    }

    /// What kind an aspect is, by your say.
    pub fn set_aspect_kind(&mut self, space: &str, key: &str, kind: AKind) {
        if let Some(a) = self.anchors.iter_mut().find(|a| a.space == space && a.key == key) {
            a.kind = kind;
        }
    }

    /// "This is not an aspect": it stays a plain word in your nodes and never comes back.
    pub fn remove_aspect(&mut self, space: &str, key: &str) {
        if !self.removed.iter().any(|(sp, k)| sp == space && k == key) {
            self.removed.push((space.into(), key.into()));
        }
        self.tidy_anchors();
    }

    /// Take the try-out data away (your own moments stay).
    pub fn remove_samples(&mut self) {
        self.moments.retain(|m| !m.sample);
        self.trash.retain(|m| !m.sample);
        let used: HashSet<String> = self.moments.iter().map(|m| m.space.clone()).collect();
        self.spaces.retain(|s| s.id == LIFE || used.contains(&s.id) || !s.id.starts_with("s-"));
        if self.space(&self.current).is_none() {
            self.current = LIFE.into();
        }
        for m in self.moments.iter_mut() {
            m.links.retain(|_| true);
        }
        let ids: HashSet<String> = self.moments.iter().map(|m| m.id.clone()).collect();
        for m in self.moments.iter_mut() {
            m.links.retain(|l| ids.contains(l));
        }
        self.tidy_anchors();
    }

    pub fn has_samples(&self) -> bool {
        self.moments.iter().any(|m| m.sample)
    }

    /// Add the try-out data: a few days of life and the world of Sela, settled in the order made.
    pub fn add_samples(&mut self, now: f64) {
        if self.has_samples() {
            return;
        }
        let day = 86_400_000.0;
        let hr = 3_600_000.0;
        if self.space("s-sela").is_none() && self.spaces.len() < MAX_SPACES {
            self.spaces.push(Space { id: "s-sela".into(), name: "Sela".into(), icon: "feather".into(), kind: SpaceKind::World, cause: true, view: None, loose: None });
        }
        let f = |n: &str, k: AKind| Found { name: n.into(), kind: k };
        use AKind::*;
        let start = (now / day).floor() * day - 3.0 * day;
        // Sela first, so its scenes exist before life mentions them.
        let sela: Vec<(&str, f64, &str, Vec<Found>, Vec<&str>, Vec<&str>)> = vec![
            ("s-s1", 0.2, "At dawn the two brothers walk the beach. The younger one stacks stones at the waterline, one for every person they lost.", vec![f("brothers", Person), f("beach", Place), f("stones", Thing)], vec![], vec![]),
            ("s-s2", 0.4, "The Order lands at night. They burn the village, and the fire can be seen from the beach for miles.", vec![f("the Order", Topic), f("village", Place), f("fire", Topic), f("beach", Place)], vec![], vec![]),
            ("s-s3", 0.6, "Because of the fire, the brothers are split up. The elder brother is taken by the Order.", vec![f("fire", Topic), f("brothers", Person), f("the Order", Topic)], vec!["s-s2"], vec![]),
            ("s-s4", 1.1, "The elder brother learns that the Order collects stones that hold memories.", vec![f("brothers", Person), f("the Order", Topic), f("stones", Thing), f("memories", Topic)], vec!["s-s3"], vec![]),
            ("s-s5", 1.3, "The younger brother keeps beach sand in his pocket so he never forgets home.", vec![f("brothers", Person), f("beach", Place), f("sand", Thing)], vec![], vec![]),
            ("s-s6", 1.8, "Years later the elder finds a stack of stones in the Order's vault and knows his brother is alive.", vec![f("stones", Thing), f("the Order", Topic), f("brothers", Person)], vec!["s-s1", "s-s4"], vec![]),
            ("s-s7", 2.3, "The brothers meet again by the fire, and neither of them speaks first.", vec![f("brothers", Person), f("fire", Topic)], vec!["s-s6"], vec!["The brothers meet again on the beach.", "The brothers meet again on the beach, at night."]),
        ];
        for (id, d, text, given, causes, versions) in sela {
            let created = start + d * day;
            self.moments.push(Moment {
                id: id.into(),
                space: "s-sela".into(),
                created,
                text: text.into(),
                versions: versions.iter().enumerate().map(|(i, t)| Version { text: (*t).into(), at: created - (versions.len() - i) as f64 * hr }).collect(),
                x: 0.0,
                y: 0.0,
                placed: false,
                pinned: false,
                seen: true,
                recording: false,
                given,
                links: Vec::new(),
                causes: causes.iter().map(|c| c.to_string()).collect(),
                from: None,
                home: None,
                sample: true,
            });
            self.settle(id);
        }
        let life: Vec<(&str, f64, &str, Vec<Found>, bool)> = vec![
            ("s-l1", 0.0 * day + 8.2 * hr, "Coffee with Jonas at the harbour before work. He is nervous about the new job.", vec![f("Jonas", Person), f("harbour", Place), f("work", Topic), f("job", Topic)], false),
            ("s-l2", 0.0 * day + 18.5 * hr, "Long run along the beach. My legs felt heavy but my head cleared.", vec![f("beach", Place), f("run", Activity)], true),
            ("s-l3", 1.0 * day + 14.0 * hr, "Work was slow, so I spent the afternoon sketching instead.", vec![f("work", Topic), f("sketching", Activity)], false),
            ("s-l4", 1.0 * day + 21.0 * hr, "Called mum. She asked about Jonas again. I felt guilty because I have not visited her in weeks.", vec![f("mum", Person), f("Jonas", Person)], true),
            ("s-l5", 2.0 * day + 7.5 * hr, "Bad sleep. Woke up at four thinking about work.", vec![f("sleep", Topic), f("work", Topic)], false),
            ("s-l6", 2.0 * day + 17.8 * hr, "Walked on the beach after work. The waves made me think of the Sela scene where the brothers stack stones by the water.", vec![f("beach", Place), f("work", Topic), f("brothers", Person), f("stones", Thing)], true),
            ("s-l7", 3.0 * day + 8.0 * hr, "Jonas got the job! We are celebrating at the harbour on Friday.", vec![f("Jonas", Person), f("harbour", Place), f("job", Topic)], false),
            ("s-l8", 3.0 * day + 12.5 * hr, "Sketching at lunch again. I feel lighter when I draw, and then I want to run.", vec![f("sketching", Activity), f("run", Activity)], false),
            ("s-l9", 3.0 * day + 13.0 * hr, "I should visit mum this weekend and bring Jonas.", vec![f("mum", Person), f("Jonas", Person)], false),
            ("s-l10", 3.0 * day + 19.0 * hr, "Mum loves her garden. She showed me every tomato plant on a video call.", vec![f("mum", Person), f("garden", Place)], false),
            ("s-l11", 4.0 * day + 9.0 * hr, "Mum's knee is sore again, so Sunday lunch moves to her place.", vec![f("mum", Person)], true),
            ("s-l12", 4.0 * day + 9.5 * hr, "Remind me to bring mum the seeds on Sunday.", vec![f("mum", Person)], false),
        ];
        let mut n = 0;
        for (id, at, text, given, rec) in life {
            let created = (start - 2.0 * day + at).min(now - 60_000.0 * (20 - n) as f64);
            n += 1;
            self.moments.push(Moment {
                id: id.into(),
                space: LIFE.into(),
                created,
                text: text.into(),
                versions: Vec::new(),
                x: 0.0,
                y: 0.0,
                placed: false,
                pinned: false,
                seen: id != "s-l9",
                recording: rec,
                given,
                links: Vec::new(),
                causes: Vec::new(),
                from: None,
                home: None,
                sample: true,
            });
            self.settle(id);
            let mut k = 0;
            self.pull_scenes(id, || {
                k += 1;
                format!("s-pulled-{id}-{k}")
            }, created);
        }
        // Lay the samples out the way a space looks once it has grown.
        self.tidy_layout(LIFE);
        self.tidy_layout("s-sela");
    }
}

pub fn centroid(pts: &[Pt]) -> Pt {
    if pts.is_empty() {
        return Pt::ZERO;
    }
    let s = pts.iter().fold(Pt::ZERO, |a, p| a + *p);
    s * (1.0 / pts.len() as f64)
}

/* ---------- what an aspect sheet shows (Markus approved Dec 19) ----------
Two halves. Catching up: a quiet "Lately" line and open loops (to-dos that
mention it). Remembering: what you have said it is ("loves her garden"), and
threads, where repeated mentions fold into one line with a count. Device rules
until the on-device model takes over. Never judges or guesses: every line comes
from your own words and opens the moment it came from. */

/// One idea of yours that mentions an aspect.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub id: String,
    pub created: f64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Thread {
    pub label: String,
    pub said: Vec<Said>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AspectView {
    /// Up to three short topics, newest first (Observer's words).
    pub lately: Vec<String>,
    pub loops: Vec<Said>,
    /// What you said it is, e.g. "Loves her garden." (from your words, tidied).
    pub facts: Vec<Said>,
    pub threads: Vec<Thread>,
    /// Ideas mentioned only once, not in a thread.
    pub once: Vec<Said>,
    pub moments: usize,
}

const LOOP_CUES: &[&str] = &[
    "i need to", "i have to", "i should", "i want to", "i must", "i'll", "i will", "remind me", "don't forget",
    "dont forget", "need to", "have to", "gotta", "to do", "todo", "remember to",
];
const FACT_VERBS: &[&str] = &[
    "is", "was", "loves", "love", "likes", "hates", "has", "had", "lives", "works", "makes", "got", "gets", "plays",
    "prefers", "misses", "knows", "always", "never", "can't", "doesn't", "isn't", "studies", "collects", "keeps",
    "holds", "burns", "lands",
];
/// Words too common to name a thread.
const PLAIN_WORDS: &[&str] = &[
    "about", "after", "again", "also", "always", "another", "back", "because", "been", "before", "being", "bring",
    "called", "came", "come", "could", "didn", "does", "doing", "done", "down", "each", "even", "every", "felt",
    "first", "from", "gets", "give", "going", "gone", "good", "great", "have", "having", "here", "into", "just",
    "keep", "know", "last", "later", "like", "little", "long", "look", "made", "make", "many", "maybe", "more",
    "most", "much", "must", "need", "never", "next", "nothing", "once", "only", "other", "over", "really", "said",
    "same", "should", "show", "showed", "since", "some", "something", "still", "such", "sure", "take", "tell",
    "than", "that", "their", "them", "then", "there", "these", "they", "thing", "things", "think", "thinking",
    "this", "those", "though", "through", "time", "today", "told", "took", "very", "want", "wanted", "well",
    "went", "were", "what", "when", "where", "which", "while", "will", "with", "without", "would", "your",
    "yours", "asked", "visit", "visited", "moves", "move", "loves", "likes", "makes", "knows", "remind", "call",
    "weeks", "week", "days", "years", "year", "night", "morning", "both", "neither", "first", "every",
];

/// Vague words that say nothing about what happened (Markus: "Feeling? What does that mean?").
const ABSTRACT: &[&str] = &[
    "feel", "feels", "feeling", "felt", "thought", "thoughts", "idea", "ideas", "stuff", "kind", "sort", "way",
    "lot", "lots", "bit", "part", "point", "fact", "case", "reason", "mood", "vibe", "sense", "moment", "life",
    "lighter", "heavy", "head", "fine", "okay", "nice", "weird", "again", "instead", "every", "woke", "slow",
    "bad", "better", "worse", "best", "worst", "happy", "sad", "tired", "real", "whole", "half", "late", "early",
];

fn content_words(text: &str, skip: &str) -> Vec<String> {
    let skip_words: Vec<&str> = skip.split_whitespace().collect();
    let mut out: Vec<String> = Vec::new();
    for raw in text.split(|c: char| !(c.is_alphanumeric() || c == '\'')) {
        let w = singular(&raw.to_lowercase().replace("'s", ""));
        let doing = w.ends_with("ing") || w.ends_with("ed") || w.ends_with("ly") || w.ends_with("ful") || w.ends_with("ous");
        if w.chars().count() < 4 || doing || PLAIN_WORDS.contains(&w.as_str()) || ABSTRACT.contains(&w.as_str()) || skip_words.contains(&w.as_str()) || out.contains(&w) {
            continue;
        }
        out.push(w);
    }
    out
}

/// "Mum loves her garden." -> "Loves her garden." Also "Jonas ... He is nervous about the job."
fn fact_from(text: &str, key: &str, person: bool) -> Option<String> {
    let toks: Vec<&str> = text.split_whitespace().collect();
    let low: Vec<String> = toks.iter().map(|t| plain(t)).collect();
    let key_words: Vec<&str> = key.split_whitespace().collect();
    let n = key_words.len();
    let mut start = None;
    for i in 0..low.len() {
        let here = i + n <= low.len() && low[i..i + n].iter().map(|w| singular(w)).zip(&key_words).all(|(a, b)| a == *b);
        if here && low.get(i + n).is_some_and(|v| FACT_VERBS.contains(&v.as_str())) {
            start = Some(i + n);
            break;
        }
        let sentence_start = i == 0 || toks[i - 1].ends_with(['.', '!', '?']);
        if person && i > 0 && sentence_start && matches!(low[i].as_str(), "he" | "she" | "they") && low.get(i + 1).is_some_and(|v| FACT_VERBS.contains(&v.as_str())) {
            start = Some(i + 1);
            break;
        }
    }
    let s = start?;
    let mut end = s;
    while end < toks.len() {
        end += 1;
        if toks[end - 1].ends_with(['.', '!', '?', ';', ',']) {
            break;
        }
    }
    let words: Vec<&str> = toks[s..end].to_vec();
    if words.len() < 2 {
        return None;
    }
    let t = tidy(&words);
    (!t.is_empty()).then(|| punctuate(t))
}

/// A word as it reads in a sentence: capitalised only where you wrote it that way mid-sentence ("Sunday").
fn natural(label: &str, text: &str) -> String {
    let l = label.to_lowercase();
    let proper = text.split_whitespace().enumerate().any(|(i, w)| {
        let c = w.trim_matches(|c: char| !c.is_alphanumeric()).replace("'s", "");
        i > 0 && c.to_lowercase() == l && c.chars().next().is_some_and(|f| f.is_uppercase())
    });
    if proper { label.to_string() } else { l }
}

/// "Lately: Sunday, the garden." as one quiet sentence.
pub fn lately_line(items: &[String]) -> String {
    let joined = items.join(", ");
    let mut cs = joined.chars();
    let s = cs.next().map(|f| f.to_uppercase().collect::<String>() + cs.as_str()).unwrap_or_default();
    if s.is_empty() { s } else { s + "." }
}

impl Book {
    pub fn aspect_view(&self, space: &str, key: &str) -> AspectView {
        let mut said: Vec<Said> = Vec::new();
        let mut moments = 0;
        let kind = self.anchor(space, key).map(|a| a.kind);
        for m in self.in_space(space) {
            let mut hit = false;
            for s in self.segs(m) {
                if s.aspects.iter().any(|a| a.key == key) {
                    said.push(Said { id: m.id.clone(), created: m.created, text: s.text });
                    hit = true;
                }
            }
            moments += hit as usize;
        }
        said.sort_by(|a, b| b.created.total_cmp(&a.created));
        let person = kind == Some(AKind::Person);
        let mut v = AspectView { moments, ..Default::default() };
        for s in &said {
            let low = format!(" {} ", s.text.to_lowercase().replace('\u{2019}', "'"));
            if LOOP_CUES.iter().any(|c| low.contains(&format!(" {c} "))) {
                v.loops.push(s.clone());
            } else if let Some(f) = fact_from(&s.text, key, person) {
                if !v.facts.iter().any(|x| x.text == f) {
                    v.facts.push(Said { text: f, ..s.clone() });
                }
            }
        }
        // Threads: other aspects first, then shared words, each idea in one thread.
        let mut topics: Vec<Vec<(String, String)>> = Vec::new(); // per idea: (topic key, label)
        let segs_by_text: HashMap<String, Vec<Asp>> = self
            .in_space(space)
            .flat_map(|m| self.reading(m).as_ref().clone())
            .map(|s| (s.text, s.aspects))
            .collect();
        for s in &said {
            let mut t: Vec<(String, String)> = Vec::new();
            for a in segs_by_text.get(&s.text).into_iter().flatten() {
                if a.key != key {
                    t.push((a.key.clone(), shown(&a.name)));
                }
            }
            for w in content_words(&s.text, key) {
                if !t.iter().any(|(k, _)| k.split_whitespace().any(|p| p == w)) {
                    let label = s.text.split(|c: char| !(c.is_alphanumeric() || c == '\'')).find(|r| singular(&r.to_lowercase().replace("'s", "")) == w).map(|r| r.replace("'s", "")).unwrap_or(w.clone());
                    t.push((w, label));
                }
            }
            topics.push(t);
        }
        let mut count: HashMap<&str, usize> = HashMap::new();
        for t in &topics {
            for (k, _) in t {
                *count.entry(k.as_str()).or_default() += 1;
            }
        }
        let mut taken = vec![false; said.len()];
        let mut keys: Vec<(&str, usize, usize)> = count.iter().filter(|(_, n)| **n >= 2).map(|(k, n)| {
            let first = topics.iter().position(|t| t.iter().any(|(x, _)| x == k)).unwrap_or(usize::MAX);
            (*k, *n, first)
        }).collect();
        // Aspects before words, then more mentions, then most recent.
        keys.sort_by(|a, b| {
            let aa = segs_by_text.values().flatten().any(|x| x.key == a.0);
            let bb = segs_by_text.values().flatten().any(|x| x.key == b.0);
            bb.cmp(&aa).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2))
        });
        for (k, _, _) in keys {
            let idx: Vec<usize> = (0..said.len()).filter(|&i| !taken[i] && topics[i].iter().any(|(x, _)| x == k)).collect();
            if idx.len() < 2 {
                continue;
            }
            let label = topics[idx[0]].iter().find(|(x, _)| x == k).map(|(_, l)| l.clone()).unwrap_or_default();
            let mut cs = label.chars();
            let label = cs.next().map(|f| f.to_uppercase().collect::<String>() + cs.as_str()).unwrap_or_default();
            for &i in &idx {
                taken[i] = true;
            }
            v.threads.push(Thread { label, said: idx.iter().map(|&i| said[i].clone()).collect() });
        }
        v.once = (0..said.len()).filter(|&i| !taken[i]).map(|i| said[i].clone()).collect();
        // Lately: the topic of each recent idea, newest first, up to three.
        for (i, _) in said.iter().enumerate().take(6) {
            // Only named things (other aspects) or a thread's topic: never a stray word.
            let aspect_of_idea = segs_by_text.get(&said[i].text).into_iter().flatten().find(|a| a.key != key).map(|a| shown(&a.name));
            let pick = v.threads.iter().find(|t| t.said.iter().any(|x| x.text == said[i].text)).map(|t| t.label.clone())
                .or(aspect_of_idea);
            if let Some(p) = pick {
                let is_person = segs_by_text.values().flatten().any(|x| x.kind == AKind::Person && shown(&x.name) == p);
                let shown_p = if is_person { p } else { natural(&p, &said[i].text) };
                if !v.lately.iter().any(|x| x.eq_ignore_ascii_case(&shown_p)) {
                    v.lately.push(shown_p);
                }
            }
            if v.lately.len() == 3 {
                break;
            }
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_specific_things_become_aspects_and_synonyms_merge() {
        let mut b = book();
        let keys: Vec<String> = b.anchors.iter().map(|a| format!("{}:{}", a.space, a.key)).collect();
        eprintln!("{keys:?}");
        assert!(!keys.iter().any(|k| k.ends_with(":stone") || k.ends_with(":fire") || k.ends_with(":job")), "{keys:?}");
        assert!(keys.contains(&"life:work".to_string()), "job and work are one aspect: {keys:?}");
        assert!(keys.contains(&"s-sela:order".to_string()) && keys.contains(&"life:mum".to_string()));
        // Your corrections stick, and undo with the book.
        b.remove_aspect(LIFE, "sketching");
        assert!(b.anchor(LIFE, "sketching").is_none());
        let m = b.get("s-l8").unwrap().clone();
        assert!(!b.aspects_of(&m).iter().any(|a| a.key == "sketching"), "never comes back");
        b.merge_aspect(LIFE, "harbour", "beach");
        let m = b.get("s-l1").unwrap().clone();
        assert!(b.aspects_of(&m).iter().any(|a| a.key == "beach") && !b.aspects_of(&m).iter().any(|a| a.key == "harbour"));
        assert!(b.anchor(LIFE, "harbour").is_none());
    }

    #[test]
    fn an_aspect_sheet_summarises_from_your_words() {
        let b = book();
        let v = b.aspect_view(LIFE, "mum");
        assert!(v.loops.iter().any(|s| s.text.contains("seeds")), "to-dos that mention her");
        assert!(v.facts.iter().any(|s| s.text == "Loves her garden."), "what you said she is: {:?}", v.facts);
        assert!(v.threads.iter().any(|t| t.label == "Sunday" && t.said.len() == 2), "{:?}", v.threads);
        assert!(!v.lately.is_empty() && v.lately.len() <= 3);
        assert_eq!(lately_line(&v.lately), "Sunday, garden, Jonas.");
        let total: usize = v.threads.iter().map(|t| t.said.len()).sum::<usize>() + v.once.len();
        assert!(total >= v.moments, "every idea is reachable");
    }

    fn book() -> Book {
        let mut b = Book::new();
        b.add_samples(1_800_000_000_000.0);
        b
    }

    #[test]
    fn keys_match_plurals_and_the() {
        assert_eq!(akey("the Order"), "order");
        assert_eq!(akey("brothers"), "brother");
        assert_eq!(akey("Jonas"), "jonas");
        assert!(says("The elder brother learns", "brother"));
        assert!(says("the Order's vault", "order"));
        assert!(!says("ordered food", "order"));
    }

    #[test]
    fn rambles_split_like_people_talk() {
        let cases: &[(&str, usize)] = &[
            // voice transcript, no full stops
            ("um so I went to the harbour with Jonas this morning and it was really calm anyway I need to call mum about Sunday oh and the bike tyre is flat again", 3),
            // typed jots, one per line
            ("call dentist\nbuy oat milk\nJonas birthday on the 4th", 3),
            // sentences that point back stay one idea
            ("Had coffee with Anna. It was the first time in weeks. She looked tired.", 1),
            // feelings and to-dos after a pause
            ("work was long, I feel kind of drained honestly, tomorrow I want to go for a run", 3),
            // a cue in the middle of a sentence
            ("Finished the sketch of the tower by the way the Sela scene with the brothers needs a darker ending", 2),
            // fillers only
            ("uh yeah", 1),
        ];
        for (text, n) in cases {
            let s = segments(text);
            assert_eq!(s.len(), *n, "{text}\n -> {s:#?}");
            assert!(s.iter().all(|i| !i.to_lowercase().starts_with("um ") && !i.ends_with(" and")), "{s:?}");
        }
        let s = segments("um so I went to the harbour with Jonas this morning and it was really calm anyway I need to call mum");
        assert_eq!(s[0], "I went to the harbour with Jonas this morning and it was really calm.");
        assert_eq!(s[1], "I need to call mum.");
        assert_eq!(shown("mum"), "Mum");
        assert_eq!(shown("the harbour"), "Harbour");
        assert_eq!(shown("the Order"), "The Order");
        assert_eq!(shown("isle of skye"), "Isle of Skye");
    }

    #[test]
    fn a_ramble_splits_into_ideas() {
        let s = segments("Woke up late. Ran to the bus and then I met Anna at the station but she was in a hurry. Ok.");
        assert_eq!(s.len(), 3, "{s:?}");
        assert!(s[2].ends_with("Ok."), "tiny bits join the idea before them: {s:?}");
    }

    #[test]
    fn aspects_come_from_words_only() {
        let mut b = Book::new();
        b.moments.push(Moment {
            id: "a".into(),
            space: LIFE.into(),
            created: 1.0,
            text: "Lunch at the harbour.".into(),
            versions: vec![],
            x: 0.0,
            y: 0.0,
            placed: false,
            pinned: false,
            seen: false,
            recording: false,
            given: vec![Found { name: "Jonas".into(), kind: AKind::Person }],
            links: vec![],
            causes: vec![],
            from: None,
            home: None,
            sample: false,
        });
        let keys: Vec<String> = b.aspects_of(b.get("a").unwrap()).into_iter().map(|a| a.key).collect();
        assert!(keys.contains(&"harbour".to_string()));
        assert!(!keys.contains(&"jonas".to_string()), "a name the words don't say is never assumed");
    }

    #[test]
    fn twice_makes_an_aspect_node_and_nothing_overlaps() {
        let b = book();
        assert!(b.anchor(LIFE, "jonas").is_some(), "Jonas comes up more than once");
        for id in b.about(LIFE, "jonas") {
            let m = b.get(&id).unwrap();
            assert!(m.placed);
        }
        // Nothing sits on top of anything else.
        let pts: Vec<Pt> = b.in_space(LIFE).map(|m| m.pos()).collect();
        for (i, p) in pts.iter().enumerate() {
            for q in &pts[i + 1..] {
                assert!((*p - *q).len() >= 25.0, "{p:?} {q:?}");
            }
        }
    }

    #[test]
    fn landmarks_sit_by_what_they_share() {
        let mut b = book();
        let d = |b: &Book, x: &str, y: &str| (b.anchor(LIFE, x).unwrap().pos() - b.anchor(LIFE, y).unwrap().pos()).len();
        // Mum shares moments with Jonas, none with Running.
        assert!(d(&b, "mum", "jonas") < d(&b, "mum", "running"), "related aspects sit together");
        // Tidy up keeps pinned moments and hand-moved aspects where they are.
        let pin = b.get("s-l3").unwrap().pos();
        b.get_mut("s-l3").unwrap().pinned = true;
        b.anchors.iter_mut().find(|a| a.key == "beach" && a.space == LIFE).unwrap().moved = true;
        let beach = b.anchor(LIFE, "beach").unwrap().pos();
        b.tidy_layout(LIFE);
        assert_eq!(b.get("s-l3").unwrap().pos(), pin);
        assert_eq!(b.anchor(LIFE, "beach").unwrap().pos(), beach);
        assert!(b.in_space(LIFE).all(|m| m.placed));
    }

    #[test]
    fn settling_is_once_and_still() {
        let mut b = book();
        let before: Vec<(String, Pt)> = b.moments.iter().map(|m| (m.id.clone(), m.pos())).collect();
        b.moments.push(Moment { id: "new".into(), space: LIFE.into(), created: 1_900_000_000_000.0, text: "Jonas and mum at the harbour.".into(), ..b.get("s-l1").unwrap().clone() });
        b.get_mut("new").unwrap().given.clear();
        b.get_mut("new").unwrap().placed = false;
        b.get_mut("new").unwrap().sample = false;
        b.settle("new");
        for (id, p) in before {
            assert_eq!(b.get(&id).unwrap().pos(), p, "{id} moved");
        }
    }

    /// Aspects never sit inside each other's shells; thoughts never sit on an aspect (Dec 20,
    /// Markus's screenshot: a place inside a person's rings, on a thought).
    fn assert_room(b: &Book, sp: &str, when: &str) {
        let men = b.mentions(sp);
        let r = |k: &str| reach(men.get(k).map_or(0, |v| v.len()));
        let an: Vec<&Anchor> = b.anchors_in(sp).collect();
        for (j, a) in an.iter().enumerate() {
            for c in &an[j + 1..] {
                assert!((a.pos() - c.pos()).len() >= r(&a.key) + r(&c.key) - 1.0, "{when}: {} inside {}'s shells", a.key, c.key);
            }
            for m in b.in_space(sp).filter(|m| m.placed) {
                assert!((m.pos() - a.pos()).len() >= SHELL_R1 - 1.0, "{when}: {} sits on {}", m.id, a.key);
            }
        }
    }

    #[test]
    fn aspects_keep_their_room_from_an_empty_space() {
        let mut b = Book::new();
        let texts = ["Met Ana at the park.", "Ana called me.", "Ana and I went to the park again.", "Ana is moving to Lisbon.", "Lunch with Ana.", "Ana at the cafe.", "Ana loves the cafe.", "Walked the park alone.", "Ana and Tom at the market.", "Tom at the market."];
        for (i, t) in texts.iter().enumerate() {
            let id = format!("x{i}");
            b.moments.push(Moment { id: id.clone(), space: LIFE.into(), created: 2e12 + i as f64, text: t.to_string(), versions: vec![], x: 0.0, y: 0.0, placed: false, pinned: false, seen: false, recording: false, given: vec![], links: vec![], causes: vec![], from: None, home: None, sample: false });
            b.settle(&id);
            assert_room(&b, LIFE, t);
        }
        // The first thought waited loose, then joined Ana once Ana became an aspect.
        assert!(b.get("x0").unwrap().home.is_some());
    }

    #[test]
    fn dropping_by_hand_keeps_room() {
        let mut b = book();
        assert_room(&b, LIFE, "samples");
        assert_room(&b, "s-sela", "samples");
        let (j, m) = (b.anchor(LIFE, "jonas").unwrap().pos(), b.anchor(LIFE, "mum").unwrap().pos());
        // Drag Mum onto Jonas: she ends up just outside his shells, her thoughts with her.
        let hers: Vec<(String, Pt)> = b.in_space(LIFE).filter(|o| o.home.as_deref() == Some("mum") && !o.pinned).map(|o| (o.id.clone(), o.pos() - m)).collect();
        b.move_anchor(LIFE, "mum", j + Pt::new(10.0, 0.0));
        b.drop_anchor(LIFE, "mum");
        assert_room(&b, LIFE, "drop mum");
        let now = b.anchor(LIFE, "mum").unwrap().pos();
        for (id, off) in hers {
            assert_eq!(b.get(&id).unwrap().pos() - now, off, "{id} came along");
        }
        // Drop a thought on an aspect: it slides off, pinned.
        let id = b.in_space(LIFE).find(|o| o.home.as_deref() == Some("work")).unwrap().id.clone();
        let w = b.anchor(LIFE, "work").unwrap().pos();
        b.get_mut(&id).unwrap().x = w.x;
        b.get_mut(&id).unwrap().y = w.y;
        b.drop_moment(&id);
        assert!(b.get(&id).unwrap().pinned);
        assert_room(&b, LIFE, "drop thought");
    }

    #[test]
    fn dragging_an_aspect_makes_room_then_lets_go() {
        let before = book();
        let j = before.anchor(LIFE, "jonas").unwrap().pos();
        let mut b = before.clone();
        b.move_anchor(LIFE, "mum", j);
        b.make_room(LIFE, "mum");
        assert_room(&b, LIFE, "mum dragged onto jonas");
        assert_ne!(b.anchor(LIFE, "jonas").unwrap().pos(), j, "jonas made way");
        // Far from everyone: nothing else moves (each frame starts from the layout before).
        let mut c = before.clone();
        c.move_anchor(LIFE, "mum", Pt::new(5000.0, 5000.0));
        c.make_room(LIFE, "mum");
        assert_eq!(c.anchor(LIFE, "jonas").unwrap().pos(), j);
    }

    #[test]
    fn reseating_keeps_homes_and_shells() {
        let mut b = book();
        let shell_of = |b: &Book, id: &str| {
            let m = b.get(id).unwrap();
            let d = (m.pos() - b.home_of(m).unwrap().pos()).len();
            (1..12).find(|n| (d - shell_radius(*n)).abs() < 1.5)
        };
        let ids: Vec<String> = b.in_space(LIFE).filter(|m| m.home.is_some() && !m.pinned).map(|m| m.id.clone()).collect();
        let before: Vec<_> = ids.iter().map(|id| (b.get(id).unwrap().home.clone(), shell_of(&b, id))).collect();
        let j = b.anchor(LIFE, "jonas").unwrap().pos();
        b.move_anchor(LIFE, "mum", j + Pt::new(400.0, 0.0));
        b.make_room(LIFE, "mum");
        b.reseat(LIFE);
        assert_room(&b, LIFE, "reseat");
        for (id, (home, shell)) in ids.iter().zip(before) {
            assert_eq!(b.get(id).unwrap().home, home, "{id}");
            assert!(shell_of(&b, id).is_some() && shell_of(&b, id) >= shell, "{id} on a shell");
        }
    }

    #[test]
    fn unpinned_thoughts_go_back_to_their_shell() {
        let mut b = book();
        let id = b.in_space(LIFE).find(|o| o.home.is_some() && !o.pinned).unwrap().id.clone();
        b.get_mut(&id).unwrap().x += 300.0;
        b.get_mut(&id).unwrap().pinned = true;
        b.unpin(&id);
        let m = b.get(&id).unwrap();
        let d = (m.pos() - b.home_of(m).unwrap().pos()).len();
        assert!(!m.pinned && (1..12).any(|n| (d - shell_radius(n)).abs() < 1.5), "{id} back on a shell, {d} away");
        assert_room(&b, LIFE, "unpin");
    }

    #[test]
    fn a_thought_lives_with_what_it_is_mainly_about() {
        let mut b = book();
        let home = |b: &mut Book, id: &str, text: &str| {
            b.moments.push(Moment { id: id.into(), text: text.into(), placed: false, pinned: false, sample: false, home: None, ..b.get("s-l1").unwrap().clone() });
            b.settle(id);
            b.get(id).unwrap().home.clone().unwrap_or_default()
        };
        // A day is when it happened, never an aspect (Markus's harbour/Jonas/Sunday node).
        assert_eq!(home(&mut b, "a", "Went to the harbour with Jonas on Sunday."), "harbour");
        assert!(b.anchors.iter().all(|a| a.key != "sunday"));
        // Named first wins a tie; most ideas win over named first.
        assert_eq!(home(&mut b, "b", "Jonas came by the harbour."), "jonas");
        assert_eq!(home(&mut b, "c", "Walked to the harbour with mum. She loved the boats. Mum wants to go again."), "mum");
        // "He" right after a person counts for that person.
        assert_eq!(home(&mut b, "d", "The harbour with Jonas. He is nervous about the new job. He starts Monday."), "jonas");
        // A day alone makes no home: the node stays loose.
        assert_eq!(home(&mut b, "e", "Sunday lunch was lovely. Sunday again next week."), "");
    }

    #[test]
    fn each_thought_lives_with_one_aspect_on_a_shell() {
        let b = book();
        for sp in [LIFE, "s-sela"] {
            for m in b.in_space(sp) {
                let Some(home) = b.home_of(m) else { continue };
                // On one of its home's shells, closer to home than to any other aspect.
                let d = (m.pos() - home.pos()).len();
                assert!((1..12).any(|n| (d - shell_radius(n)).abs() < 1.5), "{} is {d} from home, between shells", m.id);
                let named: Vec<String> = b.aspects_of(m).into_iter().map(|a| a.key).collect();
                for o in b.anchors_in(sp).filter(|o| o.key != home.key && !named.contains(&o.key)) {
                    assert!((m.pos() - o.pos()).len() > d, "{} sits nearer {}, which it never names, than its home", m.id, o.key);
                }
            }
        }
    }

    #[test]
    fn more_relevant_thoughts_sit_on_inner_shells() {
        assert_eq!((shell_holds(1), shell_holds(2), shell_holds(3)), (2, 8, 18));
        assert_eq!((shell_for(1.0), shell_for(0.5), shell_for(0.34), shell_for(0.1)), (1, 2, 3, 3));
        let mut b = Book::new();
        let mk = |b: &mut Book, id: &str, t: f64, text: &str| {
            b.moments.push(Moment { id: id.into(), space: LIFE.into(), created: t, text: text.into(), versions: vec![], x: 0.0, y: 0.0, placed: false, pinned: false, seen: false, recording: false, given: vec![], links: vec![], causes: vec![], from: None, home: None, sample: false });
            b.settle(id);
        };
        mk(&mut b, "a", 1.0, "Coffee with Anna.");
        mk(&mut b, "b", 2.0, "Called Anna.");
        mk(&mut b, "c", 3.0, "Met Anna and Jonas at the harbour.");
        mk(&mut b, "d", 4.0, "Lunch with Anna.");
        mk(&mut b, "e", 5.0, "Walked with Anna.");
        let anna = b.anchor(LIFE, "anna").expect("Anna is an aspect").pos();
        let d = |b: &Book, id: &str| (b.get(id).unwrap().pos() - anna).len();
        assert!((d(&b, "b") - shell_radius(1)).abs() < 1.5, "all about Anna: shell 1");
        assert!(d(&b, "c") > shell_radius(2) - 1.5, "Anna among others: further out");
        assert!((d(&b, "e") - shell_radius(2)).abs() < 1.5, "shell 1 holds 2, so the next goes one ring out");
        assert!(!b.shells(LIFE).is_empty());
        let atoms = b.atoms(LIFE);
        assert!(atoms.iter().any(|(c, r)| (*c - anna).len() < 1.0 && *r >= d(&b, "e")), "an atom reaches past its outer thought");
    }

    #[test]
    fn aspects_that_share_nothing_keep_a_wide_gap() {
        let b = book();
        let men = b.mentions(LIFE);
        let an: Vec<&Anchor> = b.anchors_in(LIFE).collect();
        for (i, x) in an.iter().enumerate() {
            for y in &an[i + 1..] {
                let shared = men[&x.key].iter().any(|id| men[&y.key].contains(id));
                let room = reach(men[&x.key].len()) + reach(men[&y.key].len());
                let gap = if shared { GAP_NEAR } else { GAP_FAR };
                assert!((x.pos() - y.pos()).len() >= room + gap - 1.0, "{} and {}", x.key, y.key);
            }
        }
    }

    #[test]
    fn old_saves_get_the_new_layout_once() {
        let mut b = book();
        b.layout = 0;
        b.get_mut("s-l3").unwrap().pinned = true;
        b.get_mut("s-l3").unwrap().x = 999.0;
        b.upgrade_layout();
        assert_eq!(b.layout, LAYOUT);
        assert_eq!(b.get("s-l3").unwrap().x, 999.0, "pinned stays");
        let after: Vec<Pt> = b.moments.iter().map(|m| m.pos()).collect();
        b.upgrade_layout();
        assert_eq!(after, b.moments.iter().map(|m| m.pos()).collect::<Vec<_>>(), "only once");
        assert_eq!(Book::new().layout, LAYOUT, "a new book needs no upgrade");
    }

    #[test]
    fn a_life_scene_is_pulled_into_its_world() {
        let b = book();
        let pulled: Vec<&Moment> = b.moments.iter().filter(|m| m.from.as_deref() == Some("s-l6")).collect();
        assert_eq!(pulled.len(), 1);
        assert_eq!(pulled[0].space, "s-sela");
        assert!(pulled[0].text.contains("brothers"));
        assert!(b.get("s-l6").is_some(), "the scene stays inside the day node too");
        assert!(b.links("s-l6").iter().any(|l| l.kind == LinkKind::Scene));
    }

    #[test]
    fn cause_links_only_from_your_words_in_life() {
        let mut b = book();
        // Life has causes off by default.
        assert!(!b.links("s-l4").iter().any(|l| matches!(l.kind, LinkKind::CauseFrom | LinkKind::CauseTo)));
        b.space_mut(LIFE).unwrap().cause = true;
        let l = b.links("s-l4");
        // "because I have not visited her": names mum, the newest earlier moment about mum... there is none, so nothing.
        assert!(l.iter().all(|l| l.yours || !matches!(l.kind, LinkKind::CauseFrom | LinkKind::CauseTo)));
        // In Sela, Observer's suggestion and the scene's own "because of the fire" both point back to the fire scene.
        let s3 = b.links("s-s3");
        assert!(s3.iter().any(|l| l.kind == LinkKind::CauseFrom && l.other == "s-s2"));
        assert!(b.links("s-s2").iter().any(|l| l.kind == LinkKind::CauseTo && l.other == "s-s3"));
    }

    #[test]
    fn world_moments_keep_versions_life_moments_never_change() {
        let mut b = book();
        assert!(!b.revise("s-l1", "Different", 2.0));
        let n = b.moments.len();
        assert!(b.revise("s-s5", "The younger brother keeps sand from the beach in a jar.", 2.0));
        let m = b.get("s-s5").unwrap();
        assert_eq!(m.versions.len(), 1);
        assert_eq!(b.moments.len(), n, "one node, not a duplicate");
        assert_eq!(b.get("s-s7").unwrap().all_versions().len(), 3);
    }

    #[test]
    fn find_searches_spaces_you_tag() {
        let b = book();
        let life_only = b.find("brothers", &[LIFE.into()]);
        assert_eq!(life_only, vec!["s-l6".to_string()]);
        let both = b.find("brothers", &[LIFE.into(), "s-sela".into()]);
        assert!(both.len() > 4);
        assert_eq!(b.find("", &["s-sela".into()]).len(), b.in_space("s-sela").count());
    }

    #[test]
    fn trash_and_undo() {
        let mut b = book();
        let mut h = Hist::default();
        h.record(b.clone(), "Trash", 1.0);
        assert!(b.trash("s-l7"));
        assert!(b.get("s-l7").is_none());
        assert_eq!(h.undo(&mut b).as_deref(), Some("Trash"));
        assert!(b.get("s-l7").is_some());
        h.redo(&mut b);
        assert!(b.get("s-l7").is_none());
    }

    #[test]
    fn samples_come_and_go() {
        let mut b = book();
        assert!(b.has_samples());
        b.remove_samples();
        assert!(b.moments.is_empty());
        assert!(b.anchors.is_empty());
        assert_eq!(b.spaces.len(), 1);
    }

    #[test]
    fn links_you_draw() {
        let mut b = book();
        assert!(b.link("s-l3", "s-l5"));
        assert!(!b.link("s-l5", "s-l3"), "once is enough");
        assert!(b.links("s-l5").iter().any(|l| l.kind == LinkKind::Yours && l.other == "s-l3"));
    }

    #[test]
    fn spaces_start_empty_and_are_capped() {
        let mut b = Book::new();
        for i in 0..6 {
            b.add_space(format!("w{i}"), "World", "moon");
        }
        assert_eq!(b.spaces.len(), MAX_SPACES);
        assert_eq!(b.in_space("w0").count(), 0);
    }

    #[test]
    fn old_prototype_notes_come_into_life_once() {
        let json = r#"[
            {"id":"b","x":5,"y":5,"text":"  Coffee with Anna  ","created":20,"updated":20,"found":[{"name":"Anna","kind":"person"}]},
            {"id":"a","x":0,"y":0,"text":"Walked to the lake","created":10,"updated":10},
            {"id":"t","x":0,"y":0,"text":"gone","created":5,"updated":5,"trashed":30},
            {"id":"e","x":0,"y":0,"text":"   ","created":1,"updated":1}
        ]"#;
        let old: Vec<OldNote> = serde_json::from_str(json).unwrap();
        let b = Book::from_old_notes(old, 1_800_000_000_000.0);
        let mine: Vec<&Moment> = b.moments.iter().filter(|m| !m.sample).collect();
        assert_eq!(mine.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec!["a", "b"], "oldest first, no trash, no empty");
        assert_eq!(mine[1].text, "Coffee with Anna");
        assert_eq!(mine[1].given.len(), 1);
        assert!(mine.iter().all(|m| m.space == LIFE && m.placed && m.seen));
        assert!(b.has_samples());
    }
}
