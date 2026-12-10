//! Zaun community engine: the community authority shared by the embedded and standalone hosts
//! (ADR-0012).
//!
//! A sans-IO core: [`Engine::handle`] takes a transport event and [`Engine::tick`] runs
//! timers; both return [`transport::Effects`]. The engine is single-threaded, so it is the
//! single writer of ADR-0002.
//!
//! - [`clock`]: the time seam (`SystemTime::now` is banned elsewhere);
//! - [`db`]: opening `host.db` (mode 0600, pragmas, migrations) and the [`db::Writer`];
//! - [`repo`]: tenant-scoped repositories; every call takes a
//!   [`CommunityId`](zaun_community_protocol::ids::CommunityId);
//! - [`conn`]: per-connection state (reassembly, version, binding, flow control);
//! - `pipeline`: framing → envelope → session gating → idempotency → one transaction;
//! - [`service`]: the command handlers behind one `dispatch` match (`HANDLERS.md`);
//! - `distrib`: the outbox distributor with coalescing and the in-flight window;
//! - [`transport`]: the frozen adapter seam;
//! - [`export`]: moving a community to another host (`zaun-export/v1` bundles);
//! - [`review`]: what a review bot gets for a held post or edit, and its verdict;
//! - [`Engine::purge_community`] and [`Engine::compact`]: deleting a community for good;
//! - `engine`: the engine itself, its configuration, timers, file transfers and bot API.
//!
//! Synchronous `rusqlite` only: no async runtime (ADR-0002).

pub mod automod;
pub mod bot_policy;
pub mod bot_source;
pub mod clock;
pub mod conn;
pub mod db;
mod distrib;
mod engine;
pub mod export;
pub mod expression_store;
mod host_keys;
mod pipeline;
mod prelude;
pub mod repo;
pub mod review;
pub mod service;
pub mod transport;

pub use engine::purge::{PurgeError, PurgeSummary};
pub use engine::{
    AttachmentLimits, CreationPolicy, Engine, EngineConfig, EngineError, HostedBot,
    IceCredentialSlot, IceCredentialSource, OperatorBotOp, RelayCheck, RelayQuery, RelayRefusal,
    VoiceConfig, Work,
};
pub use host_keys::{HOST_SECRET_LEN, HostKeys, HostSecret};
pub use service::ratelimit::abuse::{AbuseConfig, Preset as RatePreset};
pub use service::ratelimit::rules::known as rate_rule_known;
