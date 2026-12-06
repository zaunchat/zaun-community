//! The simulated community: the engine over an in-memory transport, its members' sessions,
//! routing between them, and setup through the protocol path.

pub(crate) mod connect;
pub(crate) mod harness;
pub(crate) mod node;
pub(crate) mod online;
pub(crate) mod route;
pub(crate) mod setup;
