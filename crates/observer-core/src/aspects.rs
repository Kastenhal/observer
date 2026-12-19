//! Aspects (Markus, Dec 15): the people, places and things a node mentions. When two nodes share
//! an aspect, a fibre in that aspect's colour joins them, shown only on demand (open a node, or
//! focus one aspect). Found on this device with simple rules, so nothing leaves it.
//!
//! Rules: names (capitalised words, joined when they follow each other, e.g. "New York"), family
//! words (mom, dad, sister...), and places after "at/to/from the" (the gym, the lake).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// Words that are capitalised but aren't names.
const NOT_NAMES: &[&str] = &[
    "i", "i'm", "i've", "i'll", "i'd", "the", "a", "an", "and", "but", "or", "so", "then", "today", "tomorrow", "yesterday", "tonight",
    "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "this", "that", "it", "it's", "we", "he", "she",
    "they", "my", "our", "his", "her", "their", "you", "your", "need", "felt", "feel", "feeling", "went", "had", "got", "think",
    "maybe", "also", "just", "really", "after", "before", "when", "at", "in", "on", "to", "for", "with", "from", "met", "saw", "call",
    "buy", "do", "did", "was", "is", "am", "are", "be", "not", "no", "yes", "ok", "okay", "morning", "evening", "afternoon", "night",
    "lunch", "dinner", "breakfast", "good", "bad", "great", "tired", "happy", "sad", "what", "why", "how", "who", "where", "there",
    "here", "some", "lots", "very", "still", "again", "work", "worked", "working", "remember", "should", "could", "would", "will",
    "can", "let", "let's", "going", "gonna", "want", "wanted", "like", "love", "hate", "first", "next", "last", "now", "later",
];
/// Verbs that often start a sentence in a brain dump ("Flew to...", "Ate..."): not names.
const STARTERS: &[&str] = &[
    "flew", "ate", "ran", "took", "made", "came", "left", "saw", "met", "drove", "walked", "slept", "woke", "spent", "tried", "talked",
    "wrote", "read", "bought", "paid", "watched", "played", "cooked", "cleaned", "finished", "started", "spoke", "told", "asked",
    "lost", "found", "won", "sent", "gave", "brought", "kept", "thought", "heard", "learned", "visited", "stayed", "missed", "needs",
];
const FAMILY: &[&str] = &[
    "mom", "mum", "dad", "mother", "father", "sister", "brother", "wife", "husband", "son", "daughter", "grandma", "grandpa",
    "aunt", "uncle", "cousin", "boss", "partner", "girlfriend", "boyfriend", "kids", "baby",
];
const PLACE_LEAD: &[&str] = &["at", "to", "from", "in", "into", "through", "near", "around", "by", "past", "across", "inside", "outside", "behind", "toward", "towards", "over"];
const NOT_PLACES: &[&str] = &["end", "same", "time", "moment", "way", "rest", "point", "top", "bottom", "start", "morning", "evening", "night", "day", "week"];

/// One aspect: a key that matches across nodes (lowercase) and how it was first written.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Aspect {
    pub key: String,
    pub name: String,
    pub kind: AKind,
}

/// What an aspect is (word list, Markus Dec 19): Person (a specific person or pet), Place (a location you
/// can go to), Activity (something you do again and again), Thing (a physical object you own or use),
/// Topic (a subject you keep coming back to). Feelings are NOT aspects: they belong to a moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AKind {
    #[default]
    Person,
    Place,
    Thing,
    Activity,
    /// Old saves said "feeling"; they load as Topic and emotion words are then dropped.
    #[serde(alias = "feeling")]
    Topic,
}

impl AKind {
    pub fn parse(s: &str) -> Option<AKind> {
        Some(match s.trim().to_lowercase().as_str() {
            "person" | "people" => AKind::Person,
            "place" => AKind::Place,
            "thing" | "object" => AKind::Thing,
            "activity" | "doing" => AKind::Activity,
            "topic" | "subject" => AKind::Topic,
            _ => return None,
        })
    }
    pub fn label(self) -> &'static str {
        match self {
            AKind::Person => "Person",
            AKind::Place => "Place",
            AKind::Thing => "Thing",
            AKind::Activity => "Activity",
            AKind::Topic => "Topic",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            AKind::Person => "user",
            AKind::Place => "map-pin",
            AKind::Thing => "tag",
            AKind::Activity => "dumbbell",
            AKind::Topic => "hash",
        }
    }
}

