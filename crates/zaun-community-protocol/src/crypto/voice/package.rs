//! `VoiceKeyPackage` (ADR-0018, ctx `zaun/v1/voice-key-package`): a participant's X-Wing
//! public key for one voice session, signed by its member key.
//!
//! | # | Field | Encoding |
//! |---|---|---|
//! | 1 | format | `u8` = `0x01` |
//! | 2 | suite | `u8` = [`SUITE_V1`] |
//! | 3 | `community_id` | `bytes[32]` |
//! | 4 | `channel_id` | `bytes[16]` |
//! | 5 | `member_id` | `bytes[16]` |
//! | 6 | `voice_session` | `bytes[16]` |
//! | 7 | `kem_public` | `bytes[1216]` (X-Wing) |
//! | 8 | `created_at` | `u64`, ms since the epoch |
//!
//! On the wire: the canonical bytes ([`KEY_PACKAGE_BYTES_LEN`]) followed by the composite
//! signature (`SIGNATURE_LEN`), [`KEY_PACKAGE_WIRE_LEN`] bytes in all.

use super::identity::{VoiceIdentity, VoicePublicKey};
use super::session::VoiceSessionId;
use super::{KEM_PUBLIC_LEN, KEY_PACKAGE_BYTES_LEN, KEY_PACKAGE_WIRE_LEN, SUITE_V1, VoiceError};
use crate::crypto::{Context, SecretKey};
use crate::encoding::{Decode, DecodeError, Encode, EncodeError, Reader, Writer};
use crate::ids::{ChannelId, CommunityId, MemberId};
use crate::keys::{PublicKey, Signature};
use crate::signed::{FORMAT_V1, Signed, SignedObject};

/// A participant's voice key for one session in one voice channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyPackage {
    /// 2: the voice suite.
    pub suite: u8,
    /// 3: the community.
    pub community_id: CommunityId,
    /// 4: the voice channel.
    pub channel_id: ChannelId,
    /// 5: the participant; its member key signs.
    pub member_id: MemberId,
    /// 6: this participation.
    pub voice_session: VoiceSessionId,
    /// 7: the X-Wing public key sender keys are wrapped to.
    pub kem_public: VoicePublicKey,
    /// 8: ms since the epoch.
    pub created_at: u64,
}

impl Encode for KeyPackage {
    fn encode(&self, w: &mut Writer) -> Result<(), EncodeError> {
        w.u8(FORMAT_V1);
        w.u8(self.suite);
        w.put(&self.community_id)?;
        w.fixed(self.channel_id.as_bytes());
        w.fixed(self.member_id.as_bytes());
        w.fixed(self.voice_session.as_bytes());
        w.fixed(self.kem_public.as_bytes());
        w.u64(self.created_at);
        Ok(())
    }
}

impl Decode for KeyPackage {
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        if r.u8()? != FORMAT_V1 {
            return Err(DecodeError::Invalid("format"));
        }
        let suite = r.u8()?;
        if suite != SUITE_V1 {
            return Err(DecodeError::Invalid("suite"));
        }
        let community_id = r.get()?;
        let channel_id = ChannelId::from_bytes(r.array()?);
        let member_id = MemberId::from_bytes(r.array()?);
        let voice_session = VoiceSessionId::from_bytes(r.array()?);
        let kem: [u8; KEM_PUBLIC_LEN] = r.array()?;
        let kem_public =
            VoicePublicKey::from_bytes(&kem).map_err(|_| DecodeError::Invalid("kem_public"))?;
        Ok(Self {
            suite,
            community_id,
            channel_id,
            member_id,
            voice_session,
            kem_public,
            created_at: r.u64()?,
        })
    }
}

impl SignedObject for KeyPackage {
    const CONTEXT: Context = Context::VoiceKeyPackage;
}

/// What a receiver expects of a peer's key package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageExpectation {
    /// The community of the voice channel.
    pub community_id: CommunityId,
    /// The voice channel.
    pub channel_id: ChannelId,
    /// The member the roster says this package belongs to.
    pub member_id: MemberId,
    /// The community's minimum signature suite (`0x01` today).
    pub min_suite: u8,
}

/// A key package whose signature was made here or verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedKeyPackage(Signed<KeyPackage>);

impl KeyPackage {
    /// Makes and signs this participant's key package.
    ///
    /// # Errors
    /// [`VoiceError::Signed`] when signing fails.
    pub fn create(
        member_key: &SecretKey,
        identity: &VoiceIdentity,
        community_id: CommunityId,
        channel_id: ChannelId,
        member_id: MemberId,
        voice_session: VoiceSessionId,
        created_at: u64,
    ) -> Result<SignedKeyPackage, VoiceError> {
        let package = Self {
            suite: SUITE_V1,
            community_id,
            channel_id,
            member_id,
            voice_session,
            kem_public: identity.public_key().clone(),
            created_at,
        };
        Ok(SignedKeyPackage(package.sign(member_key)?))
    }

    /// Verifies a peer's key package from the wire under `member_key` (the roster's key for
    /// `expected.member_id`), then checks the community, channel and member.
    ///
    /// # Errors
    /// [`VoiceError::Length`], [`VoiceError::Signed`] (checked before decoding) or
    /// [`VoiceError::Mismatch`].
    pub fn verify(
        wire: &[u8],
        member_key: &PublicKey,
        expected: &PackageExpectation,
    ) -> Result<SignedKeyPackage, VoiceError> {
        if wire.len() != KEY_PACKAGE_WIRE_LEN {
            return Err(VoiceError::Length("key package"));
        }
        let (bytes, sig) = wire.split_at(KEY_PACKAGE_BYTES_LEN);
        let sig = Signature::from_bytes(sig).map_err(|e| VoiceError::Signed(e.into()))?;
        let signed =
            Signed::<Self>::verify_and_decode(bytes, &sig, member_key, expected.min_suite)?;
        let p = signed.object();
        if p.community_id != expected.community_id {
            return Err(VoiceError::Mismatch("community_id"));
        }
        if p.channel_id != expected.channel_id {
            return Err(VoiceError::Mismatch("channel_id"));
        }
        if p.member_id != expected.member_id {
            return Err(VoiceError::Mismatch("member_id"));
        }
        Ok(SignedKeyPackage(signed))
    }
}

impl SignedKeyPackage {
    /// The package.
    #[must_use]
    pub const fn package(&self) -> &KeyPackage {
        self.0.object()
    }

    /// `SHA3-256` of the canonical bytes: bound into every key wrapped to this package.
    #[must_use]
    pub fn hash(&self) -> [u8; 32] {
        self.0.hash()
    }

    /// The wire form: canonical bytes ‖ signature.
    #[must_use]
    pub fn to_wire(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(KEY_PACKAGE_WIRE_LEN);
        out.extend_from_slice(self.0.bytes());
        out.extend_from_slice(self.0.signature().as_bytes());
        out
    }
}
