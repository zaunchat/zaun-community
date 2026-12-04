//! Golden tests: every ```json example of specification §6–§10, pasted verbatim, checked to
//! still occur in the specification, then parsed into the typed bodies.
//!
//! Examples needing placeholder substitution before the typed parse (ids written as `"…"`,
//! `"Pz…"`, `"Mm1…"`, `"<…>"`): §7.2 (ok response), §7.4, §8.2, §8.9, §10.3. §7.1 and the
//! §7.2 error example parse without substitution.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::Value;
use zaun_community_protocol::command::object::{AdmissionPolicy, Channel, PolicyView};
use zaun_community_protocol::command::{Command, message, sync};
use zaun_community_protocol::error_code::ErrorCode;
use zaun_community_protocol::event::{Event, Parsed};

const S7_1: &str = r#"{
  "v": 1,
  "type": "message.send",
  "request_id": "q8c2mD3nXyQe7pLs1aB0vw",
  "community_id": "Xb3…43 chars…",
  "channel_id": "Kc9vQ1uN2mR8sT0pW4yZ6A",
  "body": { "content": "Hello", "reply_to": null }
}"#;

const S7_2_OK: &str = r#"{ "v": 1, "type": "response", "request_id": "q8c2mD3nXyQe7pLs1aB0vw", "ok": true,
  "body": { "message_id": "Pz…", "sequence": 42, "timestamp": 1795551600000 } }"#;

const S7_2_ERR: &str = r#"{ "v": 1, "type": "response", "request_id": "q8c2mD3nXyQe7pLs1aB0vw", "ok": false,
  "error": { "code": "SLOWMODE_ACTIVE", "message": "slowmode is active", "retry_after_ms": 3500 } }"#;

const S7_4: &str = r#"{
  "v": 1,
  "type": "message.created",
  "community_id": "Xb3…",
  "channel_id": "Kc9vQ1uN2mR8sT0pW4yZ6A",
  "stream": "channel",
  "sequence": 42,
  "timestamp": 1795551600000,
  "actor_id": "Mm1…",
  "body": {
    "message_id": "Pz…", "author_id": "Mm1…", "content": "Hello",
    "reply_to": null, "mentions": { "everyone": false, "members": [], "roles": [] },
    "attachments": []
  }
}"#;

const S8_2: &str = r#"{
  "channel_id": "…", "kind": { "t": "text" }, "name": "general", "topic": null,
  "parent_id": null, "position": 0, "slowmode_s": 0, "locked": false, "typing": "anonymous",
  "retention": { "max_age_s": null, "max_count": null }, "sync_with_parent": true,
  "history": { "t": "full" }, "history_rev": 1,
  "distribution": { "t": "direct_simplex" },
  "overrides": [ { "target": { "t": "role", "c": "AAAAAAAAAAAAAAAAAAAAAA" },
                   "allow": "0", "deny": "2048" } ],
  "config": {}
}"#;

const S8_9: &str = r#"{ "level": { "t": "medium" }, "requires_approval": false, "waiting_period_s": 600,
  "probation_period_s": 86400, "probation_activity_min": 3,
  "newcomer_restrictions": "<decimal permission bits removed during probation>",
  "join_rate": { "per_hour": 30 }, "pending_expiry_s": 604800,
  "invite_creation": { "t": "permission" }, "verification": [] }"#;

const S10_3: &str = r#"{
  "member": { "events": [], "has_more": false } ,
  "channels": [ { "channel_id": "…", "events": [], "has_more": true } ],
  "resync": [ { "stream": "channel", "channel_id": "…" } ],
  "hidden": [ "<channel_id the client listed but can no longer view>" ],
  "new": [ { "channel_id": "…", "head_seq": 17, "floor": 12 } ],
  "floors": [ { "channel_id": "…", "floor": 0 } ],
  "chain_heads": []
}"#;

/// A valid 16-byte id substituted for each placeholder.
const ID: &str = "Kc9vQ1uN2mR8sT0pW4yZ6A";

