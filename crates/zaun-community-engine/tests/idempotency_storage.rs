//! Idempotency records (specification §7.3, `schema.md` "Retention and eviction"): at most
//! 1 000 per member, and an `invite.create` record keeps no invitation secret yet replays
//! the same working link.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;
use crate::support;

use serde_json::json;
use support::{Net, community, ok, secret_of};
use zaun_community_engine::conn::REPEAT_QUIET_MS;
use zaun_community_engine::repo::idempotency::{self, Record};
use zaun_community_engine::repo::members;
use zaun_community_protocol::ids::{MemberId, RequestId};

#[test]
fn a_member_keeps_at_most_1000_records_and_the_oldest_go_first() {
    let (_dir, mut w) = common::writer();
    let c = common::community_id(1);
    common::add_community(&mut w, c);
    let m = MemberId::random().unwrap();
    w.transaction(|tx| members::insert(tx, c, &common::active_member(m, 1, "m"), &[1; 8]))
        .unwrap();
    let rec = Record {
        command: "message.send".to_owned(),
        body_hash: [0; 32],
        response: "{}".to_owned(),
    };
    let ids: Vec<RequestId> = (0..1_005).map(|_| RequestId::random().unwrap()).collect();
    w.transaction(|tx| {
        for (i, id) in ids.iter().enumerate() {
            idempotency::put(tx, c, m, *id, &rec, 1_000 + i as u64, u64::MAX >> 12)?;
        }
        Ok::<_, rusqlite::Error>(())
    })
    .unwrap();
    let kept: i64 = w
        .conn()
        .query_row("SELECT count(*) FROM idempotency", [], |r| r.get(0))
        .unwrap();
    assert_eq!(kept, 1_000);
    let now = 5_000;
    for id in &ids[..5] {
        assert!(
            idempotency::get(w.conn(), c, m, *id, now)
                .unwrap()
                .is_none()
        );
    }
    for id in &ids[5..] {
        assert!(
            idempotency::get(w.conn(), c, m, *id, now)
                .unwrap()
                .is_some()
        );
    }
}

#[test]
fn the_cap_walks_the_members_index_without_sorting() {
    // It runs with every recorded command.
    let (_dir, w) = common::writer();
    let mut stmt = w
        .conn()
        .prepare(
            "EXPLAIN QUERY PLAN SELECT rowid FROM idempotency \
             WHERE community_id = ?1 AND member_id = ?2 \
             ORDER BY created_at DESC, rowid DESC LIMIT -1 OFFSET ?3",
        )
        .unwrap();
    let plan: Vec<String> = stmt
        .query_map(rusqlite::params![[1u8; 32], [2u8; 16], 1_000], |r| r.get(3))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let plan = plan.join("; ");
    assert!(plan.contains("idempotency_by_member"), "{plan}");
    assert!(!plan.contains("TEMP B-TREE"), "{plan}");
}

#[test]
fn a_replayed_invite_create_answers_the_same_link_without_storing_it() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Replay", 0);
    let rid = RequestId::random().unwrap();
    let body = json!({ "max_uses": 0, "expires_in_s": 3600 });
    let c = f.owner.community;
    let first = ok(&f
        .owner
        .call_with(&mut net, "invite.create", rid, c, None, &body));
    let link = first["link"].as_str().unwrap().to_owned();
    let secret = secret_of(&link);
    let stored: Vec<u8> = rusqlite::Connection::open(&net.path)
        .unwrap()
        .query_row(
            "SELECT response FROM idempotency WHERE request_id = ?1",
            [rid.as_bytes()],
            |r| r.get(0),
        )
        .unwrap();
    let stored = String::from_utf8(stored).unwrap();
    assert!(!stored.contains(&secret), "{stored}");
    assert!(!stored.contains("zaun://join/"), "{stored}");
    assert!(stored.contains(first["invite_id"].as_str().unwrap()));

    let invites = |net: &mut Net, f: &mut support::Fixture| {
        let listed = ok(&f
            .owner
            .call(net, "invite.list", None, json!({ "limit": 10 })));
        listed["invites"].as_array().unwrap().len()
    };
    let before = invites(&mut net, &mut f);
    net.advance(REPEAT_QUIET_MS + 1);
    let again = ok(&f
        .owner
        .call_with(&mut net, "invite.create", rid, c, None, &body));
    assert_eq!(again, first, "the replay is the same answer");
    assert_eq!(invites(&mut net, &mut f), before, "nothing ran twice");

    let mut joiner = net.connect("joiner");
    let admitted = joiner.redeem(&mut net, f.genesis.community_id, &secret, "late");
    ok(&admitted);
}
