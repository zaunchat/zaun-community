//! Following a community to its new host (migration.md, "How clients learn about the new
//! host" and "Members re-authenticating at the new host").

use crate::command::Validate;
use crate::command::migration::Reauth;
use crate::crypto::SecretKey;
use crate::event::DescriptorUpdated;
use crate::ids::{Challenge, CommunityId, HostId};
use crate::keys::PublicKey;
use crate::signed::{
    AcceptedState, MemberReauth, SignedObject, SignedRootRotation, ValidPair, ValidityError,
    claimed_embedded_rotation, validate_pair,
};

use crate::client::BuildError;

/// Where a member re-authenticates: the community, the new host, the delegation epoch its
/// verified welcome proved, and that welcome's challenge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReauthTarget {
    /// The community.
    pub community_id: CommunityId,
    /// The new host.
    pub host_id: HostId,
    /// The epoch of the delegation that names the new host.
    pub delegation_epoch: u64,
    /// `host_challenge` from this connection's latest verified welcome.
    pub host_challenge: Challenge,
}

/// The `migration.reauth` body: a `MemberReauth` signed with the member's existing key.
/// Send it with `target.community_id` as the envelope `community_id`.
///
/// # Errors
/// Signing errors.
pub fn reauth_body(
    member: &SecretKey,
    target: ReauthTarget,
    now_ms: u64,
) -> Result<Reauth, BuildError> {
    let signed = MemberReauth {
        community_id: target.community_id,
        host_id: target.host_id,
        delegation_epoch: target.delegation_epoch,
        host_challenge: target.host_challenge,
        member_public_key: member.public_key(),
        issued_at: now_ms,
    }
    .sign(member)?;
    let body = Reauth {
        member_public_key: member.public_key(),
        reauth: signed.to_json(),
    };
    body.validate().map_err(BuildError::Body)?;
    Ok(body)
}

/// A verified move: the new pair (store its state) and how to reach the new host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    /// The verified descriptor and delegation; [`ValidPair::state`] is the state to store,
    /// and `pair.chain().links()` the rotation chain to keep for the next one.
    pub pair: ValidPair,
    /// The new host.
    pub host_id: HostId,
    /// Its key: the welcome's `host_public_key` must equal it.
    pub host_public_key: PublicKey,
    /// Its SimpleX addresses, signed by the root key.
    pub host_addresses: Vec<String>,
    /// The new delegation's epoch.
    pub delegation_epoch: u64,
}

/// Checks a `community.descriptor_updated` event against the client's stored state (§4.3,
/// with anti-rollback: a lower revision or delegation epoch is refused) and says whether the
/// community moved to another host. `chain` is the rotation chain the client holds; a
/// rotation embedded in the new descriptor extends it, as at the host.
///
/// `Ok(None)`: valid, and still delegated to `current_host` (a descriptor edit).
///
/// # Errors
/// [`ValidityError`] for a pair that is not valid, or older than `accepted`. A descriptor
/// without a delegation (suspension) is [`ValidityError::NoDelegation`].
pub fn moved(
    community_id: &CommunityId,
    event: &DescriptorUpdated,
    chain: &[SignedRootRotation],
    accepted: &AcceptedState,
    current_host: HostId,
    now_ms: u64,
) -> Result<Option<Moved>, ValidityError> {
    // §3.6: only field 7 is read before verification, to extend the candidate chain;
    // `validate_pair` then verifies it link by link with the descriptor.
    let mut links = chain.to_vec();
    if let Ok(Some(link)) = claimed_embedded_rotation(&event.descriptor.bytes)
        && links.last().map(|l| &l.bytes) != Some(&link.bytes)
    {
        links.push(link);
    }
    let pair = validate_pair(
        community_id,
        &event.descriptor,
        &event.delegation,
        &links,
        Some(accepted),
        now_ms,
    )?;
    let g = pair.delegation().object();
    if g.host_id == current_host {
        return Ok(None);
    }
    Ok(Some(Moved {
        host_id: g.host_id,
        host_public_key: g.host_public_key.clone(),
        host_addresses: g.host_addresses.clone(),
        delegation_epoch: g.epoch,
        pair,
    }))
}
