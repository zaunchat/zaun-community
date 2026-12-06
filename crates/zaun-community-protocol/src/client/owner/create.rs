//! `community.create` (§8.1): the genesis pair and the owner's registration.

use super::Genesis;
use crate::client::BuildError;
use crate::command::Validate;
use crate::command::community::Create;
use crate::command::object::NewProfile;
use crate::crypto::SecretKey;
use crate::ids::Challenge;
use crate::signed::{MemberKeyRegistration, Purpose, SignedObject};

/// The `community.create` body (§8.1): the genesis pair, the owner's member key and its
/// registration (purpose 1) for the host's current `host_challenge` (from the welcome).
///
/// # Errors
/// [`BuildError::OwnerKey`] when `member` is not the owner binding; signing or body errors.
pub fn create_body(
    genesis: &Genesis,
    member: &SecretKey,
    host_challenge: Challenge,
    display_name: impl Into<String>,
    now_ms: u64,
) -> Result<Create, BuildError> {
    let member_public_key = member.public_key();
    if member_public_key != genesis.descriptor.object().owner_member_key {
        return Err(BuildError::OwnerKey);
    }
    let registration = MemberKeyRegistration {
        purpose: Purpose::CreateCommunity,
        community_id: genesis.community_id(),
        host_id: genesis.delegation.object().host_id,
        host_challenge,
        member_public_key: member_public_key.clone(),
        issued_at: now_ms,
    };
    let registration = registration.sign(member)?;
    let body = Create {
        descriptor: genesis.descriptor.to_json(),
        delegation: genesis.delegation.to_json(),
        member_public_key,
        registration: registration.to_json(),
        profile: NewProfile {
            display_name: display_name.into(),
        },
    };
    body.validate().map_err(BuildError::Body)?;
    Ok(body)
}
