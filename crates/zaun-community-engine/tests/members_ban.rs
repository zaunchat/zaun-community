//! `member.ban`, `member.unban`, `member.bans` (specification §8.3, governance.md §8).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::json;
use support::{Net, code, community, invite, ok};
use zaun_community_engine::transport::Control;

#[test]
fn a_banned_key_cannot_return_but_a_new_key_can() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Bans", 2);
    let g = Some(f.general);
    let link = invite(&mut net, &mut f.owner);
    let m0_invite = ok(&f.members[0].call(
        &mut net,
        "invite.create",
        None,
        json!({ "max_uses": 0, "expires_in_s": null }),
    ));
    let m0_secret = support::secret_of(m0_invite["link"].as_str().unwrap());
    ok(&f.members[0].call(&mut net, "message.send", g, json!({ "content": "spam" })));
    ok(&f.members[0].call(&mut net, "message.send", g, json!({ "content": "more" })));
    let banned_id = f.members[0].member;
    let body = json!({ "member_id": banned_id, "reason": "spam", "delete_messages_s": 3600 });
    let ban_id =
        ok(&f.owner.call(&mut net, "member.ban", None, body))["banned"][0]["ban_id"].clone();

    let m0 = &mut f.members[0];
    m0.pull(&mut net);
    let removed = m0.events_of("member.removed");
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0]["body"]["reason"], json!({ "t": "banned" }));
    let banned: Vec<_> = m0
        .responses
        .iter()
        .filter(|r| r["error"]["code"] == "BANNED")
        .collect();
    assert_eq!(banned.len(), 1, "BANNED is sent once");
    // The connection waits for the client's next hello, then closes after the grace period.
    let tref = f.members[0].tref.clone();
    net.advance(60_000);
    assert!(
        !net.transport
            .controls
            .contains(&Control::Close(tref.clone()))
    );
    f.members[0].hello(&mut net, Some(f.genesis.community_id));
    net.advance(60_000);
    assert!(net.transport.controls.contains(&Control::Close(tref)));

    let m1 = &mut f.members[1];
    m1.pull(&mut net);
    assert_eq!(m1.events_of("member.left").len(), 1);
    let bulk = m1.events_of("messages.bulk_deleted");
    assert_eq!(bulk.len(), 1);
    assert_eq!(bulk[0]["body"]["message_ids"].as_array().unwrap().len(), 2);
    let hist = ok(&m1.call(&mut net, "message.history", g, json!({ "limit": 10 })));
    assert!(hist["messages"].as_array().unwrap().is_empty());

    let mut again = net.connect("same-key");
    again.key = f.members[0].key.clone();
    let r = again.redeem(&mut net, f.genesis.community_id, &link, "back");
    assert_eq!(code(&r), "INVITE_INVALID", "a banned key cannot redeem");
    let mut fresh = net.connect("new-key");
    let r = fresh.redeem(&mut net, f.genesis.community_id, &m0_secret, "x");
    assert_eq!(
        code(&r),
        "INVITE_INVALID",
        "the banned member's invitations are revoked"
    );
    ok(&fresh.redeem(&mut net, f.genesis.community_id, &link, "new me"));

    let page = ok(&f
        .owner
        .call(&mut net, "member.bans", None, json!({ "limit": 10 })));
    assert_eq!(page["bans"][0]["ban_id"], ban_id);
    assert_eq!(page["bans"][0]["display_name"], "member 0");
    assert_eq!(page["bans"][0]["reason"], "spam");
    assert!(page.get("next").is_none());
    let denied = f.members[1].call(&mut net, "member.bans", None, json!({ "limit": 10 }));
    assert_eq!(code(&denied), "FORBIDDEN");

    let u = f
        .owner
        .call(&mut net, "member.unban", None, json!({ "ban_id": ban_id }));
    ok(&u);
    let gone = f
        .owner
        .call(&mut net, "member.unban", None, json!({ "ban_id": ban_id }));
    assert_eq!(code(&gone), "NOT_FOUND");
    let mut back = net.connect("unbanned");
    back.key = f.members[0].key.clone();
    let r = ok(&back.redeem(&mut net, f.genesis.community_id, &link, "back"));
    assert_eq!(
        r["member_id"],
        json!(banned_id),
        "same key, same member, admission again"
    );
}

#[test]
fn bans_page_with_next() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Pages", 3);
    for m in &f.members {
        let body =
            json!({ "member_id": m.member, "delete_messages_s": 0, "revoke_invites": false });
        ok(&f.owner.call(&mut net, "member.ban", None, body));
    }
    let again = json!({ "member_id": f.members[0].member, "delete_messages_s": 0 });
    let r = f.owner.call(&mut net, "member.ban", None, again);
    assert_eq!(code(&r), "CONFLICT", "already banned");
    let first = ok(&f
        .owner
        .call(&mut net, "member.bans", None, json!({ "limit": 2 })));
    assert_eq!(first["bans"].as_array().unwrap().len(), 2);
    let next = first["next"].clone();
    assert_eq!(next, first["bans"][1]["ban_id"]);
    let second = ok(&f.owner.call(
        &mut net,
        "member.bans",
        None,
        json!({ "limit": 2, "after": next }),
    ));
    assert_eq!(second["bans"].as_array().unwrap().len(), 1);
    assert!(second.get("next").is_none());
    let gone = f.owner.call(
        &mut net,
        "member.get",
        None,
        json!({ "member_id": f.members[0].member }),
    );
    assert_eq!(code(&gone), "NOT_FOUND", "banned members are not listed");
}
