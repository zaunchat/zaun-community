//! Approving an export bundle with the root key (§4.10, `zaun-host import --approval`).

use crate::client::BuildError;
use crate::crypto::SecretKey;
use crate::ids::CommunityId;
use crate::signed::{ExportApproval, Signed, SignedObject};

/// Signs an `ExportApproval` for the bundle whose manifest hashes to `manifest_hash` (the
/// value `zaun-host export` prints). `root` must be the community's current root key: the
/// importer verifies the approval under the root key of the descriptor in force. Hand the
/// importing operator its JSON form (`{bytes, sig}`, [`Signed::to_json`]).
///
/// # Errors
/// Signing errors.
pub fn approve_export(
    root: &SecretKey,
    community_id: CommunityId,
    manifest_hash: [u8; 32],
    now_ms: u64,
) -> Result<Signed<ExportApproval>, BuildError> {
    let approval = ExportApproval {
        community_id,
        manifest_hash,
        issued_at: now_ms,
    };
    Ok(approval.sign(root)?)
}
