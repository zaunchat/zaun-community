//! Tenant-scoped repositories (ADR-0008, `schema.md` "Tenant isolation").
//!
//! Every function takes the [`CommunityId`](zaun_community_protocol::ids::CommunityId) as its
//! own argument, never inside a record, and every statement filters by it. Records therefore
//! carry no `community_id`, so a caller cannot pass a row of one community with the id of
//! another. The host-wide tables (`connections`, `events`, `outbox`) and lookups by secret
//! hash are the documented exceptions. Functions take a `&Connection`; pass the
//! `Transaction` of [`Writer::transaction`](crate::db::Writer::transaction) (it derefs to one)
//! for writes.

pub mod admission;
pub mod app_commands;
pub mod attachments;
pub mod audit;
pub mod automod;
pub(crate) mod bans;
mod batch;
pub mod bot_logs;
pub mod bots;
pub mod channels;
pub(crate) mod columns;
pub mod command_permissions;
pub mod communities;
pub mod connections;
pub mod counters;
pub mod delivery;
pub mod dm_requests;
pub mod dms;
pub mod e2ee;
pub mod events;
pub mod expressions;
pub mod floors;
pub mod idempotency;
pub mod interactions;
pub mod invites;
pub mod members;
pub mod messages;
pub(crate) mod moderation;
pub mod overrides;
pub mod pins;
pub(crate) mod reactions;
pub mod rejections;
pub mod retention;
pub mod roles;
pub mod search;
mod sql;
pub mod voice;

pub use members::{roles as member_roles, state as member_state, status as member_status};
pub use messages::events as message_events;
