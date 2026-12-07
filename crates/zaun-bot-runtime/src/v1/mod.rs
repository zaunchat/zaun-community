//! Bots built against `zaun:bot@0.1.0` (wit/0.1.0/). The component model has no optional
//! imports, so the runtime links every contract version side by side: wasmtime keys `0.1.x`,
//! `0.2.x`, `0.3.x` and `0.4.x` apart, so one [`Linker`] holds every set of names without clashing.
//!
//! Every 0.1.0 type but `member`, `channel`, `voice-state` and `voice-event` has exactly the
//! shape of its 0.3.0 namesake, and wasmtime checks component types by structure, not by Rust
//! type. So the 0.1.0 imports call the current (0.4.0) implementation with the 0.3.0 Rust types, and
//! only the records that changed are converted ([`shapes`]): 0.1.0 bots never see a member's
//! voice channel, a channel's retention, the player's new fields or the new voice events.
//! 0.2.0 bots are the `v2` module's.

mod exports;
mod imports;
mod shapes;
mod world;

pub(crate) use exports::Exports;
pub(crate) use imports::{add_to_linker, forward};
pub use world::SUPPORTED_WORLDS;
pub(crate) use world::World;
