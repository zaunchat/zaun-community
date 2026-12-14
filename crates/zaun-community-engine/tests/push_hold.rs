//! `push.hold` (specification §10.5 "Holding pushes"): a busy connection's pushes wait a
//! moment and go together in one message; a quiet one's go at once; a member's own command
//! takes what waits along with its answer; a client that did not offer it is pushed as before.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::membership_kit;
use crate::support;

use membership_kit::signal;
use serde_json::{Value, json};
use support::{Client, Fixture, Net, community, ok};
use zaun_community_engine::conn::{BUSY_GAP_MS, HOLD_MAX_MS, HOLD_MIN_MS};

/// A community whose one member said hello again, offering `caps`, views `general`, and has
/// read and acked everything; the clock then moves past a busy spell.
fn viewer(net: &mut Net, caps: &[&str]) -> Fixture {
    let mut f = community(net, "Hold", 1);
    let c = Some(f.genesis.community_id);
    let welcome = f.members[0].hello_with(net, c, caps);
    let listed = welcome["capabilities"].as_array().unwrap().clone();
    for cap in caps {
        assert!(listed.contains(&json!(cap)), "{cap} not listed");
    }
    let g = json!(f.general);
    signal(
        net,
        &mut f.members[0],
        "signal.presence",
        None,
        json!({ "viewing": g }),
    );
    f.members[0].pull(net);
    f.members[0].ack(net);
    // Past the member batches and presence lists of the set-up, then quiet.
    net.advance(4_000);
    f.members[0].pull(net);
    f.members[0].ack(net);
    net.advance(BUSY_GAP_MS + 1);
    f.members[0].pull(net);
    f.members[0].events.clear();
    f.members[0].messages = 0;
    f
}

fn post(net: &mut Net, who: &mut Client, ch: zaun_community_protocol::ids::ChannelId, text: &str) {
    ok(&who.call(net, "message.send", Some(ch), json!({ "content": text })));
}

fn contents(m: &Client) -> Vec<String> {
    m.events_of("message.created")
        .iter()
        .map(|e| e["body"]["content"].as_str().unwrap().to_owned())
        .collect()
}

/// Posts `n` messages by the owner, `gap_ms` apart.
fn burst(net: &mut Net, f: &mut Fixture, n: usize, gap_ms: u64) {
    for i in 0..n {
        post(net, &mut f.owner, f.general, &format!("post {i}"));
        net.advance(gap_ms);
    }
}

#[test]
fn a_quiet_connection_is_pushed_at_once() {
    let mut net = Net::new();
    let mut f = viewer(&mut net, &["frag", "push.hold"]);
    post(&mut net, &mut f.owner, f.general, "hello");
    f.members[0].pull(&mut net);
    assert_eq!(contents(&f.members[0]), ["hello"]);
    // Quiet again: the next one goes at once too.
    net.advance(BUSY_GAP_MS);
    post(&mut net, &mut f.owner, f.general, "again");
    f.members[0].pull(&mut net);
    assert_eq!(contents(&f.members[0]), ["hello", "again"]);
    assert_eq!(f.members[0].messages, 2);
}

#[test]
fn a_busy_connection_gets_what_follows_in_one_message_when_the_hold_ends() {
    let mut net = Net::new();
    let mut f = viewer(&mut net, &["frag", "push.hold"]);
    post(&mut net, &mut f.owner, f.general, "first");
    f.members[0].pull(&mut net);
    assert_eq!(f.members[0].messages, 1, "the first goes at once");
    // Three more within the busy gap: held.
    for i in 0..3 {
        net.advance(50);
        post(&mut net, &mut f.owner, f.general, &format!("held {i}"));
    }
    f.members[0].pull(&mut net);
    assert_eq!(contents(&f.members[0]), ["first"], "held, not sent");
    // The first hold of a spell is HOLD_MIN_MS from the first held post.
    net.advance(HOLD_MIN_MS - 100 - 1);
    f.members[0].pull(&mut net);
    assert_eq!(f.members[0].messages, 1);
    net.advance(1);
    f.members[0].pull(&mut net);
    assert_eq!(
        contents(&f.members[0]),
        ["first", "held 0", "held 1", "held 2"],
        "in order"
    );
    assert_eq!(f.members[0].messages, 2, "the three in one message");
}

