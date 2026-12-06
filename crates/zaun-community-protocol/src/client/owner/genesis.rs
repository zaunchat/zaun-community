//! The genesis descriptor and the first delegation (§4.1, §4.2).

use super::{DescriptorContent, HostInfo};
use crate::client::BuildError;
use crate::crypto::{self, SecretKey};
use crate::ids::CommunityId;
use crate::keys::PublicKey;
use crate::limits::PROTOCOL_VERSION;
use crate::signed::{
    CommunityDescriptor, DelegationRef, HostDelegation, Scopes, Signed, SignedObject,
};

/// A signed genesis descriptor (revision 1) and the delegation it references (epoch 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Genesis {
    /// Signed by the root key.
    pub descriptor: Signed<CommunityDescriptor>,
    /// Signed by the root key.
    pub delegation: Signed<HostDelegation>,
}

impl Genesis {
    /// The new community's id (derived from the genesis root key).
    #[must_use]
    pub fn community_id(&self) -> CommunityId {
        self.descriptor.object().community_id
    }
}

/// Signs a delegation of every v1 scope (§4.2) to `host`, valid from `now_ms`.
///
/// # Errors
/// [`BuildError::Signed`] for a field rule (addresses) or a signing failure.
pub fn delegate(
    root: &SecretKey,
    community_id: CommunityId,
    host: &HostInfo,
    epoch: u64,
    expires_at: Option<u64>,
    now_ms: u64,
) -> Result<Signed<HostDelegation>, BuildError> {
    let delegation = HostDelegation {
        community_id,
        host_id: host.host_id(),
        host_public_key: host.public_key.clone(),
        host_addresses: host.addresses.clone(),
        scopes: Scopes::V1_HOST,
        epoch,
        not_before: now_ms,
        expires_at,
        issued_at: now_ms,
    };
    Ok(delegation.sign(root)?)
}

/// Builds and signs the genesis pair: delegation epoch 1 to `host` (no expiry, ADR-0005),
/// descriptor revision 1 naming it, with `owner_member_key` as the owner binding.
///
/// `recovery` is the public half of the recovery key (the next root key,
/// [`super::generate_recovery_key`]): its `next_root_hash` is the genesis commitment, part of
/// the community id (§2, §4.6). Its secret is needed for the first rotation.
///
/// # Errors
/// [`BuildError::OwnerIsRoot`] when `owner_member_key` is the root key;
/// [`BuildError::WrongRecoveryKey`] when `recovery` is the root key or the owner key;
/// [`BuildError::Signed`] for a field rule or a signing failure.
pub fn genesis(
    root: &SecretKey,
    recovery: &PublicKey,
    owner_member_key: &PublicKey,
    content: DescriptorContent,
    host: &HostInfo,
    now_ms: u64,
) -> Result<Genesis, BuildError> {
    let root_public_key = root.public_key();
    if *owner_member_key == root_public_key {
        return Err(BuildError::OwnerIsRoot);
    }
    if *recovery == root_public_key || recovery == owner_member_key {
        return Err(BuildError::WrongRecoveryKey);
    }
    let genesis_next_hash = crypto::next_root_hash(recovery);
    let community_id = crypto::community_id(&root_public_key, &genesis_next_hash);
    let delegation = delegate(root, community_id, host, 1, None, now_ms)?;
    let descriptor = CommunityDescriptor {
        community_id,
        revision: 1,
        root_public_key,
        genesis_next_hash,
        next_root_hash: genesis_next_hash,
        rotations: Vec::new(),
        min_suite: 1,
        name: content.name,
        description: content.description,
        icon: content.icon,
        languages: content.languages,
        categories: content.categories,
        rules: content.rules,
        moderation_policy: content.moderation_policy,
        operator_contact: content.operator_contact,
        abuse_contact: content.abuse_contact,
        admission_summary: content.admission_summary,
        discovery: content.discovery,
        protocol_min: PROTOCOL_VERSION,
        protocol_max: PROTOCOL_VERSION,
        owner_member_key: owner_member_key.clone(),
        delegation: Some(DelegationRef {
            epoch: 1,
            delegation_hash: delegation.hash(),
        }),
        public_channel_links: Vec::new(),
        issued_at: now_ms,
    };
    let descriptor = descriptor.sign(root)?;
    Ok(Genesis {
        descriptor,
        delegation,
    })
}