/// An aspect as Claude names it for one node (stored on the node).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub name: String,
    pub kind: AKind,
}

pub fn key_of(name: &str) -> String {
    let k = name.trim().to_lowercase();
    k.strip_suffix("'s").unwrap_or(&k).to_string()
}

/// Claude's aspects for a node, checked: known kinds, short names, at most 20.
pub fn from_claude(raw: &[(String, String)]) -> Vec<Found> {
    let mut out: Vec<Found> = Vec::new();
    for (kind, name) in raw {
        let (Some(kind), name) = (AKind::parse(kind), name.trim()) else { continue };
        if name.is_empty() || name.chars().count() > 40 || out.iter().any(|f| key_of(&f.name) == key_of(name)) {
            continue;
        }
        out.push(Found { name: name.to_string(), kind });
        if out.len() >= 20 {
            break;
        }
    }
    out
}

fn clean(w: &str) -> &str {
    w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'')
}

/// The aspects a node's text mentions, each once, in the order they appear.
pub fn extract(text: &str) -> Vec<Aspect> {
    let mut out: Vec<Aspect> = Vec::new();
    let mut push = |name: String| {
        let key = key_of(&name);
        let name = name.strip_suffix("'s").unwrap_or(&name).to_string();
        let kind = if name.starts_with("the ") { AKind::Place } else { AKind::Person };
        if key.len() >= 2 && !out.iter().any(|a| a.key == key) {
            out.push(Aspect { key, name, kind });
        }
    };
    for sentence in crate::sort::sentences(text) {
        let words: Vec<&str> = sentence.split_whitespace().collect();
        let mut i = 0;
        while i < words.len() {
            let w = clean(words[i]);
            let lower = w.to_lowercase();
            let base = lower.strip_suffix("'s").unwrap_or(&lower);
            if FAMILY.contains(&base) {
                push(base.to_string());
                i += 1;
                continue;
            }
            // at/to/from the X: a place or thing
            // "the office party was fun": a sentence that starts with "the X" names a place or thing too.
            if i == 0 && lower == "the" {
                if let Some(n) = words.get(1) {
                    let n = clean(n).to_lowercase();
                    if n.len() >= 3 && n.chars().all(|c| c.is_alphabetic()) && !NOT_PLACES.contains(&n.as_str()) {
                        push(format!("the {n}"));
                        i += 2;
                        continue;
                    }
                }
            }
            if PLACE_LEAD.contains(&lower.as_str()) && words.get(i + 1).map(|n| clean(n).eq_ignore_ascii_case("the")).unwrap_or(false) {
                if let Some(n) = words.get(i + 2) {
                    let n = clean(n).to_lowercase();
                    if n.len() >= 3 && n.chars().all(|c| c.is_alphabetic()) && !NOT_PLACES.contains(&n.as_str()) {
                        push(format!("the {n}"));
                        i += 3;
                        continue;
                    }
                }
            }
            // Names: capitalised words that aren't common words, joined when they follow each other.
            let is_name = |w: &str| {
                let w = clean(w);
                w.chars().next().is_some_and(|c| c.is_uppercase())
                    && w.chars().count() >= 2
                    && !NOT_NAMES.contains(&w.to_lowercase().as_str())
                    && w.chars().all(|c| c.is_alphabetic() || c == '\'' || c == '-')
            };
            // A capitalised verb starting the sentence ("Called mom") isn't a name.
            let starter = i == 0 && (STARTERS.contains(&base) || (base.ends_with("ed") && base.len() > 4));
            if is_name(words[i]) && !starter {
                let mut j = i;
                let mut parts = Vec::new();
                while j < words.len() && is_name(words[j]) {
                    parts.push(clean(words[j]));
                    let ends = words[j].ends_with(',') || words[j].ends_with(':');
                    j += 1;
                    if ends {
                        break;
                    }
                }
                push(parts.join(" "));
                i = j;
                continue;
            }
            i += 1;
        }
    }
    out
}

