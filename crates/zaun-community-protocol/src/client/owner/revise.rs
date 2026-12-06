//! Descriptor revisions and root rotation (§4.1, §4.6, §8.1 `community.descriptor.publish`).

use crate::client::BuildError;
use crate::command::Validate;
use crate::command::community::DescriptorPublish;
use crate::crypto::{self, SecretKey};
use crate::keys::PublicKey;
use crate::signed::{
    CommunityDescriptor, DelegationRef, HostDelegation, RootRotation, Signed, SignedObject,
    SignedRootRotation,
};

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

/// Signs the rotation from the current root `old` to `new` (§4.6): `rotation_seq` follows
/// the descriptor's latest rotation, and both keys sign.
///
/// # Errors
/// [`BuildError::WrongRootKey`] when `old` is not `current.root_public_key`; signing errors.
pub fn rotate_root(
    current: &CommunityDescriptor,
    old: &SecretKey,
    new: &SecretKey,
    now_ms: u64,
) -> Result<SignedRootRotation, BuildError> {
    let old_root = old.public_key();
    if old_root != current.root_public_key {
        return Err(BuildError::WrongRootKey);
    }
    // The owner's own descriptor: its embedded rotation was signed by this owner.
    let last_seq = match current.rotations.last() {
        Some(r) => {
            RootRotation::decode_unverified(&r.bytes)
                .map_err(|e| BuildError::Signed(e.into()))?
                .rotation_seq
        }
        None => 0,
    };
    let new_root = new.public_key();
    let rotation = RootRotation {
        community_id: current.community_id,
        rotation_seq: last_seq.saturating_add(1),
        new_suite: new_root.suite().byte(),
        old_root,
        new_root,
        issued_at: now_ms,
    };
    Ok(SignedRootRotation::sign(&rotation, old, new)?)
}

/// The next revision after `rotation`: the new root key and `rotations = [rotation]`
/// (§4.1 field 5). Sign it with the **new** key via [`publish_body`], together with
/// [`resign_delegation`]: the delegation is verified under the current root (§4.3 rule 3).
#[must_use]
pub fn rotated_revision(
    current: &CommunityDescriptor,
    rotation: SignedRootRotation,
    new_root: &PublicKey,
    now_ms: u64,
) -> CommunityDescriptor {
    CommunityDescriptor {
        root_public_key: new_root.clone(),
        rotations: vec![rotation],
        ..next_revision(current, now_ms)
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
