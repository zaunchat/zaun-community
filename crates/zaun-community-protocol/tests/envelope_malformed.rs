//! Command parsing: malformed inputs, unknown-field tolerance, version and size checks.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use zaun_community_protocol::envelope::{ErrorBody, Rejection, parse_command};
use zaun_community_protocol::ids::RequestId;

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

fn assert_bad(text: &str, field: Option<&str>, with_id: bool) {
    let r = rejected(text);
    assert_eq!(r.error, ErrorBody::bad_request(field), "{text}");
    assert_eq!(r.request_id, if with_id { rid() } else { None }, "{text}");
}

#[test]
fn accepts_the_base_and_ignores_unknown_fields() {
    let cmd = parse_command(&base(), Some(1)).unwrap();
    assert_eq!(cmd.body.get(), "{}");
    assert_eq!(cmd.channel_id, None);
    // Clients may not send authorship or timestamps; hosts ignore them (§7.1).
    let extra = base().replace(
        r#""v":1,"#,
        r#""v":1,"author_id":"x","timestamp":5,"future":{"a":[1,2]},"#,
    );
    assert!(parse_command(&extra, Some(1)).is_ok());
    let absent = format!(r#"{{"v":1,"type":"session.hello","request_id":"{RID}","body":{{}}}}"#);
    let cmd = parse_command(&absent, None).unwrap();
    assert_eq!((cmd.community_id, cmd.channel_id), (None, None));
}

#[test]
fn not_json_or_not_an_object_is_bad_request_with_null_id() {
    for text in [
        "",
        "not json",
        "[]",
        "\"x\"",
        "1",
        "{",
        "{\"v\":1,}",
        "null",
    ] {
        assert_bad(text, None, false);
    }
    // Derived struct parsers would accept fields by position; envelopes are objects only.
    assert_bad(
        &format!(r#"[1,"message.send","{RID}",null,null,{{}}]"#),
        None,
        false,
    );
    assert_bad(&format!("{} trailing", base()), None, false);
    assert!(parse_command(&format!(" \n{}\t ", base()), Some(1)).is_ok());
    // Duplicate keys are malformed (a duplicated `body` would make the hash ambiguous).
    let dup = base().replace(r#""body":{}"#, r#""body":{},"body":{"x":1}"#);
    assert_bad(&dup, None, false);
}

#[test]
fn frozen_fields_missing_or_ill_typed_give_null_id() {
    let b = base();
    assert_bad(&b.replace(r#""v":1,"#, ""), Some("v"), false);
    assert_bad(
        &b.replace(r#""type":"message.send","#, ""),
        Some("type"),
        false,
    );
    assert_bad(
        &b.replace(&format!(r#""request_id":"{RID}","#), ""),
        Some("request_id"),
        false,
    );
    for v in [r#""1""#, "-1", "65536", "1.5", "null", "true"] {
        assert_bad(
            &b.replace(r#""v":1"#, &format!(r#""v":{v}"#)),
            Some("v"),
            false,
        );
    }
    for t in ["5", "null", "[]", "{}"] {
        let text = b.replace(r#""type":"message.send""#, &format!(r#""type":{t}"#));
        assert_bad(&text, Some("type"), false);
    }
}

#[test]
fn bad_id_encodings_are_rejected() {
    let quoted = |s: &str| format!("\"{s}\"");
    for bad in [
        format!("{RID}=="),              // padding
        RID[..21].to_owned(),            // short
        format!("{RID}A"),               // long
        RID.replace('8', "+"),           // not URL-safe
        "q8c2mD3nXyQe7pLs1aB0vx".into(), // non-zero trailing bits
        CID.to_owned(),                  // a 32-byte id
    ] {
        let text = cmd("message.send", &quoted(&bad), &quoted(CID), "null", "{}");
        assert_bad(&text, Some("request_id"), false);
    }
    assert_bad(
        &cmd("x.y", "17", &quoted(CID), "null", "{}"),
        Some("request_id"),
        false,
    );
    for bad in [format!("{CID}="), CID[..42].to_owned(), RID.to_owned()] {
        let text = cmd("message.send", &quoted(RID), &quoted(&bad), "null", "{}");
        assert_bad(&text, Some("community_id"), true);
    }
    for bad in [
        "\"Kc9vQ1uN2mR8sT0pW4yZ6A==\"",
        "\"Kc9vQ1uN2mR8sT0pW4yZ6\"",
        "5",
        "{}",
    ] {
        let text = cmd("message.send", &quoted(RID), &quoted(CID), bad, "{}");
        assert_bad(&text, Some("channel_id"), true);
    }
}

#[test]
fn body_must_be_an_object() {
    let b = base();
    assert_bad(&b.replace(r#","body":{}"#, ""), Some("body"), true);
    for body in ["null", "[]", "\"{}\"", "1"] {
        assert_bad(
            &b.replace(r#""body":{}"#, &format!(r#""body":{body}"#)),
            Some("body"),
            true,
        );
    }
}

#[test]
fn null_request_id_only_for_signals() {
    let text = cmd("message.send", "null", &format!("\"{CID}\""), "null", "{}");
    assert_bad(&text, Some("request_id"), false);
    let signal = cmd("signal.typing", "null", &format!("\"{CID}\""), "null", "{}");
    let parsed = parse_command(&signal, Some(1)).unwrap();
    assert!(parsed.is_signal() && parsed.request_id.is_none() && !parsed.is_mutating());
}
