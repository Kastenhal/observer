//! The basic icons a note can have (Lucide line icons, ISC license), in five groups of five.
//!
//! The icon picker is slot 1 of a note's wheel. It opens from slot 1, so its slot 4 is Back; the
//! five groups sit in slots 1, 2, 3, 5 and 6. Each group's wheel has its own Back (facing the way
//! you came) and its five icons fill the other slots in clock order.

use crate::geom::opposite;
use crate::slots::{Action, Feature, Slots};

/// (group name, [(Lucide name, spoken name); 5])
pub const GROUPS: [(&str, [(&str, &str); 5]); 5] = [
    ("People", [("user", "Person"), ("users", "People"), ("baby", "Child"), ("heart", "Love"), ("smile", "Mood")]),
    ("Places", [("house", "Home"), ("map-pin", "Place"), ("briefcase", "Work"), ("plane", "Travel"), ("utensils", "Food")]),
    ("To do", [("list-todo", "Task"), ("calendar", "Date"), ("clock", "Time"), ("bell", "Reminder"), ("flag", "Important")]),
    ("Ideas", [("lightbulb", "Idea"), ("book-open", "Reading"), ("graduation-cap", "Learning"), ("pen-line", "Writing"), ("sparkles", "Inspiration")]),
    ("Life", [("dumbbell", "Fitness"), ("music", "Music"), ("shopping-cart", "Shopping"), ("wallet", "Money"), ("leaf", "Nature")]),
];

/// Every icon name, for checking saved notes and drawing.
pub fn all() -> impl Iterator<Item = (&'static str, &'static str)> {
    GROUPS.iter().flat_map(|(_, icons)| icons.iter().copied())
}

/// The slots free on a wheel opened from slot index `from`, in clock order.
fn free(from: usize) -> impl Iterator<Item = usize> {
    (0..6).filter(move |i| *i != opposite(from))
}

