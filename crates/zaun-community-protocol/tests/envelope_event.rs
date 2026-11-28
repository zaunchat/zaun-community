//! §7.4 event envelope rules and §7.2 response parsing edge cases.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use zaun_community_protocol::envelope::{
    EventEnvelope, EventError, MAX_JSON_INTEGER, ResponseEnvelope, Stream,
};

const CID: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

fn event(fields: &str) -> Result<EventEnvelope, serde_json::Error> {
    serde_json::from_str(&format!(
        r#"{{"v":1,"type":"x.y","community_id":"{CID}","timestamp":5,"body":{{}}{fields}}}"#
    ))
}

const CH: &str = r#","channel_id":"Kc9vQ1uN2mR8sT0pW4yZ6A""#;

#[test]
fn sequence_rules_per_stream() {
    assert!(event(&format!(r#"{CH},"stream":"channel","sequence":1"#)).is_ok());
    assert!(event(&format!(r#"{CH},"stream":"channel""#)).is_err());
    assert!(
        event(r#","stream":"channel","sequence":1"#).is_err(),
        "channel_id required"
    );
    assert!(event(r#","stream":"member","sequence":1"#).is_ok());
    assert!(event(&format!(r#"{CH},"stream":"member","sequence":1"#)).is_ok());
    assert!(event(r#","stream":"member""#).is_err());
    let live = event(r#","stream":"live","actor_id":null"#).unwrap();
    assert_eq!(
        (live.stream, live.sequence, live.actor_id),
        (Stream::Live, None, None)
    );
    assert!(event(r#","stream":"live","sequence":null"#).is_ok());
    assert!(event(r#","stream":"live","sequence":3"#).is_err());
    assert!(event(r#","stream":"other","sequence":3"#).is_err());
    let positional = format!(r#"[1,"x.y","{CID}",null,"live",null,5,null,{{}}]"#);
    assert!(serde_json::from_str::<EventEnvelope>(&positional).is_err());
}

#[test]
fn integers_and_body_and_type_are_checked() {
    let max = MAX_JSON_INTEGER;
    let ok = format!(r#","stream":"member","sequence":{max}"#);
    assert!(event(&ok).is_ok());
    assert!(event(&format!(r#","stream":"member","sequence":{}"#, max + 1)).is_err());
    let mut e = event(&ok).unwrap();
    e.timestamp = max + 1;
    assert_eq!(e.validate(), Err(EventError::IntegerTooLarge));
    e.timestamp = 0;
    e.kind = "response".into();
    assert_eq!(e.validate(), Err(EventError::NotAnEvent));
    e.kind = "x.y".into();
    e.body = serde_json::value::to_raw_value(&[1]).unwrap();
    assert_eq!(e.validate(), Err(EventError::NotAnEvent));
}

#[test]
fn unknown_fields_ignored_and_serialisation_shape() {
    let e = event(r#","stream":"live","added_in_v2":{"x":1}"#).unwrap();
    let json = serde_json::to_string(&e).unwrap();
    assert_eq!(
        json,
        format!(
            r#"{{"v":1,"type":"x.y","community_id":"{CID}","stream":"live","timestamp":5,"actor_id":null,"body":{{}}}}"#
        )
    );
}

#[test]
fn responses_require_a_matching_body_or_error() {
    let rid = r#""request_id":"q8c2mD3nXyQe7pLs1aB0vw""#;
    for bad in [
        format!(r#"{{"v":1,"type":"response",{rid},"ok":true}}"#),
        format!(r#"{{"v":1,"type":"response",{rid},"ok":true,"body":[]}}"#),
        format!(r#"{{"v":1,"type":"response",{rid},"ok":false,"body":{{}}}}"#),
        format!(r#"{{"v":1,"type":"event",{rid},"ok":true,"body":{{}}}}"#),
        r#"{"v":1,"type":"response","ok":true,"body":{}}"#.to_owned(),
        r#"[1,"response","q8c2mD3nXyQe7pLs1aB0vw",true,{}]"#.to_owned(),
    ] {
        assert!(
            serde_json::from_str::<ResponseEnvelope>(&bad).is_err(),
            "{bad}"
        );
    }
    let null_id = r#"{"v":1,"type":"response","request_id":null,"ok":false,"error":{"code":"BAD_REQUEST","message":"m"},"x":1}"#;
    let r: ResponseEnvelope = serde_json::from_str(null_id).unwrap();
    assert!(r.request_id.is_none() && r.error_body().is_some());
}
