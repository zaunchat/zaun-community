//! `CommunityDescriptor` (specification §4.1, ctx `zaun/v1/descriptor`).

mod codec;
mod parts;
mod rules;

pub use parts::{AdmissionMode, AdmissionSummary, DelegationRef, Discovery, VerificationLevel};

use super::object::{SignedObject, read_format};
use super::rotation::SignedRootRotation;
use crate::crypto::Context;
use crate::encoding::{DecodeError, Reader};
use crate::ids::CommunityId;
use crate::keys::PublicKey;

/// The community's public, owner-signed statement. Signed by the current root key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommunityDescriptor {
    /// 2: derives from the **genesis** root key and `genesis_next_hash` (§2, §4.6).
    pub community_id: CommunityId,
    /// 3: ≥ 1; strictly increasing per community within a rotation (a higher `rotation_seq`
    /// supersedes any revision, §4.3 rule 5).
    pub revision: u64,
    /// 4: the current root key (genesis, or `new_root` of the last rotation).
    pub root_public_key: PublicKey,
    /// 5: the genesis commitment to the first next root key; with the genesis key it
    /// re-derives `community_id`. Never changes.
    pub genesis_next_hash: [u8; 32],
    /// 6: the commitment in force: `genesis_next_hash`, or the last rotation's
    /// `next_root_hash`.
    pub next_root_hash: [u8; 32],
    /// 7: ≤ 1: only the most recent rotation; empty when never rotated.
    pub rotations: Vec<SignedRootRotation>,
    /// 8: ≥ `0x01`; never decreases across revisions.
    pub min_suite: u8,
    /// 9: 2–100 scalars, ≤ 400 bytes.
    pub name: String,
    /// 10: ≤ 1 000 scalars, ≤ 4 000 bytes.
    pub description: Option<String>,
    /// 11: `SHA3-256` of the icon bytes.
    pub icon: Option<[u8; 32]>,
    /// 12: ≤ 8 BCP 47 tags, each ≤ 35 bytes.
    pub languages: Vec<String>,
    /// 13: ≤ 8 topic tags, each 1–32 scalars.
    pub categories: Vec<String>,
    /// 14: ≤ 20 rules, each 1–500 scalars, ≤ 8 192 bytes encoded in total.
    pub rules: Vec<String>,
    /// 15: ≤ 4 000 scalars.
    pub moderation_policy: Option<String>,
    /// 16: ≤ 256 scalars.
    pub operator_contact: Option<String>,
    /// 17: ≤ 256 scalars.
    pub abuse_contact: Option<String>,
    /// 18: the owner's public claim about admission.
    pub admission_summary: AdmissionSummary,
    /// 19: private, unlisted or listed.
    pub discovery: Discovery,
    /// 20: ≥ 1.
    pub protocol_min: u16,
    /// 21: ≥ `protocol_min`.
    pub protocol_max: u16,
    /// 22: the owner binding (ADR-0005).
    pub owner_member_key: PublicKey,
    /// 23: none = no host authorised (community suspended).
    pub delegation: Option<DelegationRef>,
    /// 24: experimental (Appendix A); ≤ 4, each ≤ 2 048 B; empty in v1-conformant descriptors.
    pub public_channel_links: Vec<String>,
    /// 25: ms.
    pub issued_at: u64,
}

impl SignedObject for CommunityDescriptor {
    const CONTEXT: Context = Context::Descriptor;
}

/// The descriptor's **claimed** latest rotation (field 7), read from unverified bytes at its
/// fixed offset 2 090 (after `format`, `community_id`, `revision`, `root_public_key`,
/// `genesis_next_hash` and `next_root_hash`); nothing after field 7 is decoded.
///
/// It only chooses the candidate rotation chain. That chain and the descriptor are then
/// authenticated by [`super::verify_chain`] and the descriptor's signature, before the
/// descriptor is decoded (§3.6).
///
/// # Errors
/// [`DecodeError`] when fields 1–7 do not read.
pub fn claimed_embedded_rotation(
    descriptor_bytes: &[u8],
) -> Result<Option<SignedRootRotation>, DecodeError> {
    let mut r = Reader::new(descriptor_bytes);
    read_format(&mut r)?;
    let _community: CommunityId = r.get()?;
    let _revision = r.u64()?;
    let _root: PublicKey = r.get()?;
    let _commitments = r.fixed(64)?;
    Ok(r.list(rules::ROTATIONS_MAX, Reader::get)?.pop())
}
