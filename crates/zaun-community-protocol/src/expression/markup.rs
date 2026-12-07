//! Custom emoji in text (specification §8.16): `<:name:id>`, or `<a:name:id>` for an
//! animated one, as Discord writes them. The host never reads them from message content;
//! clients show the community's emoji there and `:name:` for an id they do not know.

use std::ops::Range;

use super::name::emoji_name_ok;
use crate::ids::ExpressionId;

/// A custom emoji written in text or a reaction.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EmojiRef {
    /// `<a:…>`: written as animated.
    pub animated: bool,
    /// The name it was written with (`[a-z0-9_]`, 2–32).
    pub name: String,
    /// The emoji.
    pub id: ExpressionId,
}

impl EmojiRef {
    /// Reads `text` that is exactly one reference.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let inner = text.strip_prefix('<')?.strip_suffix('>')?;
        let (animated, rest) = match inner.strip_prefix("a:") {
            Some(rest) => (true, rest),
            None => (false, inner.strip_prefix(':')?),
        };
        let (name, id) = rest.split_once(':')?;
        if !emoji_name_ok(name) {
            return None;
        }
        Some(Self {
            animated,
            name: name.to_owned(),
            id: ExpressionId::from_b64(id).ok()?,
        })
    }

    /// `<:name:id>` or `<a:name:id>`.
    #[must_use]
    pub fn markup(&self) -> String {
        let a = if self.animated { "a" } else { "" };
        format!("<{a}:{}:{}>", self.name, self.id.to_b64())
    }

    /// What a client shows for an emoji it does not have: `:name:`.
    #[must_use]
    pub fn fallback(&self) -> String {
        format!(":{}:", self.name)
    }
}

/// A piece of message text: plain text, or a custom emoji.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment<'a> {
    /// Text as written.
    Text(&'a str),
    /// A reference, at this byte range of the text.
    Emoji(EmojiRef, Range<usize>),
}

/// Every custom emoji reference in `text`, in order, with its byte range.
#[must_use]
pub fn find(text: &str) -> Vec<(Range<usize>, EmojiRef)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(open) = text[from..].find('<').map(|i| from + i) {
        // The longest reference, `<a:` + 32 + `:` + 22 + `>`, is 59 bytes.
        let close = text[open..]
            .char_indices()
            .take(64)
            .find(|(_, c)| *c == '>')
            .map(|(i, _)| open + i);
        match close.and_then(|end| Some((end, EmojiRef::parse(&text[open..=end])?))) {
            Some((end, r)) => {
                out.push((open..end + 1, r));
                from = end + 1;
            }
            None => from = open + 1,
        }
    }
    out
}

/// `text` cut into plain text and custom emoji, in order; joining the pieces back gives
/// `text`.
#[must_use]
pub fn segments(text: &str) -> Vec<Segment<'_>> {
    let mut out = Vec::new();
    let mut at = 0;
    for (range, r) in find(text) {
        if range.start > at {
            out.push(Segment::Text(&text[at..range.start]));
        }
        at = range.end;
        out.push(Segment::Emoji(r, range));
    }
    if at < text.len() {
        out.push(Segment::Text(&text[at..]));
    }
    out
}

/// `text` with every reference `known` does not accept replaced by its `:name:`.
#[must_use]
pub fn with_fallbacks(text: &str, known: impl Fn(&EmojiRef) -> bool) -> String {
    segments(text)
        .into_iter()
        .map(|s| match s {
            Segment::Text(t) => t.to_owned(),
            Segment::Emoji(r, range) if known(&r) => text[range].to_owned(),
            Segment::Emoji(r, _) => r.fallback(),
        })
        .collect()
}
