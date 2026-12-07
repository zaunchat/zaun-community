//! `message.search` `content` (§8.5): words, `"phrases"` and `prefix*`, under the one word
//! rule the host's index and every client's highlighting share.
//!
//! A word is a maximal run of letters and digits; anything else separates words. Words
//! compare folded: lowercase, with the Latin-1 accents removed.

use crate::limits::{SEARCH_PREFIX_MIN, SEARCH_TERMS_MAX};

/// One term of a search: its words, adjacent and in order. A term of one word is a word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Term {
    /// The folded words; never empty.
    pub words: Vec<String>,
    /// The last word matches any word it begins.
    pub prefix: bool,
}

/// The words of `text`: `(start, end, folded)`, offsets in Unicode scalar values.
#[must_use]
pub fn words(text: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut current: Option<(usize, String)> = None;
    for (i, c) in text.chars().enumerate() {
        if c.is_alphanumeric() {
            current
                .get_or_insert_with(|| (i, String::new()))
                .1
                .extend(fold(c));
        } else if let Some((start, word)) = current.take() {
            out.push((start, i, word));
        }
    }
    if let Some((start, word)) = current {
        out.push((start, text.chars().count(), word));
    }
    out
}

/// `c` lowercased, a Latin-1 letter without its accent.
fn fold(c: char) -> impl Iterator<Item = char> {
    let base = match c {
        'À'..='Å' | 'à'..='å' => 'a',
        'Ç' | 'ç' => 'c',
        'È'..='Ë' | 'è'..='ë' => 'e',
        'Ì'..='Ï' | 'ì'..='ï' => 'i',
        'Ñ' | 'ñ' => 'n',
        'Ò'..='Ö' | 'Ø' | 'ò'..='ö' | 'ø' => 'o',
        'Ù'..='Ü' | 'ù'..='ü' => 'u',
        'Ý' | 'ý' | 'ÿ' => 'y',
        other => other,
    };
    base.to_lowercase()
}

/// The terms of `content`, in order: a `"…"` run is a phrase (a missing closing quote ends
/// it at the end); any other whitespace-separated chunk is a word, or a phrase when
/// punctuation splits it (`don't`). A chunk ending in `*` is a prefix when its last word has
/// at least [`SEARCH_PREFIX_MIN`] scalars (a shorter one, which [`short_prefix`] finds and
/// `message.search` refuses, reads as a whole word). Chunks without a letter or digit are
/// dropped.
#[must_use]
pub fn terms(content: &str) -> Vec<Term> {
    let mut out = Vec::new();
    for (chunk, quoted) in chunks(content) {
        let words: Vec<String> = words(chunk).into_iter().map(|(_, _, w)| w).collect();
        let Some(last) = words.last() else { continue };
        let prefix = starred(chunk, quoted) && last.chars().count() >= SEARCH_PREFIX_MIN;
        out.push(Term { words, prefix });
    }
    out
}

/// The first chunk of `content` written as a prefix (`ab*`) whose last word has fewer than
/// [`SEARCH_PREFIX_MIN`] scalars before the `*`: such a prefix would expand to most of the
/// index, so `message.search` refuses it (`BAD_REQUEST{field: "content"}`) and a client marks
/// it before sending.
#[must_use]
pub fn short_prefix(content: &str) -> Option<&str> {
    chunks(content).into_iter().find_map(|(chunk, quoted)| {
        let last = words(chunk).pop()?;
        (starred(chunk, quoted) && last.2.chars().count() < SEARCH_PREFIX_MIN).then_some(chunk)
    })
}

/// Whether an unquoted `chunk` asks for a prefix: a `*` right after a letter or digit.
fn starred(chunk: &str, quoted: bool) -> bool {
    !quoted && chunk.ends_with('*') && chunk.trim_end_matches('*').ends_with(char::is_alphanumeric)
}

/// The raw chunks of `content` and whether each was quoted.
fn chunks(content: &str) -> Vec<(&str, bool)> {
    let mut out = Vec::new();
    let mut rest = content;
    while let Some(start) = rest.find(|c: char| !c.is_whitespace()) {
        rest = &rest[start..];
        if let Some(inner) = rest.strip_prefix('"') {
            let end = inner.find('"').unwrap_or(inner.len());
            out.push((&inner[..end], true));
            rest = inner.get(end + 1..).unwrap_or("");
        } else {
            let end = rest
                .find(|c: char| c.is_whitespace() || c == '"')
                .unwrap_or(rest.len());
            out.push((&rest[..end], false));
            rest = &rest[end..];
        }
    }
    out
}

/// Whether `terms` fit [`SEARCH_TERMS_MAX`].
#[must_use]
pub const fn within_limit(terms: &[Term]) -> bool {
    terms.len() <= SEARCH_TERMS_MAX
}

/// Where `terms` occur in `content`: sorted, merged `[start, end)` ranges in Unicode scalar
/// values, at most `max`.
#[must_use]
pub fn highlights(content: &str, terms: &[Term], max: usize) -> Vec<[u32; 2]> {
    let found = words(content);
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for term in terms {
        let n = term.words.len();
        for i in 0..found.len().saturating_sub(n - 1) {
            let window = &found[i..i + n];
            let hit = window
                .iter()
                .zip(&term.words)
                .enumerate()
                .all(|(k, (w, t))| {
                    if term.prefix && k + 1 == n {
                        w.2.starts_with(t.as_str())
                    } else {
                        w.2 == *t
                    }
                });
            if hit {
                ranges.push((window[0].0, window[n - 1].1));
            }
        }
    }
    ranges.sort_unstable();
    let mut merged: Vec<[u32; 2]> = Vec::new();
    for (s, e) in ranges {
        let (s, e) = (to_u32(s), to_u32(e));
        match merged.last_mut() {
            Some(last) if s <= last[1] => last[1] = last[1].max(e),
            _ => merged.push([s, e]),
        }
    }
    merged.truncate(max);
    merged
}

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
#[path = "search_terms_tests.rs"]
mod tests;
