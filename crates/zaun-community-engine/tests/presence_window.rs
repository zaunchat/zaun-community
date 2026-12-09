//! Presence per window (specification §10.5): the changes of a community are collected and
//! sent as one `signal.presence` list per recipient at most every 3 s; only a change of what
//! others see is sent (an `invisible` member's updates are not), a flap inside the window is
//! dropped, and a member goes offline when it becomes inactive or says hello again.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::membership_kit;
use crate::support;

use membership_kit::signal;
use serde_json::{Value, json};
use support::{Client, Net, community, ok};
use zaun_community_protocol::ids::MemberId;

/// The presence entries of every `signal.presence` `who` received.
fn entries(who: &Client) -> Vec<Value> {
    who.events_of("signal.presence")
        .iter()
        .flat_map(|e| match e["body"]["presences"].as_array() {
            Some(list) => list.clone(),
            None => vec![e["body"].clone()],
        })
        .collect()
}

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
fn a_burst_of_changes_is_one_list_per_recipient_per_window() {
    let mut net = Net::new();
    let n = 12;
    let mut f = community(&mut net, "Burst", n);
    for m in &mut f.members {
        status(&mut net, m, "online");
    }
    net.advance(3_000);
    f.owner.pull(&mut net);
    for m in &mut f.members {
        m.pull(&mut net);
    }
    let owner_events = f.owner.events_of("signal.presence");
    let all: usize = f
        .members
        .iter()
        .map(|m| m.events_of("signal.presence").len())
        .sum::<usize>()
        + owner_events.len();
    eprintln!("signal.presence events for {n} members coming online: {all}");
    // The first change goes out at once, the other n - 1 in one list after the window.
    assert_eq!(owner_events.len(), 2, "{owner_events:?}");
    let seen = entries(&f.owner);
    assert_eq!(seen.len(), n);
    assert!(seen.iter().all(|e| e["status"]["t"] == "online"));
    for m in &f.members {
        let mine = entries(m);
        assert_eq!(mine.len(), n - 1, "everyone but itself");
        assert!(mine.iter().all(|e| e["member_id"] != json!(m.member)));
    }
    let list = &owner_events[1];
    assert_eq!(list["stream"], "live");
    assert!(list["actor_id"].is_null());
    let ids: Vec<MemberId> = list["body"]["presences"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| serde_json::from_value(e["member_id"].clone()).unwrap())
        .collect();
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    assert_eq!(ids, sorted, "sorted by member id");
}

#[test]
fn invisible_updates_do_not_repeat_offline() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Invis", 1);
    status(&mut net, &mut f.members[0], "invisible");
    net.advance(3_000);
    signal(
        &mut net,
        &mut f.members[0],
        "signal.presence",
        None,
        json!({ "status": { "t": "invisible" }, "activity": { "type": "playing", "name": "x" } }),
    );
    net.advance(3_000);
    f.owner.pull(&mut net);
    assert!(
        f.owner.events_of("signal.presence").is_empty(),
        "others never saw it, so nothing changed for them"
    );
    // Going invisible after being seen is one `offline`.
    net.advance(3_000);
    status(&mut net, &mut f.members[0], "idle");
    net.advance(3_000);
    status(&mut net, &mut f.members[0], "invisible");
    net.advance(3_000);
    status(&mut net, &mut f.members[0], "invisible");
    net.advance(3_000);
    f.owner.pull(&mut net);
    let got: Vec<String> = entries(&f.owner)
        .iter()
        .map(|e| e["status"]["t"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(got, ["idle", "offline"]);
}

#[test]
fn a_flap_inside_the_window_is_dropped() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Flap", 1);
    let c = f.members[0].community;
    status(&mut net, &mut f.members[0], "online");
    f.owner.pull(&mut net);
    assert_eq!(entries(&f.owner).len(), 1);
    net.advance(3_000);
    // A new session shows the member offline, unless it says it is online again within
    // the window: then others see nothing at all.
    f.members[0].hello(&mut net, c);
    status(&mut net, &mut f.members[0], "online");
    net.advance(3_000);
    net.advance(3_000);
    f.owner.pull(&mut net);
    assert_eq!(entries(&f.owner).len(), 1, "{:?}", entries(&f.owner));
}

