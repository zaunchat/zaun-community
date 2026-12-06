//! Transport framing over SimpleX direct connections (specification §5).
//!
//! An envelope's compact JSON text travels as one *whole* frame message (`zaun:1:<json>`) or,
//! when it does not fit the per-message budget, as 2–32 *fragment* messages
//! (`zaun:1f:<frag_id>:<index>:<count>:<chunk>`). [`encode`] produces the messages,
//! [`classify`] recognises an inbound text, and a [`Reassembler`] per connection joins
//! fragments under the bounds of §5.2. Every message emitted costs one SMP message against
//! the in-flight window (§10.5), so [`EncodedFrame::smp_messages`] is what flow control counts.
//!
//! Pure: no I/O, no clock (time is `now_ms`), no randomness (the caller supplies [`FragId`]).

pub mod app_data;
mod encode;
mod fragment_id;
mod parse;
mod prefix;
mod reassembly;

pub use encode::{EncodeError, EncodedFrame, MIN_BUDGET, encode, escaped_len};
pub use fragment_id::FragId;
pub use parse::{Fragment, Inbound, classify};
pub use prefix::{FRAG_ID_CHARS, FRAGMENT_PREFIX, PROTOCOL_PREFIX, WHOLE_PREFIX};
pub use reassembly::{DiscardReason, Pushed, Reassembler};
