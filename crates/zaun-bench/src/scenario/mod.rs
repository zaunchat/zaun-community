//! The benchmark scenarios run after setup: fan-out, catch-up, a large store and search.

pub(crate) mod catchup;
pub(crate) mod coldstart;
mod coldstart_load;
mod coldstart_seed;
pub(crate) mod fanout;
pub(crate) mod messages;
pub(crate) mod search;
mod search_load;
mod search_queries;
pub(crate) mod setup;
pub(crate) mod store;
pub(crate) mod tiers;
