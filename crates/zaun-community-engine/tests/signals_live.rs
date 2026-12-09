//! Ephemeral signals (specification §10.5): forwarded live only, never stored, throttled to
//! one per member per channel per 3 s, typing only to members viewing the channel, `viewing`
//! never forwarded, and no response.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::membership_kit;
use crate::support;

use membership_kit::{count, signal};
use serde_json::{Value, json};
use support::{Net, community};

fn general(f: &support::Fixture) -> Value {
    json!(f.general)
}

#[test]
fn presence_is_forwarded_live_without_viewing_and_never_stored() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Pres", 1);
    let before = count(&net, "SELECT count(*) FROM events");
    let g = general(&f);
    let body = json!({
        "status": { "t": "dnd" },
        "activity": { "type": "playing", "name": "coding" },
        "viewing": g
    });
    signal(&mut net, &mut f.members[0], "signal.presence", None, body);
    assert!(f.members[0].responses.is_empty(), "signals get no response");
    f.owner.pull(&mut net);
    let got = f.owner.events_of("signal.presence");
    assert_eq!(got.len(), 1);
    assert_eq!(got[0]["stream"], "live");
    assert_eq!(
        got[0]["body"]["presences"][0]["member_id"],
        json!(f.members[0].member)
    );
    assert_eq!(got[0]["body"]["presences"][0]["status"]["t"], "dnd");
    assert!(got[0]["body"].get("viewing").is_none());
    assert!(got[0].get("sequence").is_none());
    f.members[0].pull(&mut net);
    assert!(f.members[0].events_of("signal.presence").is_empty());
    assert_eq!(count(&net, "SELECT count(*) FROM events"), before);
    // A second status within 3 s is dropped; after the window it goes through.
    signal(
        &mut net,
        &mut f.members[0],
        "signal.presence",
        None,
        json!({ "status": { "t": "idle" } }),
    );
    f.owner.pull(&mut net);
    assert_eq!(f.owner.events_of("signal.presence").len(), 1);
    net.advance(3_000);
    signal(
        &mut net,
        &mut f.members[0],
        "signal.presence",
        None,
        json!({ "status": { "t": "idle" } }),
    );
    f.owner.pull(&mut net);
    assert_eq!(f.owner.events_of("signal.presence").len(), 2);
}

#[test]
fn typing_reaches_only_viewers_and_is_throttled_and_coalesced() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Type", 3);
    let g = general(&f);
    // The owner and member 1 view `general`; member 2 views nothing.
    for who in [&mut f.owner, &mut f.members[1]] {
        signal(
            &mut net,
            who,
            "signal.presence",
            None,
            json!({ "viewing": g }),
        );
    }
    signal(
        &mut net,
        &mut f.members[0],
        "signal.typing",
        Some(&g),
        json!({}),
    );
    f.owner.pull(&mut net);
    f.members[1].pull(&mut net);
    f.members[2].pull(&mut net);
    let seen = f.owner.events_of("signal.typing");
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0]["body"]["member_ids"], json!([f.members[0].member]));
    assert_eq!(seen[0]["channel_id"], g);
    assert_eq!(f.members[1].events_of("signal.typing").len(), 1);
    assert!(f.members[2].events_of("signal.typing").is_empty());
    // Within 3 s: member 0 is throttled; member 1's typing waits for the channel's next
    // coalesced event, which the tick sends.
    signal(
        &mut net,
        &mut f.members[0],
        "signal.typing",
        None,
        json!({ "channel_id": g }),
    );
    signal(
        &mut net,
        &mut f.members[1],
        "signal.typing",
        Some(&g),
        json!({}),
    );
    f.owner.pull(&mut net);
    assert_eq!(f.owner.events_of("signal.typing").len(), 1);
    net.advance(3_000);
    f.owner.pull(&mut net);
    let seen = f.owner.events_of("signal.typing");
    assert_eq!(seen.len(), 2);
    // The whole list: member 0 still types (its signal is 3 s old, it expires at 6 s).
    assert_eq!(
        seen[1]["body"]["member_ids"],
        json!([f.members[0].member, f.members[1].member])
    );
    assert!(seen[1]["body"]["typing_seq"].as_u64() > seen[0]["body"]["typing_seq"].as_u64());
    assert_eq!(
        count(
            &net,
            "SELECT count(*) FROM events WHERE type LIKE 'signal.%'"
        ),
        0
    );
}

#[test]
fn refused_signals_are_dropped_silently() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Drop", 1);
    let g = general(&f);
    signal(
        &mut net,
        &mut f.owner,
        "signal.presence",
        None,
        json!({ "viewing": g }),
    );
    // Neither status nor viewing; unknown channel; mismatched envelope and body channels.
    signal(
        &mut net,
        &mut f.members[0],
        "signal.presence",
        None,
        json!({ "activity": "x" }),
    );
    let unknown = json!("AAAAAAAAAAAAAAAAAAAAAA");
    signal(
        &mut net,
        &mut f.members[0],
        "signal.typing",
        Some(&unknown),
        json!({}),
    );
    signal(
        &mut net,
        &mut f.members[0],
        "signal.typing",
        Some(&g),
        json!({ "channel_id": unknown }),
    );
    f.owner.pull(&mut net);
    assert!(f.owner.events_of("signal.typing").is_empty());
    assert!(f.owner.events_of("signal.presence").is_empty());
    assert!(f.members[0].responses.is_empty());
    assert!(net.engine.take_diagnostics().is_empty());
}
