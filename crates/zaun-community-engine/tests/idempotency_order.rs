//! Idempotency comes before the membership gate (specification §7.3): a retry of a command
//! that ran gets its stored response even if the member was suspended since.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::json;
use support::{Net, code, community, ok};
use zaun_community_protocol::ids::RequestId;

#[test]
fn a_retry_after_a_suspension_gets_the_stored_response() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Retry", 1);
    let (c, ch) = (f.owner.community, Some(f.general));
    let rid = RequestId::random().unwrap();
    let body = json!({ "content": "before" });
    let m = &mut f.members[0];
    let first = ok(&m.call_with(&mut net, "message.send", rid, c, ch, &body));
    let me = m.member;
    ok(&f.owner.call(
        &mut net,
        "membership.suspend",
        None,
        json!({ "member_id": me, "reason": "cool off" }),
    ));
    let m = &mut f.members[0];
    // Past the resend quiet time, so the host answers again (§7.3).
    net.advance(31_000);
    let again = ok(&m.call_with(&mut net, "message.send", rid, c, ch, &body));
    assert_eq!(again["message_id"], first["message_id"]);
    let fresh = m.call(&mut net, "message.send", ch, body);
    assert_eq!(code(&fresh), "SUSPENDED");
}
