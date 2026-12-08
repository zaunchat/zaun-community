//! Test bot for the runtime's guest tests. `/ping` answers `pong`; other command names
//! exercise the sandbox: `fs` (no files), `spin` (CPU deadline), `slow` (auto-defer),
//! `oom` (memory limit), `store` (storage), `fetch` (network grant), `timer`; `secret`
//! answers `slow`ly and ephemerally; `tally` answers how often it ran, kept in storage. A click on a component `slow` answers late with a
//! message.

wit_bindgen::generate!({ world: "bot", path: "../../../wit/0.1.0" });

use zaun::bot::types::{
    ApplicationCommand, ChoiceValue, CommandKind, InteractionData, MessageBody, MessageFlags,
    Response,
};
use zaun::bot::{http, interactions, log, storage, timers};

struct Echo;

fn say(text: &str) -> Response {
    say_with(text, MessageFlags::empty())
}

fn say_with(text: &str, flags: MessageFlags) -> Response {
    Response::Message(MessageBody {
        content: Some(text.to_owned()),
        embeds: Vec::new(),
        components: Vec::new(),
        attachments: Vec::new(),
        mentions: None,
        flags,
    })
}

/// Runs for 2.8 s, past the runtime's auto-defer.
fn busy() {
    let start = std::time::Instant::now();
    while start.elapsed().as_millis() < 2_800 {
        core::hint::black_box(0);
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

impl Guest for Echo {
    fn init(_config: Vec<(String, String)>) -> Registration {
        Registration {
            commands: vec![command("ping"), command("slow"), command("secret"), command("tally")],
        }
    }

    fn on_event(event: Event) {
        if let Event::MessageCreated(m) = event {
            log::write(log::Level::Info, &format!("saw {} (dm: {})", m.message.content, m.is_dm));
        }
    }

    fn on_interaction(i: Interaction) {
        let id = &i.interaction_id;
        if let InteractionData::Component(c) = &i.data {
            if c.custom_id == "slow" {
                busy();
                let _ = interactions::respond(id, &say("clicked"));
            }
            return;
        }
        let InteractionData::Command(c) = &i.data else { return };
        if c.name == "secret" {
            busy();
            let _ = interactions::respond(id, &say_with("hush", MessageFlags::EPHEMERAL));
            return;
        }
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
                busy();
                "late".to_owned()
            }
            "oom" => {
                let v = core::hint::black_box(vec![1u8; core::hint::black_box(256 << 20)]);
                format!("{}", v[v.len() - 1])
            }
            "tally" => {
                let seen = storage::get("tally").ok().flatten();
                let seen = seen.and_then(|v| String::from_utf8(v).ok());
                let n = seen.and_then(|s| s.parse::<u64>().ok()).unwrap_or(0) + 1;
                let _ = storage::set("tally", n.to_string().as_bytes());
                n.to_string()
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
