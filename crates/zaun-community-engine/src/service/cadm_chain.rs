//! The stored descriptor and the rotation chain (specification §4.1 field 5, §4.6).
//!
//! The host keeps no separate rotation table: every accepted descriptor revision is in
//! `community_descriptor_history`, and `community.descriptor.publish` accepts a chain that
//! grows by at most the new descriptor's embedded rotation. The full chain is therefore the
//! distinct embedded rotations of the stored revisions, in order.

use rusqlite::Connection;
use zaun_community_protocol::command::object::SignedRotation;
use zaun_community_protocol::ids::CommunityId;
use zaun_community_protocol::signed::{
    CommunityDescriptor, RootRotation, SignedError, SignedObject, SignedRootRotation,
};

use super::store;
use crate::service::ServiceError;

/// Decodes stored descriptor bytes. They were verified when accepted (ADR-0006), so a
/// failure here is a corrupt row.
///
/// # Errors
/// `INTERNAL`.
pub(super) fn decode(bytes: &[u8]) -> Result<CommunityDescriptor, ServiceError> {
    Ok(CommunityDescriptor::decode_unverified(bytes).map_err(SignedError::from)?)
}

/// The full rotation chain of `c` from its genesis key, in `rotation_seq` order.
///
/// # Errors
/// SQLite errors or a corrupt stored descriptor (`INTERNAL`).
pub(super) fn stored(
    conn: &Connection,
    c: CommunityId,
) -> Result<Vec<SignedRootRotation>, ServiceError> {
    let mut chain: Vec<SignedRootRotation> = Vec::new();
    for bytes in store::revisions(conn, c)? {
        let Some(link) = decode(&bytes)?.rotations.pop() else {
            continue;
        };
        let seq = RootRotation::decode_unverified(&link.bytes)
            .map_err(SignedError::from)?
            .rotation_seq;
        // Later revisions repeat the latest rotation until the next one.
        if u64::try_from(chain.len()).is_ok_and(|n| seq == n + 1) {
            chain.push(link);
        }
    }
    Ok(chain)
}

/// The JSON form of a rotation (§4.6).
#[must_use]
pub(super) fn wire(link: &SignedRootRotation) -> SignedRotation {
    SignedRotation {
        bytes: link.bytes.clone(),
        sig_old: link.sig_old.as_bytes().to_vec(),
        sig_new: link.sig_new.as_bytes().to_vec(),
    }
}
