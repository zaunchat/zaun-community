//! A member key and its signed registration for one host (§4.4).

use crate::client::BuildError;
use crate::crypto::SecretKey;
use crate::ids::{Challenge, CommunityId, HostId, RngError};
use crate::signed::{MemberKeyRegistration, Purpose, Signed, SignedObject};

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
