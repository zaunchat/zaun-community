//! Descriptor and delegation validity (specification §4.3). Pure: the verifier's stored
//! state and `now_ms` are parameters, and the updated state is returned.

mod pair;

pub use pair::{ValidPair, delegation_expired, validate_pair};

use super::descriptor::{CommunityDescriptor, DelegationRef};
use super::error::{SignedError, ValidityError};
use super::object::Signed;
use super::rotation::{ChainHead, SignedRootRotation, claimed_genesis, verify_chain};
use crate::crypto::content_hash;
use crate::ids::CommunityId;
use crate::json::SignedJson;

/// Clock-skew allowance on delegation validity windows (rule 4), in milliseconds.
pub const CLOCK_SKEW_MS: u64 = 300_000;

/// What a verifier stores per community for anti-rollback (rule 5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptedState {
    /// Highest accepted descriptor revision.
    pub revision: u64,
    /// `SHA3-256` of that descriptor's bytes (an equal revision must have equal bytes).
    pub descriptor_hash: [u8; 32],
    /// Highest accepted delegation epoch and its hash; none before the first delegation.
    pub delegation: Option<DelegationRef>,
    /// Highest accepted `rotation_seq` (0 when never rotated).
    pub rotation_seq: u64,
    /// `SHA3-256` of the root key accepted at `rotation_seq`; every later chain must pass
    /// through that key, so a retired key cannot fork the chain.
    pub root_key_hash: [u8; 32],
    /// Highest accepted `min_suite`.
    pub min_suite: u8,
}

/// A descriptor that passed rule 1 and the descriptor parts of rule 5.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidDescriptor {
    descriptor: Signed<CommunityDescriptor>,
    chain: ChainHead,
}

impl ValidDescriptor {
    /// The verified descriptor.
    #[must_use]
    pub const fn descriptor(&self) -> &Signed<CommunityDescriptor> {
        &self.descriptor
    }

    /// The verified rotation chain.
    #[must_use]
    pub const fn chain(&self) -> &ChainHead {
        &self.chain
    }

    /// The state to store after accepting this descriptor alone (for example a suspension):
    /// the delegation part is carried over from `previous`.
    #[must_use]
    pub fn accepted_state(&self, previous: Option<&AcceptedState>) -> AcceptedState {
        let d = self.descriptor.object();
        AcceptedState {
            revision: d.revision,
            descriptor_hash: self.descriptor.hash(),
            delegation: previous.and_then(|p| p.delegation),
            rotation_seq: self.chain.rotation_seq(),
            root_key_hash: content_hash(self.chain.key().as_bytes()),
            min_suite: d.min_suite,
        }
    }
}

/// Rule 1 and the descriptor parts of rule 5: `chain` is the full rotation chain from the
/// genesis key (`community.rotations`), `accepted` the verifier's stored state, if any.
///
/// # Errors
/// [`ValidityError`] naming the first rule that fails.
pub fn validate_descriptor(
    community_id: &CommunityId,
    descriptor: &SignedJson,
    chain: &[SignedRootRotation],
    accepted: Option<&AcceptedState>,
) -> Result<ValidDescriptor, ValidityError> {
    let genesis = claimed_genesis(&descriptor.bytes, chain)
        .map_err(|e| ValidityError::Descriptor(SignedError::Decode(e)))?;
    let chain_head = verify_chain(community_id, &genesis, chain)?;
    let floor = accepted.map_or(1, |a| a.min_suite);
    let signed = Signed::<CommunityDescriptor>::from_json(descriptor, chain_head.key(), floor)
        .map_err(ValidityError::Descriptor)?;
    let d = signed.object();
    if d.community_id != *community_id {
        return Err(ValidityError::Community);
    }
    if d.root_public_key != *chain_head.key() {
        return Err(ValidityError::RootKey);
    }
    // SPEC: the descriptor carries only the latest rotation and the full chain comes from
    // `community.rotations`; we require the embedded one to have the same canonical bytes as
    // the chain's last element (not the same signature bytes, §3.2), and to be absent
    // exactly when the chain is empty.
    if d.rotations.last().map(|r| &r.bytes) != chain.last().map(|r| &r.bytes) {
        return Err(ValidityError::EmbeddedRotation);
    }
    if chain_head.suite() < d.min_suite {
        return Err(ValidityError::SuiteBelowMinimum);
    }
    if let Some(a) = accepted {
        if d.revision < a.revision {
            return Err(ValidityError::RevisionRollback);
        }
        if d.revision == a.revision && signed.hash() != a.descriptor_hash {
            return Err(ValidityError::RevisionConflict);
        }
        // SPEC: rule 5 only rejects a shorter chain; we also require the chain to pass
        // through the root key accepted at that length, or a retired key could fork it.
        let then = chain_head
            .key_at(a.rotation_seq)
            .ok_or(ValidityError::ChainRollback)?;
        if content_hash(then.as_bytes()) != a.root_key_hash {
            return Err(ValidityError::RootKeyFork);
        }
        if d.min_suite < a.min_suite {
            return Err(ValidityError::MinSuiteRollback);
        }
    }
    Ok(ValidDescriptor {
        descriptor: signed,
        chain: chain_head,
    })
}
