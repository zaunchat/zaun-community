//! Test bot built against zaun:bot@1.2.0's world `bot-sdk`, for the runtime's guest tests: it
//! exports `event-members` and logs each event with the members the host handed over
//! (`members <kind> <id>:<bot|person>:<name>:<roles>,…`); an event through the world's
//! `on-event` logs `plain <kind>`.

wit_bindgen::generate!({ world: "bot-sdk", path: "../../../wit/1.2.0" });

use exports::zaun::bot::event_members::{Guest as EventMembers, MemberSummary};
use zaun::bot::log;

struct Members;

fn kind(event: &Event) -> &'static str {
    match event {
        Event::Ready(_) => "ready",
        Event::MessageCreated(_) => "message",
        Event::ReactionAdded(_) => "reaction",
        _ => "other",
    }
}

fn shown(m: &MemberSummary) -> String {
    let who = if m.bot_id.is_some() { "bot" } else { "person" };
    format!("{}:{who}:{}:{}", m.member_id, m.display_name, m.role_ids.join("+"))
}

impl EventMembers for Members {
    fn on_event(event: Event, members: Vec<MemberSummary>) {
        let list: Vec<String> = members.iter().map(shown).collect();
        let line = format!("members {} {}", kind(&event), list.join(","));
        log::write(log::Level::Info, line.trim_end());
    }
}

impl Guest for Members {
    fn init(_config: Vec<(String, String)>) -> Registration {
        Registration { commands: Vec::new() }
    }

    fn on_config_change(_config: Vec<(String, String)>) {}

    fn on_event(event: Event) {
        log::write(log::Level::Info, &format!("plain {}", kind(&event)));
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

export!(Members);
