//! Presence and custom status (specification §8.3, §10.5): typed activities, `invisible`
//! shown as `offline`, offline when the connection closes, `presence.list`, and a custom
//! status kept by the host, shown in member objects and cleared when it expires.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::membership_kit;
use crate::support;

use membership_kit::signal;
use serde_json::json;
use support::{Net, community, ok};
use zaun_community_engine::transport::Inbound;

#[test]
fn invisible_members_look_offline_and_lose_their_activity() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Inv", 1);
    let game = json!({ "type": "listening", "name": "lofi radio", "details": "track 3" });
    signal(
        &mut net,
        &mut f.members[0],
        "signal.presence",
        None,
        json!({ "status": { "t": "online" }, "activity": game }),
    );
    f.owner.pull(&mut net);
    let got = f.owner.events_of("signal.presence");
    assert_eq!(
        got.last().unwrap()["body"]["presences"][0]["activity"]["name"],
        "lofi radio"
    );
    let listed = ok(&f.owner.call(&mut net, "presence.list", None, json!({})));
    assert_eq!(listed["presences"].as_array().unwrap().len(), 1);
    assert_eq!(listed["presences"][0]["activity"]["type"], "listening");

    net.advance(3_001);
    signal(
        &mut net,
        &mut f.members[0],
        "signal.presence",
        None,
        json!({ "status": { "t": "invisible" }, "activity": game }),
    );
    // Going offline is held one window (§10.5).
    net.advance(3_000);
    f.owner.pull(&mut net);
    let last = f
        .owner
        .events_of("signal.presence")
        .last()
        .cloned()
        .unwrap();
    assert_eq!(last["body"]["presences"][0]["status"]["t"], "offline");
    assert!(last["body"]["presences"][0].get("activity").is_none());
    let listed = ok(&f.owner.call(&mut net, "presence.list", None, json!({})));
    assert!(listed["presences"].as_array().unwrap().is_empty());
}

#[test]
fn closing_the_connection_announces_offline() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Off", 1);
    signal(
        &mut net,
        &mut f.members[0],
        "signal.presence",
        None,
        json!({ "status": { "t": "dnd" } }),
    );
    f.owner.pull(&mut net);
    let before = f.owner.events_of("signal.presence").len();
    net.feed(Inbound::Closed(f.members[0].tref.clone()));
    net.advance(3_000);
    f.owner.pull(&mut net);
    let events = f.owner.events_of("signal.presence");
    assert_eq!(events.len(), before + 1);
    assert_eq!(
        events.last().unwrap()["body"]["presences"][0]["status"]["t"],
        "offline"
    );
}

#[test]
fn custom_status_is_kept_shown_and_expires() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Cst", 1);
    let me = f.members[0].member.unwrap();
    let set = ok(&f.members[0].call(
        &mut net,
        "member.status.set",
        None,
        json!({ "text": "Out for lunch", "emoji": "🍔", "expires_at": 5_000_000_000_000u64 }),
    ));
    assert_eq!(set["status_text"], "Out for lunch");
    // Member events go in the community's next batch (§10.5), at most every 3 s.
    net.advance(3_000);
    f.owner.pull(&mut net);
    let updated = f.owner.events_of("member.updated");
    assert_eq!(updated.last().unwrap()["body"]["status_emoji"], "🍔");
    let seen = ok(&f
        .owner
        .call(&mut net, "member.get", None, json!({ "member_id": me })));
    assert_eq!(seen["status_text"], "Out for lunch");

    // A short one clears itself, and everyone hears about it.
    let soon = zaun_community_engine::clock::Clock::now_ms(&*net.clock) + 2_000;
    ok(&f.members[0].call(
        &mut net,
        "member.status.set",
        None,
        json!({ "text": "brb", "expires_at": soon }),
    ));
    f.owner.pull(&mut net);
    let before = f.owner.events_of("member.updated").len();
    net.advance(3_000);
    f.owner.pull(&mut net);
    let updates = f.owner.events_of("member.updated");
    // The set and its expiry came within one batch window: both, in order.
    assert_eq!(updates.len(), before + 2);
    assert_eq!(updates[before]["body"]["status_text"], "brb");
    assert!(updates.last().unwrap()["body"].get("status_text").is_none());
    let seen = ok(&f
        .owner
        .call(&mut net, "member.get", None, json!({ "member_id": me })));
    assert!(seen.get("status_text").is_none());

    // An empty body clears it; a too long text is refused.
    ok(&f.members[0].call(&mut net, "member.status.set", None, json!({ "text": "x" })));
    let cleared = ok(&f.members[0].call(&mut net, "member.status.set", None, json!({})));
    assert!(cleared.get("status_text").is_none());
    let long = f.members[0].call(
        &mut net,
        "member.status.set",
        None,
        json!({ "text": "a".repeat(129) }),
    );
    assert_eq!(support::code(&long), "PAYLOAD_TOO_LARGE");
}
