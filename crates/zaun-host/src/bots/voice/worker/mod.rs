//! One hosted bot's voice thread: it runs the bot's voice calls in order, and turns the stay's
//! and the player's events into notices for the bot. Joining blocks this thread only.

mod audio;
mod events;
mod ops;
mod playback;
mod rejoin;
#[cfg(test)]
mod tests;
mod thread;

pub(super) use thread::{Job, Slot, Worker, refuse};
pub(crate) use thread::{OGG_BUDGET_MAX, VoiceSetup};
