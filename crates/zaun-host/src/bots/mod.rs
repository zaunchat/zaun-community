//! Hosted bots (ADR-0019): the bridge between the engine's in-process `bot:` connections
//! and the WebAssembly runtime.
//!
//! Each hosted bot gets a protocol client session over the local link, exactly like a member
//! over SimpleX, so the engine checks its commands, sends it events and expects its acks the
//! same way. The bridge thread owns the sessions and the [`Runtime`](zaun_bot_runtime::Runtime); a bot's calls arrive as
//! [`Request`]s from its [`HostLink`](zaun_bot_runtime::HostLink) and wait for the engine's
//! answer.

mod bridge;
mod conn;
mod control;
pub(crate) mod convert;
mod cursors;
mod download;
mod link;
mod logs;
mod packages;
mod start;
#[cfg(test)]
mod tests;
mod update_checks;
mod upload;
mod voice;
pub(crate) mod wx;

pub use control::EngineBotControl;
pub use link::Request;
pub use logs::BotLogs;
pub use packages::AttachmentPackages;
pub use start::{Bots, BotsSetup, log_sender};
pub use update_checks::{UpdateChecks, until_next};
