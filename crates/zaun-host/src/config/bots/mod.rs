//! `[bots]` (`hosting.md`, "Configuration"; ADR-0019): the operator's ceiling on what any bot
//! may be granted. The owner can grant a bot less, never more.

mod ceiling;
mod hosts;
mod raw;

pub use ceiling::BotsConfig;
pub use hosts::valid_host;
pub(super) use raw::RawBots;
