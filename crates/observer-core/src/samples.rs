//! Sample nodes (Markus, Dec 15): about 30 realistic nodes about a few people and places, so
//! gravity can be tried with one flick. They're ordinary nodes; one Undo takes them all away.
//! Sentences start in lower case so the device's own aspect rules (aspects::extract) find only
//! the people and places, the same way a quick note would read.

use crate::Pt;

pub const TEXTS: [&str; 30] = [
    "coffee with Anna at the cafe, she's thinking about moving to Lisbon",
    "long run at the park this morning, legs felt heavy but my head cleared",
    "Jonas called about the band rehearsal on friday",
    "mum sent photos from the garden, the roses are back",
    "at the office all day, too many meetings, felt drained",
    "Anna lent me her book about slow living",
    "at the gym: legs and back, new best on squats",
    "rehearsal with Jonas, the new song finally clicked",
    "walked through the park after work, quiet and cold",
    "mum's birthday is coming up, need a gift idea",
    "lunch with Anna, we talked about her new job",
    "at the office: presentation went better than expected",
    "Jonas and Lena came over for dinner, cooked pasta",
    "Lena wants to start climbing, maybe at the gym",
    "felt anxious this morning, a short walk in the park helped",
    "called mum, she's feeling better after the flu",
    "at the cafe, packed, wrote for an hour anyway",
    "Anna and I planned a weekend trip",
    "went to the gym, it was empty, good focused hour",
    "Jonas sent the recording from rehearsal, sounds rough but fun",
    "deadline at the office moved again",
    "Lena's art show opens next week, promised to go",
    "sat at the cafe and sketched people walking by",
    "mum asked if I'm sleeping enough, honestly not really",
    "ran into Anna at the park, walked together for a while",
    "rehearsal cancelled, Jonas is sick",
    "back from the gym I felt calm for the first time this week",
    "Lena and Anna met for the first time, they got along",
    "quiet evening, guitar and tea, no screens",
    "the office party was more fun than I thought",
];

/// Where they land: spread over a wide area around `centre` (a sunflower spiral with a little
/// deterministic wobble), so gravity has something to gather.
pub fn scatter(n: usize, centre: Pt) -> Vec<Pt> {
    let golden = std::f64::consts::PI * (3.0 - 5f64.sqrt());
    (0..n)
        .map(|i| {
            let r = 70.0 * ((i as f64) + 0.5).sqrt() + ((i * 37) % 23) as f64;
            let a = i as f64 * golden;
            Pt::new((centre.x + r * a.cos()).round(), (centre.y + r * a.sin()).round())
        })
        .collect()
}

