//! `RootRotation` and `SignedRootRotation` (specification §4.6, ctx `zaun/v1/root-rotation`).

mod chain;
mod head;
mod link;

pub use chain::{claimed_genesis, verify_chain};
pub use head::ChainHead;
pub use link::SignedRootRotation;

use super::fields::{Rule, decode_checked, encode_checked, ensure};
use super::object::{FORMAT_V1, SignedObject, read_format};
use crate::crypto::Context;
use crate::encoding::{Decode, DecodeError, Encode, EncodeError, Reader, Writer};
use crate::ids::CommunityId;
use crate::keys::{PublicKey, Suite};

/// The replacement of the community's root key, signed by the old **and** the new key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootRotation {
    /// 2: the community.
    pub community_id: CommunityId,
    /// 3: 1 for the first rotation, then +1.
    pub rotation_seq: u64,
    /// 4: the root key being retired.
    pub old_root: PublicKey,
    /// 5: the root key taking over.
    pub new_root: PublicKey,
    /// 6: the suite of `new_root`; ≥ the old key's suite.
    pub new_suite: u8,
    /// 7: ms.
    pub issued_at: u64,
}

impl RootRotation {
    fn rules(&self) -> Rule {
        ensure(self.rotation_seq >= 1, "rotation_seq")?;
        // SPEC: `new_suite` is a suite byte, so an unknown value is rejected (§3.1); it must
        // also name `new_root`'s actual suite ("the suite of new_root").
        let known = Suite::from_byte(self.new_suite).is_some();
        ensure(
            known && self.new_suite == self.new_root.suite().byte(),
            "new_suite",
        )?;
        ensure(self.new_suite >= self.old_root.suite().byte(), "new_suite")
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
        w.u8(self.new_suite);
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
            new_suite: r.u8()?,
            issued_at: r.u64()?,
        };
        decode_checked(value, Self::rules)
    }
}

impl SignedObject for RootRotation {
    const CONTEXT: Context = Context::RootRotation;
}
