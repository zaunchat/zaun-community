//! Bots built against `zaun:bot@0.5.0` (wit/0.5.0/). 0.6.0 added `messages.pin`, `unpin` and
//! `pins` and the record `pinned-message`, and changed no 0.5.0 type or function. So every
//! 0.5.0 import is the 0.6.0 implementation under its `@0.5.0` name, and a 0.5.0 bot's
//! exports have exactly the 0.6.0 shapes (wasmtime checks shapes, not names): the runtime
//! instantiates it as a 0.6.0 bot, and it gets the same events.

use wasmtime::StoreContextMut;
use wasmtime::component::Linker;

use crate::bindings::zaun::bot::{audit, community, messages};
use crate::state::State;
use crate::v1::forward;

/// Adds every 0.5.0 import to `linker`: 0.4.0's, `get-member` and `list-members` with the
/// custom status, and the functions 0.5.0 added.
pub(crate) fn add_to_linker(linker: &mut Linker<State>) -> wasmtime::Result<()> {
    crate::v3::imports_at!(linker, "0.5.0");
    forward!(linker, "0.5.0", "messages", messages::Host {
        "bulk-delete" => bulk_delete(channel: String, ids: Vec<String>);
    });
    forward!(linker, "0.5.0", "community", community::Host {
        "get-member" => get_member(id: String);
        "list-members" => list_members(after: Option<String>, limit: u32);
        "set-display-name" => set_display_name(member: String, name: String);
        "ban" => ban(member: String, reason: Option<String>, delete_s: Option<u32>);
        "unban" => unban(member: String, reason: Option<String>);
    });
    forward!(linker, "0.5.0", "audit", audit::Host {
        "list" => list(
            before: Option<String>, limit: u32, action: Option<String>, actor: Option<String>
        );
    });
    Ok(())
}
