//! End to end: moderation bots built against zaun:bot@0.5.0
//! (`zaun-bot-runtime/tests/guests/echo5`, driven by the owner's messages) through the engine,
//! the bridge and the runtime. A helper bot's ban is refused until the operator grants
//! `BAN_MEMBERS`; a moderator above it hears `member-banned` with the helper as the actor,
//! lifts the ban, bans again and cannot lift its own ban (S4); it bulk-deletes the helper's
//! messages, reads the audit log, the roles and the channels, renames the helper, and hears an
//! edit with its text before and a voice join.
//! Building the guests needs `wasm32-wasip2`, so this runs only with `ZAUN_BOT_GUEST_TESTS=1`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use zaun_community_engine::OperatorBotOp;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::command::bot::GrantChoice;
use zaun_community_protocol::command::object::{Capabilities, Grants};
use zaun_community_protocol::crypto::{SecretKey, content_hash};
use zaun_community_protocol::signed::{BotPackage, write_unsigned_package};

use super::bot_e2e_tests::{Host, enabled, guest, package_of};
use super::test_owner::{POLLS, STEP};

/// View, send and read history.
pub(super) fn basic() -> P {
    P::VIEW_CHANNEL | P::SEND_MESSAGES | P::READ_MESSAGE_HISTORY
}

/// What the moderators ask for.
fn moderator() -> P {
    basic() | P::BAN_MEMBERS | P::MANAGE_MESSAGES | P::VIEW_AUDIT_LOG | P::MANAGE_NICKNAMES
}

/// An unsigned 0.5.0 package of `component` as `app`, asking for `permissions`, every event,
/// message content and members.
fn package(component: &[u8], app: &str, permissions: P) -> Vec<u8> {
    let manifest = serde_json::to_vec(&json!({"app_id": app, "version": "1.0.0",
        "name": "Mod", "permissions": permissions.bits().to_string(), "events": ["*"],
        "capabilities": {"message_content": true, "members": true}}))
    .unwrap();
    let header = BotPackage {
        app_id: app.into(),
        version: "1.0.0".into(),
        publisher_key: Some(SecretKey::generate().unwrap().public_key()),
        world: "zaun:bot/bot@0.5.0".into(),
        manifest_sha3: content_hash(&manifest),
        component_sha3: content_hash(component),
        created_at: 1,
    };
    write_unsigned_package(&header, &manifest, component).unwrap()
}

/// Installs `bytes` with its managed role at `position`, granted `permissions` when given;
/// its card.
pub(super) fn install(h: &Host, bytes: Vec<u8>, position: u32, permissions: Option<P>) -> Value {
    h.operator(OperatorBotOp::Install {
        package: bytes,
        source: None,
        grants: permissions.map(|p| GrantChoice {
            permissions: Some(p),
            capabilities: None,
        }),
        role_position: Some(position),
    })
}

pub(super) fn id(card: &Value, key: &str) -> String {
    card[key].as_str().unwrap().to_owned()
}

/// Waits for a log line of `bot` starting with `prefix` (after `seen` such lines); it.
pub(super) fn line(h: &Host, bot: &str, prefix: &str, seen: usize) -> String {
    for _ in 0..POLLS {
        let lines: Vec<String> = h
            .logs_of(bot)
            .into_iter()
            .filter_map(|l| {
                // At a word's start: `ban ` is not the end of `unban `.
                let (i, _) = l
                    .match_indices(prefix)
                    .find(|(i, _)| *i == 0 || l.as_bytes()[i - 1] == b' ')?;
                Some(l[i..].to_owned())
            })
            .collect();
        if let Some(l) = lines.get(seen) {
            return l.clone();
        }
        std::thread::sleep(STEP);
    }
    panic!("{prefix} not logged: {:?}", h.logs_of(bot));
}

/// The owner says `text` in #general; the message id.
pub(super) fn say(h: &mut Host, text: &str) -> Value {
    let general = h.general.clone();
    h.owner.call(
        "message.send",
        Some(&general),
        json!({"content": text, "attachments": []}),
    )["message_id"]
        .clone()
}

/// Asks `bot` (member `member`) to run `command`; its outcome, the `seen`-th of its kind.
pub(super) fn ask(h: &mut Host, bot: &str, member: &str, command: &str, seen: usize) -> String {
    say(h, &format!("{member} {command}"));
    let name = command.split_whitespace().next().unwrap();
    line(h, bot, &format!("{name} "), seen)
}

