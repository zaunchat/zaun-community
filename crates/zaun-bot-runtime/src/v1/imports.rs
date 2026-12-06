//! The 0.1.0 imports, defined under their `@0.1.0` names and served by the 0.3.0
//! implementation. Arguments and results are the 0.3.0 Rust types (the same shapes), except
//! where a changed record comes back ([`super::shapes`], and channels without `retention`).

use wasmtime::StoreContextMut;
use wasmtime::component::Linker;

use super::shapes;
use crate::bindings::zaun::bot::types::{
    Activity, ApplicationCommand, HostError, MessageBody, Response,
};
use crate::bindings::zaun::bot::{
    commands, community, dms, http, interactions, log, messages, presence, storage, timers, voice,
};
use crate::state::State;

/// Defines `$iface@$version` functions: each calls the 0.3.0 host method of the same name.
/// `unit` marks a function without a result.
macro_rules! forward {
    ($linker:expr, $version:literal, $iface:literal, $trait:path { $(
        $(#[$unit:ident])? $wit:literal => $f:ident ( $($a:ident : $t:ty),* );
    )* }) => {{
        let mut inst = $linker.instance(concat!("zaun:bot/", $iface, "@", $version))?;
        $( forward!(@one inst, $trait, $($unit)?, $wit, $f, ($($a : $t),*)); )*
    }};
    (@one $inst:ident, $trait:path, unit, $wit:literal, $f:ident, ($($a:ident : $t:ty),*)) => {
        $inst.func_wrap(
            $wit,
            |mut c: StoreContextMut<'_, State>, ($($a,)*): ($($t,)*)| {
                <State as $trait>::$f(c.data_mut(), $($a),*);
                Ok(())
            },
        )?;
    };
    (@one $inst:ident, $trait:path, , $wit:literal, $f:ident, ($($a:ident : $t:ty),*)) => {
        $inst.func_wrap(
            $wit,
            |mut c: StoreContextMut<'_, State>, ($($a,)*): ($($t,)*)| {
                Ok((<State as $trait>::$f(c.data_mut(), $($a),*),))
            },
        )?;
    };
}
pub(crate) use forward;

/// Adds every 0.1.0 import to `linker`.
pub(crate) fn add_to_linker(linker: &mut Linker<State>) -> wasmtime::Result<()> {
    // `types` declares only types; a bot still imports it as an instance.
    linker.instance("zaun:bot/types@0.1.0")?;
    forward!(linker, "0.1.0", "messages", messages::Host {
        "send" => send(channel: String, body: MessageBody, reply_to: Option<String>);
        "edit" => edit(channel: String, message: String, body: MessageBody);
        "delete" => delete(channel: String, message: String);
        "react" => react(channel: String, message: String, emoji: String);
        "unreact" => unreact(channel: String, message: String, emoji: String);
        "history" => history(channel: String, before: Option<u64>, limit: u32);
        "upload" => upload(channel: String, name: String, mime: String, bytes: Vec<u8>);
        "dm" => dm(member: String, body: MessageBody);
    });
    forward!(linker, "0.1.0", "dms", dms::Host {
        "close" => close(channel: String);
    });
    crate::v2::old_channels(linker, "zaun:bot/community@0.1.0", "zaun:bot/dms@0.1.0")?;
    forward!(linker, "0.1.0", "interactions", interactions::Host {
        "respond" => respond(id: String, response: Response);
        "followup" => followup(id: String, body: MessageBody);
        "edit-original" => edit_original(id: String, body: MessageBody);
        "delete-original" => delete_original(id: String);
    });
    forward!(linker, "0.1.0", "commands", commands::Host {
        "set" => set(list: Vec<ApplicationCommand>);
    });
    community(linker)?;
    forward!(linker, "0.1.0", "storage", storage::Host {
        "get" => get(key: String);
        "set" => set(key: String, value: Vec<u8>);
        "delete" => delete(key: String);
        "list-keys" => list_keys(prefix: String, after: Option<String>, limit: u32);
    });
    forward!(linker, "0.1.0", "http", http::Host {
        "fetch" => fetch(req: http::Request);
    });
    forward!(linker, "0.1.0", "timers", timers::Host {
        "after" => after(ms: u64, tag: String);
        "every" => every(ms: u64, tag: String);
        #[unit] "cancel" => cancel(id: u64);
    });
    voice(linker)?;
    forward!(linker, "0.1.0", "log", log::Host {
        #[unit] "write" => write(level: log::Level, message: String);
    });
    forward!(linker, "0.1.0", "presence", presence::Host {
        #[unit] "set" => set(status: presence::Status, activity: Option<Activity>);
        "set-status-text" => set_status_text(
            text: Option<String>, emoji: Option<String>, expires_at: Option<u64>
        );
    });
    Ok(())
}

/// `community`: members come back without their voice channel (and channels without
/// `retention`, `old_channels`).
fn community(linker: &mut Linker<State>) -> wasmtime::Result<()> {
    use community::Host as H;
    forward!(linker, "0.1.0", "community", community::Host {
        "get-role" => get_role(id: String);
        "list-roles" => list_roles();
        "add-role" => add_role(member: String, role: String);
        "remove-role" => remove_role(member: String, role: String);
        "timeout" => timeout(member: String, until: Option<u64>, reason: Option<String>);
        "kick" => kick(member: String, reason: Option<String>);
    });
    let mut inst = linker.instance("zaun:bot/community@0.1.0")?;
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
                H::list_members(c.data_mut(), after, limit)
                    .map(|list| list.into_iter().map(shapes::member).collect());
            Ok((r,))
        },
    )?;
    Ok(())
}

/// `voice`: the state comes back without the 0.2.0 fields.
fn voice(linker: &mut Linker<State>) -> wasmtime::Result<()> {
    forward!(linker, "0.1.0", "voice", voice::Host {
        "join" => join(channel: String);
        #[unit] "leave" => leave();
        "play" => play(track: voice::Track);
        "enqueue" => enqueue(track: voice::Track);
        #[unit] "skip" => skip();
        #[unit] "stop" => stop();
        #[unit] "pause" => pause();
        #[unit] "resume" => resume();
        "push" => push(packets: Vec<Vec<u8>>);
        #[unit] "end-stream" => end_stream();
    });
    let mut inst = linker.instance("zaun:bot/voice@0.1.0")?;
    inst.func_wrap("state", |mut c: StoreContextMut<'_, State>, (): ()| {
        Ok((shapes::voice_state(voice::Host::state(c.data_mut())),))
    })?;
    Ok(())
}
