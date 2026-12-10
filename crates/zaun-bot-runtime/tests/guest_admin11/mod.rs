//! The 1.1.0 guest (`tests/guests/admin11`, driven by messages): each new import is the
//! protocol command on the bot's connection with the body the engine reads (checked against
//! the protocol crate where it has the command), its answer reaches the bot converted, and
//! the capability checks that are not permission bits refuse before anything is sent.

use std::sync::{Arc, OnceLock};

use serde_json::{Value, json};
use zaun_bot_runtime::{BotInput, Capabilities, Grants, HostLink, Limits, RuntimeReport};

use super::{Bot, Sent, build, enabled};

fn guest_admin11() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| build("admin11"))
}

/// Answers what the guest asks; each command is kept as `{channel, body}`.
struct AdminLink(Sent);

fn answer(kind: &str, body: &Value) -> Result<Value, Value> {
    Ok(match kind {
        "role.create" | "role.update" => json!({"role_id": "R1",
            "name": body.get("name").cloned().unwrap_or_else(|| json!("mods")),
            "position": 1, "permissions": "65537", "hoist": true, "mentionable": true}),
        "automod.rules.create" => json!({"rule_id": "AR1", "name": body["name"], "enabled": true,
            "trigger": body["trigger"], "actions": body["actions"], "exempt_roles": [],
            "exempt_channels": [], "creator_id": "BOT", "created_at": 1, "updated_at": 1}),
        "automod.rules.list" => json!({"rules": [{"rule_id": "AR2", "name": "pings",
            "enabled": true, "trigger": {"t": "mention_spam", "max_mentions": 5},
            "actions": [{"t": "block"}, {"t": "timeout", "duration_s": 60}],
            "exempt_roles": [], "exempt_channels": [], "creator_id": "O",
            "created_at": 1, "updated_at": 2}]}),
        "invite.create" => json!({"invite_id": "I1", "link": "zaun://join/x",
            "expires_at": 9, "max_uses": 5}),
        "message.get" => json!({"message_id": body["message_id"], "author_id": "A",
            "content": "hello", "sequence": 4, "created_at": 3}),
        "reaction.list" => json!({"member_ids": ["M1", "M2"]}),
        "message.search" => json!({"hits": [{"message": {"message_id": "x", "channel_id": "c1",
            "content": "a link"}}], "total": 7, "total_capped": false}),
        "community.get" => json!({"community_id": "C", "name": "Zaun", "owner_id": "O",
            "member_count": 42, "profile": {"default_slowmode_s": 0, "review_failure": "closed"}}),
        "member.list" => json!({"members": [{"member_id": "M1", "display_name": "alice",
            "role_ids": [], "joined_at": 0}]}),
        "member.permissions" => json!({"permissions": "1024"}),
        "presence.list" => json!({"presences": [{"member_id": "M1", "status": {"t": "idle"}}]}),
        "expression.upload" => {
            let offset = body["offset"].as_u64().unwrap_or(0);
            json!({"received": (offset + 47_104).min(50_000)})
        }
        "expression.create" => json!({"expression_id": "E1", "kind": {"t": "emoji"},
            "name": body["name"], "mime": "image/png", "size": 50_000, "created_at": 1}),
        "audit.list" => json!({"entries": [{"audit_id": "A1", "action": "role.update",
            "target": {"t": "role", "c": "R1"}, "at": 1, "changes": []}]}),
        "voice.moderate" if body["member_id"] == "away" => {
            return Err(json!({"code": "NOT_FOUND", "message": "x"}));
        }
        _ => json!({}),
    })
}

impl HostLink for AdminLink {
    fn command(&self, kind: &str, channel: Option<&str>, body: String) -> Result<String, String> {
        let body: Value = serde_json::from_str(&body).unwrap();
        let entry = json!({"channel": channel, "body": body});
        self.0.lock().unwrap().push((kind.to_owned(), entry));
        answer(kind, &body)
            .map(|v| v.to_string())
            .map_err(|e| e.to_string())
    }

