//! `member.kick` and `member.timeout` (specification §6.1, §8.3).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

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
    net.advance(60_000);
    assert!(
        net.transport
            .controls
            .contains(&Control::Close(f.members[0].tref.clone())),
        "the connection closes after the grace period"
    );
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
