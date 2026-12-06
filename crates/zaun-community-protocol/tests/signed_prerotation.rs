//! Root-key pre-rotation (specification §2, §4.3 rule 5, §4.6): the community id commits to
//! the first recovery key, only the committed key can rotate, and a recovery supersedes every
//! descriptor of the root key it replaces.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "signed_fixtures.rs"]
mod fixtures;

use fixtures::*;
use zaun_community_protocol::crypto;
use zaun_community_protocol::json::SignedJson;
use zaun_community_protocol::signed::{
    AcceptedState, HostDelegation, RootRotation, RotationError, SignedObject, SignedRootRotation,
    ValidityError, validate_pair,
};

/// A thief's key: not part of the fixture chain.
const THIEF: u8 = 0x66;

/// Signs a (descriptor, delegation) pair with `signer` and validates it.
fn check(
    signer: u8,
    revision: u64,
    chain: &[SignedRootRotation],
    delegation: &HostDelegation,
    accepted: Option<&AcceptedState>,
) -> Result<AcceptedState, ValidityError> {
    let embedded = chain.last().cloned().into_iter().collect();
    let mut d = descriptor(signer, revision, embedded, Some(delegation));
    // The commitment in force: the last rotation's, else the genesis one.
    d.next_root_hash = chain.last().map_or(commit(ROOT1), |last| {
        RootRotation::decode_unverified(&last.bytes)
            .unwrap()
            .next_root_hash
    });
    let sk = key(signer);
    let d: SignedJson = d.sign_deterministic(&sk).unwrap().to_json();
    let g = delegation
        .clone()
        .sign_deterministic(&sk)
        .unwrap()
        .to_json();
    validate_pair(&genesis_community(), &d, &g, chain, accepted, NOW).map(|p| p.state().clone())
}

#[test]
fn the_community_id_rederives_from_genesis_plus_the_commitment() {
    let k0 = key(ROOT0).public_key();
    let k1 = key(ROOT1).public_key();
    let mut next = b"zaun/next-root/v1\0".to_vec();
    next.extend_from_slice(k1.as_bytes());
    assert_eq!(crypto::next_root_hash(&k1), crypto::content_hash(&next));
    let mut id = b"zaun/community-id/v2\0".to_vec();
    id.extend_from_slice(k0.as_bytes());
    id.extend_from_slice(&commit(ROOT1));
    assert_eq!(genesis_community().as_bytes(), &crypto::content_hash(&id));
    // Another recovery key is another community, so the commitment cannot be swapped.
    assert_ne!(
        crypto::community_id(&k0, &commit(ROOT2)),
        genesis_community()
    );
    // After a rotation the id still re-derives from the chain's genesis key and the
    // descriptor's genesis commitment.
    let link = sign_rotation(&rotation(1, ROOT0, ROOT1), ROOT1);
    let g = delegation(genesis_community(), 1);
    let state = check(ROOT1, 2, std::slice::from_ref(&link), &g, None).unwrap();
    assert_eq!(state.next_root_hash, commit(ROOT2));
    let d = descriptor(ROOT1, 2, vec![link], None);
    assert_eq!(
        crypto::community_id(&k0, &d.genesis_next_hash),
        d.community_id
    );
}

#[test]
fn a_rotation_by_a_key_that_does_not_match_the_commitment_is_rejected() {
    let g = delegation(genesis_community(), 1);
    // A well-formed rotation to THIEF, signed by THIEF: the genesis committed to ROOT1.
    let link = sign_rotation(&rotation(1, ROOT0, THIEF), THIEF);
    assert_eq!(
        check(THIEF, 2, &[link], &g, None),
        Err(ValidityError::Chain(RotationError::Commitment(1)))
    );
}

#[test]
fn a_holder_of_only_the_current_root_key_cannot_rotate() {
    let g = delegation(genesis_community(), 1);
    // At genesis: ROOT0 (in force) signs a rotation to a key of its choosing.
    let mut own = rotation(1, ROOT0, THIEF);
    own.next_root_hash = commit(THIEF + 1);
    let by_root = SignedRootRotation::sign_deterministic(&own, &key(ROOT0)).unwrap();
    assert_eq!(
        check(THIEF, 2, &[by_root], &g, None),
        Err(ValidityError::Chain(RotationError::Commitment(1)))
    );
    // After rotation 1 (ROOT1 in force, committing to ROOT2): ROOT1 cannot add rotation 2.
    let first = sign_rotation(&rotation(1, ROOT0, ROOT1), ROOT1);
    let accepted = check(ROOT1, 2, std::slice::from_ref(&first), &g, None).unwrap();
    let next = sign_rotation(&rotation(2, ROOT1, THIEF), THIEF);
    assert_eq!(
        check(THIEF, 3, &[first.clone(), next], &g, Some(&accepted)),
        Err(ValidityError::Chain(RotationError::Commitment(2)))
    );
    // Nor re-sign its own rotation 1 to commit to the thief's key, then rotate to it: a
    // verifier that accepted rotation 1 holds its commitment.
    let mut resigned = rotation(1, ROOT0, ROOT1);
    resigned.next_root_hash = commit(THIEF);
    let resigned = sign_rotation(&resigned, ROOT1);
    let mut takeover = rotation(2, ROOT1, THIEF);
    takeover.next_root_hash = commit(THIEF + 1);
    let takeover = sign_rotation(&takeover, THIEF);
    assert_eq!(
        check(THIEF, 3, &[resigned, takeover], &g, Some(&accepted)),
        Err(ValidityError::CommitmentFork)
    );
}

#[test]
fn recovery_with_the_recovery_key_supersedes_the_old_roots_descriptors() {
    // The thief holds ROOT0 (the root in force) and publishes a descriptor with a far higher
    // revision and delegation epoch, which a verifier accepts.
    let mut thief_g = delegation(genesis_community(), 50);
    thief_g.host_addresses = vec!["simplex:/contact#/?v=2&smp=thief".into()];
    let stolen = check(ROOT0, 1_000, &[], &thief_g, None).unwrap();
    // The owner rotates with the recovery key ROOT1: revision 2, epoch 1. A longer chain
    // supersedes the stolen revision and epoch.
    let link = sign_rotation(&rotation(1, ROOT0, ROOT1), ROOT1);
    let g = delegation(genesis_community(), 1);
    let recovered = check(ROOT1, 2, std::slice::from_ref(&link), &g, Some(&stolen)).unwrap();
    assert_eq!((recovered.rotation_seq, recovered.revision), (1, 2));
    assert_eq!(recovered.delegation.unwrap().epoch, 1);
    // From then on every descriptor of the old root dies, whatever its revision.
    assert_eq!(
        check(ROOT0, 1_001, &[], &thief_g, Some(&recovered)),
        Err(ValidityError::ChainRollback)
    );
    // Within the new rotation the revision floor applies again.
    assert_eq!(
        check(ROOT1, 1, std::slice::from_ref(&link), &g, Some(&recovered)),
        Err(ValidityError::RevisionRollback)
    );
}
