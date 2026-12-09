//! A resend whose answer is still on its way is not answered again (§7.3): SimpleX delivers
//! in order, so a second copy would only queue behind the first. A later resend, a resend
//! after a transient error, and a resend after a new hello are answered.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_engine::conn::REPEAT_QUIET_MS;
use zaun_community_protocol::ids::{ChannelId, CommunityId, RequestId};

/// Sends `kind` with `rid` again and returns how many transport messages came back.
fn resend(
    net: &mut Net,
    who: &mut Client,
    kind: &str,
    rid: RequestId,
    channel: Option<ChannelId>,
    body: &Value,
) -> usize {
    let community: Option<CommunityId> = who.community;
    let text = who.envelope(kind, rid, community, channel, body);
    let before = who.messages;
    who.send_text(net, &text);
    who.messages - before
}

#[test]
fn a_read_resent_while_its_answer_is_on_its_way_is_not_answered_again() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Quiet", 1);
    let m = &mut f.members[0];
    let rid = RequestId::random().unwrap();
    let body = json!({ "part": "channels" });
    let c = m.community;
    ok(&m.call_with(&mut net, "sync.snapshot", rid, c, None, &body));
    net.advance(2_000);
    assert_eq!(resend(&mut net, m, "sync.snapshot", rid, None, &body), 0);
    net.advance(REPEAT_QUIET_MS - 2_001);
    assert_eq!(resend(&mut net, m, "sync.snapshot", rid, None, &body), 0);
    // From then on the client may have lost it: answered again.
    net.advance(1);
    ok(&m.call_with(&mut net, "sync.snapshot", rid, c, None, &body));
    assert!(net.engine.take_diagnostics().is_empty());
}

#[test]
fn a_command_resent_at_once_is_neither_answered_nor_run_again() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Quiet", 1);
    let general = Some(f.general);
    let rid = RequestId::random().unwrap();
    let body = json!({ "content": "once" });
    let c = f.members[0].community;
    ok(&f.members[0].call_with(&mut net, "message.send", rid, c, general, &body));
    assert_eq!(
        resend(
            &mut net,
            &mut f.members[0],
            "message.send",
            rid,
            general,
            &body
        ),
        0
    );
    // Another body under the same id is not a resend: it still conflicts.
    let other = json!({ "content": "twice" });
    let reused = f.members[0].call_with(&mut net, "message.send", rid, c, general, &other);
    assert_eq!(code(&reused), "CONFLICT");
    f.owner.pull(&mut net);
    assert_eq!(f.owner.events_of("message.created").len(), 1);
}

#[test]
fn a_resend_after_a_transient_error_is_answered() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Quiet", 1);
    let ch = ok(&f.owner.call(
        &mut net,
        "channel.create",
        None,
        json!({ "kind": { "t": "text" }, "name": "slow", "slowmode_s": 10 }),
    ));
    let ch: ChannelId = serde_json::from_value(ch["channel_id"].clone()).unwrap();
    let m = &mut f.members[0];
    let c = m.community;
    ok(&m.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({ "content": "first" }),
    ));
    let rid = RequestId::random().unwrap();
    let body = json!({ "content": "second" });
    let slow = m.call_with(&mut net, "message.send", rid, c, Some(ch), &body);
    assert_eq!(code(&slow), "SLOWMODE_ACTIVE");
    net.advance(10_000);
    ok(&m.call_with(&mut net, "message.send", rid, c, Some(ch), &body));
}

#[test]
fn a_new_hello_lets_earlier_requests_be_answered_again() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Quiet", 1);
    let m = &mut f.members[0];
    let rid = RequestId::random().unwrap();
    let body = json!({ "part": "roles" });
    let c = m.community;
    ok(&m.call_with(&mut net, "sync.snapshot", rid, c, None, &body));
    // The client started a new session: it may have dropped what it was sent before.
    m.hello(&mut net, c);
    ok(&m.call_with(&mut net, "sync.snapshot", rid, c, None, &body));
}
