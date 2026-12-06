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
pub mod bots;
mod channel_text;
pub mod channels;
pub mod communities;
pub mod connections;
pub mod counters;
pub mod delivery;
pub mod dms;
pub mod events;
pub mod idempotency;
pub mod interactions;
mod invite_ops;
pub mod invites;
mod member_record;
pub mod member_roles;
pub mod member_state;
pub mod member_status;
pub mod members;
pub mod message_events;
mod message_read;
pub mod messages;
pub mod overrides;
pub mod rejections;
pub mod retention;
pub mod roles;
mod sql;
mod streams;
pub mod voice;
