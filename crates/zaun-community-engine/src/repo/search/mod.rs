//! The message search index (migration 0025, specification §8.5 `message.search`): the
//! queries over `message_fts` and `message_search`, the `has:` kinds, the per-channel bounds
//! a member's search stays within, and the backfill that indexes messages stored before it.
//!
//! The triggers of migration 0025 keep the index; nothing here writes it but the backfill.

mod backfill;
pub mod bounds;
pub mod filter;
pub mod kinds;
pub mod query;

pub(crate) use backfill::backfill;
