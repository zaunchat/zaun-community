//! Hosted Zaun bots (ADR-0019): WebAssembly components the host runs in-process, in a
//! sandbox.
//!
//! - [`Runtime`] loads a bot's component, runs it on its own thread, and feeds it events,
//!   interactions and posts held for review ([`BotInput`]); [`RuntimeReport`]s tell the host
//!   what happened, review verdicts included.
//! - A bot can call only the `zaun:bot` imports (`wit/`, vendored from the `zaun-bot`
//!   repository; bots built against 0.1.0 to 0.6.0 and 1.x all run, see `v1` to `v6`) and
//!   minimal WASI 0.2 (clocks, random, stderr to the log). It has no files,
//!   environment, arguments or sockets.
//! - Community actions go through [`HostLink`], the bot's in-process connection, so the
//!   engine checks them like any member's commands. [`Grants`] add what permission bits
//!   cannot express: message content, members, timers, attachments, storage, network.
//! - [`Limits`] cap memory and per-call CPU time (epoch interruption); storage is a
//!   per-bot SQLite file ([`kv`]); HTTPS goes only to granted hosts at public addresses
//!   ([`http`]).
//! - Threads and crossbeam only (ADR-0002). `wasmtime-wasi` runs its synchronous WASI
//!   bindings on a private tokio runtime, the one exception (ADR-0019 §6).

pub mod bindings;
mod clock;
mod convert;
mod engine;
mod event_members;
pub mod grants;
pub mod http;
mod imports;
mod instance;
pub mod kv;
pub mod limits;
pub mod link;
mod pace;
mod prelude;
mod report;
mod runtime;
mod state;
mod supervisor;
mod v1;
mod v2;
mod v3;
mod v4;
mod v5;
mod v6;
pub mod voice;
pub mod wx;

pub use grants::{Capabilities, Grants};
pub use http::HttpConfig;
pub use limits::Limits;
pub use link::HostLink;
pub use report::{BotInput, LogLevel, ReviewVerdict, RuntimeReport};
pub use runtime::{BotStatus, Runtime, RuntimeConfig, RuntimeError};
pub use v1::SUPPORTED_WORLDS;
pub use voice::{
    AudioFormat, AudioOptions, LoopMode, VoiceNotice, VoiceOp, VoiceReply, VoiceSource, VoiceState,
    VoiceStatus, VoiceTrack,
};
