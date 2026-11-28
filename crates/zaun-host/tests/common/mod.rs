//! Helpers for the live test: a tiny echo core in place of the engine, a real
//! `session.hello` frame, and bounded waits (no `Instant`: time is read through loops).
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use crossbeam_channel::{Receiver, Sender};
use serde_json::value::RawValue;
use simplex_client::{ChatRef, Client, Event};
use zaun_community_engine::transport::{Control, Effects, Inbound, Outbound};
use zaun_community_protocol::envelope::{CommandEnvelope, parse_command};
use zaun_community_protocol::ids::{RequestId, fill_random};
use zaun_community_protocol::{b64, framing};
use zaun_host::runtime::Core;
use zaun_host::transport::wire;

/// What the echo core answers to any text but [`CLOSE_FRAME`].
pub const RESPONSE: &str = r#"zaun:1:{"v":1,"type":"response","echo":true}"#;
/// A text that makes the echo core answer [`GOODBYE`] and then close the connection.
pub const CLOSE_FRAME: &str = r#"zaun:1:{"test":"close"}"#;
/// The echo core's last text before it closes a connection.
pub const GOODBYE: &str = r#"zaun:1:{"v":1,"type":"response","closing":true}"#;

/// Answers every text with a fixed frame, closes on [`CLOSE_FRAME`], reports every input.
pub struct EchoCore(pub Sender<Inbound>);

impl Core for EchoCore {
    fn handle(&mut self, input: Inbound) -> Effects {
        self.0.send(input.clone()).unwrap();
        let mut out = Effects::default();
        if let Inbound::Text(to, text) = input {
            let closing = text == CLOSE_FRAME;
            let reply = if closing { GOODBYE } else { RESPONSE };
            out.send.push(Outbound {
                to: to.clone(),
                text: reply.to_owned(),
            });
            if closing {
                out.control.push(Control::Close(to));
            }
        }
        out
    }
    fn tick(&mut self) -> Effects {
        Effects::default()
    }
    fn next_deadline_ms(&self) -> Option<u64> {
        None
    }
}

/// A `session.hello` command (specification §6.2) as one whole frame.
pub fn hello_frame() -> String {
    let mut nonce = [0u8; 32];
    fill_random(&mut nonce).unwrap();
    let body = serde_json::json!({
        "versions": {"min": 1, "max": 1},
        "client_nonce": b64::encode(&nonce),
        "capabilities": ["frag"],
        "community_id": null,
    });
    let body = RawValue::from_string(body.to_string()).unwrap();
    let id = Some(RequestId::random().unwrap());
    let envelope = CommandEnvelope::new("session.hello", id, None, None, body);
    let json = serde_json::to_string(&envelope).unwrap();
    parse_command(&json, None).expect("a well-formed session.hello");
    let text = format!("zaun:1:{json}");
    assert!(matches!(
        framing::classify(&text),
        framing::Inbound::Whole(_)
    ));
    text
}

/// The first event `pick` accepts, within 90 s.
pub fn wait_for<T>(client: &Client, mut pick: impl FnMut(Event) -> Option<T>) -> T {
    for _ in 0..90 {
        if let Ok(event) = client.next_event(Duration::from_secs(1))
            && let Some(t) = pick(event)
        {
            return t;
        }
    }
    panic!("timed out after 90 s");
}

/// The next input the core saw, within 90 s.
pub fn recv(seen: &Receiver<Inbound>) -> Inbound {
    seen.recv_timeout(Duration::from_secs(90))
        .expect("the core got nothing")
}

/// A Zaun frame from the other side (application data under the Zaun tag).
pub fn frame_in(event: Event) -> Option<String> {
    match event {
        Event::Data { tag, json, .. } => wire::frame(&tag, &json).map(str::to_owned),
        _ => None,
    }
}

/// The transport scenario both transport tests run, from the member's side, against a host
/// whose core is [`EchoCore`] reporting to `seen`:
/// - the member connects through the host's address, with post-quantum on;
/// - a `session.hello` frame reaches the core, and the core's answer reaches the member;
/// - neither frame is kept as a chat item on the member's side;
/// - a plain text from the member never reaches the core;
/// - `Control::Close` delivers its queued frame first, the member is told of the removal,
///   and the removal comes back to the core as `Closed`.
pub fn member_round_trip(host: zaun_host::Host, seen: &Receiver<Inbound>, member: &Client) {
    member.connect(host.address()).unwrap();
    let friend = wait_for(member, |e| match e {
        Event::FriendAdd(f) => Some(f),
        _ => None,
    });
    assert!(
        friend.info().pq,
        "the connection to the host has post-quantum on"
    );

    let Inbound::Opened(conn) = recv(seen) else {
        panic!("expected Opened first")
    };
    let hello = hello_frame();
    wire::send_frame(member, friend.id(), &hello).unwrap();
    assert_eq!(recv(seen), Inbound::Text(conn.clone(), hello));
    assert_eq!(wait_for(member, frame_in), RESPONSE);
    let kept = friend.history(100).unwrap();
    assert!(
        kept.iter()
            .all(|m| !m.text().starts_with("zaun:") && m.text() != wire::FALLBACK_TEXT),
        "frames are not kept as chat items"
    );

    member
        .send(ChatRef::Direct(friend.id()), "hello host")
        .unwrap();
    wire::send_frame(member, friend.id(), CLOSE_FRAME).unwrap();
    // The text sent before it never reached the core.
    assert_eq!(recv(seen), Inbound::Text(conn.clone(), CLOSE_FRAME.into()));
    assert_eq!(wait_for(member, frame_in), GOODBYE);
    wait_for(member, |e| {
        matches!(e, Event::FriendRemove(_)).then_some(())
    });
    assert_eq!(recv(seen), Inbound::Closed(conn));
    host.stop();
}