#[test]
fn moderation_bots_ban_unban_purge_and_hear_the_new_events() {
    if !enabled() {
        return;
    }
    let echo5 = guest("echo5");
    let mut h = Host::start_with(false, true);
    let target = install(
        &h,
        package_of(&guest("echo"), "0.1.0", "1.0.0", &json!({})),
        1,
        None,
    );
    let helper = install(
        &h,
        package(&echo5, "org.zaun.helper", moderator()),
        2,
        Some(basic()),
    );
    let moderator_card = install(&h, package(&echo5, "org.zaun.mod", moderator()), 3, None);
    let (b, c, a) = (
        id(&target, "member_id"),
        id(&helper, "member_id"),
        id(&moderator_card, "member_id"),
    );
    let (helper_bot, mod_bot) = (id(&helper, "bot_id"), id(&moderator_card, "bot_id"));
    line(&h, &helper_bot, &format!("ready {c}"), 0);
    line(&h, &mod_bot, &format!("ready {a}"), 0);

    // Not granted: the engine refuses the helper's ban like any member's.
    assert!(ask(&mut h, &helper_bot, &c, &format!("ban {b}"), 0).starts_with("ban FORBIDDEN"));
    let granted = Grants {
        permissions: moderator(),
        capabilities: Capabilities {
            message_content: true,
            members: true,
            ..Capabilities::default()
        },
    };
    h.operator(OperatorBotOp::Grant {
        bot: serde_json::from_value(helper["bot_id"].clone()).unwrap(),
        grants: granted,
    });
    let mut tries = 1;
    while ask(&mut h, &helper_bot, &c, &format!("ban {b}"), tries) != "ban ok" {
        tries += 1;
        assert!(tries < 5, "{:?}", h.logs_of(&helper_bot));
    }
    // The moderator holds BAN_MEMBERS: it hears of the ban, with the helper as the actor.
    assert_eq!(
        line(&h, &mod_bot, "banned ", 0),
        format!("banned {b} by {c} spam")
    );
    // Above the helper, it lifts the ban; its own ban it cannot lift (S4).
    assert_eq!(
        ask(&mut h, &mod_bot, &a, &format!("unban {b}"), 0),
        "unban ok"
    );
    assert_eq!(
        line(&h, &mod_bot, "unbanned ", 0),
        format!("unbanned {b} by {a}")
    );
    assert_eq!(ask(&mut h, &mod_bot, &a, &format!("ban {b}"), 0), "ban ok");
    assert_eq!(
        line(&h, &mod_bot, "banned ", 1),
        format!("banned {b} by {a} spam")
    );
    assert_eq!(
        ask(&mut h, &mod_bot, &a, &format!("unban {b}"), 1),
        "unban FORBIDDEN hierarchy"
    );

    // The helper said its outcomes in #general; the moderator purges them at once.
    let purged = ask(&mut h, &mod_bot, &a, &format!("purge {c}"), 0);
    let n: usize = purged.strip_prefix("purge ok ").unwrap().parse().unwrap();
    assert!(n >= 2, "{purged}");
    let bulk = h.owner.event(|e| e["type"] == "messages.bulk_deleted");
    assert_eq!(bulk["body"]["message_ids"].as_array().unwrap().len(), n);
    let audit = ask(&mut h, &mod_bot, &a, "audit", 0);
    assert!(
        audit.contains(&format!("member.ban:{c}")) && audit.contains(&format!("member.ban:{a}")),
        "{audit}"
    );

    // Roles and channels come from sync.snapshot; renaming a member below it works.
    let roles = ask(&mut h, &mod_bot, &a, "roles", 0);
    let roles: usize = roles.strip_prefix("roles ok ").unwrap().parse().unwrap();
    assert!(roles >= 4, "@everyone and three managed roles: {roles}");
    let channels = ask(&mut h, &mod_bot, &a, "channels", 0);
    let channels: usize = channels
        .strip_prefix("channels ok ")
        .unwrap()
        .parse()
        .unwrap();
    assert!(channels >= 1);
    assert_eq!(
        ask(&mut h, &mod_bot, &a, &format!("name {c}"), 0),
        "name ok"
    );

    // An edit reaches it with the text before; a voice join with the member and channel.
    let message = say(&mut h, "hello there");
    let general = h.general.clone();
    h.owner.call(
        "message.edit",
        Some(&general),
        json!({"message_id": message, "content": "hello again"}),
    );
    assert_eq!(
        line(&h, &mod_bot, "updated ", 0),
        format!(
            "updated {} before=hello there after=hello again",
            message.as_str().unwrap()
        )
    );
    let lounge = h.owner.call(
        "channel.create",
        None,
        json!({"kind": {"t": "voice"}, "name": "Lounge"}),
    )["channel_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let key_package = zaun_community_protocol::b64::encode(b"the owner's key package");
    h.owner.call(
        "voice.join",
        Some(&lounge),
        json!({"key_package": key_package}),
    );
    let joined = line(&h, &mod_bot, "voice ", 0);
    assert!(
        joined.ends_with(&format!(" {lounge} mute=false")),
        "{joined}"
    );
    h.stop();
}
