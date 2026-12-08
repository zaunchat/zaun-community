//! The 0.5.0 guest (`tests/guests/echo5`, a moderator driven by messages): each new import
//! sends its protocol command, each new event reaches it typed, and older guests given the
//! same events still run (they get them as `other`, and no `before`).

use std::sync::{Arc, OnceLock};

use serde_json::{Value, json};
use zaun_bot_runtime::{BotInput, Capabilities, Grants, HostLink, Limits, RuntimeReport};

use super::{Bot, Sent, build, enabled, guest, guest_v2, guest_v3, retention_event, start_with};

/// The 0.4.0 guest (a word filter that reviews posts).
fn guest_v4() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| build("review"))
}

/// The 0.5.0 guest.
fn guest_v5() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| build("echo5"))
}

/// The engine's answers a moderator needs; `member.unban` is refused as S4 refuses a ban
/// made at the bot's own position.
struct ModLink(Sent);

impl HostLink for ModLink {
    fn command(&self, kind: &str, _channel: Option<&str>, body: String) -> Result<String, String> {
        let body: Value = serde_json::from_str(&body).unwrap();
        self.0.lock().unwrap().push((kind.to_owned(), body.clone()));
        let answer = match kind {
            "member.unban" => {
                return Err(
                    json!({"code": "FORBIDDEN", "message": "x", "reason": "hierarchy"}).to_string(),
                );
            }
            "message.history" => json!({"messages": [
                {"message_id": "s1", "author_id": "SPAMMER", "content": "buy"},
                {"message_id": "o1", "author_id": "OWNER", "content": "hi"},
                {"message_id": "s2", "author_id": "SPAMMER", "content": "buy now"}]}),
            "message.bulk_delete" => json!({"message_ids": body["message_ids"], "sequence": 9}),
            "audit.list" => json!({"entries": [{"audit_id": "A1", "actor_id": "BOT",
                "action": "member.ban", "target": {"t": "member", "c": "M"}, "at": 1,
                "changes": []}], "has_more": false}),
            "sync.snapshot" if body["part"] == "roles" && body.get("after").is_none() => {
                json!({"as_of_member_seq": 1, "next": "R2",
                    "items": [{"role_id": "R1", "name": "@everyone", "position": 0}]})
            }
            "sync.snapshot" if body["part"] == "roles" => json!({"as_of_member_seq": 1,
                "items": [{"role_id": "R2", "name": "mods", "position": 1}]}),
            "sync.snapshot" => json!({"as_of_member_seq": 1, "items": [{"channel_id": "c1",
                "name": "general", "kind": {"t": "text"}, "position": 0}]}),
            _ => json!({}),
        };
        Ok(answer.to_string())
    }

