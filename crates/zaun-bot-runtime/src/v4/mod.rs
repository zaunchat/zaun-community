//! Bots built against `zaun:bot@0.4.0` (wit/0.4.0/). 0.5.0 added `messages.bulk-delete`,
//! `community.ban`, `unban`, `set-display-name` and the `audit` interface, and changed no
//! function (nor did 0.6.0), so every 0.4.0 import is the current implementation under its
//! `@0.4.0` name.
//! Records differ: `message-updated` carries `message-event` (no `before`), and
//! the cases 0.5.0 added do not exist ([`shapes`]; the runtime hands older bots those events
//! as `other`, as before), and members have no custom status (in events, interactions and
//! `get-member`/`list-members`). 0.3.0 bots get the same shapes.

mod exports;
mod interaction;
pub(crate) mod shapes;

pub(crate) use exports::Exports;

/// Adds every 0.4.0 import to `linker`.
pub(crate) fn add_to_linker(
    linker: &mut wasmtime::component::Linker<crate::state::State>,
) -> wasmtime::Result<()> {
    crate::v3::imports_at!(linker, "0.4.0");
    old_members(linker, "zaun:bot/community@0.4.0")
}

/// Defines `get-member` and `list-members` in `community_name` (0.2.0 to 0.4.0), each
/// returning members without the custom status 0.5.0 added.
pub(crate) fn old_members(
    linker: &mut wasmtime::component::Linker<crate::state::State>,
    community_name: &str,
) -> wasmtime::Result<()> {
    use wasmtime::StoreContextMut;

    use crate::bindings::zaun::bot::community::Host as H;
    use crate::bindings::zaun::bot::types::HostError;
    use crate::state::State;

    let mut inst = linker.instance(community_name)?;
    inst.func_wrap(
        "get-member",
        |mut c: StoreContextMut<'_, State>, (id,): (String,)| {
            let r: Result<shapes::Member, HostError> =
                H::get_member(c.data_mut(), id).map(shapes::member);
            Ok((r,))
        },
    )?;
    inst.func_wrap(
        "list-members",
        |mut c: StoreContextMut<'_, State>, (after, limit): (Option<String>, u32)| {
            let r: Result<Vec<shapes::Member>, HostError> =
                H::list_members(c.data_mut(), after, limit).map(shapes::members);
            Ok((r,))
        },
    )?;
    Ok(())
}
