//! The 1.0.0 guest (`tests/guests/channels`, a channel manager driven by messages): each
//! `channels` import is the protocol command on the bot's connection with the channel on the
//! envelope, permission bits as decimal strings and override targets as `{t, c}`; `overrides`
//! reads the snapshot's channel; a refusal reaches the bot with its code and reason.

use std::sync::{Arc, OnceLock};

use serde_json::{Value, json};
use zaun_bot_runtime::{BotInput, Capabilities, Grants, HostLink, Limits, RuntimeReport};

use super::{Bot, Sent, build, enabled};

/// The 1.0.0 guest.
fn guest_channels() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| build("channels"))
}

/// The engine's answers a channel manager needs: the channel created or edited, one channel
/// in the snapshot with two overrides, and a refusal to delete `kept`. Each command is kept
/// as `{channel, body}`.
struct ChannelLink(Sent);

impl HostLink for ChannelLink {
    fn command(&self, kind: &str, channel: Option<&str>, body: String) -> Result<String, String> {
        let body: Value = serde_json::from_str(&body).unwrap();
        let entry = json!({"channel": channel, "body": body});
        self.0.lock().unwrap().push((kind.to_owned(), entry));
        let answer = match kind {
            "channel.create" => {
                json!({"channel_id": "new1", "name": body["name"], "kind": "text", "position": 3})
            }
            "channel.update" => json!({
                "channel_id": channel, "kind": "text", "position": 0,
                "name": body.get("name").cloned().unwrap_or_else(|| json!("t")),
            }),
            "channel.delete" if channel == Some("kept") => {
                return Err(
                    json!({"code": "FORBIDDEN", "message": "x", "reason": "hierarchy"}).to_string(),
                );
            }
            "sync.snapshot" => json!({"items": [{
                "channel_id": "c1", "name": "t", "kind": "text", "position": 0,
                "overrides": [
                    {"target": {"t": "role", "c": "AAAAAAAAAAAAAAAAAAAAAA"}, "allow": "0", "deny": "1"},
                    {"target": {"t": "member", "c": "M1"}, "allow": "65537", "deny": "0"},
                ],
            }], "next": null}),
            _ => json!({}),
        };
        Ok(answer.to_string())
    }

    fn upload(&self, _: &str, _: &str, _: &str, _: Vec<u8>) -> Result<String, String> {
        Err(r#"{"code":"UNSUPPORTED_FEATURE"}"#.to_owned())
    }
}

fn start_channels() -> Bot {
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
            guest_channels(),
            grants,
            limits,
            Box::new(ChannelLink(Arc::clone(&sent))),
            Vec::new(),
        )
        .unwrap();
    Bot {
        runtime,
        sent,
        _dir: dir,
    }
}

/// The owner's message `text` in `c1`.
fn said(text: &str) -> BotInput {
    let v = json!({"type": "message.created", "channel_id": "c1", "sequence": 1,
        "timestamp": 2, "body": {"message_id": "m9", "author_id": "OWNER", "content": text}});
    BotInput::Event(v.to_string())
}

fn logs(bot: &Bot, line: &str) {
    bot.wait_report(|r| matches!(r, RuntimeReport::Log { line: l, .. } if l == line));
}

#[test]
fn a_1_0_0_guest_creates_edits_overrides_and_deletes_channels() {
    if !enabled() {
        return;
    }
    let bot = start_channels();
    let ready = json!({"type": "bot.ready",
        "body": {"bot_id": "bot1", "member_id": "BOT", "community_id": "C"}});
    bot.runtime
        .deliver("bot1", BotInput::Event(ready.to_string()))
        .unwrap();
    logs(&bot, "ready BOT");

    bot.runtime
        .deliver("bot1", said("BOT create ticket-0001 cat1"))
        .unwrap();
    logs(&bot, "create ok new1 ticket-0001");
    let create = bot.wait_sent(|k, _| k == "channel.create");
    assert_eq!(
        create,
        json!({"channel": null, "body": {
            "kind": {"t": "text"}, "name": "ticket-0001", "topic": "private", "parent_id": "cat1",
            "overrides": [
                {"target": {"t": "role", "c": "AAAAAAAAAAAAAAAAAAAAAA"}, "allow": "0", "deny": "1"},
                {"target": {"t": "member", "c": "BOT"}, "allow": "65537", "deny": "0"},
            ],
        }})
    );

    // `some(none)` clears the topic: JSON null.
    bot.runtime
        .deliver("bot1", said("BOT rename new1 closed-0001"))
        .unwrap();
    logs(&bot, "rename ok closed-0001");
    let rename = bot.wait_sent(|k, _| k == "channel.update");
    assert_eq!(
        rename,
        json!({"channel": "new1", "body": {"name": "closed-0001", "topic": null}})
    );
    bot.runtime.deliver("bot1", said("BOT lock new1")).unwrap();
    logs(&bot, "lock ok new1");

    bot.runtime
        .deliver("bot1", said("BOT allow new1 M2"))
        .unwrap();
    logs(&bot, "allow ok");
    bot.runtime
        .deliver("bot1", said("BOT forget new1 M2"))
        .unwrap();
    logs(&bot, "forget ok");
    let updates: Vec<Value> = bot
        .sent
        .lock()
        .unwrap()
        .iter()
        .filter(|(k, _)| k == "channel.permissions.update")
        .map(|(_, v)| v.clone())
        .collect();
    assert_eq!(
        updates,
        [
            json!({"channel": "new1", "body": {"set": [
                {"target": {"t": "member", "c": "M2"}, "allow": "65537", "deny": "0"},
            ], "remove": []}}),
            json!({"channel": "new1", "body": {"set": [],
                "remove": [{"t": "member", "c": "M2"}]}}),
        ]
    );

    bot.runtime
        .deliver("bot1", said("BOT overrides c1"))
        .unwrap();
    logs(
        &bot,
        "overrides ok r:AAAAAAAAAAAAAAAAAAAAAA:0:1,m:M1:65537:0",
    );
    bot.runtime
        .deliver("bot1", said("BOT overrides gone"))
        .unwrap();
    logs(&bot, "overrides NOT_FOUND");

    bot.runtime
        .deliver("bot1", said("BOT delete new1"))
        .unwrap();
    logs(&bot, "delete ok");
    // The engine's refusal reaches the bot with its code and reason.
    bot.runtime
        .deliver("bot1", said("BOT delete kept"))
        .unwrap();
    logs(&bot, "delete FORBIDDEN hierarchy");
}