/// The design documents are kept out of the published repository; without them the
/// document checks are skipped.
fn spec() -> Option<String> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/community-protocol/specification.md"
    );
    let text = std::fs::read_to_string(path).ok();
    if text.is_none() {
        eprintln!("{path} not present; skipped");
    }
    text
}

fn fill(text: &str) -> String {
    let id = format!("\"{ID}\"");
    text.replace("\"Pz…\"", &id)
        .replace("\"Mm1…\"", &id)
        .replace("\"…\"", &id)
        .replace(
            "\"<channel_id the client listed but can no longer view>\"",
            &id,
        )
        .replace(
            "\"<decimal permission bits removed during probation>\"",
            "\"4194304\"",
        )
}

fn body(envelope: &str) -> String {
    let value: Value = serde_json::from_str(envelope).unwrap();
    value["body"].to_string()
}

#[test]
fn every_example_is_verbatim_and_counted() {
    let Some(spec) = spec() else { return };
    let all = [S7_1, S7_2_OK, S7_2_ERR, S7_4, S8_2, S8_9, S10_3];
    for example in all {
        assert!(
            spec.contains(example),
            "not verbatim in the spec:\n{example}"
        );
    }
    let start = spec.find("\n## 6. ").unwrap();
    let end = spec.find("\n## 11. ").unwrap();
    let fences = spec[start..end].matches("```json").count();
    assert_eq!(fences, all.len(), "a JSON example was added to §6–§10");
}

#[test]
fn s7_1_command_body() {
    let command = Command::parse("message.send", &body(S7_1)).unwrap();
    let Command::MessageSend(send) = command else {
        panic!("wrong variant")
    };
    assert_eq!(send.content, "Hello");
    assert!(send.reply_to.is_none() && send.attachments.is_empty());
}

#[test]
fn s7_2_responses() {
    let sent: message::Sent = serde_json::from_str(&body(&fill(S7_2_OK))).unwrap();
    assert_eq!((sent.sequence, sent.timestamp), (42, 1_795_551_600_000));
    let err: Value = serde_json::from_str(S7_2_ERR).unwrap();
    let code: ErrorCode = serde_json::from_value(err["error"]["code"].clone()).unwrap();
    assert_eq!(code, ErrorCode::SlowmodeActive);
}

#[test]
fn s7_4_event_body() {
    let parsed = Event::parse("message.created", &body(&fill(S7_4))).unwrap();
    let Parsed::Known(Event::MessageCreated(m)) = parsed else {
        panic!("not message.created")
    };
    assert_eq!(m.content, "Hello");
    assert!(!m.mentions.everyone && m.attachments.is_empty());
}

#[test]
fn s8_2_channel_object_round_trips() {
    let text = fill(S8_2);
    let channel: Channel = serde_json::from_str(&text).unwrap();
    assert_eq!(channel.name, "general");
    assert_eq!(channel.overrides[0].deny.bits(), 2048);
    let back = serde_json::to_value(&channel).unwrap();
    assert_eq!(back, serde_json::from_str::<Value>(&text).unwrap());
}

#[test]
fn s8_9_admission_policy_round_trips() {
    let text = fill(S8_9);
    let policy: AdmissionPolicy = serde_json::from_str(&text).unwrap();
    assert_eq!(policy.waiting_period_s, 600);
    let back = serde_json::to_value(&policy).unwrap();
    assert_eq!(back, serde_json::from_str::<Value>(&text).unwrap());
    let view: PolicyView = serde_json::from_str(&text).unwrap();
    assert!(matches!(view, PolicyView::Full(_)));
}

#[test]
fn s10_3_resume_response_round_trips() {
    let text = fill(S10_3);
    let resumed: sync::Resumed = serde_json::from_str(&text).unwrap();
    assert!(resumed.channels[0].has_more);
    assert_eq!(resumed.new[0].head_seq, 17);
    let back = serde_json::to_value(&resumed).unwrap();
    assert_eq!(back, serde_json::from_str::<Value>(&text).unwrap());
}
