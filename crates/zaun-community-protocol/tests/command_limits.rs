//! Limit boundaries (specification §12): each value at its limit is accepted and just past it
//! is refused with the documented error.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use zaun_community_protocol::command::{BodyError, Command};

const A: &str = "Kc9vQ1uN2mR8sT0pW4yZ6A";

fn parse(name: &str, body: &Value) -> Result<Command, BodyError> {
    Command::parse(name, &body.to_string())
}

fn ok(name: &str, body: Value) {
    if let Err(e) = parse(name, &body) {
        panic!("{name} {body}: {e:?}");
    }
}

fn too_large(name: &str, body: Value, field: &str, limit: u64) {
    let want = BodyError::PayloadTooLarge {
        field: field.into(),
        limit,
    };
    assert_eq!(parse(name, &body).err(), Some(want), "{name} {body}");
}

fn bad(name: &str, body: Value, field: &str) {
    match parse(name, &body) {
        Err(BodyError::BadRequest { field: Some(f), .. }) if f == field => {}
        other => panic!("{name} {body}: expected BAD_REQUEST({field}), got {other:?}"),
    }
}

fn ids(n: usize) -> Vec<String> {
    (0..n)
        .map(|i| {
            zaun_community_protocol::b64::encode(&[
                u8::try_from(i % 256).unwrap(),
                u8::try_from(i / 256).unwrap(),
                1,
                2,
                3,
                4,
                5,
                6,
                7,
                8,
                9,
                10,
                11,
                12,
                13,
                14,
            ])
        })
        .collect()
}

#[test]
fn text_limits() {
    let send = |c: String| json!({"content": c});
    ok("message.send", send("x".repeat(4_000)));
    ok("message.send", send("é".repeat(4_000)));
    too_large("message.send", send("x".repeat(4_001)), "content", 4_000);
    bad("message.send", send(String::new()), "content");
    let create = |n: String| json!({"kind": {"t": "text"}, "name": n});
    ok("channel.create", create("n".repeat(100)));
    too_large("channel.create", create("n".repeat(101)), "name", 100);
    bad("channel.create", create(String::new()), "name");
    ok(
        "channel.create",
        json!({"kind": {"t": "text"}, "name": "a", "topic": "t".repeat(1_024)}),
    );
    too_large(
        "channel.create",
        json!({"kind": {"t": "text"}, "name": "a", "topic": "t".repeat(1_025)}),
        "topic",
        1_024,
    );
    ok(
        "member.update",
        json!({"member_id": A, "display_name": "d".repeat(32)}),
    );
    too_large(
        "member.update",
        json!({"member_id": A, "display_name": "d".repeat(33)}),
        "display_name",
        32,
    );
    ok(
        "member.kick",
        json!({"member_id": A, "reason": "r".repeat(512)}),
    );
    too_large(
        "member.kick",
        json!({"member_id": A, "reason": "r".repeat(513)}),
        "reason",
        512,
    );
    ok("role.create", json!({"name": "r".repeat(100)}));
    too_large("role.create", json!({"name": "r".repeat(101)}), "name", 100);
    let report = |d: String| json!({"category": {"t": "spam"}, "description": d, "target": {"t": "member", "c": A}, "evidence_message_ids": []});
    ok("report.create", report("d".repeat(2_000)));
    too_large(
        "report.create",
        report("d".repeat(2_001)),
        "description",
        2_000,
    );
    ok(
        "signal.presence",
        json!({"status": {"t": "online"}, "activity": {"type": "playing", "name": "a".repeat(128)}}),
    );
    too_large(
        "signal.presence",
        json!({"status": {"t": "online"}, "activity": {"type": "playing", "name": "a".repeat(129)}}),
        "activity.name",
        128,
    );
    too_large(
        "member.status.set",
        json!({"text": "a".repeat(129)}),
        "text",
        128,
    );
}

#[test]
fn list_limits() {
    let mentions = |m: usize, r: usize| json!({"content": "hi", "mentions": {"everyone": false, "members": ids(m), "roles": ids(r)}});
    ok("message.send", mentions(50, 20));
    too_large("message.send", mentions(51, 0), "mentions.members", 50);
    too_large("message.send", mentions(0, 21), "mentions.roles", 20);
    let evidence = |n: usize| json!({"category": {"t": "rules"}, "target": {"t": "message", "c": A}, "evidence_message_ids": ids(n)});
    ok("report.create", evidence(20));
    too_large("report.create", evidence(21), "evidence_message_ids", 20);
    let resume = |n: usize| json!({"member_after": 0, "channels": ids(n).iter().map(|c| json!({"channel_id": c, "after": 0})).collect::<Vec<_>>()});
    ok("sync.resume", resume(100));
    too_large("sync.resume", resume(101), "channels", 100);
    let ack = |n: usize| json!({"member": 0, "channels": ids(n).iter().map(|c| json!({"channel_id": c, "seq": 1})).collect::<Vec<_>>()});
    ok("sync.ack", ack(100));
    too_large("sync.ack", ack(101), "channels", 100);
    let hello = |caps: Vec<String>| json!({"versions": {"min": 1, "max": 1}, "client_nonce": "A".repeat(43), "capabilities": caps, "community_id": null});
    ok("session.hello", hello(vec!["c".repeat(64); 32]));
    too_large(
        "session.hello",
        hello(vec!["c".into(); 33]),
        "capabilities",
        32,
    );
    too_large(
        "session.hello",
        hello(vec!["c".repeat(65)]),
        "capabilities",
        64,
    );
    let overrides = |n: usize| json!({"channel_id": A, "set": ids(n).iter().map(|m| json!({"target": {"t": "member", "c": m}, "allow": "1", "deny": "0"})).collect::<Vec<_>>(), "remove": []});
    ok("channel.permissions.update", overrides(100));
    too_large("channel.permissions.update", overrides(101), "set", 100);
    let icon = |n: usize| json!({"descriptor": {"bytes": "AA", "sig": "AA"}, "icon": zaun_community_protocol::b64::encode(&vec![0u8; n])});
    ok("community.descriptor.publish", icon(49_152));
    too_large("community.descriptor.publish", icon(49_153), "icon", 49_152);
}
