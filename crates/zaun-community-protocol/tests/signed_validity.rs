//! Validity rules: descriptor/delegation pairs (§4.3) and the rotation chain (§4.6).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "signed_fixtures.rs"]
mod fixtures;

use fixtures::*;
use zaun_community_protocol::crypto::{self, VerifyError};
use zaun_community_protocol::ids::CommunityId;
use zaun_community_protocol::json::SignedJson;
use zaun_community_protocol::signed::{
    AcceptedState, CLOCK_SKEW_MS, CommunityDescriptor, HostDelegation, RotationError, SignedError,
    SignedObject, SignedRootRotation, ValidityError, claimed_embedded_rotation, claimed_genesis,
    validate_descriptor, validate_pair,
};

struct Setup {
    descriptor: CommunityDescriptor,
    delegation: HostDelegation,
    chain: Vec<SignedRootRotation>,
    signer: u8,
}

impl Setup {
    fn plain() -> Self {
        let delegation = delegation(genesis_community(), 1);
        Self {
            descriptor: descriptor(ROOT0, 1, vec![], Some(&delegation)),
            delegation,
            chain: vec![],
            signer: ROOT0,
        }
    }

    fn rotated() -> Self {
        let link = sign_rotation(&rotation(1, ROOT0, ROOT1), ROOT1);
        let delegation = delegation(genesis_community(), 1);
        let descriptor = descriptor(ROOT1, 2, vec![link.clone()], Some(&delegation));
        Self {
            descriptor,
            delegation,
            chain: vec![link],
            signer: ROOT1,
        }
    }

    /// Re-points the descriptor at the current delegation.
    fn relink(mut self) -> Self {
        let rebuilt = descriptor(
            self.signer,
            self.descriptor.revision,
            self.descriptor.rotations.clone(),
            Some(&self.delegation),
        );
        self.descriptor.delegation = rebuilt.delegation;
        self
    }

    fn json(&self) -> (SignedJson, SignedJson) {
        let sk = key(self.signer);
        (
            self.descriptor
                .clone()
                .sign_deterministic(&sk)
                .unwrap()
                .to_json(),
            self.delegation
                .clone()
                .sign_deterministic(&sk)
                .unwrap()
                .to_json(),
        )
    }

    fn check(
        &self,
        accepted: Option<&AcceptedState>,
        now: u64,
    ) -> Result<AcceptedState, ValidityError> {
        let (d, g) = self.json();
        validate_pair(&genesis_community(), &d, &g, &self.chain, accepted, now)
            .map(|p| p.state().clone())
    }
}

#[test]
fn a_fresh_pair_is_valid_and_yields_the_state_to_store() {
    let setup = Setup::plain();
    let state = setup.check(None, NOW).unwrap();
    assert_eq!(
        (state.revision, state.rotation_seq, state.min_suite),
        (1, 0, 1)
    );
    let reference = setup.descriptor.delegation.unwrap();
    assert_eq!(state.delegation, Some(reference));
    assert_eq!(
        state.descriptor_hash,
        crypto::content_hash(&setup.json().0.bytes)
    );
    // Re-validating the same pair against the stored state succeeds.
    assert_eq!(setup.check(Some(&state), NOW), Ok(state));
}

#[test]
fn a_rotated_chain_is_followed() {
    let setup = Setup::rotated();
    let state = setup.check(None, NOW).unwrap();
    assert_eq!(state.rotation_seq, 1);
    // The genesis key is read from the chain's first rotation, the genesis commitment from
    // the descriptor.
    let (d, _) = setup.json();
    assert_eq!(
        claimed_genesis(&d.bytes, &setup.chain).unwrap(),
        (key(ROOT0).public_key(), commit(ROOT1))
    );
    // Without the chain the descriptor's root key does not derive the community id.
    let (d, g) = setup.json();
    let r = validate_pair(&genesis_community(), &d, &g, &[], None, NOW);
    assert_eq!(
        r.map(drop),
        Err(ValidityError::Chain(RotationError::Genesis))
    );
    // A descriptor still signed by the retired key fails.
    let mut old = Setup::rotated();
    old.signer = ROOT0;
    assert!(matches!(
        old.check(None, NOW),
        Err(ValidityError::Descriptor(SignedError::Signature(_)))
    ));
}

