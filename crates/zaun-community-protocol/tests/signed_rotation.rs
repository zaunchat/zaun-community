//! Rotation-chain verification (specification §4.6).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "signed_fixtures.rs"]
mod fixtures;

use fixtures::*;
use zaun_community_protocol::crypto;
use zaun_community_protocol::ids::CommunityId;
use zaun_community_protocol::signed::{RotationError, SignedError, SignedObject, verify_chain};

#[test]
fn rotation_chain_rules() {
    let community = genesis_community();
    let genesis = key(ROOT0).public_key();
    let g = commit(ROOT1);
    let good = sign_rotation(&rotation(1, ROOT0, ROOT1), ROOT1);
    let head = verify_chain(&community, &genesis, &g, std::slice::from_ref(&good)).unwrap();
    assert_eq!((head.rotation_seq(), head.suite()), (1, 1));
    assert_eq!(head.key(), &key(ROOT1).public_key());
    assert_eq!(head.genesis(), &genesis);
    assert_eq!(head.genesis_next_hash(), &g);
    assert_eq!(head.next_root_hash(), &commit(ROOT2));
    assert_eq!(head.key_at(0), Some(&genesis));
    assert_eq!(head.next_root_hash_at(0), Some(&g));
    assert_eq!(head.key_at(2), None);
    let empty = verify_chain(&community, &genesis, &g, &[]).unwrap();
    assert_eq!((empty.key(), empty.next_root_hash()), (&genesis, &g));

    // Two rotations: ROOT0 → ROOT1 → ROOT2.
    let second = sign_rotation(&rotation(2, ROOT1, ROOT2), ROOT2);
    let head = verify_chain(&community, &genesis, &g, &[good.clone(), second.clone()]).unwrap();
    assert_eq!(
        (head.rotation_seq(), head.key()),
        (2, &key(ROOT2).public_key())
    );
    assert_eq!(head.key_at(1), Some(&key(ROOT1).public_key()));
    // Out of order: the first link reveals a key the genesis did not commit to.
    assert_eq!(
        verify_chain(&community, &genesis, &g, &[second.clone(), good.clone()]),
        Err(RotationError::Commitment(1))
    );

    let wrong_seq = sign_rotation(&rotation(2, ROOT0, ROOT1), ROOT1);
    assert_eq!(
        verify_chain(&community, &genesis, &g, &[wrong_seq]),
        Err(RotationError::Sequence(1))
    );

    let mut other = rotation(1, ROOT0, ROOT1);
    other.community_id = CommunityId::from_bytes([5; 32]);
    let other = sign_rotation(&other, ROOT1);
    assert_eq!(
        verify_chain(&community, &genesis, &g, &[other]),
        Err(RotationError::Community(1))
    );

    // Signed by the committed key but naming another key as `old_root`.
    let mismatched = sign_rotation(&rotation(2, ROOT0, ROOT2), ROOT2);
    assert_eq!(
        verify_chain(&community, &genesis, &g, &[good.clone(), mismatched]),
        Err(RotationError::OldRoot(2))
    );

    // Not signed by new_root (here by the retiring key).
    let mut forged = good.clone();
    forged.sig = sign_rotation(&rotation(1, ROOT0, ROOT1), ROOT0).sig;
    assert!(matches!(
        verify_chain(&community, &genesis, &g, &[forged]),
        Err(RotationError::Signed {
            index: 1,
            error: SignedError::Signature(_)
        })
    ));
    assert_eq!(
        verify_chain(&CommunityId::from_bytes([0; 32]), &genesis, &g, &[good]),
        Err(RotationError::Genesis)
    );
}

/// A rotation never brings back a root key the chain already had, keeps the same one, or
/// commits a key to itself.
#[test]
fn a_rotation_cannot_return_to_an_earlier_key() {
    let community = genesis_community();
    let genesis = key(ROOT0).public_key();
    assert!(rotation(1, ROOT0, ROOT0).to_bytes().is_err());
    let mut own = rotation(1, ROOT0, ROOT1);
    own.next_root_hash = commit(ROOT1);
    assert!(own.to_bytes().is_err());
    // ROOT1 commits back to the genesis key, which then reveals itself.
    let mut there = rotation(1, ROOT0, ROOT1);
    there.next_root_hash = commit(ROOT0);
    let there = sign_rotation(&there, ROOT1);
    let mut back = rotation(2, ROOT1, ROOT0);
    back.next_root_hash = commit(ROOT2);
    let back = sign_rotation(&back, ROOT0);
    assert_eq!(
        verify_chain(&community, &genesis, &commit(ROOT1), &[there, back]),
        Err(RotationError::RepeatedKey(2))
    );
    // A genesis key that commits to itself derives no valid community.
    let selfish = commit(ROOT0);
    let id = crypto::community_id(&genesis, &selfish);
    assert_eq!(
        verify_chain(&id, &genesis, &selfish, &[]),
        Err(RotationError::Genesis)
    );
}
