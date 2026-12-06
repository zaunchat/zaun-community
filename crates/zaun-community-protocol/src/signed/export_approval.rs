//! `ExportApproval` (ctx `zaun/v1/export-approval`, specification §4.10): the community's
//! root key approving one export bundle, named by the `SHA3-256` of its `ExportManifest`'s
//! canonical bytes. An importer requires it, so a bundle signed by any host the root ever
//! delegated to is not enough to take a community over.

use super::error::ApprovalError;
use super::object::{FORMAT_V1, Signed, SignedObject, read_format};
use crate::crypto::Context;
use crate::encoding::{Decode, DecodeError, Encode, EncodeError, Reader, Writer};
use crate::ids::CommunityId;
use crate::json::SignedJson;
use crate::keys::PublicKey;

/// The root key's approval of one export bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportApproval {
    /// 2: the community.
    pub community_id: CommunityId,
    /// 3: `SHA3-256` of the approved `ExportManifest`'s canonical bytes.
    pub manifest_hash: [u8; 32],
    /// 4: ms.
    pub issued_at: u64,
}

impl Encode for ExportApproval {
    fn encode(&self, w: &mut Writer) -> Result<(), EncodeError> {
        w.u8(FORMAT_V1);
        w.put(&self.community_id)?;
        w.put(&self.manifest_hash)?;
        w.u64(self.issued_at);
        Ok(())
    }
}

impl Decode for ExportApproval {
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        read_format(r)?;
        Ok(Self {
            community_id: r.get()?,
            manifest_hash: r.get()?,
            issued_at: r.u64()?,
        })
    }
}

impl SignedObject for ExportApproval {
    const CONTEXT: Context = Context::ExportApproval;
}

impl ExportApproval {
    /// Verifies an approval for an import: under `root` (the community's current root key,
    /// from the descriptor in force) with `min_suite`, then that it names `community_id` and
    /// `manifest_hash`.
    ///
    /// # Errors
    /// [`ApprovalError`] naming the first failing check.
    pub fn verify_for_import(
        json: &SignedJson,
        root: &PublicKey,
        community_id: &CommunityId,
        manifest_hash: &[u8; 32],
        min_suite: u8,
    ) -> Result<Signed<Self>, ApprovalError> {
        let signed = Signed::<Self>::from_json(json, root, min_suite)?;
        let a = signed.object();
        if a.community_id != *community_id {
            return Err(ApprovalError::Community);
        }
        if a.manifest_hash != *manifest_hash {
            return Err(ApprovalError::Manifest);
        }
        Ok(signed)
    }
}