#[test]
fn the_hold_grows_while_busy_up_to_its_cap_and_quiet_ends_it() {
    let mut net = Net::new();
    let mut f = viewer(&mut net, &["frag", "push.hold"]);
    post(&mut net, &mut f.owner, f.general, "start");
    // One post every 100 ms for 6 s: each push holds longer, never past HOLD_MAX_MS.
    let mut waits = Vec::new();
    let mut last = net.clock_now();
    let mut seen = 1;
    for i in 0..60 {
        net.advance(100);
        post(&mut net, &mut f.owner, f.general, &format!("p{i}"));
        f.members[0].pull(&mut net);
        let n = f.members[0].events_of("message.created").len();
        if n > seen {
            seen = n;
            let now = net.clock_now();
            waits.push(now - last);
            last = now;
        }
    }
    assert!(waits.len() >= 6, "pushes went: {waits:?}");
    assert!(waits.iter().all(|w| *w <= HOLD_MAX_MS + 100), "{waits:?}");
    assert!(
        waits.windows(2).take(4).all(|w| w[1] >= w[0]),
        "the hold grows: {waits:?}"
    );
    // At most one message a hold: far fewer messages than posts.
    assert!(
        f.members[0].messages <= 12,
        "{} messages",
        f.members[0].messages
    );
    net.advance(HOLD_MAX_MS);
    f.members[0].pull(&mut net);
    assert_eq!(
        f.members[0].events_of("message.created").len(),
        61,
        "none lost"
    );
    // Quiet: at once again.
    net.advance(BUSY_GAP_MS);
    f.members[0].pull(&mut net);
    let before = f.members[0].messages;
    post(&mut net, &mut f.owner, f.general, "after the spell");
    f.members[0].pull(&mut net);
    assert_eq!(f.members[0].messages, before + 1);
    assert_eq!(contents(&f.members[0]).last().unwrap(), "after the spell");
}

#[test]
fn a_command_takes_what_waits_along_with_its_answer() {
    let mut net = Net::new();
    let mut f = viewer(&mut net, &["frag", "push.hold"]);
    post(&mut net, &mut f.owner, f.general, "first");
    net.advance(50);
    post(&mut net, &mut f.owner, f.general, "held");
    f.members[0].pull(&mut net);
    assert_eq!(contents(&f.members[0]), ["first"]);
    // The member posts: its answer, the held post and its own message all go now.
    let g = f.general;
    post(&mut net, &mut f.members[0], g, "mine");
    assert_eq!(contents(&f.members[0]), ["first", "held", "mine"]);
}

#[test]
fn a_signal_rides_with_held_pushes() {
    let mut net = Net::new();
    let mut f = viewer(&mut net, &["frag", "push.hold"]);
    let g = json!(f.general);
    post(&mut net, &mut f.owner, f.general, "first");
    net.advance(50);
    post(&mut net, &mut f.owner, f.general, "held");
    f.members[0].pull(&mut net);
    let before = f.members[0].messages;
    // The owner types while the member's pushes are held: the typing list joins them.
    signal(&mut net, &mut f.owner, "signal.typing", Some(&g), json!({}));
    f.members[0].pull(&mut net);
    assert_eq!(f.members[0].messages, before, "nothing alone");
    net.advance(HOLD_MIN_MS);
    f.members[0].pull(&mut net);
    assert_eq!(f.members[0].messages, before + 1, "one message");
    assert_eq!(contents(&f.members[0]), ["first", "held"]);
    assert_eq!(f.members[0].events_of("signal.typing").len(), 1);
}

#[test]
fn a_client_that_did_not_offer_it_is_pushed_every_post_at_once() {
    let mut net = Net::new();
    let mut f = viewer(&mut net, &["frag"]);
    burst(&mut net, &mut f, 5, 50);
    f.members[0].pull(&mut net);
    assert_eq!(f.members[0].events_of("message.created").len(), 5);
    assert_eq!(f.members[0].messages, 5, "one message a post, as before");
}

#[test]
fn a_host_that_stops_sends_what_it_held() {
    let mut net = Net::new();
    let mut f = viewer(&mut net, &["frag", "push.hold"]);
    post(&mut net, &mut f.owner, f.general, "first");
    net.advance(50);
    post(&mut net, &mut f.owner, f.general, "held");
    f.members[0].pull(&mut net);
    assert_eq!(contents(&f.members[0]), ["first"]);
    let effects = net.engine.flush_held();
    net.transport.apply(effects);
    f.members[0].pull(&mut net);
    assert_eq!(contents(&f.members[0]), ["first", "held"]);
}

#[test]
fn a_held_push_still_reaches_a_member_that_views_none_by_mention() {
    let mut net = Net::new();
    let mut f = viewer(&mut net, &["frag", "push.hold"]);
    signal(
        &mut net,
        &mut f.members[0],
        "signal.presence",
        None,
        json!({ "viewing": Value::Null }),
    );
    let me = json!(f.members[0].member.unwrap());
    let mentions = json!({ "everyone": false, "members": [me], "roles": [] });
    for i in 0..3 {
        ok(&f.owner.call(
            &mut net,
            "message.send",
            Some(f.general),
            json!({ "content": format!("hey {i}"), "mentions": mentions }),
        ));
        net.advance(50);
    }
    net.advance(HOLD_MAX_MS);
    f.members[0].pull(&mut net);
    assert_eq!(contents(&f.members[0]), ["hey 0", "hey 1", "hey 2"]);
}
