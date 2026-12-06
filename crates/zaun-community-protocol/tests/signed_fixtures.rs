//! Shared fixtures for the `signed_*` tests: fixed test keys and objects. Included by the
//! other test files with `#[path = "signed_fixtures.rs"] mod fixtures;`.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use zaun_community_protocol::crypto::{self, SECRET_KEY_LEN, SecretKey};
use zaun_community_protocol::ids::{Challenge, CommunityId, Nonce};
use zaun_community_protocol::signed::{
    AdmissionMode, AdmissionSummary, BotPackage, CommunityDescriptor, DelegationRef, Discovery,
    ExportApproval, ExportManifest, HostDelegation, HostSessionProof, ManifestEntry,
    MemberKeyRegistration, MemberReauth, Purpose, RootRotation, Scopes, SignedObject,
    SignedRootRotation, VerificationLevel,
};

/// Fixed test seeds (published test keys, not secrets). `ROOT0` is the genesis root key;
/// each `ROOTn+1` is the recovery (next) key `ROOTn` commits to, so the chain of fixtures is
/// `ROOT0 → ROOT1 → ROOT2 → ROOT3`.
pub const ROOT0: u8 = 0x10;
pub const ROOT1: u8 = 0x11;
pub const ROOT2: u8 = 0x12;
pub const ROOT3: u8 = 0x13;
pub const HOST: u8 = 0x20;
pub const MEMBER: u8 = 0x30;

/// 2026-11-24T00:00:00Z in ms.
pub const NOW: u64 = 1_795_478_400_000;

pub fn key(fill: u8) -> SecretKey {
    SecretKey::from_bytes(&[fill; SECRET_KEY_LEN])
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(text: &str) -> Vec<u8> {
    let text: String = text.split_whitespace().collect();
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

/// `next_root_hash` of the key with seed `seed`: the commitment to it.
pub fn commit(seed: u8) -> [u8; 32] {
    crypto::next_root_hash(&key(seed).public_key())
}

/// The id of the fixture community: genesis key `ROOT0`, committing to `ROOT1`.
pub fn genesis_community() -> CommunityId {
    crypto::community_id(&key(ROOT0).public_key(), &commit(ROOT1))
}

pub fn delegation(community_id: CommunityId, epoch: u64) -> HostDelegation {
    let host_public_key = key(HOST).public_key();
    HostDelegation {
        community_id,
        host_id: crypto::host_id(&host_public_key),
        host_public_key,
        host_addresses: vec!["simplex:/contact#/?v=2-7&smp=smp%3A%2F%2Fhost.example".into()],
        scopes: Scopes::V1_HOST,
        epoch,
        not_before: NOW - 60_000,
        expires_at: Some(NOW + 86_400_000),
        issued_at: NOW - 60_000,
    }
}

pub fn descriptor(
    root: u8,
    revision: u64,
    rotations: Vec<SignedRootRotation>,
    delegation: Option<&HostDelegation>,
) -> CommunityDescriptor {
    let delegation = delegation.map(|d| DelegationRef {
        epoch: d.epoch,
        delegation_hash: crypto::content_hash(&d.to_bytes().unwrap()),
    });
    CommunityDescriptor {
        community_id: genesis_community(),
        revision,
        root_public_key: key(root).public_key(),
        genesis_next_hash: commit(ROOT1),
        // The fixture chain is ROOTn → ROOTn+1, so the key in force commits to the next seed.
        next_root_hash: commit(root + 1),
        rotations,
        min_suite: 1,
        name: "Zaun Test".into(),
        description: Some("A community for golden vectors. Ünïcödé ok.".into()),
        icon: Some([0x1c; 32]),
        languages: vec!["en".into(), "de-CH".into()],
        categories: vec!["testing".into()],
        rules: vec!["Be kind.".into(), "No spam.".into()],
        moderation_policy: None,
        operator_contact: Some("ops@example.org".into()),
        abuse_contact: None,
        admission_summary: AdmissionSummary {
            mode: AdmissionMode::ApprovalRequired,
            level: VerificationLevel::Low,
        },
        discovery: Discovery::Unlisted,
        protocol_min: 1,
        protocol_max: 1,
        owner_member_key: key(MEMBER).public_key(),
        delegation,
        public_channel_links: vec![],
        issued_at: NOW,
    }
}

/// Rotation `seq` from `old` to `new`, committing to the seed after `new`.
pub fn rotation(seq: u64, old: u8, new: u8) -> RootRotation {
    RootRotation {
        community_id: genesis_community(),
        rotation_seq: seq,
        old_root: key(old).public_key(),
        new_root: key(new).public_key(),
        next_root_hash: commit(new + 1),
        issued_at: NOW - 1_000,
    }
}

/// Signs `rotation` with the key of seed `new` (deterministically, for stable fixtures).
pub fn sign_rotation(rotation: &RootRotation, new: u8) -> SignedRootRotation {
    SignedRootRotation::sign_deterministic(rotation, &key(new)).unwrap()
}

/// The fixture `ExportApproval` of `manifest(2)`.
pub fn approval() -> ExportApproval {
    ExportApproval {
        community_id: genesis_community(),
        manifest_hash: crypto::content_hash(&manifest(2).to_bytes().unwrap()),
        issued_at: NOW,
    }
}

pub fn registration(challenge: [u8; 32]) -> MemberKeyRegistration {
    MemberKeyRegistration {
        purpose: Purpose::JoinByInvitation,
        community_id: genesis_community(),
        host_id: crypto::host_id(&key(HOST).public_key()),
        host_challenge: Challenge::from_bytes(challenge),
        member_public_key: key(MEMBER).public_key(),
        issued_at: NOW,
    }
}

pub fn reauth(challenge: [u8; 32], epoch: u64) -> MemberReauth {
    MemberReauth {
        community_id: genesis_community(),
        host_id: crypto::host_id(&key(HOST).public_key()),
        delegation_epoch: epoch,
        host_challenge: Challenge::from_bytes(challenge),
        member_public_key: key(MEMBER).public_key(),
        issued_at: NOW,
    }
}

pub const PUBLISHER: u8 = 0x40;

pub fn bot_package() -> BotPackage {
    BotPackage {
        app_id: "chat.zaun.ping".to_owned(),
        version: "1.2.3-beta.1".to_owned(),
        publisher_key: Some(key(PUBLISHER).public_key()),
        world: "zaun:bot/bot@0.1.0".to_owned(),
        manifest_sha3: [0x51; 32],
        component_sha3: [0x52; 32],
        created_at: NOW,
    }
}

pub fn manifest(entries: usize) -> ExportManifest {
    ExportManifest {
        community_id: genesis_community(),
        host_public_key: key(HOST).public_key(),
        schema_version: 3,
        revision: 2,
        delegation_epoch: 2,
        exported_at: NOW,
        entries: (0..entries)
            .map(|i| ManifestEntry {
                name: format!("table/members/{i}"),
                size: 1_000 + i as u64,
                sha3_256: [u8::try_from(i % 256).unwrap(); 32],
            })
            .collect(),
    }
}

pub fn session_proof(nonce: [u8; 32], community: Option<(CommunityId, u64)>) -> HostSessionProof {
    HostSessionProof {
        host_id: crypto::host_id(&key(HOST).public_key()),
        client_nonce: Nonce::from_bytes(nonce),
        host_challenge: Challenge::from_bytes([0xc3; 32]),
        community_id: community.map(|(id, _)| id),
        delegation_epoch: community.map(|(_, epoch)| epoch),
        issued_at: NOW,
    }
}
