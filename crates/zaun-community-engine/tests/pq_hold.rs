//! No content without post-quantum (ADR-0017): while a connection's ratchet lacks the KEM both
//! ways (a re-sync), nothing is sent on it and pushes wait in its flow queue; they go once
//! post-quantum is back, and the connection closes if it is not back in time.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::json;
use support::{Net, community, ok};
use zaun_community_engine::conn::{PQ_WAIT_MS, QUEUE_MAX};
use zaun_community_engine::transport::{Control, Inbound};

fn pq(net: &mut Net, who: &support::Client, on: bool) {
    net.feed(Inbound::PostQuantum(who.tref.clone(), on));
}

fn post(net: &mut Net, f: &mut support::Fixture, text: &str) {
    let ch = f.general;
    ok(&f
        .owner
        .call(net, "message.send", Some(ch), json!({ "content": text })));
}

#[test]
fn nothing_is_sent_without_post_quantum_and_held_pushes_go_once_it_is_back() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Hold", 1);
    f.members[0].pull(&mut net);
    ok(&f.members[0].ack(&mut net));
    pq(&mut net, &f.members[0], false);
    post(&mut net, &mut f, "while off");
    post(&mut net, &mut f, "still off");
    net.advance(1_000);
    let m = &mut f.members[0];
    let before = m.messages;
    m.pull(&mut net);
    assert_eq!(
        m.messages, before,
        "no frame of any kind while post-quantum is off"
    );
    // A command meanwhile gets no answer either (the client asks again later).
    let rid = zaun_community_protocol::ids::RequestId::random().unwrap();
    let text = m.envelope("community.get", rid, m.community, None, &json!({}));
    m.send_text(&mut net, &text);
    m.pull(&mut net);
    assert!(m.take_response(rid).is_none());
    pq(&mut net, &f.members[0], true);
    let m = &mut f.members[0];
    m.pull(&mut net);
    let got: Vec<_> = m
        .events_of("message.created")
        .iter()
        .map(|e| e["body"]["content"].clone())
        .collect();
    assert!(
        got.ends_with(&[json!("while off"), json!("still off")]),
        "{got:?}"
    );
}

#[test]
fn a_connection_whose_post_quantum_never_comes_back_is_closed() {
    let mut net = Net::new();
    let f = community(&mut net, "Gone", 1);
    pq(&mut net, &f.members[0], false);
    net.advance(PQ_WAIT_MS - 1);
    assert!(
        !net.transport
            .controls
            .iter()
            .any(|c| matches!(c, Control::Close(t) if *t == f.members[0].tref))
    );
    net.advance(1);
    assert!(
        net.transport
            .controls
            .iter()
            .any(|c| matches!(c, Control::Close(t) if *t == f.members[0].tref))
    );
    // Back in time instead: kept.
    let mut net = Net::new();
    let f = community(&mut net, "Back", 1);
    pq(&mut net, &f.members[0], false);
    net.advance(PQ_WAIT_MS / 2);
    pq(&mut net, &f.members[0], true);
    net.advance(PQ_WAIT_MS);
    assert!(
        !net.transport
            .controls
            .iter()
            .any(|c| matches!(c, Control::Close(_)))
    );
}

#[test]
fn the_held_queue_stays_bounded() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Bound", 10);
    f.members[0].pull(&mut net);
    ok(&f.members[0].ack(&mut net));
    pq(&mut net, &f.members[0], false);
    // More than QUEUE_MAX events, within the post-quantum wait: past QUEUE_MAX the member
    // stalls, its queue is dropped (the events stay in their streams), and it catches up with
    // `sync.resume` once post-quantum is back.
    let ch = f.general;
    let mut posted = 0;
    while posted <= QUEUE_MAX {
        net.advance(500);
        for who in f
            .members
            .iter_mut()
            .skip(1)
            .chain(std::iter::once(&mut f.owner))
        {
            ok(&who.call(
                &mut net,
                "message.send",
                Some(ch),
                json!({ "content": format!("x{posted}") }),
            ));
            posted += 1;
        }
    }
    pq(&mut net, &f.members[0], true);
    let m = &mut f.members[0];
    let before = m.events_of("message.created").len();
    m.pull(&mut net);
    assert_eq!(
        m.events_of("message.created").len(),
        before,
        "the overflowing queue was dropped"
    );
    assert_eq!(m.events_of("sync.resume_hint").len(), 1, "told to catch up");
}
