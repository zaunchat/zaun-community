//! `events`, `member_stream` and `outbox` (ADR-0007, ADR-0009).
//!
//! `events.payload` holds the accepted event envelope's JSON text **without** `sequence`:
//! a member-stream event has one sequence per recipient, so the sequence is added when the
//! event is rendered for a member.

mod journal;
pub(crate) mod streams;
mod table;

pub use journal::{any_in, journal_states};
pub use streams::{StreamEvent, channel_range, member_range};
pub use table::{Pending, insert, insert_about, journal, mark_done, pending, recipients};
