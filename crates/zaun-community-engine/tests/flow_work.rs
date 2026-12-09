//! The engine's per-connection work follows what changed (specification §10.5 flow control at
//! scale): an ack flushes only its own connection's queue, however many other members have
//! events waiting for window room, and a tick runs only the connection timers that are due.
//! Measured with the engine's work counters, not with time.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::json;
use support::{Client, Net, community, ok};
use zaun_community_engine::Work;
use zaun_community_protocol::ids::ChannelId;

fn post(net: &mut Net, owner: &mut Client, ch: ChannelId, n: usize) {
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

fn since(net: &Net, before: Work) -> Work {
    let now = net.engine.work();
    Work {
        visits: now.visits - before.visits,
        flushes: now.flushes - before.flushes,
        batches: now.batches - before.batches,
        timers: now.timers - before.timers,
    }
}

#[test]
fn an_ack_flushes_only_its_own_queue_while_other_members_wait_for_room() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Work", 8);
    // 60 posts in their own batches fill every member's 48-message window; nobody acks, so
    // each member has events queued.
    post(&mut net, &mut f.owner, f.general, 60);
    let before = net.engine.work();
    let m = &mut f.members[0];
    m.pull(&mut net);
    ok(&m.ack(&mut net));
    let work = since(&net, before);
    assert_eq!(work.visits, 1, "only the acking connection is looked at");
    assert_eq!(work.flushes, 1, "only its queue is flushed: {work:?}");
    assert!(work.batches >= 1, "its freed window takes queued events");
    // The others still wait, untouched, until they ack themselves.
    let before = net.engine.work();
    let m = &mut f.members[1];
    m.pull(&mut net);
    ok(&m.ack(&mut net));
    assert_eq!(since(&net, before).flushes, 1);
}

#[test]
fn a_tick_runs_only_the_connection_timers_that_are_due() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Ticks", 8);
    post(&mut net, &mut f.owner, f.general, 3);
    net.tick();
    let before = net.engine.work();
    net.advance(1_000);
    let work = since(&net, before);
    assert_eq!(work.timers, 0, "no connection is due: {work:?}");
    assert_eq!(work.visits, 0, "nothing changed: {work:?}");
}
