//! `command::object::SignedRotation` and `signed::SignedRootRotation` share the §4.6 JSON
//! form; only the signed type checks the signature encodings when it parses.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "signed_fixtures.rs"]
mod fixtures;

use fixtures::*;
use serde_json::json;
use zaun_community_protocol::command::object::SignedRotation;
use zaun_community_protocol::signed::SignedRootRotation;

#[test]
fn both_rotation_types_share_the_json_form() {
    let signed = sign_rotation(&rotation(1, ROOT0, ROOT1), ROOT0, ROOT1);
    let text = serde_json::to_string(&signed).unwrap();
    let loose: SignedRotation = serde_json::from_str(&text).unwrap();
    assert_eq!(serde_json::to_string(&loose).unwrap(), text);
    let back: SignedRootRotation = serde_json::from_str(&text).unwrap();
    assert_eq!(back, signed);
}

#[test]
fn only_the_signed_type_rejects_bad_signature_encodings() {
    let bad = json!({"bytes": "AA", "sig_old": "AA", "sig_new": "AA"});
    assert!(serde_json::from_value::<SignedRotation>(bad.clone()).is_ok());
    assert!(serde_json::from_value::<SignedRootRotation>(bad).is_err());
}
