//! Incoming protocol JSON to WIT values: events, interactions, messages, their components,
//! the shared objects and held posts for review.

mod components;
pub(crate) mod event;
pub(crate) mod interaction;
pub(crate) mod message;
mod moderation;
pub(crate) mod objects;
pub(crate) mod review;
