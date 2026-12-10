//! Bots built against `zaun:bot@0.6.0` (wit/0.6.0/). 1.0.0 added `interface channels` and its
//! records and changed no 0.6.0 type or function, so every 0.6.0 import is the current
//! implementation under its `@0.6.0` name and a 0.6.0 bot is instantiated as a current one.
//! wasmtime keys 0.x versions by minor, so these names never meet the 1.x definitions.

use wasmtime::StoreContextMut;
use wasmtime::component::Linker;

use crate::bindings::zaun::bot::messages;
use crate::state::State;
use crate::v1::forward;

/// Adds every 0.6.0 import to `linker`: 0.5.0's, and `pin`, `unpin` and `pins`.
pub(crate) fn add_to_linker(linker: &mut Linker<State>) -> wasmtime::Result<()> {
    crate::v5::v5_imports_at!(linker, "0.6.0");
    forward!(linker, "0.6.0", "messages", messages::Host {
        "pin" => pin(channel: String, message: String);
        "unpin" => unpin(channel: String, message: String);
        "pins" => pins(channel: String, before: Option<u64>, limit: u32);
    });
    Ok(())
}
