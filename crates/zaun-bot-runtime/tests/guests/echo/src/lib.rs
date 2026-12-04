//! Test bot for the runtime's guest tests. `/ping` answers `pong`; other command names
//! exercise the sandbox: `fs` (no files), `spin` (CPU deadline), `slow` (auto-defer),
//! `oom` (memory limit), `store` (storage), `fetch` (network grant), `timer`.

wit_bindgen::generate!({ world: "bot", path: "../../../wit/0.1.0" });

use zaun::bot::types::{
    ApplicationCommand, ChoiceValue, CommandKind, InteractionData, MessageBody, MessageFlags,
    Response,
};
use zaun::bot::{http, interactions, log, storage, timers};

struct Echo;

fn say(text: &str) -> Response {
    Response::Message(MessageBody {
        content: Some(text.to_owned()),
        embeds: Vec::new(),
        components: Vec::new(),
        attachments: Vec::new(),
        mentions: None,
        flags: MessageFlags::empty(),
    })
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

impl Guest for Echo {
    fn init(_config: Vec<(String, String)>) -> Registration {
        Registration { commands: vec![command("ping")] }
    }

    fn on_event(event: Event) {
        if let Event::MessageCreated(m) = event {
            log::write(log::Level::Info, &format!("saw {} (dm: {})", m.message.content, m.is_dm));
        }
    }

    fn on_interaction(i: Interaction) {
        let InteractionData::Command(c) = &i.data else { return };
        let id = &i.interaction_id;
        let text = match c.name.as_str() {
            "ping" => "pong".to_owned(),
            "fs" => match std::fs::read("/etc/passwd") {
                Ok(_) => "read".to_owned(),
                Err(_) => "denied".to_owned(),
            },
            "spin" => loop {
                core::hint::black_box(0);
            },
            // Quick host calls whose time counts as waiting, forever: the wall cap stops it.
            "hammer" => loop {
                let _ = interactions::delete_original("x");
            },
            "slow" => {
                let start = std::time::Instant::now();
                while start.elapsed().as_millis() < 2_800 {
                    core::hint::black_box(0);
                }
                "late".to_owned()
            }
            "oom" => {
                let v = core::hint::black_box(vec![1u8; core::hint::black_box(256 << 20)]);
                format!("{}", v[v.len() - 1])
            }
            "store" => {
                let ok = storage::set("k", b"v").is_ok();
                let got = storage::get("k").ok().flatten();
                format!("{ok}:{}", got.map(|v| v.len()).unwrap_or(0))
            }
            "fetch" => {
                let req = http::Request {
                    method: "GET".to_owned(),
                    url: "https://example.org/".to_owned(),
                    headers: Vec::new(),
                    body: None,
                    timeout_ms: None,
                };
                match http::fetch(&req) {
                    Err(http::HttpError::NotGranted(_)) => "not-granted".to_owned(),
                    Err(_) => "error".to_owned(),
                    Ok(_) => "fetched".to_owned(),
                }
            }
            "timer" => match timers::after(10, "t") {
                Ok(_) => "scheduled".to_owned(),
                Err(e) => e.code,
            },
            // Without the `voice` capability the runtime refuses before the host sees it.
            "voice" => match zaun::bot::voice::join("AAAAAAAAAAAAAAAAAAAAAA") {
                Ok(()) => "joined".to_owned(),
                Err(e) => e.code,
            },
            other => other.to_owned(),
        };
        let _ = interactions::respond(id, &say(&text));
    }

    fn on_autocomplete(_i: Interaction) -> Vec<Choice> {
        vec![Choice { name: "one".to_owned(), name_localizations: Vec::new(), value: ChoiceValue::Integer(1) }]
    }

    fn on_timer(_id: u64, tag: String) {
        log::write(log::Level::Info, &format!("timer {tag}"));
    }

    fn on_voice_event(event: zaun::bot::voice::VoiceEvent) {
        if let zaun::bot::voice::VoiceEvent::TrackStart(title) = event {
            log::write(log::Level::Info, &format!("track {}", title.unwrap_or_default()));
        }
    }
}

export!(Echo);