/// Stress test (Markus, Dec 15): `n` varied one-line jots, the way ideas get dumped through a
/// busy week. About a third mention nobody and nowhere (no aspect at all); the rest mix a pool of
/// 24 people and 16 places, some much more common than others. Deterministic, so runs compare.
pub fn jots(n: usize) -> Vec<String> {
    const PEOPLE: [&str; 24] = ["Anna", "Jonas", "Lena", "mum", "dad", "Sam", "Priya", "Tom", "Mia", "Leo", "Nora", "Omar",
        "Ella", "Finn", "Kai", "Ruth", "Ben", "Ivy", "Max", "Zoe", "Hugo", "Lina", "Theo", "Ada"];
    const PLACES: [&str; 16] = ["the park", "the gym", "the office", "the cafe", "the library", "the market", "the beach",
        "the studio", "the station", "the lake", "the bakery", "the garden", "the river", "the bookshop", "the hills", "the pool"];
    const WITH: [&str; 12] = ["coffee with {p}", "call {p} back", "{p} had a good idea for the weekend", "ask {p} about the trip",
        "{p} recommended a podcast", "lunch with {p}, talked for hours", "{p} seems stressed lately", "send {p} the photos",
        "{p} wants to start running", "birthday gift for {p}", "{p} laughed at my terrible joke", "help {p} move on saturday"];
    const AT: [&str; 10] = ["idea while walking to {q}", "too crowded at {q} today", "read for an hour at {q}", "met someone nice at {q}",
        "rain at {q}, still went", "sketch the view from {q}", "lost my keys at {q}", "quiet morning at {q}",
        "good light near {q} around six", "felt calm at {q}"];
    const BOTH: [&str; 6] = ["{p} and I went to {q}", "ran into {p} at {q}", "{p} is always late to {q}", "met {p} at {q} after work",
        "{p} showed me a new spot near {q}", "walked with {p} through {q}"];
    const BARE: [&str; 40] = ["app idea: a lamp that dims with the sunset", "buy more coffee filters", "learn to fold paper cranes",
        "why do I always feel tired on wednesdays", "try cooking without a recipe", "write a short story about a lighthouse",
        "fix the squeaky door", "maybe start a journal again", "song idea in d minor, slow", "water the plants",
        "drink more water", "look into night classes", "a board game about tides", "clean the desk before monday",
        "felt proud of myself today", "need new running shoes", "what would a quiet phone look like", "read more poetry",
        "budget for the month", "make bread this weekend", "sleep before midnight", "a chair that remembers how you sit",
        "felt a bit lonely tonight", "draw every day for a week", "cancel the unused subscription", "idea: notes that fade if ignored",
        "remember to stretch", "try a cold shower", "honestly happy right now", "a map of every song I love",
        "too much screen time", "plan a small trip", "call the dentist", "practise guitar scales", "pick up the parcel",
        "the moon looked huge", "write down three good things", "sort the photo folder", "tidy the inbox", "learn one new word a day"];
    let mut seed: u64 = 0x5eed_0b5e;
    let mut next = |m: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((seed >> 33) as usize) % m
    };
    // Skewed pick: low indexes come up far more often, like a few close people and many acquaintances.
    let mut out: Vec<String> = Vec::with_capacity(n);
    for i in 0..n {
        let kind = next(100);
        let p = { let a = next(PEOPLE.len()); let b = next(PEOPLE.len()); PEOPLE[a.min(b)] };
        let q = { let a = next(PLACES.len()); let b = next(PLACES.len()); PLACES[a.min(b)] };
        let t = if kind < 33 {
            BARE[next(BARE.len())].to_string()
        } else if kind < 63 {
            WITH[next(WITH.len())].replace("{p}", p)
        } else if kind < 88 {
            AT[next(AT.len())].replace("{q}", q)
        } else {
            BOTH[next(BOTH.len())].replace("{p}", p).replace("{q}", q)
        };
        // A few repeat word for word, the way the same thought comes back.
        out.push(if i > 50 && next(20) == 0 { out[next(i)].clone() } else { t });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jots_are_varied_and_a_third_have_no_aspect() {
        let j = jots(1000);
        assert_eq!(j.len(), 1000);
        let bare = j.iter().filter(|t| crate::aspects::extract(t).is_empty()).count();
        assert!((250..450).contains(&bare), "bare {bare}");
        let distinct: std::collections::HashSet<_> = j.iter().collect();
        assert!(distinct.len() > 300, "distinct {}", distinct.len());
    }

    #[test]
    fn samples_mention_people_and_places_that_come_back() {
        use std::collections::HashMap;
        let mut count: HashMap<String, usize> = HashMap::new();
        for t in TEXTS {
            for a in crate::aspects::extract(t) {
                *count.entry(a.key).or_default() += 1;
            }
        }
        for k in ["anna", "jonas", "lena", "mum", "the park", "the gym", "the office", "the cafe"] {
            let key = crate::aspects::key_of(k);
            assert!(count.get(&key).copied().unwrap_or(0) >= 3, "{k} comes back: {count:?}");
        }
        assert_eq!(scatter(30, Pt::new(0.0, 0.0)).len(), 30);
    }
}
