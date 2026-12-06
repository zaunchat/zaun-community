//! The `membership.request` body (§8.9).

use super::register::{RegistrationTarget, registration};
use crate::client::BuildError;
use crate::command::Validate;
use crate::command::membership::Request;
use crate::command::object::NewProfile;
use crate::crypto::SecretKey;
use crate::signed::Purpose;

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
