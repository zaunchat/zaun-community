//! Threads joined by bounded channels (ADR-0002): `zaun-transport-rx` reads client events,
//! `zaun-engine` owns the engine, `zaun-transport-tx` performs its effects.

mod admin;
mod attach;
#[cfg(test)]
mod bot_e2e_admin11_tests;
#[cfg(test)]
mod bot_e2e_channels_tests;
#[cfg(test)]
mod bot_e2e_members_tests;
#[cfg(test)]
mod bot_e2e_moderation_tests;
#[cfg(test)]
mod bot_e2e_pins_tests;
#[cfg(test)]
mod bot_e2e_review_tests;
#[cfg(test)]
pub(crate) mod bot_e2e_tests;
mod core;
mod engine_loop;
#[cfg(test)]
mod fakes;
mod local;
#[cfg(test)]
mod local_tests;
mod pipeline;
#[cfg(test)]
mod registry_app_tests;
#[cfg(test)]
mod registry_e2e_tests;
mod silence;
mod stop;
#[cfg(test)]
mod test_owner;
#[cfg(test)]
mod tests;
mod transport_loops;

pub use admin::{ADMIN_CAPACITY, AdminJob};
pub use core::Core;
pub use engine_loop::TICK_MS;
pub use local::{LOCAL_PREFIX, LocalLink, LocalOutbound, is_local};
pub(crate) use pipeline::Pipeline;
pub use pipeline::{EFFECTS_CAPACITY, INBOUND_CAPACITY, REPORTS_CAPACITY};
