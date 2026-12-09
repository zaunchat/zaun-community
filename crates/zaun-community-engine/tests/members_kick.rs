//! `member.kick` and `member.timeout` (specification §6.1, §8.3).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::json;
use support::{Net, code, community, invite, ok};
use zaun_community_engine::transport::Control;

#[test]
fn kick_ends_the_binding_and_closes_the_connection() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Kicks", 2);
    let link = invite(&mut net, &mut f.owner);
    let kicked = f.members[0].member;
    let body = json!({ "member_id": kicked, "reason": "rude" });
    ok(&f.owner.call(&mut net, "member.kick", None, body));

    let m0 = &mut f.members[0];
    m0.pull(&mut net);
    let removed = m0.events_of("member.removed");
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0]["body"]["reason"], json!({ "t": "kicked" }));
    assert_eq!(
        code(&m0.call(&mut net, "community.get", None, json!({}))),
        "NOT_BOUND"
    );
    let m1 = &mut f.members[1];
    // Member events go in the community's next batch (§10.5), at most every 3 s.
    net.advance(3_000);
    m1.pull(&mut net);
    assert_eq!(
        m1.events_of("member.left")[0]["body"]["member_id"],
        json!(kicked)
    );
    let gone = m1.call(&mut net, "member.get", None, json!({ "member_id": kicked }));
    assert_eq!(code(&gone), "NOT_FOUND");
    assert!(
        !net.transport
            .controls
            .contains(&Control::Close(f.members[0].tref.clone()))
    );
    // The connection waits for the client's next hello (it may have been away), then
    // closes after the grace period.
    net.advance(60_000);
    let tref = f.members[0].tref.clone();
    let closed = |net: &Net| {
        net.transport
            .controls
            .contains(&Control::Close(tref.clone()))
    };
    assert!(!closed(&net));
    f.members[0].hello(&mut net, Some(f.genesis.community_id));
    net.advance(60_000);
    assert!(closed(&net), "the connection closes after the grace period");
    let mut back = net.connect("back");
    back.key = f.members[0].key.clone();
    let r = ok(&back.redeem(&mut net, f.genesis.community_id, &link, "back"));
    assert_eq!(r["member_id"], json!(kicked), "a kicked member may rejoin");
}

#[test]
fn timeout_blocks_sending_until_cleared() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Quiet", 1);
    let g = Some(f.general);
    let m = f.members[0].member;
    let until = net.clock_now() + 60_000;
    let r = ok(&f.owner.call(
        &mut net,
        "member.timeout",
        None,
        json!({ "member_id": m, "until": until }),
    ));
    assert_eq!(
        r["timeout_until"], until,
        "visible to TIMEOUT_MEMBERS holders"
    );
    let m0 = &mut f.members[0];
    let refused = m0.call(&mut net, "message.send", g, json!({ "content": "hi" }));
    assert_eq!(code(&refused), "TIMED_OUT");
    assert_eq!(refused["error"]["until"], until);
    m0.pull(&mut net);
    assert_eq!(m0.events_of("member.timed_out")[0]["body"]["until"], until);
    let own = ok(&m0.call(&mut net, "member.get", None, json!({ "member_id": m })));
    assert_eq!(own["timeout_until"], until);

    let far = net.clock_now() + 29 * 24 * 3_600_000;
    let r = f.owner.call(
        &mut net,
        "member.timeout",
        None,
        json!({ "member_id": m, "until": far }),
    );
    assert_eq!(code(&r), "BAD_REQUEST", "at most 28 days");
    let owner = json!({ "member_id": f.owner.member, "until": null });
    assert_eq!(
        code(&f.owner.call(&mut net, "member.timeout", None, owner)),
        "FORBIDDEN"
    );

    ok(&f.owner.call(
        &mut net,
        "member.timeout",
        None,
        json!({ "member_id": m, "until": null }),
    ));
    let m0 = &mut f.members[0];
    ok(&m0.call(&mut net, "message.send", g, json!({ "content": "back" })));
    m0.pull(&mut net);
    let cleared = m0.events_of("member.timed_out");
    assert_eq!(cleared.last().unwrap()["body"]["until"], json!(null));
    let other = m0.call(
        &mut net,
        "member.get",
        None,
        json!({ "member_id": f.owner.member }),
    );
    assert!(ok(&other).get("timeout_until").is_none());
}

