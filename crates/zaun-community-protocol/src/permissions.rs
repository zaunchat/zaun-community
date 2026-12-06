//! Permission resolution and the management hierarchy (`permissions.md`).
//!
//! Pure functions over plain data. The engine is authoritative; clients may run the same
//! functions to drive their UI.
//!
//! Typical use for one command:
//! 1. [`gate`] (or [`gate_unbound`]) on the member's state and the command's wire name;
//! 2. [`required`] for the command's [`Requirement`];
//! 3. a [`Resolver`] built once per member, then [`Resolver::community`] or
//!    [`Resolver::channel`] for the requirement's scope, and [`Requirement::check`];
//! 4. the command's hierarchy check ([`roles`], [`members`], [`overrides`], [`invites`],
//!    [`safety`]) with [`Resolver::party`] for actor and target.
//!
//! Further pure checks that are plain bit tests on a resolved set are left to the engine:
//! `channel.create` under a parent and moving a channel into a category need
//! `MANAGE_CHANNELS` in the parent's `chp` too (§4.4).

mod denial;
mod gate;
mod hierarchy;
mod input;
mod lockdown;
mod requirement;
mod resolve;
mod resolved;
mod restrict;
mod table;

pub mod grants;
pub mod invites;
pub mod members;
pub mod overrides;
pub mod roles;
pub mod safety;

pub use denial::{ConflictReason, Denial, DenialReason, Invalid, Refusal};
pub use gate::{
    GateDenial, PENDING_ALLOWED, SUSPENDED_ALLOWED, UNBOUND_ALLOWED, UNBOUND_ONLY, gate,
    gate_unbound,
};
pub use grants::{ChannelOverride, Grant};
pub use hierarchy::{Party, Top, act_on, h1, h2, h3, h3_owner_only, h4, no_new_unknown};
pub use input::{Channel, Context, Override, OverrideTarget, Role, Subject};
pub use lockdown::{
    EXPENSIVE_EXEMPT, EXPENSIVE_HISTORY_DEPTH, EXPENSIVE_MEMBER_PAGE, Lockdown,
    LockdownRestrictions,
};
pub use requirement::{Access, Requirement, Scope};
pub use resolve::{
    ALL, LOCK_MASK, TIMEOUT_KEEP, all_in, applicable, base, channel_grants, community_dependencies,
    dependencies, with_dependants,
};
pub use resolved::{Resolved, Steps};
pub use restrict::{DM_GRANTS, DM_IF_GRANTED, Resolver, WAITING_MASK};
pub use safety::ActiveLockdown;
pub use table::{TABLE, commands, required};
