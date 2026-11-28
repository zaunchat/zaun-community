//! Error bodies (§11): every constructor's wire shape, recording, round trips, no secrets.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use zaun_community_protocol::envelope::{
    ErrorBody, RateCategory, RateScope, Reason, ResponseEnvelope, VersionRange,
};
use zaun_community_protocol::ids::ChannelId;

fn all() -> Vec<(ErrorBody, Value)> {
    let ch = ChannelId::from_bytes([7; 16]);
    vec![
        (
            ErrorBody::bad_request(Some("body.content")),
            json!({"code":"BAD_REQUEST","field":"body.content"}),
        ),
        (ErrorBody::bad_request(None), json!({"code":"BAD_REQUEST"})),
        (
            ErrorBody::payload_too_large(65_536),
            json!({"code":"PAYLOAD_TOO_LARGE","limit":65_536}),
        ),
        (
            ErrorBody::unsupported_version(VersionRange { min: 1, max: 3 }),
            json!({"code":"UNSUPPORTED_VERSION","supported":{"min":1,"max":3}}),
        ),
        (
            ErrorBody::unsupported_command(),
            json!({"code":"UNSUPPORTED_COMMAND"}),
        ),
        (
            ErrorBody::unsupported_feature("attachments"),
            json!({"code":"UNSUPPORTED_FEATURE","feature":"attachments"}),
        ),
        (
            ErrorBody::hello_required(),
            json!({"code":"HELLO_REQUIRED"}),
        ),
        (ErrorBody::not_bound(), json!({"code":"NOT_BOUND"})),
        (
            ErrorBody::wrong_community(),
            json!({"code":"WRONG_COMMUNITY"}),
        ),
        (
            ErrorBody::host_not_authorized(),
            json!({"code":"HOST_NOT_AUTHORIZED"}),
        ),
        (
            ErrorBody::forbidden(Some(u64::MAX), Some(Reason::Hierarchy)),
            json!({"code":"FORBIDDEN","missing":"18446744073709551615","reason":"hierarchy"}),
        ),
        (
            ErrorBody::forbidden(None, None),
            json!({"code":"FORBIDDEN"}),
        ),
        (
            ErrorBody::pending_approval(),
            json!({"code":"PENDING_APPROVAL"}),
        ),
        (
            ErrorBody::suspended(Some(9)),
            json!({"code":"SUSPENDED","until":9}),
        ),
        (ErrorBody::suspended(None), json!({"code":"SUSPENDED"})),
        (
            ErrorBody::admission_closed(),
            json!({"code":"ADMISSION_CLOSED"}),
        ),
        (ErrorBody::not_found(), json!({"code":"NOT_FOUND"})),
        (
            ErrorBody::conflict(Reason::RequestIdReused),
            json!({"code":"CONFLICT","reason":"request_id_reused"}),
        ),
        (
            ErrorBody::invalid_signature("descriptor"),
            json!({"code":"INVALID_SIGNATURE","object":"descriptor"}),
        ),
        (
            ErrorBody::invite_invalid(),
            json!({"code":"INVITE_INVALID"}),
        ),
        (
            ErrorBody::slowmode_active(3_500),
            json!({"code":"SLOWMODE_ACTIVE","retry_after_ms":3_500}),
        ),
        (
            ErrorBody::rate_limited(10, RateScope::Invite, Some(RateCategory::InviteRedeem)),
            json!({"code":"RATE_LIMITED","retry_after_ms":10,"scope":"invite","category":"invite_redeem"}),
        ),
        (
            ErrorBody::rate_limited(10, RateScope::Host, None),
            json!({"code":"RATE_LIMITED","retry_after_ms":10,"scope":"host"}),
        ),
        (
            ErrorBody::timed_out(77),
            json!({"code":"TIMED_OUT","until":77}),
        ),
        (ErrorBody::banned(), json!({"code":"BANNED"})),
        (
            ErrorBody::busy(250),
            json!({"code":"BUSY","retry_after_ms":250}),
        ),
        (
            ErrorBody::resync_required_member(),
            json!({"code":"RESYNC_REQUIRED","stream":"member"}),
        ),
        (
            ErrorBody::resync_required_channel(ch),
            json!({"code":"RESYNC_REQUIRED","stream":"channel","channel_id":ch.to_b64()}),
        ),
        (ErrorBody::internal(), json!({"code":"INTERNAL"})),
    ]
}

#[test]
fn every_code_has_the_documented_extras_and_round_trips() {
    for (body, expected) in all() {
        let mut got = serde_json::to_value(&body).unwrap();
        let message = got.as_object_mut().unwrap().remove("message").unwrap();
        assert!(!message.as_str().unwrap().is_empty());
        assert_eq!(got, expected);
        let text = serde_json::to_string(&body).unwrap();
        assert!(
            text.starts_with(r#"{"code":"#),
            "extras follow code: {text}"
        );
        assert_eq!(serde_json::from_str::<ErrorBody>(&text).unwrap(), body);
    }
}

#[test]
fn recording_follows_the_transient_codes() {
    for (body, _) in all() {
        let transient = ["BUSY", "RATE_LIMITED", "INTERNAL", "SLOWMODE_ACTIVE"];
        let code = serde_json::to_value(body.code).unwrap();
        let response = ResponseEnvelope::error(None, body);
        assert_eq!(
            response.is_recorded(),
            !transient.contains(&code.as_str().unwrap())
        );
    }
}

#[test]
fn bodies_tolerate_unknown_fields_and_reject_bad_extras() {
    let text = r#"{"code":"NOT_FOUND","message":"m","hint":"new in v2"}"#;
    assert_eq!(
        serde_json::from_str::<ErrorBody>(text).unwrap().code,
        ErrorBody::not_found().code
    );
    for bad in [
        r#"{"code":"FORBIDDEN","message":"m","missing":5}"#,
        r#"{"code":"FORBIDDEN","message":"m","missing":"05"}"#,
        r#"{"code":"NOPE","message":"m"}"#,
    ] {
        assert!(serde_json::from_str::<ErrorBody>(bad).is_err(), "{bad}");
    }
}