#[test]
fn rule_one_failures() {
    let setup = Setup::plain();
    let (d, g) = setup.json();
    let other = CommunityId::from_bytes([9; 32]);
    assert_eq!(
        validate_pair(&other, &d, &g, &[], None, NOW).map(drop),
        Err(ValidityError::Chain(RotationError::Genesis))
    );
    // The embedded rotation must equal the chain's last one.
    let mut s = Setup::rotated();
    s.descriptor.rotations.clear();
    assert_eq!(s.check(None, NOW), Err(ValidityError::EmbeddedRotation));
    // root_public_key must be the chain's last key (signed by that key, but naming another).
    let mut s = Setup::plain();
    s.descriptor.root_public_key = key(ROOT1).public_key();
    assert_eq!(
        s.check(None, NOW),
        Err(ValidityError::Chain(RotationError::Genesis))
    );
    // After a rotation: signed by the chain's last key but naming the retired key.
    let mut s = Setup::rotated();
    s.descriptor.root_public_key = key(ROOT0).public_key();
    assert_eq!(s.check(None, NOW), Err(ValidityError::RootKey));
    // next_root_hash must be the chain's commitment in force, not the genesis one.
    let mut s = Setup::rotated();
    s.descriptor.next_root_hash = commit(ROOT1);
    assert_eq!(s.check(None, NOW), Err(ValidityError::NextRootHash));
    // genesis_next_hash is part of the id: another one derives another community.
    let mut s = Setup::plain();
    s.descriptor.genesis_next_hash = commit(ROOT2);
    assert_eq!(
        s.check(None, NOW),
        Err(ValidityError::Chain(RotationError::Genesis))
    );
    // A malformed descriptor that still carries a valid signature fails to decode.
    let sk = key(ROOT0);
    let mut bytes = setup.descriptor.to_bytes().unwrap();
    bytes.push(0);
    let sig = crypto::sign(&sk, crypto::Context::Descriptor, &bytes).unwrap();
    let bad = SignedJson {
        bytes,
        sig: sig.as_bytes().to_vec(),
    };
    assert!(matches!(
        validate_pair(&genesis_community(), &bad, &g, &[], None, NOW),
        Err(ValidityError::Descriptor(SignedError::Decode(_)))
    ));
}

#[test]
fn rules_two_and_three_failures() {
    let mut s = Setup::plain();
    s.descriptor.delegation = None;
    assert_eq!(s.check(None, NOW), Err(ValidityError::NoDelegation));
    let (d, _) = s.json();
    assert!(validate_descriptor(&genesis_community(), &d, &[], None).is_ok());

    let mut s = Setup::plain();
    s.delegation.issued_at += 1; // the descriptor's hash no longer matches
    assert_eq!(s.check(None, NOW), Err(ValidityError::DelegationHash));

    let mut s = Setup::plain();
    s.descriptor.delegation.as_mut().unwrap().epoch = 2;
    assert_eq!(s.check(None, NOW), Err(ValidityError::DelegationEpoch));

    let mut s = Setup::plain();
    s.delegation.community_id = CommunityId::from_bytes([7; 32]);
    assert_eq!(
        s.relink().check(None, NOW),
        Err(ValidityError::DelegationCommunity)
    );

    // A delegation signed by another key.
    let s = Setup::plain();
    let (d, _) = s.json();
    let g = s.delegation.clone().sign(&key(HOST)).unwrap().to_json();
    let r = validate_pair(&genesis_community(), &d, &g, &[], None, NOW);
    assert!(matches!(
        r,
        Err(ValidityError::Delegation(SignedError::Signature(_)))
    ));
}