#[test]
fn a_new_hello_shows_the_member_offline() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Hello", 1);
    let c = f.members[0].community;
    status(&mut net, &mut f.members[0], "dnd");
    net.advance(3_000);
    f.members[0].hello(&mut net, c);
    net.advance(3_000);
    f.owner.pull(&mut net);
    let got: Vec<String> = entries(&f.owner)
        .iter()
        .map(|e| e["status"]["t"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(got, ["dnd", "offline"]);
    let listed = ok(&f.owner.call(&mut net, "presence.list", None, json!({})));
    assert!(listed["presences"].as_array().unwrap().is_empty());
}

#[test]
fn an_inactive_member_goes_offline_and_back_online_when_active() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Idle", 1);
    status(&mut net, &mut f.members[0], "online");
    // Both ack what they got (nobody stalls); then the owner stays active and the member
    // sends nothing for 5 minutes.
    net.advance(60_000);
    for who in [&mut f.owner, &mut f.members[0]] {
        who.pull(&mut net);
        who.ack(&mut net);
    }
    net.advance(4 * 60_000);
    f.owner.pull(&mut net);
    f.owner.ack(&mut net);
    let wake = net.engine.next_deadline_ms().unwrap();
    assert!(
        wake <= net.clock_now() + 60_000 + 1,
        "the engine wakes when the member becomes inactive"
    );
    net.advance(60_000 + 1);
    net.advance(3_000);
    f.owner.pull(&mut net);
    let got: Vec<String> = entries(&f.owner)
        .iter()
        .map(|e| e["status"]["t"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(got, ["online", "offline"]);
    let listed = ok(&f.owner.call(&mut net, "presence.list", None, json!({})));
    assert!(listed["presences"].as_array().unwrap().is_empty());
    // Active again (a command, and the ack of its answer): others see its status again.
    ok(&f.members[0].call(&mut net, "presence.list", None, json!({})));
    f.members[0].pull(&mut net);
    f.members[0].ack(&mut net);
    net.advance(3_000);
    f.owner.pull(&mut net);
    let last = entries(&f.owner).last().cloned().unwrap();
    assert_eq!(last["status"]["t"], "online");
}

/// The statuses `who` received, in order.
fn statuses(who: &Client) -> Vec<String> {
    entries(who)
        .iter()
        .map(|e| e["status"]["t"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_stalled_member_goes_offline() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Stall", 1);
    status(&mut net, &mut f.members[0], "online");
    // The member gets a message and never acks it; the owner acks hers.
    let general = f.general;
    ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(general),
        json!({ "content": "hi" }),
    ));
    f.owner.pull(&mut net);
    f.owner.ack(&mut net);
    net.advance(60_000);
    f.owner.ack(&mut net);
    net.advance(60_000);
    net.advance(3_000);
    f.owner.pull(&mut net);
    assert_eq!(statuses(&f.owner), ["online", "offline"]);
}

#[test]
fn a_kicked_member_goes_offline_and_leaves_no_presence() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Kick", 2);
    status(&mut net, &mut f.members[0], "dnd");
    f.owner.pull(&mut net);
    let body = json!({ "member_id": f.members[0].member, "reason": "rude" });
    ok(&f.owner.call(&mut net, "member.kick", None, body));
    // Signals are dropped for a recipient with events queued: the owner keeps up.
    f.owner.pull(&mut net);
    f.owner.ack(&mut net);
    // The kick closed the member's connection: the engine wants its timers at once.
    assert!(net.engine.next_deadline_ms().unwrap() <= net.clock_now());
    net.tick();
    net.advance(3_000);
    f.owner.pull(&mut net);
    assert_eq!(statuses(&f.owner), ["dnd", "offline"]);
    // Long after the kicked connection is gone, nothing of its presence is left.
    for _ in 0..3 {
        net.advance(60_000);
        f.owner.pull(&mut net);
        f.owner.ack(&mut net);
    }
    let listed = ok(&f.owner.call(&mut net, "presence.list", None, json!({})));
    assert!(listed["presences"].as_array().unwrap().is_empty());
    assert_eq!(statuses(&f.owner), ["dnd", "offline"]);
    assert!(
        net.engine.next_deadline_ms().unwrap() > net.clock_now(),
        "no presence deadline in the past"
    );
}
