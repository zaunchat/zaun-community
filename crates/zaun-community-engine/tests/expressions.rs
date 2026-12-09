//! Custom emoji and stickers (specification §8.16): who may make them, names, the catalogue
//! and its events, the revision, counts and the byte quota, and the audit log.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::expression_kit;
use crate::support;

use admin_common::{audit_actions, seed_role};
use expression_kit::{emoji, host, host_with, id_of, png, sticker, upload};
use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_engine::expression_store::ExpressionLimits;
use zaun_community_protocol::bits::Permissions as P;

fn snapshot(net: &mut Net, who: &mut Client, rev: Option<&str>) -> Value {
    let mut body = json!({"part": "expressions"});
    if let Some(r) = rev {
        body["rev"] = json!(r);
    }
    ok(&who.call(net, "sync.snapshot", None, body))
}

#[test]
fn a_manager_s_emoji_reaches_every_member_and_the_catalogue() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Emoji", 1);
    let made = ok(&emoji(&mut net, &mut f.owner, "wave", &png(64, 64, 1)));
    assert_eq!(made["name"], "wave");
    assert_eq!(made["kind"], json!({"t": "emoji"}));
    assert_eq!(
        (made["width"].as_u64(), made["animated"].as_bool()),
        (Some(64), Some(false))
    );
    let m = &mut f.members[0];
    m.pull(&mut net);
    let heard = m.events_of("expression.created");
    assert_eq!(heard.len(), 1);
    assert_eq!(heard[0]["stream"], "member");
    assert_eq!(heard[0]["body"]["expression"], made);
    let page = snapshot(&mut net, m, None);
    assert_eq!(page["items"], json!([made]));
    assert_eq!(page["rev"], heard[0]["body"]["rev"]);
    // A client that holds the current revision gets an empty page.
    let rev = page["rev"].as_str().unwrap().to_owned();
    let same = snapshot(&mut net, m, Some(&rev));
    assert_eq!(same["items"], json!([]));
    assert_eq!(same["rev"], json!(rev));
}

#[test]
fn making_and_changing_expressions_needs_manage_emojis() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Perms", 1);
    let made = id_of(&emoji(&mut net, &mut f.owner, "ok", &png(8, 8, 1)));
    let m = &mut f.members[0];
    assert_eq!(code(&upload(&mut net, m, &png(8, 8, 2))), "FORBIDDEN");
    let rename = json!({"expression_id": made, "name": "yes"});
    assert_eq!(
        code(&m.call(&mut net, "expression.update", None, rename.clone())),
        "FORBIDDEN"
    );
    let delete = json!({"expression_id": made});
    assert_eq!(
        code(&m.call(&mut net, "expression.delete", None, delete.clone())),
        "FORBIDDEN"
    );
    seed_role(&net, f.genesis.community_id, m.member, P::MANAGE_EMOJIS, 1);
    ok(&emoji(&mut net, m, "mine", &png(8, 8, 2)));
    ok(&m.call(&mut net, "expression.update", None, rename));
    ok(&m.call(&mut net, "expression.delete", None, delete));
}

#[test]
fn manage_emojis_is_a_community_bit_no_channel_override_may_carry() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Override", 1);
    let target = json!({"t": "member", "c": f.members[0].member.unwrap()});
    let resp = f.owner.call(
        &mut net,
        "channel.permissions.update",
        Some(f.general),
        json!({"set": [{"target": target, "allow": P::MANAGE_EMOJIS.bits().to_string(),
            "deny": "0"}], "remove": []}),
    );
    assert_eq!(code(&resp), "BAD_REQUEST");
}

