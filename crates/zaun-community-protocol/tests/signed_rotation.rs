//! Rotation-chain verification (specification §4.6).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "signed_fixtures.rs"]
mod fixtures;

use fixtures::*;
use zaun_community_protocol::ids::CommunityId;
use zaun_community_protocol::signed::{RotationError, SignedError, verify_chain};

#[test]
fn rotation_chain_rules() {
    let community = genesis_community();
    let genesis = key(ROOT0).public_key();
    let good = sign_rotation(&rotation(1, ROOT0, ROOT1), ROOT0, ROOT1);
    let head = verify_chain(&community, &genesis, std::slice::from_ref(&good)).unwrap();
    assert_eq!((head.rotation_seq(), head.suite()), (1, 1));
    assert_eq!(head.key(), &key(ROOT1).public_key());
    assert_eq!(head.genesis(), &genesis);
    assert_eq!(head.key_at(0), Some(&genesis));
    assert_eq!(head.key_at(2), None);
    assert_eq!(
        verify_chain(&community, &genesis, &[]).unwrap().key(),
        &genesis
    );

    // Two rotations: ROOT0 → ROOT1 → a third test key.
    let second = sign_rotation(&rotation(2, ROOT1, 0x40), ROOT1, 0x40);
    let head = verify_chain(&community, &genesis, &[good.clone(), second.clone()]).unwrap();
    assert_eq!(
        (head.rotation_seq(), head.key()),
        (2, &key(0x40).public_key())
    );
    assert_eq!(head.key_at(1), Some(&key(ROOT1).public_key()));
    // Out of order.
    assert!(matches!(
        verify_chain(&community, &genesis, &[second.clone(), good.clone()]),
        Err(RotationError::Signed { index: 1, .. })
    ));

    let wrong_seq = sign_rotation(&rotation(2, ROOT0, ROOT1), ROOT0, ROOT1);
    assert_eq!(
        verify_chain(&community, &genesis, &[wrong_seq]),
        Err(RotationError::Sequence(1))
    );

    let mut other = rotation(1, ROOT0, ROOT1);
    other.community_id = CommunityId::from_bytes([5; 32]);
    let other = sign_rotation(&other, ROOT0, ROOT1);
    assert_eq!(
        verify_chain(&community, &genesis, &[other]),
        Err(RotationError::Community(1))
    );

    // A link that does not continue the chain: signed by the retired key again.
    let skip = sign_rotation(&rotation(2, ROOT0, 0x40), ROOT0, 0x40);
    assert!(matches!(
        verify_chain(&community, &genesis, &[good.clone(), skip]),
        Err(RotationError::Signed { index: 2, .. })
    ));

    // Signed by the current key but naming another key as `old_root`.
    let mismatched = sign_rotation(&rotation(2, ROOT0, 0x40), ROOT1, 0x40);
    assert_eq!(
        verify_chain(&community, &genesis, &[good.clone(), mismatched]),
        Err(RotationError::OldRoot(2))
    );

    // sig_new not made by new_root.
    let mut forged = good.clone();
    forged.sig_new = good.sig_old.clone();
    assert!(matches!(
        verify_chain(&community, &genesis, &[forged]),
        Err(RotationError::Signed {
            index: 1,
            error: SignedError::Signature(_)
        })
    ));
    assert_eq!(
        verify_chain(&CommunityId::from_bytes([0; 32]), &genesis, &[good]),
        Err(RotationError::Genesis)
    );
}

/// A rotation never brings back a root key the chain already had (or keeps the same one).
#[test]
fn a_rotation_cannot_return_to_an_earlier_key() {
    let community = genesis_community();
    let genesis = key(ROOT0).public_key();
    let same = sign_rotation(&rotation(1, ROOT0, ROOT0), ROOT0, ROOT0);
    assert_eq!(
        verify_chain(&community, &genesis, &[same]),
        Err(RotationError::RepeatedKey(1))
    );
    let good = sign_rotation(&rotation(1, ROOT0, ROOT1), ROOT0, ROOT1);
    let back = sign_rotation(&rotation(2, ROOT1, ROOT0), ROOT1, ROOT0);
    assert_eq!(
        verify_chain(&community, &genesis, &[good, back]),
        Err(RotationError::RepeatedKey(2))
    );
}
