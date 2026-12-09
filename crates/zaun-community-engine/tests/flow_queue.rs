//! Flow control (specification §10.5): a full window queues instead of stalling; a stall
//! comes only from two minutes without an ack or a queue overflow, and lasts until
//! `sync.resume`; a member that missed pushes (a stall, or events while it was inactive) is
//! told with `sync.resume_hint` the next time it speaks, so nothing is lost silently.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::{Value, json};
use support::{Client, Net, community, ok};

fn post(net: &mut Net, owner: &mut Client, ch: zaun_community_protocol::ids::ChannelId, n: usize) {
    for i in 0..n {
        net.advance(600);
        ok(&owner.call(
            net,
            "message.send",
            Some(ch),
            json!({"content": format!("m{i}")}),
        ));
    }
}

fn created(c: &Client) -> Vec<u64> {
    c.events
        .iter()
        .filter(|e| e["type"] == "message.created")
        .filter_map(|e| e["sequence"].as_u64())
        .collect()
}

fn hints(c: &Client) -> usize {
    c.events_of("sync.resume_hint").len()
}

#[test]
fn a_full_window_queues_and_nothing_is_lost() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Queue", 1);
    let ch = f.general;
    // Each post is its own batch: 60 messages fill the 48-message window.
    post(&mut net, &mut f.owner, ch, 30);
    // The member is still active (it acks), so the rest queue rather than stall.
    f.members[0].pull(&mut net);
    post(&mut net, &mut f.owner, ch, 30);
    let m = &mut f.members[0];
    m.pull(&mut net);
    let got = created(m).len();
    assert!(got < 60, "the window held some back: {got}");
    ok(&m.ack(&mut net));
    m.pull(&mut net);
    ok(&m.ack(&mut net));
    m.pull(&mut net);
    let seqs = created(m);
    assert_eq!(seqs.len(), 60, "every event arrived once the member acked");
    assert!(seqs.windows(2).all(|w| w[1] == w[0] + 1), "{seqs:?}");
    assert_eq!(hints(m), 0);
}

#[test]
fn a_stall_lasts_until_resume_and_the_member_is_told() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Stall", 1);
    let ch = f.general;
    post(&mut net, &mut f.owner, ch, 2);
    f.members[0].pull(&mut net);
    // Two minutes without an ack while frames are in flight: stalled. Commands keep it
    // active, but it hears nothing.
    for _ in 0..5 {
        net.advance(30_000);
        ok(&f.members[0].call(&mut net, "community.get", None, json!({})));
    }
    let before = created(&f.members[0]).len();
    post(&mut net, &mut f.owner, ch, 3);
    let m = &mut f.members[0];
    m.pull(&mut net);
    assert_eq!(created(m).len(), before, "nothing pushed while stalled");
    assert_eq!(hints(m), 1, "told at its next command");
    // An ack does not end the stall, and the hint is not repeated.
    ok(&m.ack(&mut net));
    m.pull(&mut net);
    assert_eq!(hints(m), 1);
    post(&mut net, &mut f.owner, ch, 1);
    let m = &mut f.members[0];
    m.pull(&mut net);
    assert_eq!(created(m).len(), before);
    // `sync.resume` reads what was missed and lifts the stall.
    let after = created(m).into_iter().max().unwrap_or(0);
    let r = ok(&m.call(
        &mut net,
        "sync.resume",
        None,
        json!({"member_after": 0, "channels": [{"channel_id": ch, "after": after}]}),
    ));
    let read: Vec<&Value> = r["channels"][0]["events"]
        .as_array()
        .unwrap()
        .iter()
        .collect();
    assert!(
        read.iter()
            .filter(|e| e["type"] == "message.created")
            .count()
            >= 4,
        "{r}"
    );
    post(&mut net, &mut f.owner, ch, 1);
    let m = &mut f.members[0];
    m.pull(&mut net);
    assert_eq!(created(m).len(), before + 1, "pushed again");
}

#[test]
fn a_frame_sent_long_after_the_last_ack_does_not_stall() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Quiet", 1);
    let ch = f.general;
    f.members[0].pull(&mut net);
    ok(&f.members[0].ack(&mut net));
    // Its last ack is over two minutes old when a response, then two posts, go out.
    net.advance(150_000);
    ok(&f.members[0].call(&mut net, "community.get", None, json!({})));
    net.advance(30_000);
    post(&mut net, &mut f.owner, ch, 1);
    net.advance(1_000);
    post(&mut net, &mut f.owner, ch, 1);
    let m = &mut f.members[0];
    m.pull(&mut net);
    assert_eq!(created(m).len(), 2);
    assert_eq!(hints(m), 0);
}

#[test]
fn a_member_still_owed_a_catch_up_is_told_again_after_a_minute() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Again", 1);
    let ch = f.general;
    post(&mut net, &mut f.owner, ch, 1);
    for _ in 0..5 {
        net.advance(30_000);
        ok(&f.members[0].call(&mut net, "community.get", None, json!({})));
    }
    post(&mut net, &mut f.owner, ch, 1);
    ok(&f.members[0].call(&mut net, "community.get", None, json!({})));
    f.members[0].pull(&mut net);
    assert_eq!(hints(&f.members[0]), 1);
    net.advance(10_000);
    ok(&f.members[0].call(&mut net, "community.get", None, json!({})));
    f.members[0].pull(&mut net);
    assert_eq!(hints(&f.members[0]), 1, "not again so soon");
    net.advance(60_000);
    ok(&f.members[0].call(&mut net, "community.get", None, json!({})));
    f.members[0].pull(&mut net);
    assert_eq!(hints(&f.members[0]), 2);
}

#[test]
fn an_inactive_member_that_missed_events_is_told_when_it_speaks() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Idle", 2);
    let ch = f.general;
    // Both members go quiet for more than five minutes; events happen meanwhile.
    net.advance(6 * 60_000);
    post(&mut net, &mut f.owner, ch, 2);
    let m = &mut f.members[0];
    m.pull(&mut net);
    assert!(created(m).is_empty(), "inactive: no pushes");
    ok(&m.call(&mut net, "community.get", None, json!({})));
    m.pull(&mut net);
    assert_eq!(hints(m), 1);
    // A member that catches up with `sync.resume` first needs no further hint (it stalled on
    // what was in flight from joining while away, and was told then).
    let other = &mut f.members[1];
    other.pull(&mut net);
    let told = hints(other);
    ok(&other.call(
        &mut net,
        "sync.resume",
        None,
        json!({"member_after": 0, "channels": []}),
    ));
    ok(&other.call(&mut net, "community.get", None, json!({})));
    other.pull(&mut net);
    assert_eq!(hints(other), told);
}

#[test]
fn an_idle_member_that_stalls_is_told_at_once() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Idle stall", 1);
    let ch = f.general;
    post(&mut net, &mut f.owner, ch, 2);
    f.members[0].pull(&mut net);
    assert_eq!(hints(&f.members[0]), 0);
    // It never acks and never speaks: away, its queue holding what it was sent.
    net.advance(zaun_community_engine::conn::STALL_MS + 1_000);
    let m = &mut f.members[0];
    m.pull(&mut net);
    assert_eq!(hints(m), 1, "told when it stalled, not when it next speaks");
    // Speaking within the minute does not repeat it.
    ok(&m.call(&mut net, "community.get", None, json!({})));
    m.pull(&mut net);
    assert_eq!(hints(m), 1);
}
