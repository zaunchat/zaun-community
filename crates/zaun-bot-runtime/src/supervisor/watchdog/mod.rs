//! Auto-defer (ADR-0019 §5, specification §8.14): an interaction the bot has not answered
//! 2.5 s after it reached the runtime is answered with a deferred response, so it does not
//! fail at 3 s. The clock starts when the host hands the interaction over
//! ([`Runtime::deliver`](crate::Runtime::deliver)), which it does as the engine creates it,
//! not when the handler starts: one queued behind a slow call is deferred while it waits, and
//! its handler then finds it deferred.
//!
//! A command or modal submit gets an ephemeral `DEFERRED_CHANNEL_MESSAGE_WITH_SOURCE` (5,
//! `EPHEMERAL`), a component click `DEFERRED_UPDATE_MESSAGE` (6, nothing visible): the
//! runtime cannot know whether the bot's answer is private, so it never shows anything in the
//! channel on the bot's behalf (`imports/interactions.rs` routes the late answer).
//! Autocomplete is never deferred.

mod guard;

#[cfg(test)]
mod tests;

pub(crate) use guard::{Watch, Watchdog, arrive, done, run};