#[test]
fn a_past_timeout_is_accepted_and_already_expired() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Past", 1);
    let m = f.members[0].member;
    let past = net.clock_now() - 1;
    ok(&f.owner.call(
        &mut net,
        "member.timeout",
        None,
        json!({ "member_id": m, "until": past }),
    ));
    let g = Some(f.general);
    ok(&f.members[0].call(&mut net, "message.send", g, json!({ "content": "free" })));
}

/// A member removed while its client was away: the `member.removed` sent then reaches the
/// client before its next welcome, which drops it, so the host says it again after that
/// welcome (specification §6.1).
#[test]
fn a_member_removed_while_away_hears_why_after_its_next_welcome() {
    for (command, reason) in [("member.kick", "kicked"), ("member.ban", "banned")] {
        let mut net = Net::new();
        let mut f = community(&mut net, "Away", 1);
        let m = f.members[0].member;
        let mut body = json!({ "member_id": m, "reason": "away" });
        if command == "member.ban" {
            body["delete_messages_s"] = json!(0);
        }
        ok(&f.owner.call(&mut net, command, None, body));
        // The client was closed: what the host sent then is lost to it.
        let away = &mut f.members[0];
        away.pull(&mut net);
        away.events.clear();
        // Days later it comes back on the same connection, which the host kept.
        net.advance(3 * 24 * 3_600_000);
        assert!(
            !net.transport
                .controls
                .contains(&Control::Close(away.tref.clone()))
        );
        let welcome = away.hello(&mut net, Some(f.genesis.community_id));
        assert!(welcome["binding"].is_null(), "the binding is revoked");
        away.pull(&mut net);
        let removed = away.events_of("member.removed");
        assert_eq!(removed.len(), 1, "{:?}", away.events);
        assert_eq!(removed[0]["body"]["reason"], json!({ "t": reason }));
        assert_eq!(removed[0]["community_id"], json!(f.genesis.community_id));
        // Then the session ends as usual.
        net.advance(60_000);
        assert!(
            net.transport
                .controls
                .contains(&Control::Close(away.tref.clone()))
        );
    }
}

#[test]
fn a_removed_members_connection_is_not_kept_forever() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Gone", 1);
    let body = json!({ "member_id": f.members[0].member, "reason": "x" });
    ok(&f.owner.call(&mut net, "member.kick", None, body));
    net.advance(7 * 24 * 3_600_000);
    assert!(
        net.transport
            .controls
            .contains(&Control::Close(f.members[0].tref.clone()))
    );
}

/// Kept connections count against the host's connection cap: past 100 waiting, a removed
/// member's connection closes after the usual grace period.
#[test]
fn at_most_a_hundred_removed_connections_wait() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Wave", 0);
    let link = invite(&mut net, &mut f.owner);
    for i in 0..101 {
        let mut m = net.connect(&format!("raider-{i}"));
        loop {
            let r = m.redeem(&mut net, f.genesis.community_id, &link, "raider");
            if r["error"]["code"] != "RATE_LIMITED" {
                ok(&r);
                break;
            }
            net.advance(r["error"]["retry_after_ms"].as_u64().unwrap());
        }
        f.members.push(m);
    }
    // Above the `moderation` budget (60 per minute): this test is about the removals.
    net.engine
        .set_rate_limit("member.moderation", 1_000, 60_000);
    net.engine.set_rate_limit("host.moderation", 1_000, 1_000);
    for i in 0..101 {
        let body = json!({ "member_id": f.members[i].member, "reason": "raid" });
        ok(&f.owner.call(&mut net, "member.kick", None, body));
    }
    net.advance(60_000);
    let closed: Vec<bool> = f
        .members
        .iter()
        .map(|m| {
            net.transport
                .controls
                .contains(&Control::Close(m.tref.clone()))
        })
        .collect();
    assert_eq!(closed.iter().filter(|c| **c).count(), 1, "the 101st");
    assert!(closed[100]);
}
