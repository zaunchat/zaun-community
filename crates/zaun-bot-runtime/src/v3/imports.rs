//! The 0.3.0 and 0.4.0 imports, defined under their `@0.3.0` or `@0.4.0` names and served by
//! the current implementation. Later versions changed no 0.3.0 type but `member` (custom status
//! added in 0.5.0), so every argument and result is the current Rust type as it is, except the
//! members `get-member` and `list-members` return ([`crate::v4::old_members`]).

/// Adds every import `$version` shares with 0.3.0 to `$linker`: all of 0.3.0's and 0.4.0's
/// (which have the same imports) but `get-member` and `list-members`, whose members changed
/// shape in 0.5.0; 0.5.0 adds those and its own new functions ([`crate::v5`]).
macro_rules! imports_at {
    ($linker:expr, $version:literal) => {{
        use wasmtime::StoreContextMut;

        use crate::bindings::zaun::bot::types::{
            Activity, ApplicationCommand, MessageBody, Response,
        };
        use crate::bindings::zaun::bot::{
            audio, commands, community, dms, http, interactions, log, messages, presence,
            storage, timers, voice,
        };
        use crate::state::State;
        use crate::v1::forward;

        let linker: &mut wasmtime::component::Linker<State> = $linker;
        // `types` declares only types; a bot still imports it as an instance.
        linker.instance(concat!("zaun:bot/types@", $version))?;
        forward!(linker, $version, "messages", messages::Host {
            "send" => send(channel: String, body: MessageBody, reply_to: Option<String>);
            "edit" => edit(channel: String, message: String, body: MessageBody);
            "delete" => delete(channel: String, message: String);
            "react" => react(channel: String, message: String, emoji: String);
            "unreact" => unreact(channel: String, message: String, emoji: String);
            "history" => history(channel: String, before: Option<u64>, limit: u32);
            "upload" => upload(channel: String, name: String, mime: String, bytes: Vec<u8>);
            "dm" => dm(member: String, body: MessageBody);
        });
        forward!(linker, $version, "interactions", interactions::Host {
            "respond" => respond(id: String, response: Response);
            "followup" => followup(id: String, body: MessageBody);
            "edit-original" => edit_original(id: String, body: MessageBody);
            "delete-original" => delete_original(id: String);
        });
        forward!(linker, $version, "commands", commands::Host {
            "set" => set(list: Vec<ApplicationCommand>);
        });
        forward!(linker, $version, "storage", storage::Host {
            "get" => get(key: String);
            "set" => set(key: String, value: Vec<u8>);
            "delete" => delete(key: String);
            "list-keys" => list_keys(prefix: String, after: Option<String>, limit: u32);
        });
        forward!(linker, $version, "http", http::Host {
            "fetch" => fetch(req: http::Request);
        });
        forward!(linker, $version, "timers", timers::Host {
            "after" => after(ms: u64, tag: String);
            "every" => every(ms: u64, tag: String);
            #[unit] "cancel" => cancel(id: u64);
        });
        forward!(linker, $version, "voice", voice::Host {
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
        forward!(linker, $version, "audio", audio::Host {
            "open" => open(options: audio::StreamOptions);
            "write-opus" => write_opus(packets: Vec<Vec<u8>>);
            "write-pcm" => write_pcm(samples: Vec<i16>);
            "buffered-ms" => buffered_ms();
            "clear" => clear();
            #[unit] "close" => close(drain: bool);
        });
        forward!(linker, $version, "log", log::Host {
            #[unit] "write" => write(level: log::Level, message: String);
        });
        forward!(linker, $version, "presence", presence::Host {
            #[unit] "set" => set(status: presence::Status, activity: Option<Activity>);
            "set-status-text" => set_status_text(
                text: Option<String>, emoji: Option<String>, expires_at: Option<u64>
            );
        });
        forward!(linker, $version, "community", community::Host {
            "get-channel" => get_channel(id: String);
            "list-channels" => list_channels();
            "get-role" => get_role(id: String);
            "list-roles" => list_roles();
            "add-role" => add_role(member: String, role: String);
            "remove-role" => remove_role(member: String, role: String);
            "timeout" => timeout(member: String, until: Option<u64>, reason: Option<String>);
            "kick" => kick(member: String, reason: Option<String>);
        });
        forward!(linker, $version, "dms", dms::Host {
            "open" => open(member: String);
            "list-open" => list_open();
            "close" => close(channel: String);
        });
    }};
}
pub(crate) use imports_at;

/// Adds every 0.3.0 import to `linker`.
pub(crate) fn add_to_linker(
    linker: &mut wasmtime::component::Linker<crate::state::State>,
) -> wasmtime::Result<()> {
    imports_at!(linker, "0.3.0");
    crate::v4::old_members(linker, "zaun:bot/community@0.3.0")
}
