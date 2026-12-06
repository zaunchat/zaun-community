//! The descriptor parts of rule 5 (specification §4.3): anti-rollback against the verifier's
//! stored state, with a longer chain superseding the revision floor (recovery, §4.6).

use super::AcceptedState;
use crate::crypto::content_hash;
use crate::signed::descriptor::CommunityDescriptor;
use crate::signed::error::ValidityError;
use crate::signed::object::Signed;
use crate::signed::rotation::ChainHead;

/// Checks `signed` (verified under `chain`) against the stored state `a`; returns whether
/// the chain grew past the accepted one, in which case the revision (and, for the pair, the
/// delegation epoch) floor does not apply.
///
/// # Errors
/// [`ValidityError`] naming the first rule that fails.
pub(super) fn check(
    a: &AcceptedState,
    chain: &ChainHead,
    signed: &Signed<CommunityDescriptor>,
) -> Result<bool, ValidityError> {
    let d = signed.object();
    // SPEC: rule 5 only rejects a shorter chain; we also require the chain to pass through
    // the root key and the commitment accepted at that length, or a retired key, or the key
    // in force re-signing its own rotation, could fork it.
    let then = chain
        .key_at(a.rotation_seq)
        .ok_or(ValidityError::ChainRollback)?;
    if content_hash(then.as_bytes()) != a.root_key_hash {
        return Err(ValidityError::RootKeyFork);
    }
    if chain.next_root_hash_at(a.rotation_seq) != Some(&a.next_root_hash) {
        return Err(ValidityError::CommitmentFork);
    }
    if d.min_suite < a.min_suite {
        return Err(ValidityError::MinSuiteRollback);
    }
    let rotated = chain.rotation_seq() > a.rotation_seq;
    if !rotated && d.revision < a.revision {
        return Err(ValidityError::RevisionRollback);
    }
    if !rotated && d.revision == a.revision && signed.hash() != a.descriptor_hash {
        return Err(ValidityError::RevisionConflict);
    }
    Ok(rotated)
}
