//! The 0.6.0 guest (`tests/guests/echo6`, a pinner driven by messages): `pin` and `unpin`
//! send `message.pin` and `message.unpin` on the message's channel, a refusal reaches the bot
//! with its code and reason, and `pins` pages `channel.pins` by `pinned_at` to an empty page.
//! The 0.5.0 guest still runs beside it (`guest_v5`).

use std::sync::{Arc, OnceLock};

use serde_json::{Value, json};
use zaun_bot_runtime::{BotInput, Capabilities, Grants, HostLink, Limits, RuntimeReport};

use super::{Bot, Sent, build, enabled};

/// The 0.6.0 guest.
fn guest_v6() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| build("echo6"))
}

/// The engine's answers a pinner needs: a channel at its limit refuses a pin, and the
/// channel's two pins come a page of one at a time. Each command is kept as
/// `{channel, body}`.
struct PinLink(Sent);

fn pin(at: u64, by: &str, id: &str) -> Value {
    json!({"pinned_at": at, "pinned_by": by,
        "message": {"message_id": id, "author_id": "OWNER", "content": "hi", "pinned": true}})
}

impl HostLink for PinLink {
    fn command(&self, kind: &str, channel: Option<&str>, body: String) -> Result<String, String> {
        let body: Value = serde_json::from_str(&body).unwrap();
        let entry = json!({"channel": channel, "body": body});
        self.0.lock().unwrap().push((kind.to_owned(), entry));
        let answer = match kind {
            "message.pin" if body["message_id"] == "full" => {
                return Err(
                    json!({"code": "CONFLICT", "message": "x", "reason": "limit_reached"})
                        .to_string(),
                );
            }
            "channel.pins" => match body["before"].as_u64() {
                None => json!({"pins": [pin(20, "OWNER", "m2")], "has_more": true}),
                Some(20) => json!({"pins": [pin(10, "BOT", "m1")], "has_more": false}),
                Some(_) => json!({"pins": [], "has_more": false}),
            },
            _ => json!({}),
        };
        Ok(answer.to_string())
    }

    fn upload(&self, _: &str, _: &str, _: &str, _: Vec<u8>) -> Result<String, String> {
        Err(r#"{"code":"UNSUPPORTED_FEATURE"}"#.to_owned())
    }
}

fn start_v6() -> Bot {
    let dir = tempfile::tempdir().unwrap();
    let runtime = zaun_bot_runtime::Runtime::start(zaun_bot_runtime::RuntimeConfig {
        cache_dir: None,
        storage_dir: dir.path().to_path_buf(),
        ..zaun_bot_runtime::RuntimeConfig::default()
    })
    .unwrap();
    let sent: Sent = Arc::default();
    let grants = Grants {
        permissions: 0,
        capabilities: Capabilities {
            message_content: true,
            ..Capabilities::default()
        },
    };
    let limits = Limits {
        cpu_ms_per_call: 4_000,
        ..Limits::default()
    };
    runtime
        .load(
            "bot1",
            guest_v6(),
            grants,
            limits,
            Box::new(PinLink(Arc::clone(&sent))),
            Vec::new(),
        )
        .unwrap();
    Bot {
        runtime,
        sent,
        _dir: dir,
    }
}

fn event(kind: &str, extra: Value, body: Value) -> BotInput {
    let mut v = json!({"type": kind, "body": body});
    if let (Some(o), Some(e)) = (v.as_object_mut(), extra.as_object()) {
        o.extend(e.clone());
    }
    BotInput::Event(v.to_string())
}

/// The owner's message `text` in `c1`.
fn said(text: &str) -> BotInput {
    event(
        "message.created",
        json!({"channel_id": "c1", "sequence": 1, "timestamp": 2}),
        json!({"message_id": "m9", "author_id": "OWNER", "content": text}),
    )
}

fn logs(bot: &Bot, line: &str) {
    bot.wait_report(|r| matches!(r, RuntimeReport::Log { line: l, .. } if l == line));
}

#[test]
fn a_0_6_0_guest_pins_unpins_and_lists_pins() {
    if !enabled() {
        return;
    }
    let bot = start_v6();
    let ready = json!({"bot_id": "bot1", "member_id": "BOT", "community_id": "C"});
    bot.runtime
        .deliver("bot1", event("bot.ready", json!({}), ready))
        .unwrap();
    logs(&bot, "ready BOT");

    bot.runtime.deliver("bot1", said("BOT pin m1")).unwrap();
    logs(&bot, "pin ok");
    let pin = bot.wait_sent(|k, _| k == "message.pin");
    assert_eq!(pin, json!({"channel": "c1", "body": {"message_id": "m1"}}));
    bot.runtime.deliver("bot1", said("BOT unpin m1")).unwrap();
    logs(&bot, "unpin ok");
    let unpin = bot.wait_sent(|k, _| k == "message.unpin");
    assert_eq!(
        unpin,
        json!({"channel": "c1", "body": {"message_id": "m1"}})
    );
    // The engine's refusal reaches the bot with its code and reason.
    bot.runtime.deliver("bot1", said("BOT pin full")).unwrap();
    logs(&bot, "pin CONFLICT limit_reached");

    bot.runtime.deliver("bot1", said("BOT pins")).unwrap();
    logs(&bot, "pins ok m2@20:OWNER,m1@10:BOT");
    let pages: Vec<Value> = bot
        .sent
        .lock()
        .unwrap()
        .iter()
        .filter(|(k, _)| k == "channel.pins")
        .map(|(_, v)| v.clone())
        .collect();
    assert_eq!(
        pages,
        [
            json!({"channel": "c1", "body": {"limit": 1}}),
            json!({"channel": "c1", "body": {"limit": 1, "before": 20}}),
            json!({"channel": "c1", "body": {"limit": 1, "before": 10}}),
        ]
    );
}
