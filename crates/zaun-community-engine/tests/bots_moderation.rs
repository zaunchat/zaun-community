//! What moderation bots (zaun:bot@0.5.0) rely on: `member.ban` and `member.unban` (by member,
//! with a reason) behind the owner's grant of `BAN_MEMBERS`, `message.bulk_delete` behind
//! `MANAGE_MESSAGES`, `audit.list` by actor behind `VIEW_AUDIT_LOG`, the `member.banned`,
//! `member.unbanned`, `invite.created` and `invite.used` events to the holders of the
//! permission that guards them, and an edit's previous text to bots only (specification
//! §8.3, §8.5, §8.6, §8.8, §8.13, §9.2).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::bot_kit;
use crate::support;

use bot_kit::{connect_bot, dev_policy, install, manifest, net, package};
use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{ChannelId, CommunityId};

const VIEW: u64 = 1 | 1 << 16 | 1 << 17;

/// The moderation bits a bot asks for.
fn moderator() -> u64 {
    VIEW | (P::BAN_MEMBERS | P::MANAGE_MESSAGES | P::VIEW_AUDIT_LOG | P::MANAGE_INVITES).bits()
}

/// Installs a bot asking for `permissions` and `caps`, granted `granted` (the manifest's
/// request when `None`); its connection.
fn bot(
    net: &mut Net,
    files: &bot_kit::Files,
    owner: &mut Client,
    ch: ChannelId,
    app: &str,
    (permissions, granted): (u64, Option<u64>),
    caps: Value,
) -> (Value, Client) {
    let bytes = package(
        app,
        "1.0.0",
        None,
        &manifest(app, "1.0.0", permissions, caps),
    );
    let extra = granted.map_or_else(
        || json!({}),
        |g| json!({"grants": {"permissions": g.to_string()}}),
    );
    let card = ok(&install(net, files, owner, ch, &bytes, extra));
    let c: CommunityId = owner.community.unwrap();
    let client = connect_bot(net, &card, c);
    (card, client)
}

fn send(net: &mut Net, who: &mut Client, ch: ChannelId, text: &str) -> Value {
    ok(&who.call(net, "message.send", Some(ch), json!({ "content": text })))["message_id"].clone()
}

#[test]
fn bans_need_the_owners_grant_and_reach_holders_with_the_actor() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "mods", 2);
    let ch = f.general;
    let target = f.members[0].member.unwrap();
    // Asked for, not granted: the engine refuses like any member's command.
    let (card, mut mod_bot) = bot(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        "org.example.mod",
        (moderator(), Some(VIEW)),
        json!({"members": true}),
    );
    let ban = json!({"member_id": target, "reason": "spam", "delete_messages_s": 0});
    let refused = mod_bot.call(&mut net, "member.ban", None, ban.clone());
    assert_eq!(code(&refused), "FORBIDDEN");
    let audit = mod_bot.call(&mut net, "audit.list", None, json!({"limit": 5}));
    assert_eq!(code(&audit), "FORBIDDEN");
    let theirs = send(&mut net, &mut f.members[1], ch, "x");
    let bulk = mod_bot.call(
        &mut net,
        "message.bulk_delete",
        Some(ch),
        json!({"message_ids": [theirs]}),
    );
    assert_eq!(code(&bulk), "FORBIDDEN");

    // The owner approves the bits; now the ban goes through.
    let grant = json!({"bot_id": card["bot_id"], "permissions": moderator().to_string()});
    ok(&f.owner.call(&mut net, "bot.grant", None, grant));
    ok(&mod_bot.call(&mut net, "member.ban", None, ban));
    mod_bot.pull(&mut net);
    let banned = mod_bot.events_of("member.banned");
    assert_eq!(banned.len(), 1, "a BAN_MEMBERS holder hears of it");
    assert_eq!(banned[0]["body"]["member_id"], json!(target));
    assert_eq!(banned[0]["body"]["reason"], "spam");
    assert_eq!(
        banned[0]["actor_id"], card["member_id"],
        "the actor is the bot"
    );
    f.members[1].pull(&mut net);
    assert!(
        f.members[1].events_of("member.banned").is_empty(),
        "nor does anyone else"
    );

    // S4: a bot cannot lift a ban made at its own position; the owner can, by member.
    let unban = json!({"member_id": target, "reason": "appeal"});
    let own = mod_bot.call(&mut net, "member.unban", None, unban.clone());
    assert_eq!(code(&own), "FORBIDDEN");
    assert_eq!(own["error"]["reason"], "hierarchy");
    ok(&f.owner.call(&mut net, "member.unban", None, unban.clone()));
    mod_bot.pull(&mut net);
    let lifted = mod_bot.events_of("member.unbanned");
    assert_eq!(lifted.len(), 1);
    assert_eq!(lifted[0]["body"]["reason"], "appeal");
    assert_eq!(lifted[0]["actor_id"], json!(f.owner.member.unwrap()));
    let gone = f.owner.call(&mut net, "member.unban", None, unban);
    assert_eq!(code(&gone), "NOT_FOUND");

    // The audit log, by actor.
    let mine = ok(&mod_bot.call(
        &mut net,
        "audit.list",
        None,
        json!({"limit": 10, "actor_id": card["member_id"]}),
    ));
    let actions: Vec<&str> = mine["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    assert_eq!(actions, ["member.ban"]);
    let owners = ok(&mod_bot.call(
        &mut net,
        "audit.list",
        None,
        json!({"limit": 10, "actor_id": f.owner.member, "action": "member.unban"}),
    ));
    assert_eq!(owners["entries"][0]["reason"], "appeal");
}

