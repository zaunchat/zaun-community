//! What every handler shares: the context, the actor, audiences, emission, errors, the
//! plain data types, wire views, defaults and event JSON.

pub(crate) mod actor;
pub(crate) mod audience;
pub(crate) mod budget;
pub(crate) mod community_scope;
pub(crate) mod ctx;
pub(crate) mod defaults;
pub(crate) mod emit;
pub(crate) mod error;
pub(crate) mod event_json;
pub(crate) mod handled;
pub(crate) mod scope;
pub(crate) mod types;
pub(crate) mod views;
