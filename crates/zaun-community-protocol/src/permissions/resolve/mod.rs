//! Permission resolution (permissions §3): the grants of steps 1–6, the two-phase
//! [`Resolver`] with the step 7 restrictions, and the [`Resolved`] result.

mod accessors;
mod resolved;
mod resolver;
mod shared;
mod unrestricted;

pub use resolved::{Resolved, Steps};
pub use resolver::{DM_GRANTS, DM_IF_GRANTED, Resolver, WAITING_MASK};
pub use shared::ShareKey;
pub use unrestricted::{
    ALL, LOCK_MASK, TIMEOUT_KEEP, all_in, applicable, base, channel_grants, community_dependencies,
    dependencies, with_dependants,
};
