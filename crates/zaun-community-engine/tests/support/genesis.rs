//! Owner-side signing: a genesis descriptor and a delegation to the test host.

use zaun_community_protocol::crypto::{self, SecretKey, content_hash};
use zaun_community_protocol::ids::{Challenge, CommunityId, HostId};
use zaun_community_protocol::json::SignedJson;
use zaun_community_protocol::keys::PublicKey;
use zaun_community_protocol::signed::{
    AdmissionMode, AdmissionSummary, CommunityDescriptor, DelegationRef, Discovery, HostDelegation,
    MemberKeyRegistration, Purpose, Scopes, SignedObject, VerificationLevel,
};

/// A community's signed genesis pair.
pub struct Genesis {
    pub root: SecretKey,
    /// The recovery (next root) key the genesis commits to.
    pub recovery: SecretKey,
    pub community_id: CommunityId,
    pub descriptor: SignedJson,
    pub delegation: SignedJson,
}

/// Signs revision 1 of a descriptor naming `owner_member` as owner, delegated to `host`.
pub fn genesis(host: &PublicKey, owner_member: &PublicKey, name: &str, now: u64) -> Genesis {
    genesis_with_root(
        SecretKey::generate().unwrap(),
        host,
        owner_member,
        name,
        now,
    )
}

/// As [`genesis`], signed by the given `root`.
pub fn genesis_with_root(
    root: SecretKey,
    host: &PublicKey,
    owner_member: &PublicKey,
    name: &str,
    now: u64,
) -> Genesis {
    let root_pk = root.public_key();
    let recovery = SecretKey::generate().unwrap();
    let genesis_next_hash = crypto::next_root_hash(&recovery.public_key());
    let community_id = crypto::community_id(&root_pk, &genesis_next_hash);
    let delegation = HostDelegation {
        community_id,
        host_id: crypto::host_id(host),
        host_public_key: host.clone(),
        host_addresses: vec!["simplex:/contact#/?v=2&smp=test".to_owned()],
        scopes: Scopes::V1_HOST,
        epoch: 1,
        not_before: now,
        expires_at: None,
        issued_at: now,
    }
    .sign(&root)
    .unwrap();
    let descriptor = CommunityDescriptor {
        community_id,
        revision: 1,
        root_public_key: root_pk,
        genesis_next_hash,
        next_root_hash: genesis_next_hash,
        rotations: Vec::new(),
        min_suite: 1,
        name: name.to_owned(),
        description: None,
        icon: None,
        languages: Vec::new(),
        categories: Vec::new(),
        rules: Vec::new(),
        moderation_policy: None,
        operator_contact: None,
        abuse_contact: None,
        admission_summary: AdmissionSummary {
            mode: AdmissionMode::InvitationOnly,
            level: VerificationLevel::None,
        },
        discovery: Discovery::Private,
        protocol_min: 1,
        protocol_max: 1,
        owner_member_key: owner_member.clone(),
        delegation: Some(DelegationRef {
            epoch: 1,
            delegation_hash: content_hash(delegation.bytes()),
        }),
        public_channel_links: Vec::new(),
        issued_at: now,
    }
    .sign(&root)
    .unwrap();
    Genesis {
        root,
        recovery,
        community_id,
        descriptor: descriptor.to_json(),
        delegation: delegation.to_json(),
    }
}

/// A signed member-key registration for `purpose` against the host's latest challenge.
pub fn registration(
    member: &SecretKey,
    purpose: Purpose,
    community_id: CommunityId,
    host_id: HostId,
    challenge: Challenge,
    now: u64,
) -> SignedJson {
    MemberKeyRegistration {
        purpose,
        community_id,
        host_id,
        host_challenge: challenge,
        member_public_key: member.public_key(),
        issued_at: now,
    }
    .sign(member)
    .unwrap()
    .to_json()
}
