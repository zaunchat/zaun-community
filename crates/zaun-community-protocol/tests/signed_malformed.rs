//! Malformed signed objects: truncation, trailing bytes, bad tags, oversize lengths, unknown
//! format and suite bytes, field rules, and verify-before-decode (specification §3.1, §3.6).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "signed_fixtures.rs"]
mod fixtures;

use fixtures::*;
use zaun_community_protocol::crypto::{self, Context, VerifyError};
use zaun_community_protocol::encoding::{self, DecodeError};
use zaun_community_protocol::json::SignedJson;
use zaun_community_protocol::signed::{
    CommunityDescriptor, HostDelegation, HostSessionProof, MemberKeyRegistration, Purpose,
    RootRotation, Signed, SignedError, SignedObject, SignedRootRotation,
};

/// Decodes one object type without verifying.
type DecodeFn = fn(&[u8]) -> Result<(), DecodeError>;

fn all_encodings() -> Vec<(&'static str, Vec<u8>, DecodeFn)> {
    fn check<T: SignedObject>(bytes: &[u8]) -> Result<(), DecodeError> {
        T::decode_unverified(bytes).map(drop)
    }
    let community = genesis_community();
    let d = delegation(community, 1);
    vec![
        (
            "descriptor",
            descriptor(ROOT0, 1, vec![], Some(&d)).to_bytes().unwrap(),
            check::<CommunityDescriptor>,
        ),
        ("delegation", d.to_bytes().unwrap(), check::<HostDelegation>),
        (
            "rotation",
            rotation(1, ROOT0, ROOT1).to_bytes().unwrap(),
            check::<RootRotation>,
        ),
        (
            "member-key",
            registration([1; 32]).to_bytes().unwrap(),
            check::<MemberKeyRegistration>,
        ),
        (
            "session",
            session_proof([2; 32], Some((community, 1)))
                .to_bytes()
                .unwrap(),
            check::<HostSessionProof>,
        ),
    ]
}

#[test]
fn every_truncation_and_trailing_byte_is_rejected() {
    for (name, bytes, decode) in all_encodings() {
        assert_eq!(decode(&bytes), Ok(()), "{name}");
        for cut in 0..bytes.len() {
            assert!(decode(&bytes[..cut]).is_err(), "{name} cut at {cut}");
        }
        let mut longer = bytes.clone();
        longer.push(0);
        assert_eq!(
            decode(&longer),
            Err(DecodeError::TrailingBytes(1)),
            "{name}"
        );
    }
}

#[test]
fn unknown_format_bytes_are_rejected() {
    for (name, bytes, decode) in all_encodings() {
        for format in [0x00, 0x02, 0xff] {
            let mut bad = bytes.clone();
            bad[0] = format;
            assert_eq!(
                decode(&bad),
                Err(DecodeError::UnknownFormat(format)),
                "{name}"
            );
        }
    }
}

#[test]
fn unknown_suite_bytes_in_keys_are_rejected() {
    // The first PublicKey: descriptor and rotation at 41, delegation at 65, member key at 98.
    let offsets = [41, 65, 41, 98];
    for ((name, bytes, decode), at) in all_encodings().into_iter().zip(offsets) {
        for suite in [0x00, 0x02, 0xff] {
            let mut bad = bytes.clone();
            assert_eq!(bad[at], 0x01, "{name}");
            bad[at] = suite;
            assert_eq!(
                decode(&bad),
                Err(DecodeError::UnknownSuite(suite)),
                "{name}"
            );
        }
    }
}

#[test]
fn bad_option_tags_and_enum_bytes_are_rejected() {
    let proof = session_proof([2; 32], Some((genesis_community(), 1)));
    let mut bad = proof.to_bytes().unwrap();
    bad[97] = 0x02; // community_id option tag
    assert_eq!(
        HostSessionProof::decode_unverified(&bad),
        Err(DecodeError::InvalidOptionTag(2))
    );
    let mut bad = registration([1; 32]).to_bytes().unwrap();
    for purpose in [0x00, 0x04] {
        bad[1] = purpose;
        assert_eq!(
            MemberKeyRegistration::decode_unverified(&bad),
            Err(DecodeError::Invalid("purpose"))
        );
    }
    assert_eq!(Purpose::from_byte(3), Some(Purpose::MembershipRequest));
}

