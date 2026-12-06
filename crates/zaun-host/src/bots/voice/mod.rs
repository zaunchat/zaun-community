//! Hosted bots in voice channels (ADR-0020): each bot granted `voice` gets a voice thread
//! that joins as the bot (an end-to-end encrypted participant, `zaun-voice`) over the bot's
//! own session, and plays what the bot asks for in real time.
//!
//! A stay that ends without the bot or a moderator asking (the relay went away, the media
//! stranded, the engine saw the connection go) is joined again a few times with backoff,
//! keeping the player and its queue (`recover.rs`); only when that fails does the bot hear
//! `ended`.
//!
//! A host restart is different: the engine opens with nobody in voice, and the bots start
//! again with nothing playing and no queue (tracks, their downloads and pushed streams live
//! in memory only). Putting a bot back in its channel then would leave it there idle, and no
//! `zaun:bot` event could tell it so. Rejoining after a restart is the bot's job: it keeps
//! its channel (and queue) in its own storage and joins again on `ready`.

mod bot;
mod link;
mod queue;
mod recover;
mod source;
mod stream;
mod worker;

pub(crate) use bot::BotVoice;
pub(crate) use worker::{OGG_BUDGET_MAX, VoiceSetup};
