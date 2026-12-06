//! Rules 2–5 for a (descriptor, delegation) pair (specification §4.3).

use super::{AcceptedState, CLOCK_SKEW_MS, ValidDescriptor, validate_descriptor};
use crate::crypto::content_hash;
use crate::ids::CommunityId;
use crate::json::SignedJson;
use crate::signed::delegation::HostDelegation;
use crate::signed::descriptor::{CommunityDescriptor, DelegationRef};
use crate::signed::error::ValidityError;
use crate::signed::object::Signed;
use crate::signed::rotation::{ChainHead, SignedRootRotation};

/// A (descriptor, delegation) pair valid at the time it was checked, with the state to store.
/// Only [`validate_pair`] creates one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidPair {
    descriptor: Signed<CommunityDescriptor>,
    delegation: Signed<HostDelegation>,
    chain: ChainHead,
    state: AcceptedState,
}

impl ValidPair {
    /// The verified descriptor.
    #[must_use]
    pub const fn descriptor(&self) -> &Signed<CommunityDescriptor> {
        &self.descriptor
    }

    /// The verified delegation.
    #[must_use]
    pub const fn delegation(&self) -> &Signed<HostDelegation> {
        &self.delegation
    }

    /// The verified rotation chain.
    #[must_use]
    pub const fn chain(&self) -> &ChainHead {
        &self.chain
    }

    /// The anti-rollback state to store for the community after accepting this pair.
    #[must_use]
    pub const fn state(&self) -> &AcceptedState {
        &self.state
    }
}

/// Rule 4 with the subtraction and addition rearranged so nothing over- or underflows:
/// `not_before − skew ≤ now` and (`expires_at` none or `now ≤ expires_at + skew`).
fn check_window(delegation: &HostDelegation, now_ms: u64) -> Result<(), ValidityError> {
    if delegation.not_before > now_ms.saturating_add(CLOCK_SKEW_MS) {
        return Err(ValidityError::NotYetValid);
    }
    if delegation_expired(delegation.expires_at, now_ms) {
        return Err(ValidityError::Expired);
    }
    Ok(())
}

/// Whether a delegation with this `expires_at` (§4.2 field 9) has expired at `now_ms`: the
/// expiry half of rule 4, `now > expires_at + 300 000`. A host checks it for the delegation
/// it operates under on every command, not only when it accepts the delegation.
#[must_use]
pub const fn delegation_expired(expires_at: Option<u64>, now_ms: u64) -> bool {
    match expires_at {
        Some(expires) => now_ms > expires.saturating_add(CLOCK_SKEW_MS),
        None => false,
    }
}

fn check_epoch(
    current: DelegationRef,
    accepted: Option<&AcceptedState>,
) -> Result<(), ValidityError> {
    match accepted.and_then(|a| a.delegation) {
        Some(prev) if current.epoch < prev.epoch => Err(ValidityError::EpochRollback),
        Some(prev)
            if current.epoch == prev.epoch && current.delegation_hash != prev.delegation_hash =>
        {
            Err(ValidityError::EpochConflict)
        }
        _ => Ok(()),
    }
}

/// Whether a (descriptor, delegation) pair is valid at `now_ms` (§4.3 rules 1–5). `chain` is
/// the full rotation chain from the genesis key; `accepted` is the verifier's stored state
/// for the community, if any. On success the returned pair carries the state to store.
///
/// # Errors
/// [`ValidityError`] naming the first rule that fails.
pub fn validate_pair(
    community_id: &CommunityId,
    descriptor: &SignedJson,
    delegation: &SignedJson,
    chain: &[SignedRootRotation],
    accepted: Option<&AcceptedState>,
    now_ms: u64,
) -> Result<ValidPair, ValidityError> {
    validate_descriptor(community_id, descriptor, chain, accepted)?
        .with_delegation(delegation, accepted, now_ms)
}

impl ValidDescriptor {
    /// Rules 2–5 for `delegation` against this verified descriptor: the second half of
    /// [`validate_pair`], for a verifier that first needs the verified descriptor (for
    /// example to see whether it names a delegation at all). `accepted` must be the state
    /// the descriptor was validated against.
    ///
    /// # Errors
    /// [`ValidityError`] naming the first rule that fails.
    pub fn with_delegation(
        self,
        delegation: &SignedJson,
        accepted: Option<&AcceptedState>,
        now_ms: u64,
    ) -> Result<ValidPair, ValidityError> {
        let mut state = self.accepted_state(accepted);
        let Self {
            descriptor,
            chain: chain_head,
            rotated,
        } = self;
        let d = descriptor.object();
        let reference = d.delegation.ok_or(ValidityError::NoDelegation)?;
        if content_hash(&delegation.bytes) != reference.delegation_hash {
            return Err(ValidityError::DelegationHash);
        }
        let delegation =
            Signed::<HostDelegation>::from_json(delegation, chain_head.key(), d.min_suite)
                .map_err(ValidityError::Delegation)?;
        let g = delegation.object();
        if g.epoch != reference.epoch {
            return Err(ValidityError::DelegationEpoch);
        }
        if g.community_id != d.community_id {
            return Err(ValidityError::DelegationCommunity);
        }
        check_window(g, now_ms)?;
        // A longer chain supersedes the epochs of the shorter one (recovery, §4.6).
        if !rotated {
            check_epoch(reference, accepted)?;
        }
        state.delegation = Some(reference);
        Ok(ValidPair {
            descriptor,
            delegation,
            chain: chain_head,
            state,
        })
    }
}
