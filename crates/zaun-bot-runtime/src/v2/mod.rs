//! Bots built against `zaun:bot@0.2.0` (wit/0.2.0/). 0.3.0 only adds `retention` to
//! `channel`, so every 0.2.0 import calls the current (0.4.0) implementation with the 0.3.0 Rust types
//! (wasmtime checks component types by structure, not by Rust type), and only what carries a
//! channel is converted ([`shapes`]): `get-channel`, `list-channels`, `dms.open`,
//! `dms.list-open`, the channel events and the interactions' `resolved` channels.

mod exports;
mod imports;
pub(crate) mod shapes;

pub(crate) use exports::Exports;
pub(crate) use imports::{add_to_linker, old_channels};

#[cfg(test)]
mod tests;