    fn upload(&self, _: &str, _: &str, _: &str, _: Vec<u8>) -> Result<String, String> {
        Err(r#"{"code":"UNSUPPORTED_FEATURE"}"#.to_owned())
    }
}

fn start_v5() -> Bot {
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
            members: true,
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
            guest_v5(),
            grants,
            limits,
            Box::new(ModLink(Arc::clone(&sent))),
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

/// Waits for the log line `line`.
fn logs(bot: &Bot, line: &str) {
    bot.wait_report(|r| matches!(r, RuntimeReport::Log { line: l, .. } if l == line));
}

/// The events 0.5.0 added, plus an edit with its text before.
fn new_events() -> Vec<BotInput> {
    vec![
        event(
            "member.banned",
            json!({"actor_id": "MOD"}),
            json!({"member_id": "M", "reason": "spam"}),
        ),
        event(
            "member.unbanned",
            json!({"actor_id": "OWNER"}),
            json!({"member_id": "M"}),
        ),
        event(
            "message.updated",
            json!({"channel_id": "c1", "sequence": 2, "timestamp": 3}),
            json!({"message_id": "m1", "content": "fixed", "before": "typo", "edited_at": 3}),
        ),
        event(
            "voice.joined",
            json!({}),
            json!({"channel_id": "vc1", "participant": {"member_id": "M", "voice_session": "S",
                "self_mute": true, "self_deaf": false, "server_mute": false,
                "server_deaf": false, "can_speak": true}}),
        ),
        event(
            "voice.left",
            json!({}),
            json!({"channel_id": "vc1", "member_id": "M", "voice_session": "S",
                "reason": "left"}),
        ),
        event(
            "invite.created",
            json!({"actor_id": "OWNER"}),
            json!({"invite_id": "I", "max_uses": 3}),
        ),
        event(
            "invite.used",
            json!({}),
            json!({"invite_id": "I", "member_id": "N"}),
        ),
        event(
            "member.updated",
            json!({}),
            json!({"member_id": "M", "display_name": "m", "role_ids": [], "joined_at": 1,
                "status_text": "away"}),
        ),
    ]
}

#[test]
fn a_0_5_0_guest_moderates_and_hears_the_new_events() {
    if !enabled() {
        return;
    }
    let bot = start_v5();
    let ready = json!({"bot_id": "bot1", "member_id": "BOT", "community_id": "C"});
    bot.runtime
        .deliver("bot1", event("bot.ready", json!({}), ready))
        .unwrap();
    logs(&bot, "ready BOT");

    bot.runtime.deliver("bot1", said("BOT ban M")).unwrap();
    logs(&bot, "ban ok");
    let ban = bot.wait_sent(|k, _| k == "member.ban");
    assert_eq!(
        ban,
        json!({"member_id": "M", "reason": "spam", "delete_messages_s": 60})
    );
    bot.runtime.deliver("bot1", said("BOT unban M")).unwrap();
    logs(&bot, "unban FORBIDDEN hierarchy");
    let unban = bot.wait_sent(|k, _| k == "member.unban");
    assert_eq!(unban, json!({"member_id": "M", "reason": "appeal"}));
    bot.runtime.deliver("bot1", said("BOT name M")).unwrap();
    logs(&bot, "name ok");
    let name = bot.wait_sent(|k, _| k == "member.update");
    assert_eq!(name, json!({"member_id": "M", "display_name": "Renamed"}));
    // History, then one bulk delete of that author's messages.
    bot.runtime
        .deliver("bot1", said("BOT purge SPAMMER"))
        .unwrap();
    logs(&bot, "purge ok 2");
    let bulk = bot.wait_sent(|k, _| k == "message.bulk_delete");
    assert_eq!(bulk["message_ids"], json!(["s1", "s2"]));
    bot.runtime.deliver("bot1", said("BOT audit")).unwrap();
    logs(&bot, "audit ok member.ban:BOT");
    let audit = bot.wait_sent(|k, _| k == "audit.list");
    assert_eq!(audit, json!({"limit": 10, "action": "member.ban"}));
    // Roles and channels page through `sync.snapshot`.
    bot.runtime.deliver("bot1", said("BOT roles")).unwrap();
    logs(&bot, "roles ok 2");
    bot.runtime.deliver("bot1", said("BOT channels")).unwrap();
    logs(&bot, "channels ok 1");

    for e in new_events() {
        bot.runtime.deliver("bot1", e).unwrap();
    }
    for line in [
        "banned M by MOD spam",
        "unbanned M by OWNER",
        "updated m1 before=typo after=fixed",
        "voice M vc1 mute=true",
        "voice M - mute=false",
        "invite I by OWNER",
        "invite used I by N",
        "member M status=away",
    ] {
        logs(&bot, line);
    }
}

#[test]
fn older_guests_get_the_new_events_as_before() {
    if !enabled() {
        return;
    }
    let limits = Limits {
        cpu_ms_per_call: 4_000,
        ..Limits::default()
    };
    for bytes in [guest_v4(), guest_v3(), guest_v2(), guest()] {
        let old = start_with(bytes, Capabilities::default(), limits, Vec::new());
        old.wait_report(|r| matches!(r, RuntimeReport::Started { .. }));
        for e in new_events() {
            old.runtime.deliver("bot1", e).unwrap();
        }
        // Still running: the next event is handled, nothing trapped.
        old.runtime.deliver("bot1", retention_event()).unwrap();
        let rx = old.runtime.reports();
        let mut trapped = false;
        while let Ok(r) = rx.recv_timeout(std::time::Duration::from_millis(1_500)) {
            trapped |= matches!(
                r,
                RuntimeReport::Trapped { .. } | RuntimeReport::Disabled { .. }
            );
        }
        assert!(!trapped);
    }
}
