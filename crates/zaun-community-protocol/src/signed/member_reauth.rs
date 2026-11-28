//! `MemberReauth` (ctx `zaun/v1/member-reauth`, migration.md "Members re-authenticating at
//! the new host"): a member proves its existing member key to a host that took the community
//! over, so the new connection binds to the same `MemberId`.

use super::error::{RegistrationError, SignedError};
use super::object::{FORMAT_V1, Signed, SignedObject, read_format};
use crate::crypto::Context;
use crate::encoding::{Decode, DecodeError, Encode, EncodeError, Reader, Writer};
use crate::ids::{Challenge, CommunityId, HostId};
use crate::json::SignedJson;
use crate::keys::PublicKey;

/// Signed by the member key. Binds the challenge to the community, the new host and the
/// delegation epoch it operates under, so a proof made for one host or epoch is useless at
/// another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberReauth {
    /// 2: the community.
    pub community_id: CommunityId,
    /// 3: the host this proof is made to.
    pub host_id: HostId,
    /// 4: the delegation epoch of that host (from its welcome's proof).
    pub delegation_epoch: u64,
    /// 5: from this connection's latest `session.welcome`.
    pub host_challenge: Challenge,
    /// 6: the member key; the signer.
    pub member_public_key: PublicKey,
    /// 7: ms since the epoch.
    pub issued_at: u64,
}

impl Encode for MemberReauth {
    fn encode(&self, w: &mut Writer) -> Result<(), EncodeError> {
        w.u8(FORMAT_V1);
        w.put(&self.community_id)?;
        w.put(&self.host_id)?;
        w.u64(self.delegation_epoch);
        w.put(&self.host_challenge)?;
        w.put(&self.member_public_key)?;
        w.u64(self.issued_at);
        Ok(())
    }
}

impl Decode for MemberReauth {
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        read_format(r)?;
        Ok(Self {
            community_id: r.get()?,
            host_id: r.get()?,
            delegation_epoch: r.u64()?,
            host_challenge: r.get()?,
            member_public_key: r.get()?,
            issued_at: r.u64()?,
        })
    }
}

impl SignedObject for MemberReauth {
    const CONTEXT: Context = Context::MemberReauth;
}

/// What the host expects of a reauthentication: the envelope's community, this host, the
/// epoch it operates under and the connection's current challenge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReauthExpectation {
    /// The envelope's community.
    pub community_id: CommunityId,
    /// This host.
    pub host_id: HostId,
    /// The delegation epoch this host operates the community under.
    pub delegation_epoch: u64,
    /// The connection's current, unused challenge.
    pub host_challenge: Challenge,
}

impl MemberReauth {
    /// The host's check: verifies under the command's `member_public_key` (never a key read
    /// from the bytes), then requires field 6 to be that key and fields 2–5 to match.
    /// Consuming the challenge is the caller's job.
    ///
    /// # Errors
    /// [`RegistrationError`] for a bad signature, encoding or mismatch (an epoch mismatch is
    /// [`RegistrationError::Host`]: the proof was made for another delegation of a host).
    pub fn verify_for_host(
        signed: &SignedJson,
        member_public_key: &PublicKey,
        expected: &ReauthExpectation,
        min_suite: u8,
    ) -> Result<Signed<Self>, RegistrationError> {
        let signed = Signed::<Self>::from_json(signed, member_public_key, min_suite)
            .map_err(|e: SignedError| RegistrationError::Signed(e))?;
        let r = signed.object();
        let checks = [
            (
                r.member_public_key == *member_public_key,
                RegistrationError::MemberKey,
            ),
            (
                r.community_id == expected.community_id,
                RegistrationError::Community,
            ),
            (
                r.host_id == expected.host_id && r.delegation_epoch == expected.delegation_epoch,
                RegistrationError::Host,
            ),
            (
                r.host_challenge == expected.host_challenge,
                RegistrationError::Challenge,
            ),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, error)) => Err(error),
            None => Ok(signed),
        }
    }
}