#[test]
fn rule_four_time_window_with_skew_and_extremes() {
    let mut s = Setup::plain();
    s.delegation.not_before = NOW;
    s.delegation.expires_at = Some(NOW + 1_000);
    let s = s.relink();
    assert!(s.check(None, NOW - CLOCK_SKEW_MS).is_ok());
    assert_eq!(
        s.check(None, NOW - CLOCK_SKEW_MS - 1),
        Err(ValidityError::NotYetValid)
    );
    assert!(s.check(None, NOW + 1_000 + CLOCK_SKEW_MS).is_ok());
    assert_eq!(
        s.check(None, NOW + 1_000 + CLOCK_SKEW_MS + 1),
        Err(ValidityError::Expired)
    );

    let mut s = Setup::plain();
    s.delegation.not_before = 0;
    s.delegation.expires_at = None;
    let s = s.relink();
    assert!(s.check(None, 0).is_ok());
    assert!(s.check(None, u64::MAX).is_ok());

    let mut s = Setup::plain();
    s.delegation.not_before = u64::MAX;
    s.delegation.expires_at = Some(u64::MAX);
    let s = s.relink();
    assert!(s.check(None, u64::MAX).is_ok());
    assert!(s.check(None, u64::MAX - CLOCK_SKEW_MS).is_ok());
    assert_eq!(
        s.check(None, u64::MAX - CLOCK_SKEW_MS - 1),
        Err(ValidityError::NotYetValid)
    );
    assert_eq!(s.check(None, 0), Err(ValidityError::NotYetValid));
}

#[test]
fn rule_five_anti_rollback() {
    let v1 = Setup::plain();
    let state = v1.check(None, NOW).unwrap();

    let mut lower = Setup::plain();
    lower.descriptor.revision = 1;
    let mut higher_state = state.clone();
    higher_state.revision = 2;
    assert_eq!(
        lower.check(Some(&higher_state), NOW),
        Err(ValidityError::RevisionRollback)
    );

    lower.descriptor.issued_at += 1; // same revision, other bytes
    assert_eq!(
        lower.check(Some(&state), NOW),
        Err(ValidityError::RevisionConflict)
    );

    // A new revision with a lower epoch, then an equal epoch with other delegation bytes.
    let mut next = Setup::plain();
    next.descriptor.revision = 2;
    let mut epoch_state = state.clone();
    epoch_state.delegation.as_mut().unwrap().epoch = 2;
    assert_eq!(
        next.check(Some(&epoch_state), NOW),
        Err(ValidityError::EpochRollback)
    );
    next.delegation.issued_at += 1;
    let next = next.relink();
    assert_eq!(
        next.check(Some(&state), NOW),
        Err(ValidityError::EpochConflict)
    );

    // A higher revision and epoch are accepted and replace the state.
    let mut newer = Setup::plain();
    newer.descriptor.revision = 2;
    newer.delegation.epoch = 2;
    let newer = newer.relink();
    let new_state = newer.check(Some(&state), NOW).unwrap();
    assert_eq!(
        (new_state.revision, new_state.delegation.unwrap().epoch),
        (2, 2)
    );

    // A shorter chain than accepted.
    let rotated = Setup::rotated().check(None, NOW).unwrap();
    let mut plain = Setup::plain();
    plain.descriptor.revision = 3;
    assert_eq!(
        plain.check(Some(&rotated), NOW),
        Err(ValidityError::ChainRollback)
    );

    // A stored min_suite above every signature's suite rejects the descriptor.
    let mut suite_state = state;
    suite_state.min_suite = 2;
    let err = v1.check(Some(&suite_state), NOW).unwrap_err();
    assert_eq!(
        err,
        ValidityError::Descriptor(SignedError::Signature(VerifyError::SuiteBelowMinimum {
            suite: 1,
            min_suite: 2
        }))
    );
}

