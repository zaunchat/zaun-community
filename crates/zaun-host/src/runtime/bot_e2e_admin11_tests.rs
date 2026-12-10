//! End to end: a bot built against zaun:bot@1.1.0 (`zaun-bot-runtime/tests/guests/admin11`,
//! driven by the owner's messages) through the engine, the bridge and the runtime. It
//! creates and renames a role, creates an AutoMod rule and an invitation, reads the community,
//! its own permissions and a message, lists reactors, uploads a file and downloads it back
//! from the host's copy (whole and a range), and counts in storage. Building the guest needs
//! `wasm32-wasip2`, so this runs only with `ZAUN_BOT_GUEST_TESTS=1`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::json;
use zaun_community_protocol::bits::Permissions as P;

use super::bot_e2e_moderation_tests::{ask, basic, id, install, line, say};
use super::bot_e2e_tests::{Host, enabled, guest, package_with};

/// What the admin bot asks for.
fn admin() -> P {
    basic()
        | P::MANAGE_ROLES
        | P::MANAGE_COMMUNITY
        | P::CREATE_INVITE
        | P::MANAGE_MESSAGES
        | P::ADD_REACTIONS
        | P::ATTACH_FILES
}

#[test]
fn a_1_1_0_bot_manages_roles_automod_invites_and_reads_files_back() {
    if !enabled() {
        return;
    }
    let mut h = Host::start(true);
    let manifest = json!({"app_id": "org.zaun.admin", "version": "1.0.0", "name": "Admin",
        "permissions": admin().bits().to_string(), "events": ["*"],
        "capabilities": {"message_content": true, "members": true, "attachments": true,
            "storage_bytes": 4096}});
    let package = package_with(&guest("admin11"), "1.1.0", &manifest);
    let card = install(&h, package, 1, Some(admin()));
    let (bot, me) = (id(&card, "bot_id"), id(&card, "member_id"));
    line(&h, &bot, &format!("ready {me}"), 0);
    let general = h.general.clone();

    // Roles: created below the bot's own, then renamed (permissions within its own bits).
    let created = ask(&mut h, &bot, &me, "role-create helpers", 0);
    let role = created
        .strip_prefix("role-create ok ")
        .unwrap_or_else(|| panic!("{created}"))
        .to_owned();
    h.owner
        .event(|e| e["type"] == "role.created" && e["body"]["role_id"] == role.as_str());
    let renamed = ask(&mut h, &bot, &me, &format!("role-edit {role} crew"), 0);
    assert_eq!(renamed, "role-edit ok crew");

    let rule = ask(
        &mut h,
        &bot,
        &me,
        &format!("automod-create nospam {general}"),
        0,
    );
    assert!(rule.starts_with("automod-create ok "), "{rule}");
    let invite = ask(&mut h, &bot, &me, &format!("invite {general}"), 0);
    assert!(
        invite.starts_with("invite ok ") && invite.contains("zaun://"),
        "{invite}"
    );

    let info = ask(&mut h, &bot, &me, "about", 0);
    assert_eq!(info, "about ok Bots 2 open");
    let mine = ask(&mut h, &bot, &me, &format!("my-perms {general}"), 0);
    let bits: u64 = mine.strip_prefix("my-perms ok ").unwrap().parse().unwrap();
    assert_eq!(bits & admin().bits(), admin().bits(), "{mine}");

    // A message read back by id, and who reacted to it.
    let message = say(&mut h, "read me").as_str().unwrap().to_owned();
    let got = ask(&mut h, &bot, &me, &format!("get {general} {message}"), 0);
    assert_eq!(got, format!("get ok {message} read me"));
    h.owner.call(
        "reaction.add",
        Some(&general),
        json!({"message_id": message, "emoji": "👍"}),
    );
    let reactors = ask(
        &mut h,
        &bot,
        &me,
        &format!("reactors {general} {message}"),
        0,
    );
    assert!(
        reactors.starts_with("reactors ok ") && reactors.len() > 13,
        "{reactors}"
    );

    // A file the bot sent comes back from the host's copy, whole and from byte 6.
    let file = ask(&mut h, &bot, &me, &format!("upload-get {general}"), 0);
    assert_eq!(file, "upload-get ok hello bot file bot");

    assert_eq!(ask(&mut h, &bot, &me, "count visits", 0), "count ok 3");
    assert_eq!(ask(&mut h, &bot, &me, "count visits", 1), "count ok 6");
    h.stop();
}
