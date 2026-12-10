//! The soak test's recorder bot (zaun:bot@1.0.0): it does nothing but log one line per event it
//! gets, so the soak can check that a hosted bot receives each event at most once, also across
//! host restarts, crashes and updates (no history replayed as new events).
//!
//! Lines (`rec <kind> <key...>`):
//! - `rec ready <member>`
//! - `rec mc <channel> <seq> <message> <created_at>`: message.created
//! - `rec mu <message> <edited_at>`: message.updated
//! - `rec md <message>`: message.deleted; `rec mbd <message>` once per bulk-deleted message
//! - `rec ra|rr <message> <member> <emoji>`: reaction added / removed
//! - `rec mj|ml <member>`: member joined / left
//! - `rec cc|cd <channel>`: channel created / deleted
//!
//! Each line is also counted in the bot's storage (key: the line without `rec `, value: how
//! many times it came, in decimal), which the soak reads from the store's SQLite file: unlike
//! the host's in-memory log lines, the counts survive a crash of the host.

wit_bindgen::generate!({ world: "bot", path: "../../../../zaun-bot-runtime/wit/1.0.0" });

use zaun::bot::{log, storage};

struct Recorder;

/// Adds one to `key`'s count (the guest runs one call at a time, so get-then-set is atomic).
fn count(key: &str) {
    let n = storage::get(key)
        .ok()
        .flatten()
        .and_then(|v| String::from_utf8(v).ok())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    if let Err(e) = storage::set(key, (n + 1).to_string().as_bytes()) {
        log::write(log::Level::Warn, &format!("rec storage {} {key}", e.code));
    }
}

fn line(event: Event) -> Vec<String> {
    match event {
        Event::Ready(r) => vec![format!("ready {}", r.member_id)],
        Event::MessageCreated(m) => {
            let m = m.message;
            vec![format!(
                "mc {} {} {} {}",
                m.channel_id, m.sequence, m.message_id, m.created_at
            )]
        }
        Event::MessageUpdated(u) => vec![format!(
            "mu {} {}",
            u.message.message_id,
            u.message.edited_at.unwrap_or_default()
        )],
        Event::MessageDeleted(d) => vec![format!("md {}", d.message_id)],
        Event::MessagesBulkDeleted(d) => d
            .message_ids
            .iter()
            .map(|id| format!("mbd {id}"))
            .collect(),
        Event::ReactionAdded(r) => vec![format!("ra {} {} {}", r.message_id, r.member_id, r.emoji)],
        Event::ReactionRemoved(r) => {
            vec![format!("rr {} {} {}", r.message_id, r.member_id, r.emoji)]
        }
        Event::MemberJoined(m) => vec![format!("mj {}", m.member_id)],
        Event::MemberLeft(id) => vec![format!("ml {id}")],
        Event::ChannelCreated(c) => vec![format!("cc {}", c.channel_id)],
        Event::ChannelDeleted(id) => vec![format!("cd {id}")],
        _ => Vec::new(),
    }
}

impl Guest for Recorder {
    fn init(_config: Vec<(String, String)>) -> Registration {
        Registration {
            commands: Vec::new(),
        }
    }

    fn on_config_change(_config: Vec<(String, String)>) {}

    fn on_event(event: Event) {
        for l in line(event) {
            log::write(log::Level::Info, &format!("rec {l}"));
            // `mc` keys by message only: a replayed event is the same message again.
            let key = match l.split_whitespace().collect::<Vec<_>>().as_slice() {
                ["mc", _, _, message, _] => format!("mc {message}"),
                _ => l.clone(),
            };
            count(&key);
        }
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

export!(Recorder);
