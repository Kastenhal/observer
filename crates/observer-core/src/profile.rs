//! Your profile (Markus, Dec 15): wheel slot 5. Optional questions about mind and body, answered in
//! your own words, skippable, revisited any time. It stays on this device and is never sent anywhere.
//! One question at a time; the questions are yours to reword, add or remove, area by area.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    Mind,
    Body,
    Rest,
    People,
    Mood,
    Purpose,
}

impl Area {
    /// Clockwise from the top, like the wheel's slots.
    pub const ALL: [Area; 6] = [Area::Mind, Area::Body, Area::Rest, Area::People, Area::Mood, Area::Purpose];

    pub fn name(self) -> &'static str {
        match self {
            Area::Mind => "Mind",
            Area::Body => "Body",
            Area::Rest => "Rest",
            Area::People => "People",
            Area::Purpose => "Purpose",
            Area::Mood => "Mood",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Area::Mind => "brain",
            Area::Body => "dumbbell",
            Area::Rest => "moon",
            Area::People => "users",
            Area::Purpose => "compass",
            Area::Mood => "smile",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Area::Mind => "mind",
            Area::Body => "body",
            Area::Rest => "rest",
            Area::People => "people",
            Area::Purpose => "purpose",
            Area::Mood => "mood",
        }
    }
    pub fn parse(s: &str) -> Option<Area> {
        Area::ALL.into_iter().find(|a| a.key() == s)
    }
}

/// The starting questions: only the important things, two per area (Markus, Dec 15). Yours to
/// reword, add to or remove from (see [`Profile`]). Ids never change.
pub const QUESTIONS: [(Area, &str, &str); 12] = [
    (Area::Mind, "mind-a", "What's on your mind most these days?"),
    (Area::Mind, "mind-b", "What helps you think clearly?"),
    (Area::Body, "body-a", "Anything about your health Observer should know?"),
    (Area::Body, "body-b", "How do you like to move?"),
    (Area::Rest, "rest-a", "What does good sleep need for you?"),
    (Area::Rest, "rest-b", "How do you recharge?"),
    (Area::People, "people-a", "Who matters most to you?"),
    (Area::People, "people-b", "What do you need from others?"),
    (Area::Mood, "mood-a", "What lifts you up?"),
    (Area::Mood, "mood-b", "What drains you?"),
    (Area::Purpose, "purpose-a", "What matters most to you?"),
    (Area::Purpose, "purpose-b", "What are you working toward?"),
];

/// One question as you have it now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Q {
    pub id: String,
    /// Area key ("mind", "body", ...).
    pub area: String,
    pub text: String,
}

impl Q {
    pub fn area(&self) -> Area {
        Area::parse(&self.area).unwrap_or(Area::Mind)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    #[serde(default)]
    pub text: String,
    /// Skipped for now: it stays in the list, and you can answer it later.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub skipped: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QState {
    Answered,
    Skipped,
    Open,
}

/// Meta key "profile". Part of the notes' snapshot, so every change is undoable.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    /// Any length, any characters.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub answers: BTreeMap<String, Answer>,
    /// You said you're done with the questions (or answered them all): the profile shows from now on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub done: bool,
    /// Your questions, in order. Filled from [`QUESTIONS`] the first time.
    #[serde(default)]
    pub questions: Vec<Q>,
    /// Questions you removed. Their answers stay in `answers`, so nothing you wrote is lost.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<Q>,
    /// True once the question list was set up (so removing them all doesn't bring the defaults back).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub set_up: bool,
}

impl Profile {
    /// Fills in the starting questions the first time.
    pub fn ensure_questions(&mut self) {
        if !self.set_up {
            self.questions = QUESTIONS.iter().map(|(a, id, t)| Q { id: id.to_string(), area: a.key().into(), text: t.to_string() }).collect();
            self.set_up = true;
        }
    }
    pub fn get(&self, id: &str) -> Option<&Q> {
        self.questions.iter().find(|q| q.id == id)
    }
    pub fn in_area(&self, area: Area) -> Vec<&Q> {
        self.questions.iter().filter(|q| q.area() == area).collect()
    }
    /// (area, number in its area from 0, how many in the area)
    pub fn place(&self, id: &str) -> Option<(Area, usize, usize)> {
        let q = self.get(id)?;
        let list = self.in_area(q.area());
        Some((q.area(), list.iter().position(|x| x.id == id)?, list.len()))
    }
    pub fn state(&self, id: &str) -> QState {
        match self.answers.get(id) {
            Some(a) if !a.text.trim().is_empty() => QState::Answered,
            Some(a) if a.skipped => QState::Skipped,
            _ => QState::Open,
        }
    }
    pub fn answer(&self, id: &str) -> &str {
        self.answers.get(id).map(|a| a.text.as_str()).unwrap_or("")
    }
    /// Your words; an empty answer takes it back.
    pub fn set_answer(&mut self, id: &str, text: &str) {
        if self.get(id).is_none() {
            return;
        }
        let t = text.trim();
        if t.is_empty() {
            self.answers.remove(id);
        } else {
            self.answers.insert(id.to_string(), Answer { text: t.to_string(), skipped: false });
        }
    }
    pub fn skip(&mut self, id: &str) {
        if self.get(id).is_some() && self.state(id) != QState::Answered {
            self.answers.insert(id.to_string(), Answer { text: String::new(), skipped: true });
        }
    }
    pub fn set_name(&mut self, name: &str) {
        self.name = name.trim().to_string();
    }

