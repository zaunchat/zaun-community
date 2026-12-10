//! Bots built against `zaun:bot@0.5.0` (wit/0.5.0/). 0.6.0 and 1.0.0 added functions and
//! records and changed no 0.5.0 type or function. So every 0.5.0 import is the current
//! implementation under its `@0.5.0` name, and a 0.5.0 bot's exports have exactly the current
//! shapes (wasmtime checks shapes, not names): the runtime instantiates it as a current bot,
//! and it gets the same events.

use wasmtime::component::Linker;

use crate::state::State;

/// Adds every import `$version` shares with 0.5.0 to `$linker`: 0.4.0's, `get-member` and
/// `list-members` with the custom status, and the functions 0.5.0 added.
macro_rules! v5_imports_at {
    ($linker:expr, $version:literal) => {{
        use wasmtime::StoreContextMut;

        use crate::bindings::zaun::bot::{audit, community, messages};
        use crate::state::State;
        use crate::v1::forward;

        let linker: &mut wasmtime::component::Linker<State> = $linker;
        crate::v3::imports_at!(linker, $version);
        forward!(linker, $version, "messages", messages::Host {
            "bulk-delete" => bulk_delete(channel: String, ids: Vec<String>);
        });
        forward!(linker, $version, "community", community::Host {
            "get-member" => get_member(id: String);
            "list-members" => list_members(after: Option<String>, limit: u32);
            "set-display-name" => set_display_name(member: String, name: String);
            "ban" => ban(member: String, reason: Option<String>, delete_s: Option<u32>);
            "unban" => unban(member: String, reason: Option<String>);
        });
        forward!(linker, $version, "audit", audit::Host {
            "list" => list(
                before: Option<String>, limit: u32, action: Option<String>, actor: Option<String>
            );
        });
    }};
}
pub(crate) use v5_imports_at;

/// Adds every 0.5.0 import to `linker`.
pub(crate) fn add_to_linker(linker: &mut Linker<State>) -> wasmtime::Result<()> {
    v5_imports_at!(linker, "0.5.0");
    Ok(())
}
