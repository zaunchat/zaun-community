//! The genesis descriptor, the first delegation and `community.create` (§4.1, §4.2, §8.1).

use super::{DescriptorContent, HostInfo};
use crate::client::BuildError;
use crate::command::Validate;
use crate::command::community::Create;
use crate::command::object::NewProfile;
use crate::crypto::{self, SecretKey};
use crate::ids::{Challenge, CommunityId};
use crate::keys::PublicKey;
use crate::limits::PROTOCOL_VERSION;
use crate::signed::{
    CommunityDescriptor, DelegationRef, HostDelegation, MemberKeyRegistration, Purpose, Scopes,
    Signed, SignedObject,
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
/// # Errors
/// [`BuildError::OwnerIsRoot`] when `owner_member_key` is the root key;
/// [`BuildError::Signed`] for a field rule or a signing failure.
pub fn genesis(
    root: &SecretKey,
    owner_member_key: &PublicKey,
    content: DescriptorContent,
    host: &HostInfo,
    now_ms: u64,
) -> Result<Genesis, BuildError> {
    let root_public_key = root.public_key();
    if *owner_member_key == root_public_key {
        return Err(BuildError::OwnerIsRoot);
    }
    let community_id = crypto::community_id(&root_public_key);
    let delegation = delegate(root, community_id, host, 1, None, now_ms)?;
    let descriptor = CommunityDescriptor {
        community_id,
        revision: 1,
        root_public_key,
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

/// The `community.create` body (§8.1): the genesis pair, the owner's member key and its
/// registration (purpose 1) for the host's current `host_challenge` (from the welcome).
///
/// # Errors
/// [`BuildError::OwnerKey`] when `member` is not the owner binding; signing or body errors.
pub fn create_body(
    genesis: &Genesis,
    member: &SecretKey,
    host_challenge: Challenge,
    display_name: impl Into<String>,
    now_ms: u64,
) -> Result<Create, BuildError> {
    let member_public_key = member.public_key();
    if member_public_key != genesis.descriptor.object().owner_member_key {
        return Err(BuildError::OwnerKey);
    }
    let registration = MemberKeyRegistration {
        purpose: Purpose::CreateCommunity,
        community_id: genesis.community_id(),
        host_id: genesis.delegation.object().host_id,
        host_challenge,
        member_public_key: member_public_key.clone(),
        issued_at: now_ms,
    };
    let registration = registration.sign(member)?;
    let body = Create {
        descriptor: genesis.descriptor.to_json(),
        delegation: genesis.delegation.to_json(),
        member_public_key,
        registration: registration.to_json(),
        profile: NewProfile {
            display_name: display_name.into(),
        },
    };
    body.validate().map_err(BuildError::Body)?;
    Ok(body)
}