/// The Icon feature for slot 1 of a note's wheel.
pub fn picker() -> Feature {
    let mut top = Slots::default();
    for ((name, icons), g) in GROUPS.iter().zip(free(0)) {
        let mut inner = Slots::default();
        for ((icon, label), i) in icons.iter().zip(free(g)) {
            inner.0[i] = Some(Feature::Action { name: label.to_string(), icon: icon.to_string(), action: Action::SetIcon(icon), now: false });
        }
        top.0[g] = Some(Feature::Group { name: name.to_string(), icon: icons[0].0.to_string(), slots: Box::new(inner) });
    }
    Feature::Group { name: "Icon".into(), icon: "tag".into(), slots: Box::new(top) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slots::{build_wheel, note_slots, Cell};

    #[test]
    fn twenty_five_icons_none_on_a_back_slot() {
        assert_eq!(all().count(), 25);
        let Some(Feature::Group { slots, .. }) = &note_slots().0[0] else { panic!() };
        let (w, warn) = build_wheel(slots, "Icon", Some(0));
        assert!(warn.is_empty());
        assert_eq!(w.cells[3], Cell::Back);
        for (i, c) in w.cells.iter().enumerate() {
            if let Cell::Group { slots, .. } = c {
                let (inner, warn) = build_wheel(slots, "", Some(i));
                assert!(warn.is_empty());
                assert_eq!(inner.cells.iter().filter(|c| matches!(c, Cell::Action { .. })).count(), 5);
            }
        }
    }
}

/// Words that suggest each icon. Matched on whole words in the note's text, on the device:
/// nothing is sent anywhere (privacy).
const WORDS: [(&str, &[&str]); 25] = [
    ("user", &["mom", "mum", "dad", "mother", "father", "brother", "sister", "friend", "wife", "husband", "boyfriend", "girlfriend", "grandma", "grandpa", "aunt", "uncle", "cousin", "call", "text him", "text her"]),
    ("users", &["meeting", "team", "family", "party", "friends", "group", "everyone", "people", "guests", "together"]),
    ("baby", &["baby", "kid", "kids", "son", "daughter", "child", "children", "daycare", "toddler", "pickup"]),
    ("heart", &["love", "date night", "anniversary", "valentine", "crush", "relationship", "wedding", "miss you"]),
    ("smile", &["happy", "feel", "feeling", "felt", "mood", "grateful", "sad", "tired", "stressed", "anxious", "excited", "today was", "proud"]),
    ("house", &["home", "house", "apartment", "rent", "clean", "cleaning", "laundry", "dishes", "chores", "furniture", "repair"]),
    ("map-pin", &["address", "place", "visit", "location", "downtown", "street", "directions", "meet at"]),
    ("briefcase", &["work", "job", "office", "client", "project", "deadline", "boss", "colleague", "coworker", "interview", "presentation"]),
    ("plane", &["trip", "travel", "flight", "vacation", "holiday", "airport", "hotel", "pack", "passport", "abroad"]),
    ("utensils", &["dinner", "lunch", "breakfast", "eat", "restaurant", "recipe", "cook", "cooking", "food", "coffee", "brunch"]),
    ("list-todo", &["todo", "to do", "task", "tasks", "need to", "have to", "must", "remember to", "checklist"]),
    ("calendar", &["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "tomorrow", "weekend", "appointment", "schedule", "next week", "birthday"]),
    ("clock", &["tonight", "morning", "evening", "afternoon", "minutes", "hour", "hours", "o'clock", "noon", "midnight"]),
    ("bell", &["remind", "reminder", "alarm", "don't forget", "dont forget"]),
    ("flag", &["important", "urgent", "asap", "priority", "critical"]),
    ("lightbulb", &["idea", "ideas", "what if", "concept", "brainstorm", "invent", "maybe we could"]),
    ("book-open", &["read", "reading", "book", "books", "novel", "article", "chapter"]),
    ("graduation-cap", &["learn", "learning", "study", "class", "course", "exam", "homework", "lecture", "school", "university", "college"]),
    ("pen-line", &["write", "writing", "draft", "journal", "essay", "poem", "blog", "letter"]),
    ("sparkles", &["inspiration", "inspired", "dream", "goal", "goals", "wish", "vision", "creative"]),
    ("dumbbell", &["gym", "workout", "run", "running", "exercise", "training", "yoga", "lift", "fitness", "swim", "swimming"]),
    ("music", &["song", "songs", "music", "playlist", "band", "concert", "guitar", "piano", "album", "sing"]),
    ("shopping-cart", &["buy", "shopping", "groceries", "store", "shop", "order", "purchase", "milk", "eggs", "bread"]),
    ("wallet", &["money", "pay", "bill", "bills", "budget", "bank", "savings", "salary", "invoice", "cost", "price", "taxes"]),
    ("leaf", &["nature", "walk", "hike", "garden", "plants", "tree", "trees", "outside", "weather", "flowers", "park"]),
];

/// A clock time like "6pm", "10am" or "18:30".
fn is_time(word: &str) -> bool {
    let w = word.trim_end_matches("am").trim_end_matches("pm");
    let digits = w.chars().filter(char::is_ascii_digit).count();
    digits > 0
        && ((w.len() < word.len() && w.chars().all(|c| c.is_ascii_digit() || c == ':'))
            || (w.contains(':') && w.chars().all(|c| c.is_ascii_digit() || c == ':')))
}

/// Observer's guess at an icon for a note, from its words. The icon with the most matching words
/// wins; a tie goes to the one whose word comes first. None when nothing matches.
pub fn guess(text: &str) -> Option<&'static str> {
    let lower = text.to_lowercase();
    let clean: String = lower.chars().map(|c| if c.is_alphanumeric() || c == '\'' || c == ':' { c } else { ' ' }).collect();
    // ':' only counts inside a time like 18:30; "idea:" is the word "idea"
    let words: Vec<&str> = clean.split_whitespace().map(|w| w.trim_matches(':')).filter(|w| !w.is_empty()).collect();
    let padded = format!(" {} ", words.join(" "));
    let mut best: Option<(usize, usize, &'static str)> = None; // (hits, first position, icon)
    for (icon, list) in WORDS {
        let mut hits = 0;
        let mut first = usize::MAX;
        for w in list.iter() {
            if let Some(at) = padded.find(&format!(" {w} ")) {
                hits += 1;
                first = first.min(at);
            }
        }
        if icon == "clock" {
            let mut at = 1;
            for w in &words {
                if is_time(w) {
                    hits += 1;
                    first = first.min(at);
                }
                at += w.len() + 1;
            }
        }
        if hits > 0 && best.is_none_or(|(h, f, _)| hits > h || (hits == h && first < f)) {
            best = Some((hits, first, icon));
        }
    }
    best.map(|(_, _, icon)| icon)
}

#[cfg(test)]
mod guess_tests {
    use super::*;

    #[test]
    fn guesses_from_the_words() {
        assert_eq!(guess("Call mom about Sunday"), Some("user"));
        assert_eq!(guess("Gym 6pm"), Some("dumbbell"));
        assert_eq!(guess("App idea: voice notes that file themselves"), Some("lightbulb"));
        assert_eq!(guess("Buy milk and eggs"), Some("shopping-cart"));
        assert_eq!(guess("Flight to Lisbon, book the hotel"), Some("plane"));
        assert_eq!(guess("Meet at 18:30"), Some("map-pin")); // tie with the time: "meet at" comes first
        assert_eq!(guess("asdf qwer"), None);
        assert_eq!(guess(""), None);
    }

    #[test]
    fn every_icon_with_words_exists() {
        let names: Vec<&str> = all().map(|(n, _)| n).collect();
        for (icon, _) in WORDS {
            assert!(names.contains(&icon), "{icon}");
        }
    }
}
