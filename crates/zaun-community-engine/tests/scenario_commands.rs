//! Scenarios 2 and 3: slowmode, and idempotent retries.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::json;
use support::{Net, code, community, ok};
use zaun_community_engine::conn::REPEAT_QUIET_MS;
use zaun_community_protocol::ids::{ChannelId, RequestId};

#[test]
fn slowmode_is_enforced_with_retry_after() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Slow", 1);
    let ch = ok(&f.owner.call(
        &mut net,
        "channel.create",
        None,
        json!({ "kind": { "t": "text" }, "name": "slow", "slowmode_s": 10 }),
    ));
    let ch: ChannelId = serde_json::from_value(ch["channel_id"].clone()).unwrap();
    let m = &mut f.members[0];
    ok(&m.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({ "content": "first" }),
    ));
    net.clock.advance(4_000);
    let slow = m.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({ "content": "second" }),
    );
    assert_eq!(code(&slow), "SLOWMODE_ACTIVE");
    assert_eq!(slow["error"]["retry_after_ms"], 6_000);
    net.clock.advance(6_000);
    ok(&m.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({ "content": "second" }),
    ));
    // The owner is exempt.
    ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({ "content": "a" }),
    ));
    ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({ "content": "b" }),
    ));
}

#[test]
fn a_retry_is_replayed_once_and_a_reused_id_conflicts() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Retry", 1);
    let general = Some(f.general);
    let community_id = f.owner.community;
    let rid = RequestId::random().unwrap();
    let body = json!({ "content": "only once" });
    let first = f.members[0].call_with(&mut net, "message.send", rid, community_id, general, &body);
    // Past the time a resend is left unanswered while the first answer is on its way.
    net.advance(REPEAT_QUIET_MS);
    let again = f.members[0].call_with(&mut net, "message.send", rid, community_id, general, &body);
    assert_eq!(ok(&first), ok(&again));
    f.owner.pull(&mut net);
    assert_eq!(
        f.owner.events_of("message.created").len(),
        1,
        "no second event"
    );
    let history = ok(&f
        .owner
        .call(&mut net, "message.history", general, json!({ "limit": 10 })));
    assert_eq!(history["messages"].as_array().unwrap().len(), 1);

    let other = json!({ "content": "something else" });
    let reused =
        f.members[0].call_with(&mut net, "message.send", rid, community_id, general, &other);
    assert_eq!(code(&reused), "CONFLICT");
    assert_eq!(reused["error"]["reason"], "request_id_reused");

    // A recorded failure is replayed too; a transient one is not recorded.
    let rid2 = RequestId::random().unwrap();
    let bad_channel = Some(ChannelId::random().unwrap());
    let nf = f.members[0].call_with(
        &mut net,
        "message.send",
        rid2,
        community_id,
        bad_channel,
        &body,
    );
    assert_eq!(code(&nf), "NOT_FOUND");
    net.advance(REPEAT_QUIET_MS);
    let nf2 = f.members[0].call_with(
        &mut net,
        "message.send",
        rid2,
        community_id,
        bad_channel,
        &body,
    );
    assert_eq!(nf, nf2);
}

#[test]
fn unimplemented_commands_answer_not_implemented() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Stubs", 0);
    let resp = f
        .owner
        .call(&mut net, "verification.request", None, json!({}));
    // Reserved named commands (§8.11) are known but not part of v1.
    assert_eq!(code(&resp), "UNSUPPORTED_FEATURE");
    assert!(resp["error"]["feature"].is_string());
    let unknown = f.owner.call(&mut net, "nonsense.command", None, json!({}));
    assert_eq!(code(&unknown), "UNSUPPORTED_COMMAND");
}