    /* ---------- your questions ---------- */

    /// A new question at the end of an area. Returns its id (None for empty text).
    pub fn add(&mut self, area: Area, id: &str, text: &str) -> Option<String> {
        let t = text.trim();
        if t.is_empty() || self.get(id).is_some() {
            return None;
        }
        let q = Q { id: id.to_string(), area: area.key().into(), text: t.to_string() };
        // After the area's last question, so areas stay together.
        let at = self.questions.iter().rposition(|x| x.area() == area).map(|i| i + 1).unwrap_or(self.questions.len());
        self.questions.insert(at, q);
        Some(id.to_string())
    }
    /// New words for a question (empty text changes nothing). Its answer stays.
    pub fn reword(&mut self, id: &str, text: &str) {
        let t = text.trim();
        if let Some(q) = self.questions.iter_mut().find(|q| q.id == id) {
            if !t.is_empty() {
                q.text = t.to_string();
            }
        }
    }
    /// Take a question away; its answer is kept (see `removed`).
    pub fn remove(&mut self, id: &str) {
        if let Some(i) = self.questions.iter().position(|q| q.id == id) {
            let q = self.questions.remove(i);
            self.removed.push(q);
        }
    }

    /* ---------- progress ---------- */

    pub fn answered(&self, area: Area) -> usize {
        self.in_area(area).iter().filter(|q| self.state(&q.id) == QState::Answered).count()
    }
    pub fn total(&self) -> usize {
        self.questions.len()
    }
    pub fn total_answered(&self) -> usize {
        self.questions.iter().filter(|q| self.state(&q.id) == QState::Answered).count()
    }
    /// The first question not answered or skipped yet (index into `questions`).
    pub fn first_open(&self) -> Option<usize> {
        self.questions.iter().position(|q| self.state(&q.id) == QState::Open)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_questions_per_area_answered_skipped_revisited() {
        let mut p = Profile::default();
        p.ensure_questions();
        assert_eq!(p.total(), 12);
        assert!(Area::ALL.iter().all(|a| p.in_area(*a).len() == 2));
        assert_eq!(p.first_open(), Some(0));
        p.set_answer("mind-a", "  The move ");
        p.skip("mind-b");
        assert_eq!(p.first_open(), Some(2));
        assert_eq!(p.state("mind-b"), QState::Skipped);
        p.set_answer("mind-b", "Walking");
        assert_eq!(p.answered(Area::Mind), 2);
        p.skip("mind-a"); // skipping an answered one keeps the answer
        assert_eq!(p.answer("mind-a"), "The move");
        p.set_answer("mind-a", "");
        assert_eq!(p.state("mind-a"), QState::Open);
        p.set_answer("nope", "x");
        assert_eq!(p.total_answered(), 1);
        p.set_name("  Ünïcødé ✨ a very long name indeed  ");
        assert_eq!(p.name, "Ünïcødé ✨ a very long name indeed");
        assert_eq!(p.place("people-b"), Some((Area::People, 1, 2)));
    }

    #[test]
    fn your_questions_reword_add_remove() {
        let mut p = Profile::default();
        p.ensure_questions();
        p.set_answer("people-a", "Mum");
        p.done = true;
        p.reword("people-a", "Who are your people?");
        assert_eq!(p.get("people-a").unwrap().text, "Who are your people?");
        assert_eq!(p.answer("people-a"), "Mum");
        assert_eq!(p.add(Area::People, "q1", "  Who do you miss? "), Some("q1".into()));
        assert!(p.done, "adding your own question keeps you in your profile");
        assert_eq!(p.place("q1"), Some((Area::People, 2, 3)));
        assert_eq!(p.questions.iter().position(|q| q.id == "q1"), Some(8), "stays with its area");
        assert_eq!(p.add(Area::People, "q2", "   "), None);
        p.remove("people-a");
        assert_eq!(p.in_area(Area::People).len(), 2);
        assert_eq!(p.answers.get("people-a").map(|a| a.text.as_str()), Some("Mum"), "but the answer is kept");
        for q in p.questions.clone() {
            p.remove(&q.id);
        }
        p.ensure_questions();
        assert_eq!(p.total(), 0, "removing them all doesn't bring the defaults back");
        assert_eq!(p.add(Area::Mood, "q3", "What made you laugh?"), Some("q3".into()));
        assert_eq!(p.questions.len(), 1);
    }
}
