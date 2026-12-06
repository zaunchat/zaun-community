//! Descriptor revisions (§4.1, §8.1 `community.descriptor.publish`).

use crate::client::BuildError;
use crate::command::Validate;
use crate::command::community::DescriptorPublish;
use crate::crypto::{self, SecretKey};
use crate::signed::{CommunityDescriptor, DelegationRef, HostDelegation, Signed, SignedObject};

/// A copy of `current` with the next revision and `issued_at = now_ms`, for the owner to
/// edit and pass to [`publish_body`].
#[must_use]
pub fn next_revision(current: &CommunityDescriptor, now_ms: u64) -> CommunityDescriptor {
    CommunityDescriptor {
        revision: current.revision.saturating_add(1),
        issued_at: now_ms,
        ..current.clone()
    }
}

/// Re-signs an existing delegation under a new root key. The bytes, hence the
/// `delegation_hash` and epoch, are unchanged.
///
/// # Errors
/// Signing errors.
pub fn resign_delegation(
    new_root: &SecretKey,
    delegation: &HostDelegation,
) -> Result<Signed<HostDelegation>, BuildError> {
    Ok(delegation.clone().sign(new_root)?)
}

/// Signs `descriptor` with `root` (its current root key) and builds the
/// `community.descriptor.publish` body. A given `delegation` is referenced by the descriptor
/// (epoch and hash) and sent; a given `icon` sets the descriptor's icon hash and is sent.
///
/// # Errors
/// [`BuildError::WrongRootKey`], [`BuildError::OwnerIsRoot`], field rule, signing or body
/// (icon size) errors.
pub fn publish_body(
    mut descriptor: CommunityDescriptor,
    root: &SecretKey,
    delegation: Option<&Signed<HostDelegation>>,
    icon: Option<Vec<u8>>,
) -> Result<(Signed<CommunityDescriptor>, DescriptorPublish), BuildError> {
    if root.public_key() != descriptor.root_public_key {
        return Err(BuildError::WrongRootKey);
    }
    if descriptor.owner_member_key == descriptor.root_public_key {
        return Err(BuildError::OwnerIsRoot);
    }
    if let Some(d) = delegation {
        descriptor.delegation = Some(DelegationRef {
            epoch: d.object().epoch,
            delegation_hash: d.hash(),
        });
    }
    if let Some(bytes) = &icon {
        descriptor.icon = Some(crypto::content_hash(bytes));
    }
    let signed = descriptor.sign(root)?;
    let body = DescriptorPublish {
        descriptor: signed.to_json(),
        delegation: delegation.map(Signed::to_json),
        icon,
    };
    body.validate().map_err(BuildError::Body)?;
    Ok((signed, body))
}
