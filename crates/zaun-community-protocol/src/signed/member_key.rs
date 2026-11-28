//! `MemberKeyRegistration` (specification §4.4, ctx `zaun/v1/member-key`).

use super::error::{RegistrationError, SignedError};
use super::object::{FORMAT_V1, Signed, SignedObject, read_format};
use crate::crypto::Context;
use crate::encoding::{Decode, DecodeError, Encode, EncodeError, Reader, Writer};
use crate::ids::{Challenge, CommunityId, HostId};
use crate::json::SignedJson;
use crate::keys::PublicKey;

/// Why a member key is registered (field 2). Other values are reserved and rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Purpose {
    /// `0x01`: `community.create`.
    CreateCommunity = 1,
    /// `0x02`: `invite.redeem`.
    JoinByInvitation = 2,
    /// `0x03`: `membership.request` (§8.9).
    MembershipRequest = 3,
}

impl Purpose {
    /// Parses the purpose byte.
    #[must_use]
    pub const fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            1 => Some(Self::CreateCommunity),
            2 => Some(Self::JoinByInvitation),
            3 => Some(Self::MembershipRequest),
            _ => None,
        }
    }
}

/// Proves that the client holds the private key of the member key it registers. Signed by
/// that key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberKeyRegistration {
    /// 2: why the key is registered.
    pub purpose: Purpose,
    /// 3: the community.
    pub community_id: CommunityId,
    /// 4: the host this registration is made to.
    pub host_id: HostId,
    /// 5: from this connection's latest `session.welcome`.
    pub host_challenge: Challenge,
    /// 6: the key being registered; the signer.
    pub member_public_key: PublicKey,
    /// 7: ms since the epoch.
    pub issued_at: u64,
}

impl Encode for MemberKeyRegistration {
    fn encode(&self, w: &mut Writer) -> Result<(), EncodeError> {
        w.u8(FORMAT_V1);
        w.u8(self.purpose as u8);
        w.put(&self.community_id)?;
        w.put(&self.host_id)?;
        w.put(&self.host_challenge)?;
        w.put(&self.member_public_key)?;
        w.u64(self.issued_at);
        Ok(())
    }
}

impl Decode for MemberKeyRegistration {
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        read_format(r)?;
        let purpose = Purpose::from_byte(r.u8()?).ok_or(DecodeError::Invalid("purpose"))?;
        Ok(Self {
            purpose,
            community_id: r.get()?,
            host_id: r.get()?,
            host_challenge: r.get()?,
            member_public_key: r.get()?,
            issued_at: r.u64()?,
        })
    }
}

impl SignedObject for MemberKeyRegistration {
    const CONTEXT: Context = Context::MemberKey;
}

/// What the host expects of a registration: the command's fields and the connection's
/// current challenge (§4.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistrationExpectation {
    /// The command's purpose.
    pub purpose: Purpose,
    /// The command's community.
    pub community_id: CommunityId,
    /// This host.
    pub host_id: HostId,
    /// The connection's current, unused challenge.
    pub host_challenge: Challenge,
}

impl MemberKeyRegistration {
    /// The host's check (§4.4): verifies under the command's `member_public_key` (the signer,
    /// supplied by the caller rather than read from the unverified bytes), then requires field
    /// 6 to be that key and fields 2–5 to match. Consuming the challenge is the caller's job.
    ///
    /// # Errors
    /// [`RegistrationError`] for a bad signature, encoding or mismatch.
    pub fn verify_for_host(
        signed: &SignedJson,
        member_public_key: &PublicKey,
        expected: &RegistrationExpectation,
        min_suite: u8,
    ) -> Result<Signed<Self>, RegistrationError> {
        let signed = Signed::<Self>::from_json(signed, member_public_key, min_suite)
            .map_err(|e: SignedError| RegistrationError::Signed(e))?;
        let reg = signed.object();
        let checks = [
            (
                reg.member_public_key == *member_public_key,
                RegistrationError::MemberKey,
            ),
            (reg.purpose == expected.purpose, RegistrationError::Purpose),
            (
                reg.community_id == expected.community_id,
                RegistrationError::Community,
            ),
            (reg.host_id == expected.host_id, RegistrationError::Host),
            (
                reg.host_challenge == expected.host_challenge,
                RegistrationError::Challenge,
            ),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, error)) => Err(error),
            None => Ok(signed),
        }
    }
}