/// Where an aspect stands with you.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Observer found it coming back; shown in Observer's quiet gold until you keep it.
    #[default]
    Suggested,
    /// You kept it (or renamed, recoloured or merged into it).
    Kept,
    /// You removed it: Observer won't suggest it again.
    Removed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub kind: AKind,
    #[serde(default)]
    pub state: State,
    /// Palette index, kept once given.
    pub colour: usize,
    /// Merged into another aspect (its key).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub into: Option<String>,
}

/// Every aspect Observer has seen, and what you decided about each (meta 'book'; part of undo).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Book {
    pub entries: BTreeMap<String, Entry>,
}

/// Which aspects each node has, and which nodes each aspect has (only aspects that count).
#[derive(Clone, Debug, Default)]
pub struct Index {
    pub by_node: HashMap<String, Vec<String>>,
    pub nodes_of: HashMap<String, Vec<String>>,
}

impl Book {
    /// Follows merges; None if removed or unknown.
    pub fn resolve(&self, key: &str) -> Option<String> {
        let mut k = key.to_string();
        for _ in 0..16 {
            let e = self.entries.get(&k)?;
            match &e.into {
                Some(t) => k = t.clone(),
                None => return (e.state != State::Removed).then_some(k),
            }
        }
        None
    }

    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.entries.get(key)
    }

    fn next_colour(&self) -> usize {
        let mut used = vec![0usize; PALETTE.len()];
        for e in self.entries.values().filter(|e| e.into.is_none()) {
            used[e.colour % PALETTE.len()] += 1;
        }
        (0..PALETTE.len()).min_by_key(|&i| (used[i], i)).unwrap()
    }

    /// Learns the aspects in every node and works out which count: an aspect counts once it is in
    /// two nodes (it came back), or when you kept it. New ones are added as suggestions.
    /// `nodes` is (node id, its aspects). Returns the index and whether the book changed.
    pub fn index(&mut self, nodes: &[(String, Vec<Aspect>)]) -> (Index, bool) {
        let mut changed = false;
        let mut seen: HashMap<String, Vec<String>> = HashMap::new();
        for (id, list) in nodes {
            for a in list {
                if !self.entries.contains_key(&a.key) {
                    let colour = self.next_colour();
                    self.entries.insert(a.key.clone(), Entry { name: a.name.clone(), kind: a.kind, state: State::Suggested, colour, into: None });
                    changed = true;
                }
                if let Some(k) = self.resolve(&a.key) {
                    let v = seen.entry(k).or_default();
                    if !v.contains(id) {
                        v.push(id.clone());
                    }
                }
            }
        }
        let mut ix = Index::default();
        for (k, ids) in seen {
            let kept = self.entries.get(&k).is_some_and(|e| e.state == State::Kept);
            if ids.len() >= 2 || kept {
                for id in &ids {
                    ix.by_node.entry(id.clone()).or_default().push(k.clone());
                }
                ix.nodes_of.insert(k, ids);
            }
        }
        for v in ix.by_node.values_mut() {
            v.sort();
        }
        (ix, changed)
    }

    pub fn keep(&mut self, key: &str) {
        if let Some(e) = self.entries.get_mut(key) {
            e.state = State::Kept;
        }
    }
    pub fn rename(&mut self, key: &str, name: &str) {
        let name = name.trim();
        if let Some(e) = self.entries.get_mut(key).filter(|_| !name.is_empty()) {
            e.name = name.to_string();
            e.state = State::Kept;
        }
    }
    pub fn recolour(&mut self, key: &str, colour: usize) {
        if let Some(e) = self.entries.get_mut(key) {
            e.colour = colour % PALETTE.len();
            e.state = State::Kept;
        }
    }
    pub fn remove(&mut self, key: &str) {
        if let Some(e) = self.entries.get_mut(key) {
            e.state = State::Removed;
        }
    }
    /// `from` becomes part of `into` ("mum" into "Mom"): their nodes join up.
    pub fn merge(&mut self, from: &str, into: &str) {
        if from == into || self.resolve(into).as_deref() == Some(from) {
            return;
        }
        if let Some(e) = self.entries.get_mut(from) {
            e.into = Some(into.to_string());
        }
        self.keep(into);
    }
    pub fn colour(&self, key: &str) -> &'static str {
        PALETTE[self.entries.get(key).map(|e| e.colour).unwrap_or(0) % PALETTE.len()]
    }
}

