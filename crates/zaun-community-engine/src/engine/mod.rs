//! The engine contract (frozen for the host): a sans-IO state machine over [`Inbound`] events.
//!
//! The standalone host (`zaun-host`) and the embedded host run the same engine: an adapter
//! feeds transport events to [`Engine::handle`], calls [`Engine::tick`] whenever
//! [`Engine::next_deadline_ms`] passes (or at least every second), and performs the returned
//! [`Effects`]. The engine never blocks on I/O other than its own SQLite file.
//!
//! [`machine`] holds the engine and its entry points, [`config`] what the host configures;
//! the other files add the engine's parts: [`tick`] (timers), [`files`] (attachment
//! transfers), `relay` (the host's check of relay-only uploads), [`bots`] and [`operator`]
//! (the bot API for the host), [`purge`]; `review` (posts and edits held for review bots);
//! `settle`
//! (the end of every pass), `timers` (per-connection timers) and `work` (work counters).

pub(crate) mod bots;
pub(crate) mod config;
mod expressions;
mod file_expiry;
pub(crate) mod files;
mod machine;
pub(crate) mod operator;
pub(crate) mod purge;
mod relay;
mod review;
mod settle;
pub(crate) mod tick;
mod timers;
mod work;

pub use bots::HostedBot;
pub use config::{
    AttachmentLimits, CreationPolicy, EngineConfig, IceCredentialSlot, IceCredentialSource,
    VoiceConfig,
};
pub use machine::{Engine, EngineError};
pub use operator::OperatorBotOp;
pub use relay::{RelayCheck, RelayQuery, RelayRefusal};
pub use work::Work;
