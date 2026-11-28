//! Golden examples copied verbatim from specification §7.1, §7.2 and §7.4.
//!
//! The §7.1 and §7.4 examples elide some ids (`"Xb3…43 chars…"`, `"Xb3…"`, `"Mm1…"`), which a
//! strict decoder must reject (§2). Each is tested verbatim (rejected) and with only those
//! top-level placeholders replaced by well-formed ids (accepted). Bodies stay verbatim.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::Value;
use zaun_community_protocol::envelope::{
    BodyHash, ErrorBody, EventEnvelope, Outcome, ResponseEnvelope, Stream, parse_command,
};
use zaun_community_protocol::error_code::ErrorCode;
use zaun_community_protocol::ids::RequestId;

const COMMAND_7_1: &str = r#"{
  "v": 1,
  "type": "message.send",
  "request_id": "q8c2mD3nXyQe7pLs1aB0vw",
  "community_id": "Xb3…43 chars…",
  "channel_id": "Kc9vQ1uN2mR8sT0pW4yZ6A",
  "body": { "content": "Hello", "reply_to": null }
}"#;

const OK_7_2: &str = r#"{ "v": 1, "type": "response", "request_id": "q8c2mD3nXyQe7pLs1aB0vw", "ok": true,
  "body": { "message_id": "Pz…", "sequence": 42, "timestamp": 1795551600000 } }"#;

const ERROR_7_2: &str = r#"{ "v": 1, "type": "response", "request_id": "q8c2mD3nXyQe7pLs1aB0vw", "ok": false,
  "error": { "code": "SLOWMODE_ACTIVE", "message": "slowmode is active", "retry_after_ms": 3500 } }"#;

const EVENT_7_4: &str = r#"{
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

const COMMUNITY: &str = "Xb3AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
const MEMBER: &str = "Mm1AAAAAAAAAAAAAAAAAAA";

/// Removes JSON whitespace outside strings, keeping the spec's key order.
fn minify(text: &str) -> String {
    let (mut out, mut in_string, mut escaped) = (String::new(), false, false);
    for c in text.chars() {
        if in_string {
            in_string = escaped || c != '"';
            escaped = !escaped && c == '\\';
        } else if c == '"' {
            in_string = true;
        } else if c.is_whitespace() {
            continue;
        }
        out.push(c);
    }
    out
}

fn rid() -> RequestId {
    RequestId::from_b64("q8c2mD3nXyQe7pLs1aB0vw").unwrap()
}

#[test]
fn command_7_1_verbatim_rejects_the_elided_community_id() {
    let rejection = parse_command(COMMAND_7_1, Some(1)).unwrap_err();
    assert_eq!(rejection.request_id, Some(rid()));
    assert_eq!(
        rejection.error,
        ErrorBody::bad_request(Some("community_id"))
    );
}

#[test]
fn command_7_1_with_a_real_community_id() {
    let text = COMMAND_7_1.replace("Xb3…43 chars…", COMMUNITY);
    let cmd = parse_command(&text, Some(1)).unwrap();
    assert_eq!((cmd.v, cmd.kind.as_str()), (1, "message.send"));
    assert_eq!(cmd.request_id, Some(rid()));
    assert_eq!(cmd.community_id.unwrap().to_b64(), COMMUNITY);
    assert_eq!(cmd.channel_id.unwrap().to_b64(), "Kc9vQ1uN2mR8sT0pW4yZ6A");
    let body = r#"{ "content": "Hello", "reply_to": null }"#;
    assert_eq!(cmd.body.get(), body, "body text kept exactly as received");
    assert_eq!(cmd.body_hash(), BodyHash::of_text(body));
    assert!(cmd.is_mutating() && !cmd.is_signal());
}

#[test]
fn ok_response_7_2_parses_and_reserialises() {
    let response: ResponseEnvelope = serde_json::from_str(OK_7_2).unwrap();
    assert_eq!((response.v, response.request_id), (1, Some(rid())));
    let Outcome::Ok(body) = &response.outcome else {
        panic!("expected ok")
    };
    assert_eq!(
        body.get(),
        r#"{ "message_id": "Pz…", "sequence": 42, "timestamp": 1795551600000 }"#
    );
    assert!(response.is_recorded());
    let again: Value = serde_json::to_value(&response).unwrap();
    assert_eq!(again, serde_json::from_str::<Value>(OK_7_2).unwrap());
}

#[test]
fn error_response_7_2_matches_the_constructor_exactly() {
    let response: ResponseEnvelope = serde_json::from_str(ERROR_7_2).unwrap();
    let built = ResponseEnvelope::error(Some(rid()), ErrorBody::slowmode_active(3_500));
    assert_eq!(response.error_body(), built.error_body());
    assert!(!built.is_recorded());
    // Byte-exact against the spec text with insignificant whitespace removed (key order kept).
    assert_eq!(serde_json::to_string(&built).unwrap(), minify(ERROR_7_2));
    assert_eq!(built.error_body().unwrap().code, ErrorCode::SlowmodeActive);
}

#[test]
fn event_7_4_verbatim_rejects_the_elided_ids() {
    assert!(serde_json::from_str::<EventEnvelope>(EVENT_7_4).is_err());
}

#[test]
fn event_7_4_with_real_ids() {
    let text = EVENT_7_4
        .replace(
            r#""community_id": "Xb3…""#,
            &format!(r#""community_id": "{COMMUNITY}""#),
        )
        .replace(
            r#""actor_id": "Mm1…""#,
            &format!(r#""actor_id": "{MEMBER}""#),
        );
    let event: EventEnvelope = serde_json::from_str(&text).unwrap();
    assert_eq!(event.kind, "message.created");
    assert_eq!((event.stream, event.sequence), (Stream::Channel, Some(42)));
    assert_eq!(event.timestamp, 1_795_551_600_000);
    assert_eq!(event.actor_id.unwrap().to_b64(), MEMBER);
    assert!(event.body.get().contains(r#""author_id": "Mm1…""#));
    let again: Value = serde_json::to_value(&event).unwrap();
    assert_eq!(again, serde_json::from_str::<Value>(&text).unwrap());
}
