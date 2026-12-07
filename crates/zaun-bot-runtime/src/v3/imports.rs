//! The 0.3.0 imports, defined under their `@0.3.0` names and served by the 0.4.0
//! implementation. 0.4.0 changed no 0.3.0 type, so every argument and result is the 0.4.0
//! Rust type as it is.

use crate::prelude::*;

use wasmtime::StoreContextMut;
use wasmtime::component::Linker;

use crate::bindings::zaun::bot::types::{Activity, ApplicationCommand, MessageBody, Response};
use crate::bindings::zaun::bot::{
    audio, commands, community, dms, http, interactions, log, messages, presence, storage, timers,
    voice,
};
use crate::v1::forward;

/// Adds every 0.3.0 import to `linker`.
pub(crate) fn add_to_linker(linker: &mut Linker<State>) -> wasmtime::Result<()> {
    // `types` declares only types; a bot still imports it as an instance.
    linker.instance("zaun:bot/types@0.3.0")?;
    forward!(linker, "0.3.0", "messages", messages::Host {
        "send" => send(channel: String, body: MessageBody, reply_to: Option<String>);
        "edit" => edit(channel: String, message: String, body: MessageBody);
        "delete" => delete(channel: String, message: String);
        "react" => react(channel: String, message: String, emoji: String);
        "unreact" => unreact(channel: String, message: String, emoji: String);
        "history" => history(channel: String, before: Option<u64>, limit: u32);
        "upload" => upload(channel: String, name: String, mime: String, bytes: Vec<u8>);
        "dm" => dm(member: String, body: MessageBody);
    });
    forward!(linker, "0.3.0", "interactions", interactions::Host {
        "respond" => respond(id: String, response: Response);
        "followup" => followup(id: String, body: MessageBody);
        "edit-original" => edit_original(id: String, body: MessageBody);
        "delete-original" => delete_original(id: String);
    });
    forward!(linker, "0.3.0", "commands", commands::Host {
        "set" => set(list: Vec<ApplicationCommand>);
    });
    channels(linker)?;
    forward!(linker, "0.3.0", "storage", storage::Host {
        "get" => get(key: String);
        "set" => set(key: String, value: Vec<u8>);
        "delete" => delete(key: String);
        "list-keys" => list_keys(prefix: String, after: Option<String>, limit: u32);
    });
    forward!(linker, "0.3.0", "http", http::Host {
        "fetch" => fetch(req: http::Request);
    });
    forward!(linker, "0.3.0", "timers", timers::Host {
        "after" => after(ms: u64, tag: String);
        "every" => every(ms: u64, tag: String);
        #[unit] "cancel" => cancel(id: u64);
    });
    forward!(linker, "0.3.0", "voice", voice::Host {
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
    forward!(linker, "0.3.0", "audio", audio::Host {
        "open" => open(options: audio::StreamOptions);
        "write-opus" => write_opus(packets: Vec<Vec<u8>>);
        "write-pcm" => write_pcm(samples: Vec<i16>);
        "buffered-ms" => buffered_ms();
        "clear" => clear();
        #[unit] "close" => close(drain: bool);
    });
    forward!(linker, "0.3.0", "log", log::Host {
        #[unit] "write" => write(level: log::Level, message: String);
    });
    forward!(linker, "0.3.0", "presence", presence::Host {
        #[unit] "set" => set(status: presence::Status, activity: Option<Activity>);
        "set-status-text" => set_status_text(
            text: Option<String>, emoji: Option<String>, expires_at: Option<u64>
        );
    });
    Ok(())
}

/// `community` and `dms`, channels as they are.
fn channels(linker: &mut Linker<State>) -> wasmtime::Result<()> {
    forward!(linker, "0.3.0", "community", community::Host {
        "get-member" => get_member(id: String);
        "list-members" => list_members(after: Option<String>, limit: u32);
        "get-channel" => get_channel(id: String);
        "list-channels" => list_channels();
        "get-role" => get_role(id: String);
        "list-roles" => list_roles();
        "add-role" => add_role(member: String, role: String);
        "remove-role" => remove_role(member: String, role: String);
        "timeout" => timeout(member: String, until: Option<u64>, reason: Option<String>);
        "kick" => kick(member: String, reason: Option<String>);
    });
    forward!(linker, "0.3.0", "dms", dms::Host {
        "open" => open(member: String);
        "list-open" => list_open();
        "close" => close(channel: String);
    });
    Ok(())
}
