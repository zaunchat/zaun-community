//! A genesis descriptor with a chosen admission summary.

use zaun_community_protocol::crypto::{self, SecretKey, content_hash};
use zaun_community_protocol::signed::{
    AdmissionMode, AdmissionSummary, CommunityDescriptor, DelegationRef, Discovery, HostDelegation,
    Scopes, SignedObject, VerificationLevel,
};

use super::super::support::{Client, Genesis, Net};

/// A signed genesis pair with `mode` and `level` in its admission summary.
pub fn genesis(
    net: &Net,
    owner: &Client,
    mode: AdmissionMode,
    level: VerificationLevel,
) -> Genesis {
    let (host, now) = (net.host_public_key(), net.clock_now());
    let root = SecretKey::generate().unwrap();
    let root_pk = root.public_key();
    let recovery = SecretKey::generate().unwrap();
    let genesis_next_hash = crypto::next_root_hash(&recovery.public_key());
    let community_id = crypto::community_id(&root_pk, &genesis_next_hash);
    let delegation = HostDelegation {
        community_id,
        host_id: crypto::host_id(&host),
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
        name: "Open".to_owned(),
        description: None,
        icon: None,
        languages: Vec::new(),
        categories: Vec::new(),
        rules: Vec::new(),
        moderation_policy: None,
        operator_contact: None,
        abuse_contact: None,
        admission_summary: AdmissionSummary { mode, level },
        discovery: Discovery::Private,
        protocol_min: 1,
        protocol_max: 1,
        owner_member_key: owner.key.public_key(),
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
