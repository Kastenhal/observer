//! A note is a brain dump: you blab into one box, and Observer skims it and pulls it apart into
//! small items (where you were, what you did, how you felt, what you thought, what's left to do),
//! so later you get the gist at a glance. The original is never touched.
//!
//! This file holds the items and a rough on-device split that needs no AI. A better split from
//! Claude (only after the person allows it) arrives as JSON and is checked by [`from_claude`].

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Where you were ("At Mum's.").
    Where,
    /// What happened or what you did ("Called Mum."). Body states like tired or sick go here.
    #[serde(alias = "doing")]
    Did,
    /// An emotion you named or clearly showed ("Felt guilty about not visiting.").
    #[serde(alias = "feeling")]
    Felt,
    /// An opinion, idea, worry or question ("Maybe I should move closer.").
    #[serde(alias = "thinking")]
    Thought,
    /// Something you mean to do later ("Visit her Sunday.").
    Todo,
}

impl Kind {
    /// The order groups show in an open note.
    pub const ORDER: [Kind; 5] = [Kind::Where, Kind::Did, Kind::Felt, Kind::Thought, Kind::Todo];

    pub fn heading(self) -> &'static str {
        match self {
            Kind::Where => "Where",
            Kind::Did => "Did",
            Kind::Felt => "Felt",
            Kind::Thought => "Thought",
            Kind::Todo => "To-do",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        Some(match s.trim().to_lowercase().as_str() {
            "where" | "place" | "places" => Kind::Where,
            "doing" | "did" | "activity" => Kind::Did,
            "felt" | "feeling" | "feelings" | "mood" => Kind::Felt,
            "thinking" | "thought" | "thoughts" | "idea" | "ideas" => Kind::Thought,
            "todo" | "to-do" | "todos" | "to-dos" | "task" | "tasks" => Kind::Todo,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub kind: Kind,
    pub text: String,
    /// True once the person edited it: then it is their words, not Observer's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub yours: bool,
}

const TODO: &[&str] = &[
    "need to", "needs to", "have to", "has to", "must ", "remember to", "don't forget", "dont forget", "todo", "to do:",
    "gotta", "should call", "should buy", "should book", "should email", "pick up", "call ", "buy ", "book ", "email ",
    "text ", "pay ", "schedule ", "tomorrow i", "later i",
];
/// Emotion words: "Felt" needs one of these (or a clear emotional statement). Tired, sick, sore,
/// exhausted are body states and count as Did.
pub const EMOTIONS: &[&str] = &[
    "happy", "sad", "stressed", "anxious", "excited", "angry", "mad", "frustrated", "grateful", "lonely", "calm",
    "upset", "glad", "proud", "bored", "nervous", "overwhelmed", "relieved", "annoyed", "scared", "afraid",
    "hopeful", "content", "miserable", "guilty", "ashamed", "embarrassed", "jealous", "hurt", "heartbroken",
    "joyful", "thrilled", "furious", "disappointed", "lighter", "peaceful", "insecure", "safe", "loved",
    "grumpy", "moody", "down", "low", "elated", "homesick", "nostalgic", "touched", "moved", "thankful", "sorry",
];
const FEELING: &[&str] = &[
    "i'm so happy", "made me happy", "made me sad", "broke my heart", "i love ", "i hate ", "i miss ", "i'm proud",
    "can't stop smiling", "cried", "crying",
];
const WHERE: &[&str] = &[
    "went to", "go to ", "drove to", "walked to", "flew to", "got to", "arrived", "at home", "at work", "at the ",
    "in the office", "back home", "stayed in", "stayed at", "visited", "stopped by", "was at", "were at", "came home",
];
const THINKING: &[&str] = &[
    "think", "thought", "wonder", "maybe", "idea", "realized", "realised", "wish", "hope ", "what if", "i guess",
    "curious", "plan to", "planning", "figure out", "should i", "not sure", "considering", "dream", "worried",
    "worry", "worries", "i believe", "i bet", "probably", "perhaps",
];

fn has(s: &str, words: &[&str]) -> bool {
    words.iter().any(|w| s.contains(w))
}

/// Which kind a sentence is, by simple keyword rules. Anything else counts as something you did.
pub fn classify(sentence: &str) -> Kind {
    let s = format!(" {} ", sentence.to_lowercase().replace('\u{2019}', "'"));
    let words: Vec<&str> = s.split(|c: char| !(c.is_alphanumeric() || c == '\'')).filter(|w| !w.is_empty()).collect();
    let emotion = words.iter().any(|w| EMOTIONS.contains(w)) || has(&s, FEELING);
    let wondering = s.trim_end().ends_with('?') || s.starts_with(" maybe ") || s.starts_with(" what if ") || s.starts_with(" perhaps ");
    if wondering {
        Kind::Thought
    } else if has(&s, TODO) || s.starts_with(" i should ") || s.starts_with(" remind me ") || s.starts_with(" i want to ") {
        Kind::Todo
    } else if emotion {
        Kind::Felt
    } else if has(&s, THINKING) {
        Kind::Thought
    } else if ["at ", "in ", "back at ", "still at ", "home "].iter().any(|p| s.starts_with(&format!(" {p}"))) || (has(&s, WHERE) && words.len() <= 8) {
        Kind::Where
    } else {
        Kind::Did
    }
}

/// The note cut into sentences: at . ! ? ; and line breaks (a period inside a number or a time stays).
pub fn sentences(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut cur = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let next_digit = chars.get(i + 1).is_some_and(|n| n.is_ascii_digit());
        let end = matches!(c, '!' | '?' | ';' | '\n') || (c == '.' && !next_digit);
        if end {
            if c != '\n' && c != ';' {
                cur.push(c);
            }
            push(&mut out, &mut cur);
        } else {
            cur.push(c);
        }
    }
    push(&mut out, &mut cur);
    out
}

fn push(out: &mut Vec<String>, cur: &mut String) {
    let s = cur.trim().trim_start_matches(['-', '*', '•']).trim();
    if s.chars().any(|c| c.is_alphanumeric()) {
        out.push(s.to_string());
    }
    cur.clear();
}

/// The rough on-device split: one item per sentence, sorted by keywords.
pub fn local(text: &str) -> Vec<Item> {
    sentences(text).into_iter().map(|s| Item { kind: classify(&s), text: s, yours: false }).collect()
}

/// Claude's answer, checked: known kinds only, non-empty text, at most 40 items of 200 characters.
/// None when the answer has no usable items, so the on-device split stays.
pub fn from_claude(raw: &[(String, String)]) -> Option<Vec<Item>> {
    let items: Vec<Item> = raw
        .iter()
        .filter_map(|(k, t)| {
            let text: String = t.trim().chars().take(200).collect();
            (!text.is_empty()).then_some(Item { kind: Kind::parse(k)?, text, yours: false })
        })
        .take(40)
        .collect();
    (!items.is_empty()).then_some(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_a_brain_dump() {
        let items = local(
            "Went to the lake with Sam this morning. Swam for an hour! Felt really calm after. \
             I think I should start a photo journal. Need to call mom about Sunday",
        );
        let kinds: Vec<Kind> = items.iter().map(|i| i.kind).collect();
        assert_eq!(kinds, vec![Kind::Where, Kind::Did, Kind::Felt, Kind::Thought, Kind::Todo]);
        assert_eq!(items[1].text, "Swam for an hour!");
    }

    #[test]
    fn times_and_bullets_stay_whole() {
        let s = sentences("- Gym at 6.30\n- buy milk");
        assert_eq!(s, vec!["Gym at 6.30", "buy milk"]);
    }

    #[test]
    fn claude_answer_is_checked() {
        let raw = vec![
            ("feeling".to_string(), "Calm after swimming".to_string()),
            ("weather".to_string(), "Sunny".to_string()),
            ("todo".to_string(), "  ".to_string()),
        ];
        let items = from_claude(&raw).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, Kind::Felt);
        assert!(from_claude(&[]).is_none());
    }

    #[test]
    fn felt_needs_an_emotion_and_tired_is_did() {
        assert_eq!(classify("So tired after work."), Kind::Did);
        assert_eq!(classify("My legs felt heavy."), Kind::Did);
        assert_eq!(classify("I felt guilty because I have not visited her."), Kind::Felt);
        assert_eq!(classify("Maybe I should move closer."), Kind::Thought);
        assert_eq!(classify("Visit her Sunday, I should."), Kind::Did);
        assert_eq!(classify("I should visit mum this weekend."), Kind::Todo);
        assert_eq!(classify("At Mum's."), Kind::Where);
    }
}
