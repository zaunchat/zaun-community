//! The checks of `community.descriptor.publish` besides the signatures (specification §4.3,
//! §8.1): the host's anti-rollback state, the owner binding, the icon and the delegation.

use rusqlite::Connection;
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::ids::{CommunityId, MemberId};
use zaun_community_protocol::signed::{
    AcceptedState, CommunityDescriptor, DelegationRef, HostDelegation, Scopes, Signed,
    SignedRootRotation, ValidityError,
};

use crate::repo::communities::{CommunityRecord, CommunityState};
use crate::repo::members::state as member_state;
use crate::repo::{communities, members};
use crate::service::{Ctx, HostInfo, ServiceError};

/// The stored anti-rollback state (§4.3 rule 5) of the accepted descriptor `current`.
///
/// A suspended descriptor names no delegation, but the row keeps the last accepted one, so
/// its epoch stays the floor (rule 5: the highest delegation epoch accepted).
#[must_use]
pub(crate) fn accepted_state(
    rec: &CommunityRecord,
    current: &CommunityDescriptor,
    chain: &[SignedRootRotation],
) -> AcceptedState {
    let kept = DelegationRef {
        epoch: rec.delegation_epoch,
        delegation_hash: content_hash(&rec.delegation),
    };
    AcceptedState {
        revision: rec.revision,
        descriptor_hash: content_hash(&rec.descriptor),
        delegation: current.delegation.or(Some(kept)),
        rotation_seq: u64::try_from(chain.len()).unwrap_or(u64::MAX),
        root_key_hash: content_hash(current.root_public_key.as_bytes()),
        next_root_hash: current.next_root_hash,
        min_suite: current.min_suite,
    }
}

/// The error of a failed §4.3 check.
// SPEC: a lower or conflicting revision is `CONFLICT{stale_revision}` (§11); every other
// failure, including the epoch, chain and `min_suite` rollbacks, is `INVALID_SIGNATURE`
// naming the object, as for `community.create`.
#[must_use]
pub(crate) fn refusal(e: ValidityError) -> ServiceError {
    match e {
        ValidityError::RevisionRollback | ValidityError::RevisionConflict => {
            ErrorBody::conflict(Reason::StaleRevision).into()
        }
        other => {
            ErrorBody::invalid_signature(crate::service::community::setup::validity_object(other))
                .into()
        }
    }
}

/// The member the descriptor's `owner_member_key` binds (ADR-0005).
// SPEC: §8.1 allows transferring ownership through a new descriptor but names no check; the
// key must belong to an admitted member here and must not be the root key, else
// `BAD_REQUEST{descriptor}`, so the stored owner never disagrees with the descriptor.
///
/// # Errors
/// `BAD_REQUEST{descriptor}`, SQLite errors.
pub(crate) fn owner_of(
    conn: &Connection,
    c: CommunityId,
    d: &CommunityDescriptor,
) -> Result<MemberId, ServiceError> {
    let bad = || ServiceError::from(ErrorBody::bad_request(Some("descriptor")));
    // One key per role (§3.5): the root key is never also the owner's member key.
    if d.owner_member_key == d.root_public_key {
        return Err(bad());
    }
    let hash = content_hash(d.owner_member_key.as_bytes());
    let m = member_state::by_key_hash(conn, c, &hash)?.ok_or_else(bad)?;
    match members::get(conn, c, m)? {
        Some(rec) if rec.state.is_admitted() => Ok(m),
        _ => Err(bad()),
    }
}

