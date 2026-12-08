//! The text AutoMod compares (specification §8.17 "Matching"): each character decomposed by
//! compatibility (NFKD, so `ｆｕｌｌ` and `𝐛𝐨𝐥𝐝` read as `full` and `bold`), its combining
//! marks dropped (`é` reads as `e`), lower-cased, and a short table of Cyrillic and Greek
//! letters that look like Latin ones folded onto them (`раураl` reads as `paypal`).
//! Invisible format characters (zero-width spaces and joiners, soft hyphens, bidi controls,
//! tags) are dropped.
//!
//! Each character is folded on its own, so every byte of the result points back to the
//! character it came from, and a match is reported as the original text.
//!
//! Limits: this is not Unicode's full confusable skeleton (UTS #39); letters spaced out
//! (`b a d`), leet speak (`b4d`) and look-alikes outside the table are not folded.

use unicode_normalization::char::{decompose_compatible, is_combining_mark};

/// Normalised text and, per character of it, where it came from.
#[derive(Debug, Clone, Default)]
pub(crate) struct Folded {
    /// The normalised text.
    pub text: String,
    /// `(start in text, start in the original, end in the original)`, by start in text.
    origin: Vec<(usize, usize, usize)>,
}

impl Folded {
    /// Folds `original`.
    pub fn of(original: &str) -> Self {
        let mut out = Self {
            text: String::with_capacity(original.len()),
            origin: Vec::with_capacity(original.len()),
        };
        for (at, c) in original.char_indices() {
            let end = at + c.len_utf8();
            let start = out.text.len();
            fold_char(c, &mut out.text);
            if out.text.len() > start {
                out.origin.push((start, at, end));
            }
        }
        out
    }

    /// The original bytes `range` of the folded text came from.
    pub fn original_range(&self, range: std::ops::Range<usize>) -> std::ops::Range<usize> {
        if self.origin.is_empty() || range.is_empty() {
            return 0..0;
        }
        let first = self.entry(range.start);
        let last = self.entry(range.end - 1);
        self.origin[first].1..self.origin[last].2
    }

    /// The entry holding byte `at` of the folded text.
    fn entry(&self, at: usize) -> usize {
        match self.origin.binary_search_by(|(s, _, _)| s.cmp(&at)) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        }
    }
}

/// Folds one character onto `out`.
fn fold_char(c: char, out: &mut String) {
    if invisible(c) {
        return;
    }
    decompose_compatible(c, |d| {
        for l in d.to_lowercase() {
            if !is_combining_mark(l) && !invisible(l) {
                out.push(confusable(l));
            }
        }
    });
}

/// Folds `text` without keeping where it came from (keywords and allow-list entries).
pub(crate) fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        fold_char(c, &mut out);
    }
    out
}

/// Format characters that show nothing and split words for a matcher.
const fn invisible(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'
            | '\u{1160}'
            | '\u{17B4}'
            | '\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{E0000}'..='\u{E007F}'
    )
}

/// Lower-case Cyrillic and Greek letters (and a few Latin variants) that look like a Latin
/// letter, as that letter.
const fn confusable(c: char) -> char {
    match c {
        // Cyrillic.
        'а' => 'a',
        'в' => 'b',
        'ԁ' => 'd',
        'е' => 'e',
        'һ' | 'н' => 'h',
        'і' => 'i',
        'ј' => 'j',
        'к' => 'k',
        'ӏ' => 'l',
        'м' => 'm',
        'о' => 'o',
        'р' => 'p',
        'ԛ' => 'q',
        'ѕ' => 's',
        'с' => 'c',
        'т' => 't',
        'у' | 'ү' => 'y',
        'ԝ' => 'w',
        'х' => 'x',
        // Greek.
        'α' => 'a',
        'β' => 'b',
        'ϲ' => 'c',
        'ε' => 'e',
        'η' => 'n',
        'ι' => 'i',
        'κ' => 'k',
        'ν' => 'v',
        'ο' => 'o',
        'ρ' => 'p',
        'τ' => 't',
        'υ' | 'μ' => 'u',
        'χ' => 'x',
        'ω' => 'w',
        'γ' => 'y',
        // Latin letters without a decomposition.
        'ı' => 'i',
        'ł' => 'l',
        'ø' => 'o',
        'đ' => 'd',
        'ħ' => 'h',
        'ɑ' => 'a',
        'ɡ' => 'g',
        other => other,
    }
}

/// A word character for wildcard boundaries: a letter, digit or `_`.
pub(crate) fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}
