//! Expression names (specification §8.16): a custom emoji's is what `:name:` and
//! `<:name:id>` show, so it is short lowercase ASCII.

use super::limits::{EMOJI_NAME, STICKER_NAME};

/// Whether `name` is a valid custom emoji name: 2–32 of `a`–`z`, `0`–`9` and `_`.
#[must_use]
pub fn emoji_name_ok(name: &str) -> bool {
    (EMOJI_NAME.0..=EMOJI_NAME.1).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Whether `name` is a valid sticker name: 2–32 scalars, no control character, not blank
/// at either end.
#[must_use]
pub fn sticker_name_ok(name: &str) -> bool {
    let n = name.chars().count();
    (STICKER_NAME.0..=STICKER_NAME.1).contains(&n)
        && !name.chars().any(char::is_control)
        && name.trim() == name
}

/// A name for an emoji uploaded as `file_name`: lowercased, other characters made `_`,
/// cut to 32 and padded to 2; what an app proposes before the manager edits it.
#[must_use]
pub fn emoji_name_from(file_name: &str) -> String {
    let stem = file_name.rsplit_once('.').map_or(file_name, |(s, _)| s);
    let mut name: String = stem
        .chars()
        .map(|c| c.to_ascii_lowercase())
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .take(EMOJI_NAME.1)
        .collect();
    while name.len() < EMOJI_NAME.0 {
        name.push('_');
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_names_are_short_lowercase_ascii() {
        for ok in ["ok", "party_parrot", "a1", &"x".repeat(32)] {
            assert!(emoji_name_ok(ok), "{ok}");
        }
        for bad in [
            "a",
            "Upper",
            "with space",
            "dash-ed",
            "émoji",
            &"x".repeat(33),
            "",
        ] {
            assert!(!emoji_name_ok(bad), "{bad}");
        }
    }

    #[test]
    fn sticker_names_are_short_plain_text() {
        assert!(sticker_name_ok("Happy cat"));
        assert!(!sticker_name_ok("x"));
        assert!(!sticker_name_ok(" padded"));
        assert!(!sticker_name_ok("line\nbreak"));
    }

    #[test]
    fn a_file_name_becomes_a_valid_emoji_name() {
        assert_eq!(emoji_name_from("Party Parrot.gif"), "party_parrot");
        assert_eq!(emoji_name_from("x.png"), "x_");
        assert!(emoji_name_ok(&emoji_name_from(&"Q".repeat(80))));
    }
}