    fn upload(&self, _: &str, _: &str, _: &str, _: Vec<u8>) -> Result<String, String> {
        Err(r#"{"code":"UNSUPPORTED_FEATURE"}"#.to_owned())
    }

    fn download(
        &self,
        channel: &str,
        id: &str,
        offset: u64,
        max: u64,
    ) -> Result<(u64, Vec<u8>), String> {
        let entry = json!({"channel": channel, "body": {"attachment_id": id, "offset": offset, "max": max}});
        self.0.lock().unwrap().push(("download".to_owned(), entry));
        match id {
            "relay" => Err(json!({"code": "UNSUPPORTED", "reason": "relay_only"}).to_string()),
            "huge" => Ok((20 << 20, Vec::new())),
            _ => {
                let file = b"0123456789";
                let from = usize::try_from(offset).unwrap().min(file.len());
                let to = (from + usize::try_from(max).unwrap()).min(file.len());
                Ok((10, file[from..to].to_vec()))
            }
        }
    }
}

fn start_admin(caps: Capabilities) -> Bot {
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
        capabilities: caps,
    };
    let limits = Limits {
        cpu_ms_per_call: 4_000,
        storage_bytes: 1_000,
        ..Limits::default()
    };
    let link = Box::new(AdminLink(Arc::clone(&sent)));
    runtime
        .load("bot1", guest_admin11(), grants, limits, link, Vec::new())
        .unwrap();
    let ready = json!({"type": "bot.ready",
        "body": {"bot_id": "bot1", "member_id": "BOT", "community_id": "C"}});
    runtime
        .deliver("bot1", BotInput::Event(ready.to_string()))
        .unwrap();
    let bot = Bot {
        runtime,
        sent,
        _dir: dir,
    };
    logs(&bot, "ready BOT");
    bot
}

fn logs(bot: &Bot, line: &str) {
    bot.wait_report(|r| matches!(r, RuntimeReport::Log { line: l, .. } if l == line));
}

/// Sends `BOT <text>` and waits for the bot's log line `line`.
fn run(bot: &Bot, text: &str, line: &str) {
    let v = json!({"type": "message.created", "channel_id": "c1", "sequence": 1,
        "timestamp": 2, "body": {"message_id": "m9", "author_id": "OWNER",
        "content": format!("BOT {text}")}});
    bot.runtime
        .deliver("bot1", BotInput::Event(v.to_string()))
        .unwrap();
    logs(bot, line);
}

/// The last command of `kind` the bot sent, as `{channel, body}`.
fn last(bot: &Bot, kind: &str) -> Value {
    let sent = bot.sent.lock().unwrap();
    let found = sent.iter().rev().find(|(k, _)| k == kind);
    found.map(|(_, v)| v.clone()).unwrap_or(Value::Null)
}

/// `body` is a valid `kind` body for the protocol crate (commands it has).
fn parses(kind: &str, body: &Value) {
    zaun_community_protocol::command::Command::parse(kind, &body.to_string())
        .unwrap_or_else(|e| panic!("{kind} {body}: {e}"));
}

fn all_caps() -> Capabilities {
    Capabilities {
        message_content: true,
        members: true,
        presence: true,
        storage_bytes: 1_000,
        ..Capabilities::default()
    }
}

#[test]
fn a_1_1_0_guest_manages_roles_automod_invites_and_the_community() {
    if !enabled() {
        return;
    }
    let bot = start_admin(all_caps());
    run(&bot, "role-create mods", "role-create ok R1");
    let create = last(&bot, "role.create");
    assert_eq!(
        create["body"],
        json!({"name": "mods", "color": 65280, "hoist": true,
        "mentionable": false, "permissions": "65537"})
    );
    parses("role.create", &create["body"]);
    // `some(none)` clears the colour: JSON null.
    run(&bot, "role-edit R1 admins", "role-edit ok admins");
    let edit = last(&bot, "role.update")["body"].clone();
    assert_eq!(
        edit,
        json!({"role_id": "R1", "name": "admins", "color": null, "mentionable": true})
    );
    run(
        &bot,
        "role-reorder AAAAAAAAAAAAAAAAAAAAAQ",
        "role-reorder ok",
    );
    parses("role.reorder", &last(&bot, "role.reorder")["body"]);

    run(&bot, "mute M1", "mute ok");
    assert_eq!(
        last(&bot, "voice.moderate")["body"],
        json!({"member_id": "M1", "server_mute": true})
    );
    run(&bot, "move M1 vc2", "move ok");
    let moved = last(&bot, "voice.moderate")["body"].clone();
    assert_eq!(moved, json!({"member_id": "M1", "move_to": "vc2"}));
    run(&bot, "mute away", "mute NOT_FOUND");

    run(
        &bot,
        "automod-create nospam alerts",
        "automod-create ok AR1",
    );
    let rule = last(&bot, "automod.rules.create")["body"].clone();
    assert_eq!(
        rule["trigger"],
        json!({"t": "keyword", "keywords": ["*spam*"], "regex": [], "allow": []})
    );
    assert_eq!(
        rule["actions"],
        json!([{"t": "block"}, {"t": "alert", "channel_id": "alerts"}])
    );
    run(&bot, "automod-list", "automod-list ok pings:mentions:5:2");

    run(&bot, "invite c1", "invite ok I1 zaun://join/x");
    let invite = last(&bot, "invite.create")["body"].clone();
    assert_eq!(
        invite,
        json!({"channel_id": "c1", "max_uses": 5, "expires_in_s": 3600})
    );

    run(&bot, "about", "about ok Zaun 42 closed");
    run(&bot, "slowmode", "slowmode ok Zaun");
    let update = last(&bot, "community.update")["body"].clone();
    assert_eq!(
        update,
        json!({"default_slowmode_s": 5, "system_channel_id": null})
    );
    parses("community.update", &update);

    run(&bot, "emoji party", "emoji ok E1");
    let pieces: Vec<Value> = bot
        .sent
        .lock()
        .unwrap()
        .iter()
        .filter(|(k, _)| k == "expression.upload")
        .map(|(_, v)| v["body"]["offset"].clone())
        .collect();
    assert_eq!(pieces, [json!(0), json!(47_104)]);
    parses(
        "expression.upload",
        &last(&bot, "expression.upload")["body"],
    );
    parses(
        "expression.create",
        &last(&bot, "expression.create")["body"],
    );

    run(&bot, "audit role.update R1", "audit ok 1");
    let audit = last(&bot, "audit.list")["body"].clone();
    assert_eq!(
        audit,
        json!({"limit": 10, "action": "role.update", "target_id": "R1"})
    );
}

