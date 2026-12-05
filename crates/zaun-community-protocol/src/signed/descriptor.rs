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
    /// 2: derives from the **genesis** root key (§2, §4.6).
    pub community_id: CommunityId,
    /// 3: ≥ 1; strictly increasing per community.
    pub revision: u64,
    /// 4: the current root key (genesis, or `new_root` of the last rotation).
    pub root_public_key: PublicKey,
    /// 5: ≤ 1: only the most recent rotation; empty when never rotated.
    pub rotations: Vec<SignedRootRotation>,
    /// 6: ≥ `0x01`; never decreases across revisions.
    pub min_suite: u8,
    /// 7: 2–100 scalars, ≤ 400 bytes.
    pub name: String,
    /// 8: ≤ 1 000 scalars, ≤ 4 000 bytes.
    pub description: Option<String>,
    /// 9: `SHA3-256` of the icon bytes.
    pub icon: Option<[u8; 32]>,
    /// 10: ≤ 8 BCP 47 tags, each ≤ 35 bytes.
    pub languages: Vec<String>,
    /// 11: ≤ 8 topic tags, each 1–32 scalars.
    pub categories: Vec<String>,
    /// 12: ≤ 20 rules, each 1–500 scalars, ≤ 8 192 bytes encoded in total.
    pub rules: Vec<String>,
    /// 13: ≤ 4 000 scalars.
    pub moderation_policy: Option<String>,
    /// 14: ≤ 256 scalars.
    pub operator_contact: Option<String>,
    /// 15: ≤ 256 scalars.
    pub abuse_contact: Option<String>,
    /// 16: the owner's public claim about admission.
    pub admission_summary: AdmissionSummary,
    /// 17: private, unlisted or listed.
    pub discovery: Discovery,
    /// 18: ≥ 1.
    pub protocol_min: u16,
    /// 19: ≥ `protocol_min`.
    pub protocol_max: u16,
    /// 20: the owner binding (ADR-0005).
    pub owner_member_key: PublicKey,
    /// 21: none = no host authorised (community suspended).
    pub delegation: Option<DelegationRef>,
    /// 22: experimental (Appendix A); ≤ 4, each ≤ 2 048 B; empty in v1-conformant descriptors.
    pub public_channel_links: Vec<String>,
    /// 23: ms.
    pub issued_at: u64,
}

impl SignedObject for CommunityDescriptor {
    const CONTEXT: Context = Context::Descriptor;
}

/// The descriptor's **claimed** latest rotation (field 5), read from unverified bytes at its
/// fixed offset (after `format`, `community_id`, `revision` and `root_public_key`); nothing
/// after field 5 is decoded.
///
/// It only chooses the candidate rotation chain. That chain and the descriptor are then
/// authenticated by [`super::verify_chain`] and the descriptor's signature, before the
/// descriptor is decoded (§3.6).
///
/// # Errors
/// [`DecodeError`] when fields 1–5 do not read.
pub fn claimed_embedded_rotation(
    descriptor_bytes: &[u8],
) -> Result<Option<SignedRootRotation>, DecodeError> {
    let mut r = Reader::new(descriptor_bytes);
    read_format(&mut r)?;
    let _community: CommunityId = r.get()?;
    let _revision = r.u64()?;
    let _root: PublicKey = r.get()?;
    Ok(r.list(rules::ROTATIONS_MAX, Reader::get)?.pop())
}
