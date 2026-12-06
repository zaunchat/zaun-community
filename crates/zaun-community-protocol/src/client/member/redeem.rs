//! The `invite.redeem` body (§8.6).

use super::link::InvitePayload;
use super::register::{RegistrationTarget, registration};
use crate::client::BuildError;
use crate::command::Validate;
use crate::command::invite::Redeem;
use crate::command::object::NewProfile;
use crate::crypto::SecretKey;
use crate::ids::Challenge;
use crate::signed::Purpose;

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
