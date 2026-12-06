//! Per-field rules of signed objects, enforced on both encode and decode (specification §4).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "signed_fixtures.rs"]
mod fixtures;

use fixtures::*;
use zaun_community_protocol::encoding::{DecodeError, EncodeError};
use zaun_community_protocol::signed::{CommunityDescriptor, HostDelegation, Scopes, SignedObject};

/// Mutates a descriptor so that it breaks one rule.
type Breaker = Box<dyn Fn(&mut CommunityDescriptor)>;

#[test]
fn field_rules_hold_on_encode_and_decode() {
    let base = descriptor(ROOT0, 1, vec![], None);
    let cases: Vec<(&str, Breaker)> = vec![
        ("revision", Box::new(|d| d.revision = 0)),
        ("min_suite", Box::new(|d| d.min_suite = 0)),
        ("min_suite", Box::new(|d| d.min_suite = 2)),
        ("name", Box::new(|d| d.name = "x".into())),
        ("name", Box::new(|d| d.name = "x".repeat(101))),
        (
            "description",
            Box::new(|d| d.description = Some("é".repeat(1_001))),
        ),
        ("languages", Box::new(|d| d.languages = vec![String::new()])),
        (
            "languages",
            Box::new(|d| d.languages = vec!["en_US".into()]),
        ),
        (
            "categories",
            Box::new(|d| d.categories = vec![String::new()]),
        ),
        ("rules", Box::new(|d| d.rules = vec!["r".repeat(500); 17])),
        (
            "operator_contact",
            Box::new(|d| d.operator_contact = Some("c".repeat(257))),
        ),
        ("protocol_min", Box::new(|d| d.protocol_min = 0)),
        (
            "protocol_max",
            Box::new(|d| {
                d.protocol_min = 2;
                d.protocol_max = 1
            }),
        ),
    ];
    for (field, change) in cases {
        let mut d = base.clone();
        change(&mut d);
        assert_eq!(d.to_bytes(), Err(EncodeError::Invalid(field)), "{field}");
    }
    // 16 rules of 500 bytes encode in 4 + 16 × 504 = 8 068 ≤ 8 192 bytes.
    let mut ok = base.clone();
    ok.rules = vec!["r".repeat(500); 16];
    assert!(ok.to_bytes().is_ok());
    // A rule broken in the bytes is caught on decode too: protocol_min (just before the
    // owner key) set to 0.
    let bytes = base.to_bytes().unwrap();
    let at = bytes.len() - 8 - 4 - 1 - 1_985 - 4;
    assert_eq!(&bytes[at..at + 4], &[0, 1, 0, 1]);
    let mut bad = bytes;
    bad[at..at + 2].copy_from_slice(&[0, 0]);
    assert_eq!(
        CommunityDescriptor::decode_unverified(&bad),
        Err(DecodeError::Invalid("protocol_min"))
    );
}

#[test]
fn delegation_and_rotation_rules() {
    let mut d = delegation(genesis_community(), 1);
    d.host_id = zaun_community_protocol::ids::HostId::from_bytes([0; 32]);
    assert_eq!(d.to_bytes(), Err(EncodeError::Invalid("host_id")));
    let mut d = delegation(genesis_community(), 0);
    assert_eq!(d.to_bytes(), Err(EncodeError::Invalid("epoch")));
    d.epoch = 1;
    d.host_addresses.clear();
    assert_eq!(d.to_bytes(), Err(EncodeError::Invalid("host_addresses")));
    // Unknown scope bits are kept, re-encode identically and grant nothing extra.
    let mut d = delegation(genesis_community(), 1);
    d.scopes = Scopes::from_bits_retain(1 << 40 | 1);
    let back = HostDelegation::decode_unverified(&d.to_bytes().unwrap()).unwrap();
    assert_eq!(back.scopes.bits(), 1 << 40 | 1);
    assert!(back.grants(Scopes::OPERATE) && !back.grants(Scopes::V1_HOST));
    let mut r = rotation(1, ROOT0, ROOT1);
    r.next_root_hash = commit(ROOT1);
    assert_eq!(r.to_bytes(), Err(EncodeError::Invalid("next_root_hash")));
    r.next_root_hash = commit(ROOT2);
    r.new_root = r.old_root.clone();
    assert_eq!(r.to_bytes(), Err(EncodeError::Invalid("new_root")));
    let mut r = rotation(1, ROOT0, ROOT1);
    r.rotation_seq = 0;
    assert_eq!(r.to_bytes(), Err(EncodeError::Invalid("rotation_seq")));
}
