//! Copy parts of a node from its wheel (Markus, Dec 15): slot 2 of a node's wheel opens Copy,
//! a wheel of five parts. A flick copies that part and closes the wheel. A part with nothing in it
//! stays locked (an empty slot).

use crate::notes::Note;
use crate::slots::{Action, Feature, Slots};
use crate::sort::Kind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The node exactly as written.
    Everything,
    /// Observer's tidy version: its items under their headings.
    Summary,
    Todos,
    /// Thinking and Feeling items.
    Thoughts,
    /// The aspects in the node (people, places, things...).
    Aspects,
}

/// The Copy wheel's slots, entered from slot 2, so slot 5 faces back. (slot index, part, name, icon)
pub const LAYOUT: [(usize, Part, &str, &str); 5] = [
    (0, Part::Everything, "Everything", "file-text"),
    (1, Part::Summary, "Observer summary", "sparkles"),
    (2, Part::Todos, "To-dos", "list-todo"),
    (3, Part::Thoughts, "Thoughts and feelings", "brain"),
    (5, Part::Aspects, "Aspects", "tags"),
];

/// The text a part copies, or None when it has nothing (its slot stays locked).
/// `aspects` are the node's aspect names as shown (renamed, merged, removed ones gone).
pub fn text(note: &Note, part: Part, aspects: &[String]) -> Option<String> {
    let lines = |kinds: &[Kind]| -> Vec<String> { note.items.iter().filter(|i| kinds.contains(&i.kind)).map(|i| i.text.trim().to_string()).filter(|t| !t.is_empty()).collect() };
    let out = match part {
        Part::Everything => note.text.trim().to_string(),
        Part::Summary => Kind::ORDER
            .iter()
            .filter_map(|k| {
                let l = lines(&[*k]);
                (!l.is_empty()).then(|| format!("{}\n{}", k.heading(), l.iter().map(|t| format!("- {t}")).collect::<Vec<_>>().join("\n")))
            })
            .collect::<Vec<_>>()
            .join("\n\n"),
        Part::Todos => lines(&[Kind::Todo]).iter().map(|t| format!("- {t}")).collect::<Vec<_>>().join("\n"),
        Part::Thoughts => lines(&[Kind::Thinking, Kind::Feeling]).join("\n"),
        Part::Aspects => aspects.join(", "),
    };
    (!out.is_empty()).then_some(out)
}

/// The Copy group for a node: only the parts that have something are filled in.
pub fn group(has: impl Fn(Part) -> bool) -> Feature {
    let mut s = Slots::default();
    for (i, part, name, icon) in LAYOUT {
        if has(part) {
            s.0[i] = Some(Feature::Action { name: name.into(), icon: icon.into(), action: Action::Copy(part), now: false });
        }
    }
    Feature::Group { name: "Copy".into(), icon: "copy".into(), slots: Box::new(s) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slots::{build_wheel, note_slots_with, Cell};
    use crate::sort::Item;

    fn note(text: &str, items: &[(Kind, &str)]) -> Note {
        let mut n: Note = serde_json::from_str(&format!(r#"{{"id":"a","x":0,"y":0,"created":0,"updated":0,"text":{}}}"#, serde_json::to_string(text).unwrap())).unwrap();
        n.items = items.iter().map(|(k, t)| Item { kind: *k, text: t.to_string(), yours: false }).collect();
        n
    }

    #[test]
    fn parts_copy_only_their_items() {
        let n = note("Gym with Anna. Felt great. Buy milk", &[(Kind::Doing, "Gym with Anna"), (Kind::Feeling, "Felt great"), (Kind::Todo, "Buy milk")]);
        assert_eq!(text(&n, Part::Everything, &[]).unwrap(), "Gym with Anna. Felt great. Buy milk");
        assert_eq!(text(&n, Part::Todos, &[]).unwrap(), "- Buy milk");
        assert_eq!(text(&n, Part::Thoughts, &[]).unwrap(), "Felt great");
        assert_eq!(text(&n, Part::Summary, &[]).unwrap(), "Doing\n- Gym with Anna\n\nFeeling\n- Felt great\n\nTo-dos\n- Buy milk");
        assert_eq!(text(&n, Part::Aspects, &["Anna".into(), "the gym".into()]).unwrap(), "Anna, the gym");
        assert_eq!(text(&n, Part::Aspects, &[]), None);
    }

    #[test]
    fn empty_parts_stay_locked_and_back_faces_slot_2() {
        let n = note("Just a line", &[]);
        let slots = note_slots_with(|p| text(&n, p, &[]).is_some());
        let Some(Feature::Group { slots: inner, .. }) = &slots.0[1] else { panic!("Copy is slot 2") };
        let (w, warn) = build_wheel(inner, "Copy", Some(1));
        assert!(warn.is_empty());
        assert_eq!(w.cells[0].label(), "Everything");
        assert!(w.cells[1].is_empty() && w.cells[2].is_empty() && w.cells[3].is_empty() && w.cells[5].is_empty());
        assert!(matches!(w.cells[4], Cell::Back));
    }
}
