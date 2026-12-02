//! Sender side of §5.1: envelope JSON text → transport text messages.

use super::{FRAG_ID_CHARS, FRAGMENT_PREFIX, FragId, WHOLE_PREFIX};
use crate::limits::{MAX_FRAGMENTS, MAX_FRAME};

/// Bytes reserved for every fragment header: `zaun:1f:` + 11-char id + `:` + index (≤ 2
/// digits) + `:` + count (≤ 2 digits) + `:` (nothing in it is escaped). Reserving the worst
/// case for every fragment keeps the split a single greedy pass; at realistic budgets (≈ 13 100
/// B for simplex-client, measured in `zaun-host`) it never changes the count enough to matter,
/// since 32 fragments then carry far more than `max_frame`.
const HEADER_RESERVE: usize = FRAGMENT_PREFIX.len() + FRAG_ID_CHARS + 3 + 2 * 2;

/// The smallest accepted per-message budget: a fragment header plus one character at its
/// largest escaped (six bytes, [`escaped_len`]).
pub const MIN_BUDGET: usize = HEADER_RESERVE + 6;

/// Why an envelope cannot be framed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EncodeError {
    /// The envelope JSON exceeds `max_frame` (§5.2).
    #[error("envelope of {len} bytes exceeds max_frame {max}")]
    TooLarge {
        /// Envelope length in bytes.
        len: usize,
        /// The limit.
        max: usize,
    },
    /// The envelope needs more than [`MAX_FRAGMENTS`] fragments at this budget (§5.2).
    #[error("envelope needs more than {max} fragments")]
    TooManyFragments {
        /// The limit.
        max: usize,
    },
    /// The budget cannot hold a fragment header plus one character.
    #[error("per-message budget {budget} is below the minimum {min}")]
    BudgetTooSmall {
        /// The budget given.
        budget: usize,
        /// [`MIN_BUDGET`].
        min: usize,
    },
}

/// The transport messages of one frame, in sending order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedFrame {
    messages: Vec<String>,
}

impl EncodedFrame {
    /// The text messages to send, in order.
    #[must_use]
    pub fn messages(&self) -> &[String] {
        &self.messages
    }

    /// Consumes the frame into its messages.
    #[must_use]
    pub fn into_messages(self) -> Vec<String> {
        self.messages
    }

    /// SMP messages this frame costs against the in-flight window (§10.5): one per message.
    #[must_use]
    pub fn smp_messages(&self) -> usize {
        self.messages.len()
    }

    /// Whether the frame is a single whole message.
    #[must_use]
    pub fn is_whole(&self) -> bool {
        self.messages.len() == 1
    }
}

/// The bytes `text` takes written inside a JSON string, as a frame message travels in its
/// application data (§5.1): `"` and `\` take two, the control characters JSON writes as
/// `\b`, `\t`, `\n`, `\f`, `\r` two, every other control character six (`\u00XX`).
#[must_use]
pub fn escaped_len(text: &str) -> usize {
    text.len()
        + text
            .bytes()
            .map(|b| match b {
                b'"' | b'\\' | 0x08 | 0x09 | 0x0a | 0x0c | 0x0d => 1,
                0x00..=0x1f => 5,
                _ => 0,
            })
            .sum::<usize>()
}

/// Frames the compact envelope JSON `json` (§5.1).
///
/// `budget` is the per-message budget of the **whole** message text, prefix and header
/// included, measured as written inside a JSON string ([`escaped_len`]): each message is cut
/// by what it really costs, so text with few quotes fills a message. The host derives the
/// budget from `simplex_client::limits` (§5.1); this crate never depends on `simplex-client`.
/// A frame that fits in one message is sent whole; otherwise it is split greedily at UTF-8
/// character boundaries. `frag_id` is used only when fragmenting.
///
/// # Errors
/// [`EncodeError`] when the envelope is larger than `max_frame`, needs more than 32 fragments,
/// or the budget is below [`MIN_BUDGET`].
pub fn encode(json: &str, budget: usize, frag_id: FragId) -> Result<EncodedFrame, EncodeError> {
    if budget < MIN_BUDGET {
        return Err(EncodeError::BudgetTooSmall {
            budget,
            min: MIN_BUDGET,
        });
    }
    if json.len() > MAX_FRAME {
        return Err(EncodeError::TooLarge {
            len: json.len(),
            max: MAX_FRAME,
        });
    }
    if WHOLE_PREFIX.len() + escaped_len(json) <= budget {
        return Ok(EncodedFrame {
            messages: vec![format!("{WHOLE_PREFIX}{json}")],
        });
    }
    let chunks = split(json, budget - HEADER_RESERVE)?;
    let count = chunks.len();
    let id = frag_id.to_b64();
    let messages = chunks
        .iter()
        .enumerate()
        .map(|(index, chunk)| format!("{FRAGMENT_PREFIX}{id}:{index}:{count}:{chunk}"))
        .collect();
    Ok(EncodedFrame { messages })
}

/// Greedy split into chunks of at most `cap` escaped bytes ([`escaped_len`]), at character
/// boundaries; stops as soon as the fragment limit is exceeded so the work is bounded.
fn split(json: &str, cap: usize) -> Result<Vec<&str>, EncodeError> {
    let mut chunks = Vec::new();
    let mut start = 0;
    let mut cost = 0;
    for (i, c) in json.char_indices() {
        let mut buf = [0; 4];
        // `cap` ≥ 6 (`MIN_BUDGET` − header), so one character always fits a fresh chunk.
        let w = escaped_len(c.encode_utf8(&mut buf));
        if cost + w > cap {
            if chunks.len() == MAX_FRAGMENTS {
                return Err(EncodeError::TooManyFragments { max: MAX_FRAGMENTS });
            }
            chunks.push(&json[start..i]);
            start = i;
            cost = 0;
        }
        cost += w;
    }
    if start < json.len() {
        if chunks.len() == MAX_FRAGMENTS {
            return Err(EncodeError::TooManyFragments { max: MAX_FRAGMENTS });
        }
        chunks.push(&json[start..]);
    }
    Ok(chunks)
}
