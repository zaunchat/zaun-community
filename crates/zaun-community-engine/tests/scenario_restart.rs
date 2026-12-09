//! Scenario 6: bindings and state survive dropping and re-opening the engine.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::json;
use support::{Net, code, community, ok};
use zaun_community_protocol::ids::RequestId;

#[test]
fn bindings_and_state_survive_a_restart() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Durable", 1);
    let general = Some(f.general);
    let community_id = f.owner.community;
    let rid = RequestId::random().unwrap();
    let body = json!({ "content": "before restart" });
    let sent =
        ok(&f.members[0].call_with(&mut net, "message.send", rid, community_id, general, &body));

    net.restart();

    let m = &mut f.members[0];
    let early = m.call(&mut net, "community.get", None, json!({}));
    assert_eq!(
        code(&early),
        "HELLO_REQUIRED",
        "a new session must say hello"
    );
    let welcome = m.hello(&mut net, None);
    assert_eq!(welcome["binding"]["member_id"], json!(m.member));
    assert_eq!(welcome["binding"]["community_id"], json!(community_id));
    assert!(welcome["descriptor"].is_object());
    // The idempotency record survived: the retry is replayed, not re-executed.
    let replay = ok(&m.call_with(&mut net, "message.send", rid, community_id, general, &body));
    assert_eq!(replay, sent);
    ok(&m.call(
        &mut net,
        "message.send",
        general,
        json!({ "content": "after restart" }),
    ));

    f.owner.hello(&mut net, None);
    let resumed = ok(&f.owner.call(
        &mut net,
        "sync.resume",
        None,
        json!({ "member_after": 0, "channels": [{ "channel_id": f.general, "after": 0 }] }),
    ));
    let contents: Vec<_> = resumed["channels"][0]["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["body"]["content"].clone())
        .collect();
    assert_eq!(
        contents,
        vec![json!("before restart"), json!("after restart")]
    );
    let info = ok(&f.owner.call(&mut net, "community.get", None, json!({})));
    assert_eq!(info["owner_id"], json!(f.owner.member));
}

#[test]
fn a_re_announced_connection_keeps_its_binding_after_a_restart() {
    let mut net = Net::new();
    assert_eq!(
        net.config.text_budget, 13_124,
        "the default budget fragments create/welcome"
    );
    let mut f = community(&mut net, "Reannounce", 1);
    net.restart();
    // The SimpleX adapter re-announces every existing contact after a restart.
    for c in [&f.owner, &f.members[0]] {
        net.feed(zaun_community_engine::transport::Inbound::Opened(
            c.tref.clone(),
        ));
    }
    // No deadline was created for them: they are not closed as unbound.
    net.advance(zaun_community_protocol::limits::UNBOUND_DEADLINE_MS + 1);
    assert!(
        net.transport.controls.is_empty(),
        "{:?}",
        net.transport.controls
    );
    let m = &mut f.members[0];
    let welcome = m.hello(&mut net, None);
    assert_eq!(welcome["binding"]["member_id"], json!(m.member));
    ok(&m.call(
        &mut net,
        "message.send",
        Some(f.general),
        json!({ "content": "still here" }),
    ));
    f.owner.hello(&mut net, None);
    ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(f.general),
        json!({ "content": "welcome back" }),
    ));
    f.members[0].pull(&mut net);
    assert!(
        f.members[0]
            .events_of("message.created")
            .iter()
            .any(|e| e["body"]["content"] == "welcome back")
    );
}

#[test]
fn a_restarted_host_tells_each_bound_client_to_say_hello() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Nudge", 1);
    let mut stranger = net.connect("stranger");
    stranger.pull(&mut net);
    net.restart();
    for c in [&f.owner, &f.members[0], &stranger] {
        net.feed(zaun_community_engine::transport::Inbound::Opened(
            c.tref.clone(),
        ));
    }
    let nudged = |c: &mut support::Client, net: &mut Net| {
        c.pull(net);
        c.responses
            .iter()
            .filter(|r| r["request_id"].is_null() && r["error"]["code"] == "HELLO_REQUIRED")
            .count()
    };
    assert_eq!(
        nudged(&mut f.members[0], &mut net),
        1,
        "a bound member hears it at once"
    );
    assert_eq!(nudged(&mut f.owner, &mut net), 1);
    assert_eq!(
        nudged(&mut stranger, &mut net),
        0,
        "an unbound connection is not told"
    );
}
