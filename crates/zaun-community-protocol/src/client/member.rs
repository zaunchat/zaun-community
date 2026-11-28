//! Helpers for a member: a fresh community-scoped key (§6.1: never reused), its
//! registration for `invite.redeem` / `membership.request` (§4.4), invitation links
//! (§8.6), and following the community to a new host (`migration.reauth`).

mod link;
mod moved;

pub use link::{INVITE_LINK_PREFIX, InvitePayload, LinkError};
pub use moved::{Moved, ReauthTarget, moved, reauth_body};

use crate::command::Validate;
use crate::command::invite::Redeem;
use crate::command::membership::Request;
use crate::command::object::NewProfile;
use crate::crypto::SecretKey;
use crate::ids::{Challenge, CommunityId, HostId, RngError};
use crate::signed::{MemberKeyRegistration, Purpose, Signed, SignedObject};

use super::BuildError;

/// Generates a fresh member key. Use one per community (§6.1, ADR-0005).
///
/// # Errors
/// [`RngError`] when the OS CSPRNG fails.
pub fn generate_member_key() -> Result<SecretKey, RngError> {
    SecretKey::generate()
}

/// Where a registration is made: the community, the host and the welcome's challenge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegistrationTarget {
    /// The community.
    pub community_id: CommunityId,
    /// The host the registration is made to.
    pub host_id: HostId,
    /// `host_challenge` from this connection's latest verified welcome.
    pub host_challenge: Challenge,
}

/// Signs a `MemberKeyRegistration` (§4.4) with the member key itself.
///
/// # Errors
/// Signing errors.
pub fn registration(
    member: &SecretKey,
    purpose: Purpose,
    target: RegistrationTarget,
    now_ms: u64,
) -> Result<Signed<MemberKeyRegistration>, BuildError> {
    let registration = MemberKeyRegistration {
        purpose,
        community_id: target.community_id,
        host_id: target.host_id,
        host_challenge: target.host_challenge,
        member_public_key: member.public_key(),
        issued_at: now_ms,
    };
    Ok(registration.sign(member)?)
}

/// The `invite.redeem` body (§8.6): the link's secret, the member key and its registration
/// (purpose 2) for the link's community and host. Send it with the link's community as the
/// envelope `community_id`.
///
/// # Errors
/// Signing or body errors (display name length).
pub fn redeem_body(
    invite: &InvitePayload,
    member: &SecretKey,
    host_challenge: Challenge,
    display_name: impl Into<String>,
    now_ms: u64,
) -> Result<Redeem, BuildError> {
    let target = RegistrationTarget {
        community_id: invite.community_id,
        host_id: invite.host_id,
        host_challenge,
    };
    let signed = registration(member, Purpose::JoinByInvitation, target, now_ms)?;
    let body = Redeem {
        invite_secret: invite.invite_secret.clone(),
        member_public_key: member.public_key(),
        registration: signed.to_json(),
        profile: NewProfile {
            display_name: display_name.into(),
        },
    };
    body.validate().map_err(BuildError::Body)?;
    Ok(body)
}

/// The `membership.request` body (§8.9) with a purpose-3 registration. Send it with
/// `target.community_id` as the envelope `community_id` (§7.1).
///
/// # Errors
/// Signing or body errors (display name, note length).
pub fn request_body(
    target: RegistrationTarget,
    member: &SecretKey,
    display_name: impl Into<String>,
    note: Option<String>,
    now_ms: u64,
) -> Result<Request, BuildError> {
    let signed = registration(member, Purpose::MembershipRequest, target, now_ms)?;
    let body = Request {
        member_public_key: member.public_key(),
        registration: signed.to_json(),
        profile: NewProfile {
            display_name: display_name.into(),
        },
        note,
    };
    body.validate().map_err(BuildError::Body)?;
    Ok(body)
}
