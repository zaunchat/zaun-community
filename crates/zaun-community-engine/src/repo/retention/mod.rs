//! Retention and eviction run by `tick` (`schema.md`, "Retention and eviction").
//!
//! Each [`STEPS`] entry deletes at most about [`BATCH`] rows per statement and runs in a
//! transaction of its own, so a large backlog never becomes one long transaction: the ticker
//! runs a step again while its batch came back full, a bounded number of times per pass.
//! Lockdowns and resolved reports are swept by `service::moderation_tick`.

mod events;
mod messages;
mod sweep;

pub use sweep::{AUDIT_MS, BATCH, CHANNEL_STREAM_MS, STEPS, Step, sweep};