#[test]
fn emoji_names_follow_the_rules_and_are_unique_per_kind() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Names", 0);
    let o = &mut f.owner;
    let first = id_of(&emoji(&mut net, o, "party", &png(8, 8, 1)));
    let again = emoji(&mut net, o, "party", &png(8, 8, 2));
    assert_eq!(
        (code(&again), again["error"]["reason"].clone()),
        ("CONFLICT".into(), json!("name_taken"))
    );
    assert_eq!(
        code(&emoji(&mut net, o, "Party Time", &png(8, 8, 3))),
        "BAD_REQUEST"
    );
    // A sticker may share an emoji's name.
    ok(&sticker(&mut net, o, "party", &png(100, 100, 4)));
    let other = id_of(&emoji(&mut net, o, "other", &png(8, 8, 5)));
    let taken = o.call(
        &mut net,
        "expression.update",
        None,
        json!({"expression_id": other, "name": "party"}),
    );
    assert_eq!(taken["error"]["reason"], "name_taken");
    let bad = o.call(
        &mut net,
        "expression.update",
        None,
        json!({"expression_id": first, "name": "Big Party"}),
    );
    assert_eq!(code(&bad), "BAD_REQUEST");
    let tag = o.call(
        &mut net,
        "expression.update",
        None,
        json!({"expression_id": first, "tag": "🎉"}),
    );
    assert_eq!(code(&tag), "BAD_REQUEST");
}

#[test]
fn counts_and_the_byte_quota_are_the_host_s() {
    let limits = ExpressionLimits {
        max_emojis: 1,
        max_stickers: 5,
        max_bytes: 300,
    };
    let (mut net, _) = host_with(Some(limits));
    let mut f = community(&mut net, "Caps", 0);
    let o = &mut f.owner;
    ok(&emoji(&mut net, o, "one", &png(8, 8, 1)));
    let second = emoji(&mut net, o, "two", &png(8, 8, 2));
    assert_eq!(second["error"]["reason"], "limit_reached");
    // 300 bytes in all: a 257-byte image does not fit beside the first emoji's 73.
    let fill = vec![9u8; 200];
    let big = expression_kit::png_with(64, 64, &fill, &[]);
    assert!(big.len() > 213 && big.len() < 300);
    let over = upload(&mut net, o, &big);
    assert_eq!(over["error"]["reason"], "limit_reached");
}

#[test]
fn a_host_with_expressions_off_refuses_to_make_them() {
    let (mut net, _) = host_with(None);
    let mut f = community(&mut net, "Off", 0);
    let resp = upload(&mut net, &mut f.owner, &png(8, 8, 1));
    assert_eq!(code(&resp), "UNSUPPORTED_FEATURE");
    let welcome = f.owner.hello(&mut net, f.owner.community);
    assert!(welcome.get("host_id").is_some());
    assert!(welcome.get("expressions").is_none());
}

#[test]
fn the_welcome_names_the_host_s_counts_and_quota() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Welcome", 0);
    let welcome = f.owner.hello(&mut net, f.owner.community);
    assert_eq!(
        welcome["expressions"],
        json!({"max_emojis": 100, "max_stickers": 50, "max_bytes": 32 * 1024 * 1024})
    );
}

#[test]
fn renames_and_deletions_are_events_with_the_new_revision_and_are_audited() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Diffs", 1);
    let id = id_of(&emoji(&mut net, &mut f.owner, "old", &png(8, 8, 1)));
    let renamed = ok(&f.owner.call(
        &mut net,
        "expression.update",
        None,
        json!({"expression_id": id, "name": "new"}),
    ));
    assert_eq!(renamed["name"], "new");
    ok(&f.owner.call(
        &mut net,
        "expression.delete",
        None,
        json!({"expression_id": id}),
    ));
    let m = &mut f.members[0];
    m.pull(&mut net);
    let updated = m.events_of("expression.updated");
    assert_eq!(updated[0]["body"]["expression"]["name"], "new");
    let deleted = m.events_of("expression.deleted");
    assert_eq!(deleted[0]["body"]["expression_id"], json!(id));
    let page = snapshot(&mut net, m, None);
    assert_eq!(page["items"], json!([]));
    assert_eq!(page["rev"], deleted[0]["body"]["rev"]);
    let created = m.events_of("expression.created")[0]["body"]["rev"].clone();
    assert_ne!(created, updated[0]["body"]["rev"]);
    let actions = audit_actions(&net, f.genesis.community_id);
    let ours: Vec<&String> = actions
        .iter()
        .filter(|a| a.starts_with("expression."))
        .collect();
    assert_eq!(
        ours,
        [
            "expression.create",
            "expression.update",
            "expression.delete"
        ]
    );
}