#[test]
fn a_retired_root_key_cannot_fork_the_chain() {
    // Accepted: ROOT0 → ROOT1. The retired ROOT0 signs another first rotation ROOT0 → X: it
    // is not the key the genesis committed to, so no verifier takes it.
    let accepted = Setup::rotated().check(None, NOW).unwrap();
    let fork = sign_rotation(&rotation(1, ROOT0, 0x40), 0x40);
    let delegation = delegation(genesis_community(), 1);
    let forked = Setup {
        descriptor: descriptor(0x40, 3, vec![fork.clone()], Some(&delegation)),
        delegation,
        chain: vec![fork],
        signer: 0x40,
    };
    let refused = Err(ValidityError::Chain(RotationError::Commitment(1)));
    assert_eq!(forked.check(None, NOW), refused);
    assert_eq!(forked.check(Some(&accepted), NOW), refused);
}

#[test]
fn the_embedded_rotation_is_matched_by_canonical_bytes_not_signatures() {
    // The chain served by `community.rotations` and the descriptor's copy carry different
    // (hedged) signatures over the same bytes: still the same rotation (§3.2).
    let mut s = Setup::rotated();
    let rotation = rotation(1, ROOT0, ROOT1);
    let hedged = SignedRootRotation::sign(&rotation, &key(ROOT1)).unwrap();
    assert_ne!(hedged, s.chain[0]);
    s.descriptor.rotations = vec![hedged];
    assert!(s.check(None, NOW).is_ok());
}

/// §3.6: the embedded rotation (field 7, byte offset 2 090) is read at its fixed offset, the
/// genesis commitment at 2 026, and a rotation's `rotation_seq` (33) and `new_root` (2 026)
/// at their own, so nothing else of the unverified bytes is decoded to choose the chain.
#[test]
fn the_embedded_rotation_is_read_without_decoding_the_rest() {
    let link = sign_rotation(&rotation(1, ROOT0, ROOT1), ROOT1);
    let mut bytes = descriptor(ROOT1, 2, vec![link.clone()], None)
        .to_bytes()
        .unwrap();
    // format, community_id, revision, root key, genesis_next_hash, next_root_hash, then the
    // list: count, bytes, signature.
    assert_eq!(&bytes[41..2_026], key(ROOT1).public_key().as_bytes());
    assert_eq!(&bytes[2_026..2_058], &commit(ROOT1));
    assert_eq!(&bytes[2_058..2_090], &commit(ROOT2));
    assert_eq!(&bytes[2_090..2_094], &1u32.to_be_bytes());
    let field7_end = 2_090 + 4 + (4 + link.bytes.len()) + (4 + 3_374);
    bytes.truncate(field7_end + 1);
    assert!(CommunityDescriptor::decode_unverified(&bytes).is_err());
    assert_eq!(
        claimed_embedded_rotation(&bytes).unwrap(),
        Some(link.clone())
    );
    assert_eq!(link.claimed_seq().unwrap(), 1);
    assert_eq!(&link.bytes[33..41], &1u64.to_be_bytes());
    assert_eq!(&link.bytes[41..2_026], key(ROOT0).public_key().as_bytes());
    assert_eq!(
        &link.bytes[2_026..4_011],
        key(ROOT1).public_key().as_bytes()
    );
    assert_eq!(link.claimed_new_root().unwrap(), key(ROOT1).public_key());
    assert_eq!(&link.bytes[4_011..4_043], &commit(ROOT2));
    assert_eq!(link.bytes.len(), 4_043 + 8);
    let plain = descriptor(ROOT0, 1, vec![], None).to_bytes().unwrap();
    assert_eq!(claimed_embedded_rotation(&plain).unwrap(), None);
    assert!(claimed_embedded_rotation(&plain[..100]).is_err());
}