#[test]
fn oversize_lengths_and_counts_are_rejected() {
    let d = delegation(genesis_community(), 1);
    let bytes = d.to_bytes().unwrap();
    // host_addresses count at 65 + 1985 = 2050: 5 > 4.
    let mut bad = bytes.clone();
    bad[2050..2054].copy_from_slice(&5u32.to_be_bytes());
    assert_eq!(
        HostDelegation::decode_unverified(&bad),
        Err(DecodeError::OverLimit { len: 5, max: 4 })
    );
    // The first address length: 2 049 > 2 048.
    let mut bad = bytes.clone();
    bad[2054..2058].copy_from_slice(&2_049u32.to_be_bytes());
    assert_eq!(
        HostDelegation::decode_unverified(&bad),
        Err(DecodeError::OverLimit {
            len: 2_049,
            max: 2_048
        })
    );
    // A huge length is refused without allocating.
    let mut bad = bytes;
    bad[2054..2058].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(HostDelegation::decode_unverified(&bad).is_err());
    // Descriptor `rotations` count at 41 + 1985 = 2026: 2 > 1.
    let mut bad = descriptor(ROOT0, 1, vec![], None).to_bytes().unwrap();
    bad[2026..2030].copy_from_slice(&2u32.to_be_bytes());
    assert_eq!(
        CommunityDescriptor::decode_unverified(&bad),
        Err(DecodeError::OverLimit { len: 2, max: 1 })
    );
}

#[test]
fn signed_root_rotation_encoding() {
    let signed = sign_rotation(&rotation(1, ROOT0, ROOT1), ROOT0, ROOT1);
    let bytes = encoding::to_bytes(&signed).unwrap();
    // bytes ‖ sig_old ‖ sig_new, each with a u32 length prefix.
    assert_eq!(bytes.len(), 4 + 4_020 + 2 * (4 + 3_374));
    assert_eq!(&bytes[..4], &4_020u32.to_be_bytes());
    assert_eq!(
        encoding::from_bytes::<SignedRootRotation>(&bytes).unwrap(),
        signed
    );
    let mut bad = bytes.clone();
    bad[4 + 4_020 + 4] = 0x02; // sig_old suite
    assert_eq!(
        encoding::from_bytes::<SignedRootRotation>(&bad),
        Err(DecodeError::UnknownSuite(2))
    );
    let mut bad = bytes.clone();
    bad[4 + 4_020..4 + 4_024].copy_from_slice(&3_375u32.to_be_bytes());
    assert!(matches!(
        encoding::from_bytes::<SignedRootRotation>(&bad),
        Err(DecodeError::OverLimit { .. })
    ));
    let json = serde_json::to_string(&signed).unwrap();
    assert!(
        json.starts_with(r#"{"bytes":""#)
            && json.contains(r#""sig_old":""#)
            && json.contains(r#""sig_new":""#)
    );
    assert_eq!(
        serde_json::from_str::<SignedRootRotation>(&json).unwrap(),
        signed
    );
}

#[test]
fn signatures_are_verified_before_decoding() {
    let sk = key(MEMBER);
    let pk = sk.public_key();
    // Garbage bytes with a bad signature: the signature error comes first.
    let garbage = SignedJson {
        bytes: vec![0xff; 10],
        sig: crypto::sign(&key(HOST), Context::MemberKey, &[0xff; 10])
            .unwrap()
            .as_bytes()
            .to_vec(),
    };
    assert_eq!(
        Signed::<MemberKeyRegistration>::from_json(&garbage, &pk, 1).map(drop),
        Err(SignedError::Signature(VerifyError::Ed25519))
    );
    // Garbage bytes correctly signed: only then is decoding attempted (and fails).
    let sig = crypto::sign(&sk, Context::MemberKey, &[0xff; 10]).unwrap();
    let signed_garbage = SignedJson {
        bytes: vec![0xff; 10],
        sig: sig.as_bytes().to_vec(),
    };
    assert_eq!(
        Signed::<MemberKeyRegistration>::from_json(&signed_garbage, &pk, 1).map(drop),
        Err(SignedError::Decode(DecodeError::UnknownFormat(0xff)))
    );
    // A valid object under the wrong context type is refused.
    let json = registration([1; 32]).sign(&sk).unwrap().to_json();
    assert!(Signed::<MemberKeyRegistration>::from_json(&json, &pk, 1).is_ok());
    assert!(matches!(
        Signed::<HostSessionProof>::from_json(&json, &pk, 1),
        Err(SignedError::Signature(_))
    ));
    // A malformed signature encoding.
    let short = SignedJson {
        bytes: json.bytes.clone(),
        sig: json.sig[..100].to_vec(),
    };
    assert!(matches!(
        Signed::<MemberKeyRegistration>::from_json(&short, &pk, 1),
        Err(SignedError::SignatureEncoding(_))
    ));
    // JSON transport round trip.
    let text = serde_json::to_string(&json).unwrap();
    let back: SignedJson = serde_json::from_str(&text).unwrap();
    assert_eq!(
        Signed::<MemberKeyRegistration>::from_json(&back, &pk, 1)
            .unwrap()
            .object(),
        &registration([1; 32])
    );
}
