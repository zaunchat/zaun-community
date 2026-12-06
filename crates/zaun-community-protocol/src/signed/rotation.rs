//! `RootRotation` and `SignedRootRotation` (specification §4.6, ctx `zaun/v1/root-rotation`).
//!
//! Pre-rotation (KERI style): every root key commits to the next one with
//! `next_root_hash(k)`; the genesis commitment is part of the `CommunityId`. A rotation
//! reveals the committed key, is signed by it **alone**, and carries the next commitment. A
//! thief holding only the current root key therefore cannot rotate, and the owner recovers by
//! rotating with the pre-committed (recovery) key.

mod chain;
mod head;
mod link;

pub use chain::{claimed_genesis, verify_chain};
pub use head::ChainHead;
pub use link::SignedRootRotation;

use super::fields::{Rule, decode_checked, encode_checked, ensure};
use super::object::{FORMAT_V1, SignedObject, read_format};
use crate::crypto::{self, Context};
use crate::encoding::{Decode, DecodeError, Encode, EncodeError, Reader, Writer};
use crate::ids::CommunityId;
use crate::keys::PublicKey;

/// The replacement of the community's root key by the key the previous commitment named,
/// signed by that new key only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootRotation {
    /// 2: the community.
    pub community_id: CommunityId,
    /// 3: 1 for the first rotation, then +1.
    pub rotation_seq: u64,
    /// 4: the root key being retired (`Kᵢ₋₁`). It does not sign; it is carried so that the
    /// genesis key, needed to re-derive the community id, is in the first rotation.
    pub old_root: PublicKey,
    /// 5: the root key taking over: `next_root_hash(new_root)` equals the commitment in force.
    pub new_root: PublicKey,
    /// 6: the commitment to the following root key, `next_root_hash(next key)`.
    pub next_root_hash: [u8; 32],
    /// 7: ms.
    pub issued_at: u64,
}

impl RootRotation {
    fn rules(&self) -> Rule {
        ensure(self.rotation_seq >= 1, "rotation_seq")?;
        ensure(self.new_root != self.old_root, "new_root")?;
        // The suite never decreases along the chain (§3.3); the key carries its suite byte.
        ensure(
            self.new_root.suite().byte() >= self.old_root.suite().byte(),
            "new_root",
        )?;
        // A key never commits to itself: the next key must be a different key.
        ensure(
            self.next_root_hash != crypto::next_root_hash(&self.new_root),
            "next_root_hash",
        )
    }
}

impl Encode for RootRotation {
    fn encode(&self, w: &mut Writer) -> Result<(), EncodeError> {
        encode_checked(self.rules())?;
        w.u8(FORMAT_V1);
        w.put(&self.community_id)?;
        w.u64(self.rotation_seq);
        w.put(&self.old_root)?;
        w.put(&self.new_root)?;
        w.put(&self.next_root_hash)?;
        w.u64(self.issued_at);
        Ok(())
    }
}

impl Decode for RootRotation {
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        read_format(r)?;
        let value = Self {
            community_id: r.get()?,
            rotation_seq: r.u64()?,
            old_root: r.get()?,
            new_root: r.get()?,
            next_root_hash: r.get()?,
            issued_at: r.u64()?,
        };
        decode_checked(value, Self::rules)
    }
}

impl SignedObject for RootRotation {
    const CONTEXT: Context = Context::RootRotation;
}
