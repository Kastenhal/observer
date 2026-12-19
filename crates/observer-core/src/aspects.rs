//! Aspects: the people, places and things a node mentions. This file holds the aspect kinds and the
//! device's first-pass rules for spotting them; space.rs decides which ones count and links nodes
//! through them. Found on this device with simple rules, so nothing leaves it.
//!
//! Rules: names (capitalised words, joined when they follow each other, e.g. "New York"), family
//! words (mom, dad, sister...), and places after "at/to/from the" (the gym, the lake).

use serde::{Deserialize, Serialize};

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
    pub fn label(self) -> &'static str {
        match self {
            AKind::Person => "Person",
            AKind::Place => "Place",
            AKind::Thing => "Thing",
            AKind::Activity => "Activity",
            AKind::Topic => "Topic",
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