#[test]
fn a_1_1_0_guest_reads_messages_members_and_files() {
    if !enabled() {
        return;
    }
    let bot = start_admin(all_caps());
    run(&bot, "get c1 m5", "get ok m5 hello");
    assert_eq!(
        last(&bot, "message.get"),
        json!({"channel": "c1", "body": {"message_id": "m5"}})
    );
    run(&bot, "reactors c1 m5", "reactors ok M1,M2");
    let reactors = last(&bot, "reaction.list");
    assert_eq!(
        reactors["body"],
        json!({"message_id": "m5", "emoji": "👍", "limit": 10})
    );
    run(&bot, "clear c1 m5", "clear ok");
    run(&bot, "search link", "search ok 7 1");
    parses("message.search", &last(&bot, "message.search")["body"]);
    run(&bot, "find al", "find ok alice");
    assert_eq!(
        last(&bot, "member.list")["body"],
        json!({"query": "al", "limit": 10})
    );
    run(&bot, "with-role R1", "with-role ok 1");
    run(&bot, "perms-of M1 c1", "perms-of ok 1024");
    let perms = last(&bot, "member.permissions")["body"].clone();
    assert_eq!(perms, json!({"member_id": "M1", "channel_id": "c1"}));
    run(&bot, "my-perms", "my-perms ok 1024");
    assert_eq!(last(&bot, "member.permissions")["body"], json!({}));
    run(&bot, "presence M1", "presence ok idle");
    run(&bot, "presence M7", "presence ok offline");

    run(&bot, "download c1 a1", "download ok 0123456789");
    run(&bot, "read c1 a1", "read ok 234");
    run(&bot, "download c1 relay", "download UNSUPPORTED relay_only");
    run(
        &bot,
        "download c1 huge",
        "download PAYLOAD_TOO_LARGE attachment",
    );

    run(&bot, "count visits", "count ok 3");
    run(&bot, "count visits", "count ok 6");
    run(&bot, "cas lock me", "cas ok true");
    run(&bot, "cas lock you", "cas ok false");
    run(&bot, "expiring k v", "expiring ok");
}

#[test]
fn a_1_1_0_guest_is_refused_what_it_was_not_granted() {
    if !enabled() {
        return;
    }
    let bot = start_admin(Capabilities::default());
    run(&bot, "search link", "search NOT_GRANTED message_content");
    run(&bot, "find al", "find NOT_GRANTED members");
    run(&bot, "perms-of M1", "perms-of NOT_GRANTED members");
    run(&bot, "presence M1", "presence NOT_GRANTED presence");
    run(&bot, "count visits", "count NOT_GRANTED storage");
    // The bot's own permissions need nothing.
    run(&bot, "my-perms c1", "my-perms ok 1024");
    let sent = bot.sent.lock().unwrap();
    let kinds: Vec<&str> = sent.iter().map(|(k, _)| k.as_str()).collect();
    assert!(!kinds.contains(&"message.search") && !kinds.contains(&"presence.list"));
}
