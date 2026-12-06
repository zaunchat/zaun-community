//! The stored descriptor and the rotation chain (specification §4.1 field 7, §4.6).
//!
//! The host keeps no separate rotation table: every accepted descriptor revision is in
//! `community_descriptor_history`, and `community.descriptor.publish` accepts a chain that
//! grows by at most the new descriptor's embedded rotation. The full chain is therefore the
//! distinct embedded rotations of the stored revisions, by `rotation_seq`.

use std::collections::BTreeMap;

use rusqlite::Connection;
use zaun_community_protocol::command::object::SignedRotation;
use zaun_community_protocol::ids::CommunityId;
use zaun_community_protocol::signed::{
    CommunityDescriptor, RootRotation, SignedError, SignedObject, SignedRootRotation,
};

use crate::repo::communities::admin as store;
use crate::service::ServiceError;

/// Decodes stored descriptor bytes. They were verified when accepted (ADR-0006), so a
/// failure here is a corrupt row.
///
/// # Errors
/// `INTERNAL`.
pub(crate) fn decode(bytes: &[u8]) -> Result<CommunityDescriptor, ServiceError> {
    Ok(CommunityDescriptor::decode_unverified(bytes).map_err(SignedError::from)?)
}

/// The full rotation chain of `c` from its genesis key, in `rotation_seq` order.
///
/// Revision order is not rotation order: a recovery (§4.6) may carry a lower revision than
/// descriptors of the root key it replaced. So the rotations are collected by `rotation_seq`
/// (every stored revision embedding seq `k` embeds the same accepted rotation `k`), and the
/// chain is the contiguous run from 1.
///
/// # Errors
/// SQLite errors or a corrupt stored descriptor (`INTERNAL`).
pub(crate) fn stored(
    conn: &Connection,
    c: CommunityId,
) -> Result<Vec<SignedRootRotation>, ServiceError> {
    let mut by_seq: BTreeMap<u64, SignedRootRotation> = BTreeMap::new();
    for bytes in store::revisions(conn, c)? {
        let Some(link) = decode(&bytes)?.rotations.pop() else {
            continue;
        };
        let seq = RootRotation::decode_unverified(&link.bytes)
            .map_err(SignedError::from)?
            .rotation_seq;
        by_seq.entry(seq).or_insert(link);
    }
    let mut chain = Vec::with_capacity(by_seq.len());
    for (seq, link) in by_seq {
        if u64::try_from(chain.len()).is_ok_and(|n| seq != n + 1) {
            break;
        }
        chain.push(link);
    }
    Ok(chain)
}

/// The JSON form of a rotation (§4.6).
#[must_use]
pub(crate) fn wire(link: &SignedRootRotation) -> SignedRotation {
    SignedRotation {
        bytes: link.bytes.clone(),
        sig: link.sig.as_bytes().to_vec(),
    }
}
