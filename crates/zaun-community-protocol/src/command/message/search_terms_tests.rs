#![allow(clippy::unwrap_used)]

use super::*;

fn term(words: &[&str], prefix: bool) -> Term {
    Term {
        words: words.iter().map(|w| (*w).to_owned()).collect(),
        prefix,
    }
}

#[test]
fn words_phrases_and_prefixes_are_told_apart() {
    let t = terms(r#"Hello "big  World" hel* a* don't !!! "open"#);
    assert_eq!(
        t,
        [
            term(&["hello"], false),
            term(&["big", "world"], false),
            term(&["hel"], true),
            // A short prefix reads as a whole word (`message.search` refuses it).
            term(&["a"], false),
            term(&["don", "t"], false),
            // An unterminated quote runs to the end.
            term(&["open"], false),
        ]
    );
}

#[test]
fn a_quoted_star_is_not_a_prefix() {
    assert_eq!(terms(r#""hel*""#), [term(&["hel"], false)]);
}

#[test]
fn folding_ignores_case_and_latin_accents() {
    let w: Vec<String> = words("Café ÉTÉ naïve").into_iter().map(|w| w.2).collect();
    assert_eq!(w, ["cafe", "ete", "naive"]);
}

#[test]
fn highlights_count_scalars_not_bytes() {
    // "🎉" is one scalar (four UTF-8 bytes, two UTF-16 units).
    let content = "🎉 party at the Party-House 🎉 partying";
    let h = highlights(content, &terms("party"), 32);
    assert_eq!(h, [[2, 7], [15, 20]]);
    let h = highlights(content, &terms("part*"), 32);
    assert_eq!(h, [[2, 7], [15, 20], [29, 37]]);
}

#[test]
fn a_phrase_highlights_its_whole_run() {
    let h = highlights("we met at the big world fair", &terms(r#""big world""#), 32);
    assert_eq!(h, [[14, 23]]);
    assert!(highlights("world big", &terms(r#""big world""#), 32).is_empty());
}

#[test]
fn highlights_merge_and_stop_at_the_cap() {
    let h = highlights("aaa aaa aaa aaa", &terms("aaa aaa*"), 2);
    assert_eq!(h, [[0, 3], [4, 7]]);
}

#[test]
fn a_prefix_needs_three_scalars_before_its_star() {
    assert_eq!(short_prefix("a*"), Some("a*"));
    assert_eq!(short_prefix("hello ab*"), Some("ab*"));
    // The last word counts: `don't*` is `don` followed by the prefix `t`.
    assert_eq!(short_prefix("don't*"), Some("don't*"));
    assert_eq!(short_prefix("abc*"), None);
    assert_eq!(short_prefix("été*"), None, "scalars, not bytes");
    // Not a prefix at all: quoted, a bare star, a star after punctuation.
    assert_eq!(short_prefix(r#""ab*""#), None);
    assert_eq!(short_prefix("* ab!*"), None);
    assert_eq!(short_prefix("ab"), None);
}
