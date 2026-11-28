//! Receiver side of §5.1 and §5.3: classify one inbound transport text.

use super::{FRAGMENT_PREFIX, FragId, PROTOCOL_PREFIX, WHOLE_PREFIX};

/// Largest `count` the §5.1 syntax allows. Receivers additionally enforce the §5.2 limit
/// ([`crate::limits::MAX_FRAGMENTS`]) in the [`super::Reassembler`].
// The specification limits `count` to 32 (§5.1, §5.2). The parser accepts up to 64 so that an
// over-limit fragment is classified as a fragment and discarded by the reassembler with
// `TooManyFragments`, instead of being mistaken for non-protocol text.
const SYNTAX_MAX_COUNT: usize = 64;

/// One fragment message (§5.1), borrowing its chunk from the received text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fragment<'a> {
    /// The reassembly this fragment belongs to.
    pub frag_id: FragId,
    /// Position, `0 ≤ index < count`.
    pub index: usize,
    /// Number of fragments in the frame, `2 ≤ count ≤ 64` syntactically; over 32 is discarded.
    pub count: usize,
    /// A piece of the envelope JSON text (valid UTF-8 by construction).
    pub chunk: &'a str,
}

/// What an inbound transport text is (§5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Inbound<'a> {
    /// Does not start with `zaun:`: not a protocol message. Never parse it as a command; count
    /// it against the command rate limit; on an unbound connection send one plain notice.
    NotProtocol,
    /// Starts with `zaun:` but the frame prefix is unknown (`zaun:2:` …): answer
    /// `UNSUPPORTED_VERSION` when possible, otherwise ignore.
    UnknownPrefix,
    /// `zaun:1f:` with a malformed header (bad id, leading zeros, `index ≥ count`, …).
    // SPEC: §5 does not say how to treat a malformed fragment header. Conservative: ignore it
    // (no response, no reassembly touched), as for a discarded reassembly in §5.2.
    MalformedFragment,
    /// A whole envelope: its JSON text, to be parsed as an envelope.
    Whole(&'a str),
    /// A fragment, to be pushed into the connection's reassembler.
    Fragment(Fragment<'a>),
}

/// Classifies one inbound text message. The `zaun:1f:` prefix is tested before `zaun:1:`
/// (they differ at the 7th byte, so the order is only for clarity).
#[must_use]
pub fn classify(text: &str) -> Inbound<'_> {
    if let Some(rest) = text.strip_prefix(FRAGMENT_PREFIX) {
        return parse_fragment(rest).map_or(Inbound::MalformedFragment, Inbound::Fragment);
    }
    if let Some(json) = text.strip_prefix(WHOLE_PREFIX) {
        return Inbound::Whole(json);
    }
    if text.starts_with(PROTOCOL_PREFIX) {
        return Inbound::UnknownPrefix;
    }
    Inbound::NotProtocol
}

/// Parses `<frag_id>:<index>:<count>:<chunk>`; the chunk may itself contain `:`.
fn parse_fragment(rest: &str) -> Option<Fragment<'_>> {
    let mut parts = rest.splitn(4, ':');
    let frag_id = FragId::from_b64(parts.next()?)?;
    let index = decimal(parts.next()?)?;
    let count = decimal(parts.next()?)?;
    let chunk = parts.next()?;
    let valid = (2..=SYNTAX_MAX_COUNT).contains(&count) && index < count;
    valid.then_some(Fragment {
        frag_id,
        index,
        count,
        chunk,
    })
}

/// A decimal without leading zeros (except `"0"`), at most two digits (the syntax maximum is
/// 64), so parsing never overflows.
fn decimal(text: &str) -> Option<usize> {
    let canonical = (1..=2).contains(&text.len())
        && text.bytes().all(|b| b.is_ascii_digit())
        && (text == "0" || !text.starts_with('0'));
    if canonical { text.parse().ok() } else { None }
}
