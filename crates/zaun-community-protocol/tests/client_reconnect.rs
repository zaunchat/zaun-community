//! Reconnects: commands wait for the welcome, then resend with the same text (§6.2, §6.3).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::client_host as fixture;

use fixture::*;
use zaun_community_protocol::client::{ClientError, Session};
use zaun_community_protocol::command::message;
use zaun_community_protocol::envelope::ErrorBody;

#[test]
fn commands_wait_for_the_welcome_and_resume_after_reconnect() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = session(Some(g.community_id()));
    assert_eq!(send_message_err(&mut s), ClientError::NotReady);
    let mut s = bound_session(&mut host, &g);
    send_message(&mut s, g.community_id(), NOW);
    let original = s.drain_transmit();
    // Reconnect: a new hello pauses retries until its welcome verifies.
    s.hello(NOW + 1_000).unwrap();
    let hello = host.take(&mut s).remove(0);
    s.poll_timeouts(NOW + 10_000);
    assert!(
        s.drain_transmit()
            .iter()
            .all(|t| !t.contains("message.send"))
    );
    assert_eq!(send_message_err(&mut s), ClientError::NotReady);
    feed(
        &mut s,
        host.welcome(&hello, Some(&g), None, None),
        NOW + 11_000,
    );
    assert_eq!(commands(&mut s), original);
}

#[test]
fn hello_required_rehellos_and_keeps_the_command() {
    let g = make_genesis();
    let mut host = FakeHost::new();
    let mut s = bound_session(&mut host, &g);
    let id = send_message(&mut s, g.community_id(), NOW);
    let original = s.drain_transmit();
    feed(&mut s, host.err(id, ErrorBody::hello_required()), NOW + 10);
    let hello = host.take(&mut s).remove(0);
    assert_eq!(hello.kind, "session.hello");
    feed(&mut s, host.welcome(&hello, Some(&g), None, None), NOW + 20);
    assert_eq!(commands(&mut s), original);
}

fn send_message_err(s: &mut Session) -> ClientError {
    let body = message::Send {
        components: Vec::new(),
        sticker_ids: Vec::new(),
        flags: None,
        content: "hello".into(),
        reply_to: None,
        mentions: None,
        attachments: vec![],
        embeds: Vec::new(),
        sealed: None,
    };
    s.send(&body, None, None, NOW).unwrap_err()
}
