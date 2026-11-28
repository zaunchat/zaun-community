//! Command parsing: version (§1.1) and size (§12) checks.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use zaun_community_protocol::envelope::{
    ErrorBody, Rejection, VersionRange, check_version, command_limit, negotiate, parse_command,
};
use zaun_community_protocol::ids::RequestId;
use zaun_community_protocol::limits::{MAX_COMMAND, MAX_FRAME};

const RID: &str = "q8c2mD3nXyQe7pLs1aB0vw";
const CID: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

fn rid() -> Option<RequestId> {
    Some(RequestId::from_b64(RID).unwrap())
}

/// A command envelope from raw JSON pieces (each field's JSON text).
fn cmd(kind: &str, request_id: &str, community: &str, channel: &str, body: &str) -> String {
    format!(
        r#"{{"v":1,"type":"{kind}","request_id":{request_id},"community_id":{community},"channel_id":{channel},"body":{body}}}"#
    )
}

fn base() -> String {
    cmd(
        "message.send",
        &format!("\"{RID}\""),
        &format!("\"{CID}\""),
        "null",
        "{}",
    )
}

fn rejected(text: &str) -> Rejection {
    parse_command(text, Some(1)).unwrap_err()
}

#[test]
fn version_rules() {
    let v2 = base().replace(r#""v":1"#, r#""v":2"#);
    let r = parse_command(&v2, Some(1)).unwrap_err();
    assert_eq!(r.request_id, rid());
    assert_eq!(
        r.error,
        ErrorBody::unsupported_version(VersionRange::CURRENT)
    );
    let json = serde_json::to_string(&r.into_response()).unwrap();
    assert!(json.contains(r#""supported":{"min":1,"max":1}"#), "{json}");
    assert!(json.starts_with(r#"{"v":1,"type":"response""#), "{json}");
    // Before negotiation any `v` passes, so a newer client's hello can negotiate down.
    assert!(parse_command(&v2, None).is_ok());
}

#[test]
fn size_limits_and_their_exceptions() {
    let pad = |kind: &str, total: usize| {
        let shell = cmd(kind, &format!("\"{RID}\""), "null", "null", r#"{"p":""}"#);
        let fill = "x".repeat(total - shell.len());
        shell.replace(r#""p":"""#, &format!(r#""p":"{fill}""#))
    };
    assert!(parse_command(&pad("message.send", MAX_COMMAND), Some(1)).is_ok());
    let r = rejected(&pad("message.send", MAX_COMMAND + 1));
    assert_eq!(
        (r.error, r.request_id),
        (ErrorBody::payload_too_large(65_536), rid())
    );
    for kind in ["community.create", "community.descriptor.publish"] {
        assert_eq!(command_limit(kind), MAX_FRAME);
        assert!(parse_command(&pad(kind, MAX_FRAME), Some(1)).is_ok());
        let r = rejected(&pad(kind, MAX_FRAME + 1));
        assert_eq!(
            (r.error, r.request_id),
            (ErrorBody::payload_too_large(131_072), None)
        );
    }
}

#[test]
fn negotiation_picks_the_highest_common_version() {
    let range = |min, max| VersionRange { min, max };
    assert_eq!(negotiate(range(1, 3), VersionRange::CURRENT), Ok(1));
    assert_eq!(negotiate(range(1, 5), range(2, 4)), Ok(4));
    assert_eq!(negotiate(range(3, 3), range(1, 3)), Ok(3));
    let none = ErrorBody::unsupported_version(range(1, 1));
    assert_eq!(
        negotiate(range(2, 3), VersionRange::CURRENT),
        Err(none.clone())
    );
    assert_eq!(
        negotiate(range(3, 1), VersionRange::CURRENT),
        Err(none),
        "empty range"
    );
    assert_eq!(check_version(1, Some(1)), Ok(()));
    assert_eq!(check_version(9, None), Ok(()));
    assert_eq!(
        check_version(0, Some(1)),
        Err(ErrorBody::unsupported_version(VersionRange::CURRENT))
    );
}
