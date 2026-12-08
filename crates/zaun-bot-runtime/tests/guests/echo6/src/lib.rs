//! Test bot built against zaun:bot@0.6.0, a pinner driven by messages, for the runtime's guest
//! tests and zaun-host's end-to-end test. A message `<its member id> <command> [arg]` runs one
//! command, logs its outcome (`<command> ok …` or `<command> <code> <detail>`) and says it in
//! the channel: `pin <message>`, `unpin <message>`, and `pins` (the channel's pins as
//! `<message>@<pinned-at>:<pinned-by>`, newest first, read a page of one at a time to the end).

wit_bindgen::generate!({ world: "bot", path: "../../../wit/0.6.0" });

use std::cell::RefCell;

use zaun::bot::types::{HostError, MessageBody, MessageFlags};
use zaun::bot::{log, messages};

thread_local! {
    static ME: RefCell<String> = const { RefCell::new(String::new()) };
}

struct Echo6;

fn text(t: &str) -> MessageBody {
    MessageBody {
        content: Some(t.to_owned()),
        embeds: Vec::new(),
        components: Vec::new(),
        attachments: Vec::new(),
        mentions: None,
        flags: MessageFlags::empty(),
    }
}

fn outcome<T>(name: &str, r: Result<T, HostError>, ok: impl FnOnce(T) -> String) -> String {
    match r {
        Ok(v) => format!("{name} ok {}", ok(v)).trim_end().to_owned(),
        Err(e) => format!("{name} {} {}", e.code, e.detail.unwrap_or_default())
            .trim_end()
            .to_owned(),
    }
}

/// Every pin of `channel`, one per page, paged by `pinned-at` until an empty page.
fn all_pins(channel: &str) -> Result<Vec<String>, HostError> {
    let mut out = Vec::new();
    let mut before = None;
    loop {
        let page = messages::pins(channel, before, 1)?;
        let Some(last) = page.last() else {
            return Ok(out);
        };
        before = Some(last.pinned_at);
        out.extend(
            page.iter()
                .map(|p| format!("{}@{}:{}", p.message.message_id, p.pinned_at, p.pinned_by)),
        );
        if out.len() > 300 {
            return Ok(out);
        }
    }
}

fn run(channel: &str, command: &str, arg: &str) -> String {
    match command {
        "pin" => outcome("pin", messages::pin(channel, arg), |()| String::new()),
        "unpin" => outcome("unpin", messages::unpin(channel, arg), |()| String::new()),
        "pins" => outcome("pins", all_pins(channel), |list| list.join(",")),
        other => format!("{other} unknown"),
    }
}

impl Guest for Echo6 {
    fn init(_config: Vec<(String, String)>) -> Registration {
        Registration {
            commands: Vec::new(),
        }
    }

    fn on_config_change(_config: Vec<(String, String)>) {}

    fn on_event(event: Event) {
        let line = match event {
            Event::Ready(r) => {
                ME.with(|m| *m.borrow_mut() = r.member_id.clone());
                format!("ready {}", r.member_id)
            }
            Event::MessageCreated(m) => {
                let me = ME.with(|m| m.borrow().clone());
                let mut words = m.message.content.split_whitespace();
                if me.is_empty() || words.next() != Some(me.as_str()) {
                    return;
                }
                let command = words.next().unwrap_or_default();
                let line = run(
                    &m.message.channel_id,
                    command,
                    words.next().unwrap_or_default(),
                );
                let _ = messages::send(&m.message.channel_id, &text(&line), None);
                line
            }
            _ => return,
        };
        log::write(log::Level::Info, &line);
    }

    fn on_interaction(_i: Interaction) {}

    fn on_autocomplete(_i: Interaction) -> Vec<Choice> {
        Vec::new()
    }

    fn on_timer(_id: u64, _tag: String) {}

    fn on_voice_event(_event: VoiceEvent) {}

    fn on_review(_item: ReviewItem) -> Verdict {
        Verdict::Allow
    }
}

export!(Echo6);
