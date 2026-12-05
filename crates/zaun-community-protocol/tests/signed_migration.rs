//! Migration objects: `MemberReauth` and `ExportManifest` (ADR-0013, migration.md).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "signed_fixtures.rs"]
mod fixtures;

use fixtures::*;
use zaun_community_protocol::crypto;
use zaun_community_protocol::ids::{Challenge, CommunityId, HostId};
use zaun_community_protocol::json::SignedJson;
use zaun_community_protocol::signed::{
    ExportManifest, MANIFEST_ENTRIES_MAX, MemberReauth, ReauthExpectation, RegistrationError,
    SignedError, SignedObject,
};

fn expectation() -> ReauthExpectation {
    ReauthExpectation {
        community_id: genesis_community(),
        host_id: crypto::host_id(&key(HOST).public_key()),
        delegation_epoch: 2,
        host_challenge: Challenge::from_bytes([0xc4; 32]),
    }
}

#[test]
fn a_reauth_verifies_only_for_its_community_host_epoch_and_challenge() {
    let member = key(MEMBER).public_key();
    let json = reauth([0xc4; 32], 2).sign(&key(MEMBER)).unwrap().to_json();
    let ok = MemberReauth::verify_for_host(&json, &member, &expectation(), 1).unwrap();
    assert_eq!(ok.object().member_public_key, member);
    let cases = [
        (
            ReauthExpectation {
                community_id: CommunityId::from_bytes([1; 32]),
                ..expectation()
            },
            RegistrationError::Community,
        ),
        (
            ReauthExpectation {
                host_id: HostId::from_bytes([1; 32]),
                ..expectation()
            },
            RegistrationError::Host,
        ),
        (
            ReauthExpectation {
                delegation_epoch: 1,
                ..expectation()
            },
            RegistrationError::Host,
        ),
        (
            ReauthExpectation {
                host_challenge: Challenge::from_bytes([1; 32]),
                ..expectation()
            },
            RegistrationError::Challenge,
        ),
    ];
    for (expected, error) in cases {
        assert_eq!(
            MemberReauth::verify_for_host(&json, &member, &expected, 1).unwrap_err(),
            error
        );
    }
    // Under another key: the signature fails before anything is decoded.
    let other = key(ROOT0).public_key();
    assert!(matches!(
        MemberReauth::verify_for_host(&json, &other, &expectation(), 1),
        Err(RegistrationError::Signed(SignedError::Signature(_)))
    ));
    // Signed by another key but naming this member's key.
    let forged = reauth([0xc4; 32], 2).sign(&key(ROOT0)).unwrap().to_json();
    assert!(matches!(
        MemberReauth::verify_for_host(&forged, &member, &expectation(), 1),
        Err(RegistrationError::Signed(SignedError::Signature(_)))
    ));
}

#[test]
fn a_manifest_verifies_under_its_own_host_key_and_any_change_breaks_it() {
    let json = manifest(3).sign(&key(HOST)).unwrap().to_json();
    let ok = ExportManifest::verify_self_signed(&json, 1).unwrap();
    assert_eq!(ok.object().entries.len(), 3);
    assert_eq!(ok.object().host_public_key, key(HOST).public_key());
    // Flip one bit of a chunk hash inside the bytes.
    let mut bytes = json.bytes.clone();
    *bytes.last_mut().unwrap() ^= 1;
    let tampered = SignedJson {
        bytes,
        sig: json.sig.clone(),
    };
    assert!(ExportManifest::verify_self_signed(&tampered, 1).is_err());
    // Another key that claims to be the host: its own bytes name the real host key.
    let mut claim = manifest(3);
    claim.host_public_key = key(ROOT0).public_key();
    let wrong = SignedJson {
        bytes: claim.to_bytes().unwrap(),
        sig: json.sig,
    };
    assert!(ExportManifest::verify_self_signed(&wrong, 1).is_err());
}

/// §3.6: the manifest's signature is checked before anything past the host key is decoded,
/// so a forged manifest whose tail does not decode fails on its signature.
#[test]
fn a_manifest_is_verified_before_its_entries_are_decoded() {
    let json = manifest(3).sign(&key(HOST)).unwrap().to_json();
    let mut bytes = json.bytes.clone();
    // format, bundle_format, community_id, host key, schema_version, revision, epoch,
    // exported_at: then the entry count, set far above what the bytes hold.
    let count_at = 1 + 4 + "zaun-export/v1".len() + 32 + 1_985 + 4 + 8 + 8 + 8;
    bytes[count_at..count_at + 4].copy_from_slice(&u32::MAX.to_be_bytes());
    let forged = SignedJson {
        bytes,
        sig: json.sig,
    };
    assert!(matches!(
        ExportManifest::verify_self_signed(&forged, 1),
        Err(SignedError::Signature(_))
    ));
}

#[test]
fn manifest_limits_hold_on_encode() {
    let mut m = manifest(1);
    m.entries[0].name.clear();
    assert!(m.to_bytes().is_err());
    let mut m = manifest(1);
    m.entries[0].name = "x".repeat(129);
    assert!(m.to_bytes().is_err());
    assert_eq!(MANIFEST_ENTRIES_MAX, 1 << 20);
}
