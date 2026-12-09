//! The host's typing list is authoritative (specification §10.5): a stop goes at once, a
//! typist expires 6 s after its last signal, a post ends its author's typing, each list has a
//! higher `typing_seq`, and under backpressure the newest list is the one that gets through.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::membership_kit;
use crate::support;

use membership_kit::signal;
use serde_json::{Value, json};
use support::{Client, Fixture, Net, community, ok};

fn view(net: &mut Net, f: &mut Fixture) -> Value {
    let g = json!(f.general);
    signal(
        net,
        &mut f.owner,
        "signal.presence",
        None,
        json!({ "viewing": g }),
    );
    for m in &mut f.members {
        signal(net, m, "signal.presence", None, json!({ "viewing": g }));
    }
    g
}

fn start(net: &mut Net, who: &mut Client, g: &Value) {
    signal(net, who, "signal.typing", Some(g), json!({}));
}

fn stop(net: &mut Net, who: &mut Client, g: &Value) {
    signal(
        net,
        who,
        "signal.typing",
        Some(g),
        json!({ "stopped": true }),
    );
}

/// Every typing list `who` got so far, oldest first.
fn lists(net: &mut Net, who: &mut Client) -> Vec<Value> {
    who.pull(net);
    who.events_of("signal.typing")
        .into_iter()
        .map(|e| e["body"].clone())
        .collect()
}

fn names(body: &Value) -> Value {
    body.get("member_ids").cloned().unwrap_or(json!([]))
}

fn seq(body: &Value) -> u64 {
    body["typing_seq"].as_u64().unwrap()
}

#[test]
fn a_stop_reaches_viewers_at_once() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Stop", 1);
    let g = view(&mut net, &mut f);
    start(&mut net, &mut f.members[0], &g);
    assert_eq!(
        names(&lists(&mut net, &mut f.owner)[0]),
        json!([f.members[0].member])
    );
    // At once: no 3 s coalescing, no throttle for a stop that follows a start.
    stop(&mut net, &mut f.members[0], &g);
    let seen = lists(&mut net, &mut f.owner);
    assert_eq!(seen.len(), 2, "{seen:?}");
    assert_eq!(names(&seen[1]), json!([]), "the empty list: nobody types");
    assert!(seq(&seen[1]) > seq(&seen[0]));
    // A stop with nothing to stop sends nothing.
    stop(&mut net, &mut f.members[0], &g);
    assert_eq!(lists(&mut net, &mut f.owner).len(), 2);
    // Start/stop cannot flood the viewers: a start within 3 s of the last is still throttled.
    for _ in 0..5 {
        start(&mut net, &mut f.members[0], &g);
        stop(&mut net, &mut f.members[0], &g);
    }
    assert_eq!(
        lists(&mut net, &mut f.owner).len(),
        2,
        "no list for a throttled start"
    );
}

#[test]
fn a_stop_after_a_start_goes_even_when_the_commands_limit_is_spent() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Spent", 1);
    let g = view(&mut net, &mut f);
    start(&mut net, &mut f.members[0], &g);
    // Spend the member's `commands` bucket (120 per 6 s) with signals the host drops.
    for _ in 0..200 {
        signal(
            &mut net,
            &mut f.members[0],
            "signal.presence",
            None,
            json!({ "viewing": g }),
        );
    }
    stop(&mut net, &mut f.members[0], &g);
    let seen = lists(&mut net, &mut f.owner);
    assert_eq!(names(seen.last().unwrap()), json!([]), "{seen:?}");
}

#[test]
fn a_typist_expires_six_seconds_after_its_last_signal() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Expire", 1);
    let g = view(&mut net, &mut f);
    start(&mut net, &mut f.members[0], &g);
    assert_eq!(lists(&mut net, &mut f.owner).len(), 1);
    net.advance(5_999);
    assert_eq!(lists(&mut net, &mut f.owner).len(), 1, "still typing");
    net.advance(1);
    let seen = lists(&mut net, &mut f.owner);
    assert_eq!(seen.len(), 2);
    assert_eq!(names(&seen[1]), json!([]), "gone with no stop");
}

#[test]
fn a_post_ends_its_authors_typing() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Post", 1);
    let g = view(&mut net, &mut f);
    start(&mut net, &mut f.members[0], &g);
    assert_eq!(lists(&mut net, &mut f.owner).len(), 1);
    let general = f.general;
    ok(&f.members[0].call(
        &mut net,
        "message.send",
        Some(general),
        json!({ "content": "done typing" }),
    ));
    let seen = lists(&mut net, &mut f.owner);
    assert_eq!(seen.len(), 2);
    assert_eq!(names(&seen[1]), json!([]));
}

#[test]
fn anonymous_counts_follow_stops_and_posts() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Anon", 2);
    let general = f.general;
    ok(&f.owner.call(
        &mut net,
        "channel.update",
        Some(general),
        json!({ "typing": "anonymous" }),
    ));
    let g = view(&mut net, &mut f);
    start(&mut net, &mut f.members[0], &g);
    start(&mut net, &mut f.members[1], &g);
    net.advance(3_000);
    let count =
        |net: &mut Net, f: &mut Fixture| lists(net, &mut f.owner).last().unwrap()["count"].clone();
    assert_eq!(count(&mut net, &mut f), 2);
    stop(&mut net, &mut f.members[0], &g);
    assert_eq!(count(&mut net, &mut f), 1);
    ok(&f.members[1].call(
        &mut net,
        "message.send",
        Some(general),
        json!({ "content": "hi" }),
    ));
    assert_eq!(count(&mut net, &mut f), 0);
    for body in lists(&mut net, &mut f.owner) {
        assert!(body.get("member_ids").is_none(), "{body}");
    }
}

#[test]
fn under_backpressure_the_newest_list_gets_through() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Pressure", 1);
    let g = view(&mut net, &mut f);
    f.owner.pull(&mut net);
    ok(&f.owner.ack(&mut net));
    // The owner neither acks nor speaks: at most 8 signal-only messages reach it.
    for _ in 0..10 {
        start(&mut net, &mut f.members[0], &g);
        stop(&mut net, &mut f.members[0], &g);
        net.advance(3_000);
    }
    start(&mut net, &mut f.members[0], &g);
    let before = lists(&mut net, &mut f.owner);
    assert!(before.len() <= 8, "{}", before.len());
    assert_ne!(
        names(before.last().unwrap()),
        json!([f.members[0].member]),
        "the newest was held"
    );
    // Its next ack makes room: the newest list, and only it, arrives.
    ok(&f.owner.ack(&mut net));
    let after = lists(&mut net, &mut f.owner);
    assert_eq!(after.len(), before.len() + 1);
    let newest = after.last().unwrap();
    assert_eq!(names(newest), json!([f.members[0].member]));
    assert!(seq(newest) > seq(before.last().unwrap()));
}