#[test]
fn bulk_delete_skips_unknown_ids_and_stops_at_the_hierarchy() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "purge", 1);
    let ch = f.general;
    let (_, mut mod_bot) = bot(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        "org.example.purge",
        (moderator(), None),
        json!({}),
    );
    let ids: Vec<Value> = (0..3)
        .map(|i| send(&mut net, &mut f.members[0], ch, &format!("spam {i}")))
        .collect();
    let owners = send(&mut net, &mut f.owner, ch, "the owner's");
    // One message the bot may not delete fails the whole command: nothing goes.
    let mut with_owner = ids.clone();
    with_owner.push(owners.clone());
    let refused = mod_bot.call(
        &mut net,
        "message.bulk_delete",
        Some(ch),
        json!({"message_ids": with_owner}),
    );
    assert_eq!(code(&refused), "FORBIDDEN");
    let unknown = json!("AAAAAAAAAAAAAAAAAAAAAA");
    let mut asked = ids.clone();
    asked.push(unknown);
    let done = ok(&mod_bot.call(
        &mut net,
        "message.bulk_delete",
        Some(ch),
        json!({"message_ids": asked, "reason": "raid"}),
    ));
    assert_eq!(done["message_ids"], json!(ids));
    assert!(done["sequence"].is_u64());
    f.members[0].pull(&mut net);
    let bulk = f.members[0].events_of("messages.bulk_deleted");
    assert_eq!(bulk.len(), 1);
    assert_eq!(bulk[0]["body"]["message_ids"], json!(ids));
    let left = ok(&f
        .owner
        .call(&mut net, "message.history", Some(ch), json!({"limit": 10})));
    let left: Vec<&Value> = left["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| &m["message_id"])
        .collect();
    assert!(left.contains(&&owners) && !ids.iter().any(|i| left.contains(&i)));
    // Nothing left to delete: no event.
    let again = ok(&mod_bot.call(
        &mut net,
        "message.bulk_delete",
        Some(ch),
        json!({"message_ids": ids}),
    ));
    assert_eq!(again["message_ids"], json!([]));
    assert!(again.get("sequence").is_none());
    let too_many: Vec<String> = (0..101).map(|i| format!("{i:0>22}")).collect();
    let r = mod_bot.call(
        &mut net,
        "message.bulk_delete",
        Some(ch),
        json!({"message_ids": too_many}),
    );
    assert_eq!(code(&r), "BAD_REQUEST");
}

#[test]
fn an_edits_previous_text_goes_to_bots_that_read_it_and_is_never_stored() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "edits", 1);
    let ch = f.general;
    let (_, mut reader) = bot(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        "org.example.reader",
        (VIEW, None),
        json!({"message_content": true}),
    );
    let (_, mut blind) = bot(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        "org.example.blind",
        (VIEW, None),
        json!({}),
    );
    let id = send(&mut net, &mut f.members[0], ch, "secret typo");
    let edit = json!({"message_id": id, "content": "fixed"});
    ok(&f.members[0].call(&mut net, "message.edit", Some(ch), edit));
    reader.pull(&mut net);
    let seen = reader.events_of("message.updated");
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0]["body"]["before"], "secret typo");
    assert_eq!(seen[0]["body"]["content"], "fixed");
    blind.pull(&mut net);
    let stripped = blind.events_of("message.updated");
    assert_eq!(stripped.len(), 1);
    assert!(stripped[0]["body"].get("before").is_none());
    assert_eq!(stripped[0]["body"]["content"], "");
    f.owner.pull(&mut net);
    let human = f.owner.events_of("message.updated");
    assert_eq!(human.len(), 1);
    assert!(
        human[0]["body"].get("before").is_none(),
        "people get no before"
    );
    // The stream replays the edited state only: the old text is nowhere.
    let replay = ok(&f.owner.call(
        &mut net,
        "sync.events",
        None,
        json!({"stream": "channel", "channel_id": ch, "after": 0, "limit": 50}),
    ));
    assert!(!replay.to_string().contains("secret typo"), "{replay}");
}

#[test]
fn invitations_are_announced_to_those_who_manage_them() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "invites", 1);
    let ch = f.general;
    let (_, mut inviter) = bot(
        &mut net,
        &files,
        &mut f.owner,
        ch,
        "org.example.invites",
        (moderator(), None),
        json!({"members": true}),
    );
    let made = ok(&f.owner.call(
        &mut net,
        "invite.create",
        None,
        json!({"max_uses": 3, "expires_in_s": null}),
    ));
    inviter.pull(&mut net);
    let created = inviter.events_of("invite.created");
    assert_eq!(created.len(), 1);
    assert_eq!(created[0]["body"]["invite_id"], made["invite_id"]);
    assert_eq!(created[0]["body"]["max_uses"], 3);
    assert!(!created[0].to_string().contains("link"), "never the link");
    f.members[0].pull(&mut net);
    assert!(f.members[0].events_of("invite.created").is_empty());
    let secret = support::secret_of(made["link"].as_str().unwrap());
    let mut joiner = net.connect("joiner");
    let joined = ok(&joiner.redeem(&mut net, f.genesis.community_id, &secret, "new"));
    inviter.pull(&mut net);
    let used = inviter.events_of("invite.used");
    assert_eq!(used.len(), 1);
    assert_eq!(used[0]["body"]["invite_id"], made["invite_id"]);
    assert_eq!(used[0]["body"]["member_id"], joined["member_id"]);
}
