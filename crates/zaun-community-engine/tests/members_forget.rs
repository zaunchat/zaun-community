//! A member who leaves or is kicked is forgotten (nickname, invitation and sponsor, custom
//! status, member key); the key hash stays, so a ban still matches and the same key comes
//! back to the same row.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::membership_kit;
use crate::support;

use rusqlite::Connection;
use serde_json::json;
use support::{Net, code, community, invite, ok};
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::ids::MemberId;
use zaun_community_protocol::signed::{AdmissionMode, VerificationLevel};

/// (nickname, member_key length, invited_by_invite set, member_key_hash length, status rows).
fn row(net: &Net, m: MemberId) -> (Option<String>, i64, bool, i64, i64) {
    let conn = Connection::open(&net.path).unwrap();
    let id = m.as_bytes().to_vec();
    let (nick, key, invited, hash) = conn
        .query_row(
            "SELECT nickname, length(member_key), invited_by_invite IS NOT NULL, \
             length(member_key_hash) FROM members WHERE member_id = ?1",
            [&id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    let status = conn
        .query_row(
            "SELECT count(*) FROM member_status WHERE member_id = ?1",
            [&id],
            |r| r.get(0),
        )
        .unwrap();
    (nick, key, invited, hash, status)
}

#[test]
fn leaving_and_being_kicked_forget_the_member_but_not_its_key_hash() {
    let mut net = Net::new();
    let mut f = community(&mut net, "forget", 2);
    let (leaver, kicked) = (f.members[0].member.unwrap(), f.members[1].member.unwrap());
    for m in &mut f.members {
        ok(&m.call(
            &mut net,
            "member.status.set",
            None,
            json!({"text": "around", "expires_at": 5_000_000_000_000u64}),
        ));
    }
    let before = row(&net, leaver);
    assert_eq!(before.0.as_deref(), Some("member 0"));
    assert!(before.1 > 1_000 && before.2 && before.4 == 1, "{before:?}");

    ok(&f.members[0].call(&mut net, "community.leave", None, json!({})));
    ok(&f
        .owner
        .call(&mut net, "member.kick", None, json!({"member_id": kicked})));
    for m in [leaver, kicked] {
        assert_eq!(row(&net, m), (None, 0, false, 32, 0), "{m:?}");
    }

    // The kicked key is banned by its hash; the key that left comes back to its row.
    ok(&f.owner.call(
        &mut net,
        "member.ban",
        None,
        json!({"member_id": kicked, "delete_messages_s": 0}),
    ));
    let link = invite(&mut net, &mut f.owner);
    let c = f.genesis.community_id;
    let mut banned = net.connect("kicked-again");
    banned.key = SecretKey::from_bytes(f.members[1].key.expose_secret());
    // A banned key is told the invitation is invalid (invite_redeem.rs); the same link
    // admits the other key just below, so it is the ban that refused it.
    assert_eq!(
        code(&banned.redeem(&mut net, c, &link, "again")),
        "INVITE_INVALID"
    );
    let mut back = net.connect("back");
    back.key = SecretKey::from_bytes(f.members[0].key.expose_secret());
    ok(&back.redeem(&mut net, c, &link, "returning"));
    assert_eq!(back.member, Some(leaver));
    let again = row(&net, leaver);
    assert_eq!(again.0.as_deref(), Some("returning"));
    assert_eq!(again.1, before.1, "the key is back");
    // Its messages still name it, and it can post.
    ok(&back.call(
        &mut net,
        "message.send",
        Some(f.general),
        json!({"content": "hello again"}),
    ));
}

#[test]
fn a_member_who_left_comes_back_by_request_with_its_key() {
    let mut net = Net::new();
    let (owner, _) =
        membership_kit::open_community(&mut net, AdmissionMode::Open, VerificationLevel::Low);
    let mut a = net.connect("a");
    let c = owner.community.unwrap();
    ok(&membership_kit::request(&mut net, &mut a, c, None));
    let id = a.member.unwrap();
    let joined = row(&net, id);
    ok(&a.call(&mut net, "community.leave", None, json!({})));
    assert_eq!(row(&net, id).1, 0, "the key is forgotten");
    let mut back = net.connect("a-back");
    back.key = SecretKey::from_bytes(a.key.expose_secret());
    ok(&membership_kit::request(&mut net, &mut back, c, None));
    assert_eq!(back.member, Some(id));
    assert_eq!(row(&net, id).1, joined.1, "the key is back");
}
