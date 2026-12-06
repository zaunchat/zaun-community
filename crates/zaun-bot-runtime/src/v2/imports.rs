//! The 0.2.0 imports, defined under their `@0.2.0` names and served by the 0.3.0
//! implementation. Arguments and results are the 0.3.0 Rust types (the same shapes), except
//! the channels that come back ([`super::shapes::Channel`], without `retention`).

use wasmtime::StoreContextMut;
use wasmtime::component::Linker;

use super::shapes;
use crate::bindings::zaun::bot::types::{
    Activity, ApplicationCommand, HostError, MessageBody, Response,
};
use crate::bindings::zaun::bot::{
    audio, commands, community, dms, http, interactions, log, messages, presence, storage, timers,
    voice,
};
use crate::state::State;
use crate::v1::forward;

/// Adds every 0.2.0 import to `linker`.
pub(crate) fn add_to_linker(linker: &mut Linker<State>) -> wasmtime::Result<()> {
    // `types` declares only types; a bot still imports it as an instance.
    linker.instance("zaun:bot/types@0.2.0")?;
    forward!(linker, "0.2.0", "messages", messages::Host {
        "send" => send(channel: String, body: MessageBody, reply_to: Option<String>);
        "edit" => edit(channel: String, message: String, body: MessageBody);
        "delete" => delete(channel: String, message: String);
        "react" => react(channel: String, message: String, emoji: String);
        "unreact" => unreact(channel: String, message: String, emoji: String);
        "history" => history(channel: String, before: Option<u64>, limit: u32);
        "upload" => upload(channel: String, name: String, mime: String, bytes: Vec<u8>);
        "dm" => dm(member: String, body: MessageBody);
    });
    forward!(linker, "0.2.0", "interactions", interactions::Host {
        "respond" => respond(id: String, response: Response);
        "followup" => followup(id: String, body: MessageBody);
        "edit-original" => edit_original(id: String, body: MessageBody);
        "delete-original" => delete_original(id: String);
    });
    forward!(linker, "0.2.0", "commands", commands::Host {
        "set" => set(list: Vec<ApplicationCommand>);
    });
    channels(linker)?;
    forward!(linker, "0.2.0", "storage", storage::Host {
        "get" => get(key: String);
        "set" => set(key: String, value: Vec<u8>);
        "delete" => delete(key: String);
        "list-keys" => list_keys(prefix: String, after: Option<String>, limit: u32);
    });
    forward!(linker, "0.2.0", "http", http::Host {
        "fetch" => fetch(req: http::Request);
    });
    forward!(linker, "0.2.0", "timers", timers::Host {
        "after" => after(ms: u64, tag: String);
        "every" => every(ms: u64, tag: String);
        #[unit] "cancel" => cancel(id: u64);
    });
    forward!(linker, "0.2.0", "voice", voice::Host {
        "join" => join(channel: String);
        #[unit] "leave" => leave();
        "play" => play(track: voice::Track);
        "enqueue" => enqueue(track: voice::Track);
        #[unit] "skip" => skip();
        #[unit] "stop" => stop();
        "remove" => remove(index: u32);
        "move" => move_(from: u32, to: u32);
        "shuffle" => shuffle();
        "clear-queue" => clear_queue();
        "set-loop" => set_loop(mode: voice::LoopMode);
        "seek" => seek(ms: u64);
        "set-volume" => set_volume(percent: u16);
        #[unit] "pause" => pause();
        #[unit] "resume" => resume();
        "push" => push(packets: Vec<Vec<u8>>);
        #[unit] "end-stream" => end_stream();
        "state" => state();
    });
    forward!(linker, "0.2.0", "audio", audio::Host {
        "open" => open(options: audio::StreamOptions);
        "write-opus" => write_opus(packets: Vec<Vec<u8>>);
        "write-pcm" => write_pcm(samples: Vec<i16>);
        "buffered-ms" => buffered_ms();
        "clear" => clear();
        #[unit] "close" => close(drain: bool);
    });
    forward!(linker, "0.2.0", "log", log::Host {
        #[unit] "write" => write(level: log::Level, message: String);
    });
    forward!(linker, "0.2.0", "presence", presence::Host {
        #[unit] "set" => set(status: presence::Status, activity: Option<Activity>);
        "set-status-text" => set_status_text(
            text: Option<String>, emoji: Option<String>, expires_at: Option<u64>
        );
    });
    Ok(())
}

/// `community` and `dms`: channels come back without `retention`.
fn channels(linker: &mut Linker<State>) -> wasmtime::Result<()> {
    forward!(linker, "0.2.0", "community", community::Host {
        "get-member" => get_member(id: String);
        "list-members" => list_members(after: Option<String>, limit: u32);
        "get-role" => get_role(id: String);
        "list-roles" => list_roles();
        "add-role" => add_role(member: String, role: String);
        "remove-role" => remove_role(member: String, role: String);
        "timeout" => timeout(member: String, until: Option<u64>, reason: Option<String>);
        "kick" => kick(member: String, reason: Option<String>);
    });
    old_channels(linker, "zaun:bot/community@0.2.0", "zaun:bot/dms@0.2.0")?;
    forward!(linker, "0.2.0", "dms", dms::Host {
        "close" => close(channel: String);
    });
    Ok(())
}

/// Defines `get-channel` and `list-channels` in `community` and `open` and `list-open` in
/// `dms`, each returning channels without `retention` (0.1.0 and 0.2.0).
pub(crate) fn old_channels(
    linker: &mut Linker<State>,
    community_name: &str,
    dms_name: &str,
) -> wasmtime::Result<()> {
    let mut inst = linker.instance(community_name)?;
    inst.func_wrap(
        "get-channel",
        |mut c: StoreContextMut<'_, State>, (id,): (String,)| {
            let r: Result<shapes::Channel, HostError> =
                community::Host::get_channel(c.data_mut(), id).map(shapes::channel);
            Ok((r,))
        },
    )?;
    inst.func_wrap(
        "list-channels",
        |mut c: StoreContextMut<'_, State>, (): ()| {
            let r: Result<Vec<shapes::Channel>, HostError> =
                community::Host::list_channels(c.data_mut()).map(shapes::channels);
            Ok((r,))
        },
    )?;
    let mut inst = linker.instance(dms_name)?;
    inst.func_wrap(
        "open",
        |mut c: StoreContextMut<'_, State>, (member,): (String,)| {
            let r: Result<shapes::Channel, HostError> =
                dms::Host::open(c.data_mut(), member).map(shapes::channel);
            Ok((r,))
        },
    )?;
    inst.func_wrap("list-open", |mut c: StoreContextMut<'_, State>, (): ()| {
        let r: Result<Vec<shapes::Channel>, HostError> =
            dms::Host::list_open(c.data_mut()).map(shapes::channels);
        Ok((r,))
    })?;
    Ok(())
}