/// PNG or WebP (§4.1 field 11).
fn is_image(b: &[u8]) -> bool {
    b.starts_with(b"\x89PNG\r\n\x1a\n")
        || (b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP".as_slice()))
}

/// Stores, keeps or drops the icon so that it matches the descriptor's `icon` hash.
// SPEC: §8.1 names no error for icon bytes that do not hash to the descriptor's `icon`, a
// changed hash without bytes, bytes without a hash, or bytes that are not PNG/WebP;
// `BAD_REQUEST{icon}` is used for all of them.
///
/// # Errors
/// `BAD_REQUEST{icon}`, SQLite errors.
pub(crate) fn icon(
    conn: &Connection,
    c: CommunityId,
    hash: Option<[u8; 32]>,
    bytes: Option<&[u8]>,
) -> Result<(), ServiceError> {
    let bad = || ServiceError::from(ErrorBody::bad_request(Some("icon")));
    match (hash, bytes) {
        (None, None) => Ok(communities::admin::drop_icon(conn, c)?),
        (None, Some(_)) => Err(bad()),
        (Some(h), Some(b)) if content_hash(b) == h && is_image(b) => {
            Ok(communities::admin::put_icon(conn, c, &h, b)?)
        }
        (Some(_), Some(_)) => Err(bad()),
        (Some(h), None) => match communities::admin::icon(conn, c)? {
            Some((stored, _)) if stored == h => Ok(()),
            _ => Err(bad()),
        },
    }
}

/// Whether `g` lets this host operate the community: it names this host and key and grants
/// every v1 scope (§4.2).
#[must_use]
pub(crate) fn operates(host: &HostInfo, g: &HostDelegation) -> bool {
    g.host_id == host.id && g.host_public_key == host.public && g.grants(Scopes::V1_HOST)
}

/// The row after accepting `descriptor` (and `delegation`, or the stored one).
pub(crate) fn record(
    rec: &CommunityRecord,
    descriptor: &Signed<CommunityDescriptor>,
    delegation: Option<&Signed<HostDelegation>>,
    owner: MemberId,
    operating: bool,
) -> CommunityRecord {
    CommunityRecord {
        descriptor: descriptor.bytes().to_vec(),
        descriptor_sig: descriptor.signature().as_bytes().to_vec(),
        revision: descriptor.object().revision,
        delegation: delegation.map_or_else(|| rec.delegation.clone(), |g| g.bytes().to_vec()),
        delegation_sig: delegation.map_or_else(
            || rec.delegation_sig.clone(),
            |g| g.signature().as_bytes().to_vec(),
        ),
        delegation_epoch: delegation.map_or(rec.delegation_epoch, |g| g.object().epoch),
        delegation_expires_at: delegation
            .map_or(rec.delegation_expires_at, |g| g.object().expires_at),
        owner_member_id: Some(owner),
        state: if operating {
            CommunityState::Active
        } else {
            CommunityState::Suspended
        },
        settings: rec.settings.clone(),
        created_at: rec.created_at,
    }
}

/// The community the command is about (the binding, or for an unbound `community.rotations`
/// the envelope's `community_id`) and its row, when this host operates it.
// SPEC: §4.3 says a host that learned of a descriptor replacing its delegation answers
// `HOST_NOT_AUTHORIZED`; the pipeline does not look at `communities.state`, so the
// administration handlers do. An unbound connection naming a community this host does not
// operate (unknown, or no longer delegated) gets `NOT_FOUND`, never an actor-dependent check.
///
/// # Errors
/// `BAD_REQUEST{community_id}` (unbound, none named), `NOT_FOUND` (unbound),
/// `HOST_NOT_AUTHORIZED` (bound), `INTERNAL`.
pub(crate) fn operated(ctx: &Ctx<'_>) -> Result<(CommunityId, CommunityRecord), ServiceError> {
    let (c, refused) = match ctx.session.binding {
        Some((c, _)) => (c, ErrorBody::host_not_authorized()),
        None => (
            ctx.envelope
                .community_id
                .ok_or_else(|| ErrorBody::bad_request(Some("community_id")))?,
            ErrorBody::not_found(),
        ),
    };
    match communities::get(ctx.tx, c)? {
        Some(rec) if rec.state == CommunityState::Active => Ok((c, rec)),
        _ => Err(refused.into()),
    }
}
