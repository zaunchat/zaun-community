//! Bounds on what a quiet member is sent (specification §10.5): at most 8 signal-only
//! messages between its acks or commands, and `member.joined` / `member.left` /
//! `member.updated` coalesced into one batch per community per 3 s.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::membership_kit;
use crate::support;

use membership_kit::signal;
use serde_json::json;
use support::{Client, Net, community, invite, ok};

fn status(net: &mut Net, who: &mut Client, t: &str) {
    signal(
        net,
        who,
        "signal.presence",
        None,
        json!({ "status": { "t": t } }),
    );
}

#[test]
fn a_member_that_never_acks_is_sent_at_most_eight_signals() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Quiet", 2);
    for i in 0..12 {
        let t = if i % 2 == 0 { "online" } else { "idle" };
        status(&mut net, &mut f.members[1], t);
        net.advance(3_000);
    }
    f.members[0].pull(&mut net);
    assert_eq!(f.members[0].events_of("signal.presence").len(), 8);
    // An ack (or any command) lets signals flow again.
    f.members[0].ack(&mut net);
    status(&mut net, &mut f.members[1], "dnd");
    net.advance(3_000);
    f.members[0].pull(&mut net);
    assert_eq!(f.members[0].events_of("signal.presence").len(), 9);
}

#[test]
fn member_events_are_coalesced_into_one_batch_per_three_seconds() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Batch", 0);
    let link = invite(&mut net, &mut f.owner);
    let c = f.genesis.community_id;
    let join = |net: &mut Net, i: usize| {
        let mut m = net.connect(&format!("batch-m{i}"));
        ok(&m.redeem(net, c, &link, &format!("member {i}")));
        m
    };
    let _first = join(&mut net, 0);
    f.owner.pull(&mut net);
    assert_eq!(
        f.owner.events_of("member.joined").len(),
        1,
        "the first at once"
    );
    let _more = [join(&mut net, 1), join(&mut net, 2)];
    f.owner.pull(&mut net);
    assert_eq!(f.owner.events_of("member.joined").len(), 1, "the rest wait");
    let before = f.owner.messages;
    net.advance(3_000);
    f.owner.pull(&mut net);
    let joined = f.owner.events_of("member.joined");
    let names: Vec<&str> = joined
        .iter()
        .map(|e| e["body"]["display_name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["member 0", "member 1", "member 2"], "in order");
    assert_eq!(f.owner.messages - before, 1, "in one message");
}
