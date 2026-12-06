//! Test bot built against zaun:bot@0.3.0 (echo2 plus a channel's retention, logged on
//! `channel-updated`), for the runtime's guest tests: `/ping` answers
//! `pong` and the caller's voice channel; `/config` the values it has; `/voice` the player's
//! new fields; `/queue` and `/audio` the codes of the 0.2.0 calls; `/edit` edits `m1` to text
//! alone, a component click updates its message to text alone, `/upload` posts a file it
//! uploads, `/quoted` names an attachment id no host accepts, and `/trap` traps. `ready` is
//! logged.

wit_bindgen::generate!({ world: "bot", path: "../../../wit/0.3.0" });

use std::cell::RefCell;

use zaun::bot::types::{
    ApplicationCommand, ChoiceValue, CommandKind, InteractionData, MessageBody, MessageFlags,
    Response,
};
use zaun::bot::messages;
use zaun::bot::voice::{self, LoopMode};
use zaun::bot::{audio, interactions, log};

thread_local! {
    static CONFIG: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
}

struct Echo;

fn text(text: &str) -> MessageBody {
    MessageBody {
        content: Some(text.to_owned()),
        embeds: Vec::new(),
        components: Vec::new(),
        attachments: Vec::new(),
        mentions: None,
        flags: MessageFlags::empty(),
    }
}

fn say(t: &str) -> Response {
    Response::Message(text(t))
}

/// `content` with `attachment`; on a refusal, its code and detail.
fn post(i: &Interaction, content: &str, attachment: String) -> String {
    let body = MessageBody {
        attachments: vec![attachment],
        ..text(content)
    };
    match interactions::respond(&i.interaction_id, &Response::Message(body)) {
        Ok(_) => String::new(),
        Err(e) => format!("{} {}", e.code, e.detail.unwrap_or_default()),
    }
}

fn command(name: &str) -> ApplicationCommand {
    ApplicationCommand {
        kind: CommandKind::ChatInput,
        name: name.to_owned(),
        name_localizations: Vec::new(),
        description: "test".to_owned(),
        description_localizations: Vec::new(),
        options: Vec::new(),
        default_member_permissions: None,
    }
}

fn config_text() -> String {
    CONFIG.with(|c| {
        c.borrow()
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(",")
    })
}

fn code<T>(r: Result<T, zaun::bot::types::HostError>) -> String {
    match r {
        Ok(_) => "ok".to_owned(),
        Err(e) => e.code,
    }
}

impl Guest for Echo {
    fn init(config: Vec<(String, String)>) -> Registration {
        CONFIG.with(|c| *c.borrow_mut() = config);
        Registration { commands: vec![command("ping"), command("upload"), command("quoted")] }
    }

    fn on_config_change(config: Vec<(String, String)>) {
        CONFIG.with(|c| *c.borrow_mut() = config);
        log::write(log::Level::Info, &format!("config {}", config_text()));
    }

    fn on_event(event: Event) {
        match event {
            Event::Ready(r) => log::write(log::Level::Info, &format!("ready {}", r.member_id)),
            Event::ChannelUpdated(c) => {
                let r = c.retention.map(|r| (r.max_age_s, r.max_count));
                log::write(log::Level::Info, &format!("retention {} {r:?}", c.channel_id));
            }
            _ => {}
        }
    }

    fn on_interaction(i: Interaction) {
        if let InteractionData::Component(_) = &i.data {
            let _ = interactions::respond(&i.interaction_id, &Response::UpdateMessage(text("cleared")));
            return;
        }
        let InteractionData::Command(c) = &i.data else { return };
        let text = match c.name.as_str() {
            "ping" => format!("pong {}", i.member.voice_channel.clone().unwrap_or_default()),
            "config" => config_text(),
            "voice" => {
                let s = voice::state();
                let looped = matches!(s.loop_mode, LoopMode::Off);
                format!(
                    "{} {} {} {:?}",
                    s.participants.join("+"),
                    looped,
                    s.position_ms,
                    s.duration_ms
                )
            }
            "queue" => [
                code(voice::shuffle()),
                code(voice::remove(0)),
                code(voice::set_loop(LoopMode::Queue)),
                code(voice::seek(1_000)),
                code(voice::set_volume(300)),
            ]
            .join(" "),
            "audio" => code(audio::open(&audio::StreamOptions {
                format: audio::AudioFormat::Opus,
                low_water_ms: None,
                title: None,
            })),
            "edit" => code(messages::edit(&i.channel_id, "m1", &text("edited"))),
            "upload" => match messages::upload(&i.channel_id, "a.txt", "text/plain", b"hello") {
                Ok(id) => post(&i, "file", id),
                Err(e) => format!("upload {}", e.code),
            },
            "quoted" => post(&i, "file", "\"AAAAAAAAAAAAAAAAAAAAAA\"".to_owned()),
            "trap" => panic!("trap"),
            other => other.to_owned(),
        };
        if text.is_empty() {
            return;
        }
        let _ = interactions::respond(&i.interaction_id, &say(&text));
    }

    fn on_autocomplete(_i: Interaction) -> Vec<Choice> {
        vec![Choice { name: "one".to_owned(), name_localizations: Vec::new(), value: ChoiceValue::Integer(1) }]
    }

    fn on_timer(_id: u64, _tag: String) {}

    fn on_voice_event(event: VoiceEvent) {
        let text = match event {
            VoiceEvent::QueueEnded => "queue ended".to_owned(),
            VoiceEvent::AudioLow(ms) => format!("audio low {ms}"),
            VoiceEvent::AudioClosed => "audio closed".to_owned(),
            _ => return,
        };
        log::write(log::Level::Info, &text);
    }
}

export!(Echo);
