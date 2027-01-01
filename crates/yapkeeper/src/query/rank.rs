//! How well a session matches a query's words, which orders the results.
//! Ranking never changes which sessions match, and always ignores case.

use std::cmp::Reverse;

use super::{Word, fold};

/// Words found in nearly any conversation, which say nothing about which
/// one the person means.
const COMMON: [&str; 24] = [
    "a", "an", "and", "are", "as", "at", "be", "but", "by", "for", "from", "i", "in", "is", "it",
    "of", "on", "or", "that", "the", "this", "to", "was", "with",
];

/// Where a session stands among a query's results; lower comes first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Rank {
    /// The title or recap holds the words together, as typed.
    Named,
    /// The title and recap hold most of the words that aren't common, more
    /// of them first.
    Described(Reverse<usize>),
    /// The conversation holds the words together, as typed.
    Quoted,
    /// The words are only found apart.
    Scattered,
}

/// `words` together as typed, case ignored.
pub(super) fn sentence(words: &[Word]) -> String {
    let words: Vec<&str> = words.iter().map(Word::key).collect();
    words.join(" ")
}

/// The rank of a session with this `title` and `recap` for `words`, which
/// are not empty. `quoted` says whether its conversation holds their
/// `sentence`.
pub(super) fn rank(words: &[Word], title: &str, recap: Option<&str>, quoted: bool) -> Rank {
    let sentence = sentence(words);
    let heading = [fold(title), recap.map(fold).unwrap_or_default()];
    let holds = |text: &str| heading.iter().any(|part| part.contains(text));
    if holds(&sentence) {
        return Rank::Named;
    }
    let mut telling: Vec<&str> = words
        .iter()
        .map(Word::key)
        .filter(|word| !COMMON.contains(word))
        .collect();
    // A query of common words alone has nothing else to tell sessions by.
    if telling.is_empty() {
        telling = words.iter().map(Word::key).collect();
    }
    let held = telling.iter().filter(|word| holds(word)).count();
    match held * 2 > telling.len() {
        true => Rank::Described(Reverse(held)),
        false if quoted => Rank::Quoted,
        false => Rank::Scattered,
    }
}
