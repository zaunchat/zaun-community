//! The command table (permissions §6, specification §8): which permissions each command
//! needs. Further hierarchy checks live in the management modules.

mod community;
mod content;
mod lookup;

pub use lookup::{TABLE, commands, required};
