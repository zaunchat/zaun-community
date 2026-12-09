//! Invitations, edits and deletions, snapshots and leaving.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::json;
use support::{Net, code, community, ok, secret_of};
use zaun_community_engine::transport::Control;

#[test]
fn invitations_are_limited_listed_and_revocable() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Invites", 0);
    let once = ok(&f.owner.call(
        &mut net,
        "invite.create",
        None,
        json!({ "max_uses": 1, "expires_in_s": 3600 }),
    ));
    let secret = secret_of(once["link"].as_str().unwrap());
    let c = f.genesis.community_id;
    ok(&net.connect("a").redeem(&mut net, c, &secret, "a"));
    let used_up = net.connect("b").redeem(&mut net, c, &secret, "b");
    assert_eq!(code(&used_up), "INVITE_INVALID");
    let unknown = net.connect("c").redeem(&mut net, c, &"A".repeat(43), "c");
    assert_eq!(code(&unknown), "INVITE_INVALID");

    let list = ok(&f
        .owner
        .call(&mut net, "invite.list", None, json!({ "limit": 10 })));
    let invites = list["invites"].as_array().unwrap();
    assert_eq!(invites.len(), 2, "the fixture's and this one");
    assert!(invites.iter().any(|i| i["uses"] == 1 && i["max_uses"] == 1));
    ok(&f.owner.call(
        &mut net,
        "invite.revoke",
        None,
        json!({ "invite_id": once["invite_id"] }),
    ));
    let list = ok(&f
        .owner
        .call(&mut net, "invite.list", None, json!({ "limit": 10 })));
    assert_eq!(list["invites"].as_array().unwrap().len(), 1);
    // Expired invitations fail too.
    let short = ok(&f.owner.call(
        &mut net,
        "invite.create",
        None,
        json!({ "max_uses": 0, "expires_in_s": 60 }),
    ));
    net.clock.advance(61_000);
    let late = net.connect("d").redeem(
        &mut net,
        c,
        &secret_of(short["link"].as_str().unwrap()),
        "d",
    );
    assert_eq!(code(&late), "INVITE_INVALID");
}

#[test]
fn messages_are_edited_and_deleted_by_their_author_or_a_moderator() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Edits", 2);
    let g = Some(f.general);
    let sent = ok(&f.members[0].call(&mut net, "message.send", g, json!({ "content": "tpyo" })));
    let id = sent["message_id"].clone();
    let not_mine = f.members[1].call(
        &mut net,
        "message.edit",
        g,
        json!({ "message_id": id, "content": "x" }),
    );
    assert_eq!(code(&not_mine), "FORBIDDEN");
    let edited = ok(&f.members[0].call(
        &mut net,
        "message.edit",
        g,
        json!({ "message_id": id, "content": "typo" }),
    ));
    assert_eq!(edited["sequence"], 2);
    let not_mod = f.members[1].call(&mut net, "message.delete", g, json!({ "message_id": id }));
    assert_eq!(code(&not_mod), "FORBIDDEN");
    let deleted = ok(&f.owner.call(
        &mut net,
        "message.delete",
        g,
        json!({ "message_id": id, "reason": "spam" }),
    ));
    assert_eq!(deleted["sequence"], 3);
    f.members[1].pull(&mut net);
    let kinds: Vec<_> = f.members[1]
        .events
        .iter()
        .filter(|e| e["stream"] == "channel")
        .map(|e| e["type"].clone())
        .collect();
    assert_eq!(
        kinds,
        vec![
            json!("message.created"),
            json!("message.updated"),
            json!("message.deleted")
        ]
    );
    let hist = ok(&f.members[1].call(&mut net, "message.history", g, json!({ "limit": 10 })));
    assert!(
        hist["messages"].as_array().unwrap().is_empty(),
        "deleted messages are omitted"
    );
}

#[test]
fn snapshot_parts_and_leaving() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Leavers", 2);
    let m = &mut f.members[0];
    let snap = ok(&m.call(
        &mut net,
        "sync.snapshot",
        None,
        json!({ "part": "community" }),
    ));
    assert_eq!(snap["items"][0]["member"]["member_id"], json!(m.member));
    assert_eq!(
        snap["items"][0]["member"]["state"],
        json!({ "t": "active" })
    );
    let roles = ok(&m.call(&mut net, "sync.snapshot", None, json!({ "part": "roles" })));
    assert_eq!(roles["items"][0]["role_id"], "AAAAAAAAAAAAAAAAAAAAAA");
    let channels = ok(&m.call(
        &mut net,
        "sync.snapshot",
        None,
        json!({ "part": "channels", "limit": 1 }),
    ));
    assert_eq!(channels["items"][0]["head_seq"], 0);
    ok(&m.call(&mut net, "community.leave", None, json!({})));
    let after = m.call(&mut net, "community.get", None, json!({}));
    assert_eq!(code(&after), "NOT_BOUND");
    // Member events go in the community's next batch (§10.5), at most every 3 s.
    net.advance(3_000);
    f.members[1].pull(&mut net);
    assert_eq!(f.members[1].events_of("member.left").len(), 1);
    net.advance(60_000);
    assert!(
        net.transport
            .controls
            .contains(&Control::Close(f.members[0].tref.clone()))
    );
}