/// Colours for aspects: distinct, readable on the light canvas, and none of them Observer's gold.
pub const PALETTE: &[&str] = &[
    "#e4572e", "#17a398", "#8a5cd6", "#2f7fd8", "#d6447f", "#5f9e2f", "#c76a12", "#0f8fb3", "#b5478f", "#6b6fd4", "#3c9c6b", "#a85a3a",
];

/// Gives each aspect a colour and keeps it: aspects keep the colour they got first. `known` is the
/// saved map (key -> palette index); new aspects take the least used colour.
pub fn assign_colours(known: &mut BTreeMap<String, usize>, keys: impl IntoIterator<Item = String>) -> bool {
    let mut changed = false;
    for k in keys {
        if known.contains_key(&k) {
            continue;
        }
        let mut used = vec![0usize; PALETTE.len()];
        for &i in known.values() {
            used[i % PALETTE.len()] += 1;
        }
        let pick = (0..PALETTE.len()).min_by_key(|&i| (used[i], i)).unwrap();
        known.insert(k, pick);
        changed = true;
    }
    changed
}

/// One fibre: from the node to another node, for one shared aspect.
#[derive(Clone, Debug, PartialEq)]
pub struct Fibre {
    pub to: String,
    pub key: String,
}

/// The fibres from node `from` to every node sharing an aspect with it (only `focus`, when given).
/// Nearest nodes first, at most `cap` fibres.
pub fn fibres(nodes: &[(String, crate::Pt, Vec<Aspect>)], from: &str, focus: Option<&str>, cap: usize) -> Vec<Fibre> {
    let Some((_, at, mine)) = nodes.iter().find(|(id, _, _)| id == from) else { return Vec::new() };
    let mine: HashMap<&str, ()> = mine.iter().filter(|a| focus.is_none_or(|f| f == a.key)).map(|a| (a.key.as_str(), ())).collect();
    let mut found: Vec<(f64, Fibre)> = Vec::new();
    for (id, p, aspects) in nodes {
        if id == from {
            continue;
        }
        for a in aspects {
            if mine.contains_key(a.key.as_str()) {
                found.push(((*p - *at).len(), Fibre { to: id.clone(), key: a.key.clone() }));
            }
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().take(cap).map(|(_, f)| f).collect()
}


/// The constellation: an order that visits every point with the shortest line we can find
/// (nearest neighbour from every start, then untangled with 2-opt). Not by date (Markus, Dec 15:
/// nothing about time for now). Returns indexes into `pts`.
pub fn shortest_path(pts: &[crate::Pt]) -> Vec<usize> {
    let n = pts.len();
    if n < 3 {
        return (0..n).collect();
    }
    let len = |o: &[usize]| o.windows(2).map(|w| (pts[w[0]] - pts[w[1]]).len()).sum::<f64>();
    let mut best: Vec<usize> = (0..n).collect();
    let mut best_len = f64::INFINITY;
    for start in 0..n.min(40) {
        let mut seen = vec![false; n];
        let mut o = vec![start];
        seen[start] = true;
        while o.len() < n {
            let last = pts[*o.last().unwrap()];
            let next = (0..n).filter(|i| !seen[*i]).min_by(|a, b| (last - pts[*a]).len().total_cmp(&(last - pts[*b]).len())).unwrap();
            seen[next] = true;
            o.push(next);
        }
        let l = len(&o);
        if l < best_len {
            best_len = l;
            best = o;
        }
    }
    // 2-opt: reverse any stretch that makes the line shorter (open path, so the ends may move too).
    let mut better = true;
    let mut rounds = 0;
    while better && rounds < 50 {
        better = false;
        rounds += 1;
        for i in 0..n - 1 {
            for j in i + 1..n {
                let mut t = best.clone();
                t[i..=j].reverse();
                let l = len(&t);
                if l + 1e-9 < best_len {
                    best = t;
                    best_len = l;
                    better = true;
                }
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Pt;

    fn node(id: &str, t: &str) -> (String, Vec<Aspect>) {
        (id.to_string(), extract(t))
    }

    #[test]
    fn an_aspect_counts_once_it_comes_back_and_you_decide() {
        let mut b = Book::default();
        let nodes = vec![node("a", "Lunch with Anna at the gym"), node("b", "Anna again. Called mum"), node("c", "Mom says hi")];
        let (ix, changed) = b.index(&nodes);
        assert!(changed);
        assert_eq!(ix.nodes_of.get("anna").map(|v| v.len()), Some(2));
        assert!(!ix.nodes_of.contains_key("the gym")); // only once: not an aspect yet
        assert_eq!(b.get("anna").unwrap().state, State::Suggested);
        // merge mum into mom: now it came back
        b.merge("mum", "mom");
        let (ix, _) = b.index(&nodes);
        assert_eq!(ix.nodes_of.get("mom").map(|v| v.len()), Some(2));
        assert_eq!(b.get("mom").unwrap().state, State::Kept);
        // keep the gym: counts even once
        b.keep("the gym");
        assert!(b.index(&nodes).0.nodes_of.contains_key("the gym"));
        // remove Anna: gone, and not suggested again
        b.remove("anna");
        assert!(!b.index(&nodes).0.nodes_of.contains_key("anna"));
        b.rename("the gym", "Gym");
        b.recolour("the gym", 3);
        assert_eq!((b.get("the gym").unwrap().name.as_str(), b.colour("the gym")), ("Gym", PALETTE[3]));
        assert_eq!(b.get("the gym").unwrap().kind, AKind::Place);
    }

    #[test]
    fn claude_aspects_are_checked() {
        let raw = vec![("person".to_string(), "Anna".to_string()), ("weird".to_string(), "x".to_string()), ("feeling".to_string(), "calm".to_string()), ("topic".to_string(), "money".to_string()), ("person".to_string(), "anna".to_string())];
        let f = from_claude(&raw);
        assert_eq!(f.len(), 2, "feelings are not aspects");
        assert_eq!(f[1].kind, AKind::Topic);
    }

    fn keys(t: &str) -> Vec<String> {
        extract(t).into_iter().map(|a| a.key).collect()
    }

    #[test]
    fn finds_people_places_and_family() {
        assert_eq!(keys("Coffee with Anna at the cafe. Then went to the gym."), vec!["coffee", "anna", "the cafe", "the gym"]);
        assert_eq!(keys("Called mom about Sunday. Felt calm."), vec!["mom"]);
        assert_eq!(keys("Flew to New York with Sam's sister"), vec!["new york", "sam", "sister"]);
        assert!(keys("I think today was good. Maybe I need sleep").is_empty());
    }

    #[test]
    fn colours_stay_once_given() {
        let mut m = BTreeMap::new();
        assert!(assign_colours(&mut m, ["anna".to_string(), "the gym".to_string()]));
        let anna = m["anna"];
        assert!(!assign_colours(&mut m, ["anna".to_string()]));
        assign_colours(&mut m, ["mom".to_string()]);
        assert_eq!(m["anna"], anna);
        assert_eq!(m.values().collect::<std::collections::HashSet<_>>().len(), 3); // all different
    }

    #[test]
    fn fibres_join_nodes_that_share_aspects() {
        let n = |id: &str, x: f64, t: &str| (id.to_string(), Pt::new(x, 0.0), extract(t));
        let nodes = vec![n("a", 0.0, "Lunch with Anna at the gym"), n("b", 100.0, "Anna again"), n("c", 50.0, "the gym. I went to the gym"), n("d", 10.0, "nothing here")];
        let f = fibres(&nodes, "a", None, 12);
        assert_eq!(f.iter().map(|f| (f.to.as_str(), f.key.as_str())).collect::<Vec<_>>(), vec![("c", "the gym"), ("b", "anna")]);
        let only = fibres(&nodes, "a", Some("anna"), 12);
        assert_eq!(only.len(), 1);
        assert_eq!(fibres(&nodes, "a", None, 1).len(), 1);
    }

    #[test]
    fn constellation_takes_the_short_way() {
        let pts = [Pt::new(0.0, 0.0), Pt::new(100.0, 0.0), Pt::new(10.0, 0.0), Pt::new(50.0, 0.0)];
        let o = shortest_path(&pts);
        let xs: Vec<f64> = o.iter().map(|i| pts[*i].x).collect();
        assert!(xs == vec![0.0, 10.0, 50.0, 100.0] || xs == vec![100.0, 50.0, 10.0, 0.0], "{xs:?}");
    }
}
