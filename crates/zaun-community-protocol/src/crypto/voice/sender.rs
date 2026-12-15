//! Sender keys: a fresh SFrame base key per epoch, wrapped to each other participant with HPKE
//! (RFC 9180 base mode; X-Wing, HKDF-SHA256, AES-256-GCM), and one `VoiceSenderKeys` message
//! (ctx `zaun/v1/voice-sender-keys`) that binds the wrapped keys to the sender's member key.
//!
//! HPKE base mode does not authenticate the sender, and X-Wing has no authenticated mode, so
//! anyone holding a recipient's public key (the relaying host included) could wrap a key of its
//! own. The sender therefore signs, once per epoch, `SHA3-256` of every wrapped key it made,
//! with the recipient it was made for. A recipient opens only a wrapped key whose hash the
//! sender signed for it. One signature per epoch, not per recipient, keeps a rekey small.
//!
//! `VoiceSenderKeys`:
//!
//! | # | Field | Encoding |
//! |---|---|---|
//! | 1 | format | `u8` = `0x01` |
//! | 2 | suite | `u8` = [`SUITE_V1`] |
//! | 3 | `community_id` | `bytes[32]` |
//! | 4 | `channel_id` | `bytes[16]` |
//! | 5 | `sender_member` | `bytes[16]` |
//! | 6 | `sender_session` | `bytes[16]` |
//! | 7 | `epoch` | `u32` |
//! | 8 | `kid` | `u64`, [`kid_for`] of fields 6 and 7 |
//! | 9 | `recipients` | `list<member bytes[16] ‖ session bytes[16] ‖ sha3 bytes[32]>`, ≤ [`MAX_RECIPIENTS`] |
//! | 10 | `created_at` | `u64`, ms since the epoch |
//!
//! HPKE `info` = `"zaun/v1/voice-sender-key"` ‖ suite ‖ community ‖ channel ‖ sender member ‖
//! sender session ‖ epoch ‖ recipient member ‖ recipient session; `aad` = `SHA3-256` of the
//! recipient's key package bytes, so a key opens only for the exact package it was made for.

use std::collections::BTreeSet;
use std::fmt;

use hpke::aead::AesGcm256;
use hpke::kdf::HkdfSha256;
use hpke::kem::XWing;
use hpke::{Deserializable, Kem, OpModeR, OpModeS, Serializable};
use zeroize::Zeroizing;

use super::identity::VoiceIdentity;
use super::package::SignedKeyPackage;
use super::session::VoiceSessionId;
use super::sframe::kid_for;
use super::{
    BASE_KEY_LEN, KEM_CIPHERTEXT_LEN, MAX_RECIPIENTS, SENDER_KEYS_BYTES_MAX, SENDER_KEYS_WIRE_MAX,
    SUITE_V1, VoiceError, WRAPPED_KEY_LEN,
};
use crate::crypto::rng::Predrawn;
use crate::crypto::{Context, SecretKey, content_hash};
use crate::encoding::{Decode, DecodeError, Encode, EncodeError, Reader, Writer};
use crate::ids::{ChannelId, CommunityId, MemberId, fill_random};
use crate::keys::{PublicKey, SIGNATURE_LEN, Signature};
use crate::signed::{FORMAT_V1, Signed, SignedObject};

const WRAP_LABEL: &[u8] = b"zaun/v1/voice-sender-key";

/// An SFrame base key (32 bytes). Zeroized on drop, never printed, never on the wire unwrapped.
pub struct SenderKey(Zeroizing<[u8; BASE_KEY_LEN]>);

impl SenderKey {
    /// A fresh base key from the OS CSPRNG.
    ///
    /// # Errors
    /// [`VoiceError::Rng`] when the CSPRNG fails.
    pub fn generate() -> Result<Self, VoiceError> {
        let mut key = Zeroizing::new([0u8; BASE_KEY_LEN]);
        fill_random(key.as_mut())?;
        Ok(Self(key))
    }

    /// Wraps raw bytes. Tests only; real keys come from [`Self::generate`] or [`Self::unwrap`].
    #[must_use]
    pub fn from_bytes(bytes: &[u8; BASE_KEY_LEN]) -> Self {
        Self(Zeroizing::new(*bytes))
    }

    pub(super) fn expose(&self) -> &[u8; BASE_KEY_LEN] {
        &self.0
    }

    /// Wraps this key to `recipient`'s verified key package.
    ///
    /// # Errors
    /// [`VoiceError::Mismatch`] when the package is for another community or channel,
    /// [`VoiceError::Rng`], or [`VoiceError::Unwrap`] if HPKE fails.
    pub fn wrap_for(
        &self,
        ctx: &WrapContext,
        recipient: &SignedKeyPackage,
    ) -> Result<WrappedKey, VoiceError> {
        let p = recipient.package();
        if p.community_id != ctx.community_id {
            return Err(VoiceError::Mismatch("community_id"));
        }
        if p.channel_id != ctx.channel_id {
            return Err(VoiceError::Mismatch("channel_id"));
        }
        let info = ctx.info(p.member_id, p.voice_session);
        let aad = recipient.hash();
        let mut rng = Predrawn::new()?;
        let (enc, ct) = hpke::single_shot_seal_with_rng::<AesGcm256, HkdfSha256, XWing>(
            &OpModeS::Base,
            p.kem_public.key(),
            &info,
            self.expose(),
            &aad,
            &mut rng,
        )
        .map_err(|_| VoiceError::Unwrap)?;
        let mut out = [0u8; WRAPPED_KEY_LEN];
        out[..KEM_CIPHERTEXT_LEN].copy_from_slice(&enc.to_bytes());
        if ct.len() != WRAPPED_KEY_LEN - KEM_CIPHERTEXT_LEN {
            return Err(VoiceError::Length("wrapped key"));
        }
        out[KEM_CIPHERTEXT_LEN..].copy_from_slice(&ct);
        Ok(WrappedKey(out))
    }

    /// Opens a key wrapped to `own` (this participant's package) with `identity`.
    ///
    /// The caller must already have checked the wrapped key against a verified
    /// [`SignedSenderKeys`] ([`SignedSenderKeys::entry_for`]); [`super::GroupKeys`] does both.
    ///
    /// # Errors
    /// [`VoiceError::Unwrap`] when the key was not made for this package and context.
    pub fn unwrap(
        identity: &VoiceIdentity,
        ctx: &WrapContext,
        own: &SignedKeyPackage,
        wrapped: &WrappedKey,
    ) -> Result<Self, VoiceError> {
        let p = own.package();
        if p.kem_public != *identity.public_key() {
            return Err(VoiceError::Mismatch("kem_public"));
        }
        let (enc, ct) = wrapped.0.split_at(KEM_CIPHERTEXT_LEN);
        let enc = <XWing as Kem>::EncappedKey::from_bytes(enc).map_err(|_| VoiceError::Unwrap)?;
        let info = ctx.info(p.member_id, p.voice_session);
        let plain = Zeroizing::new(
            hpke::single_shot_open::<AesGcm256, HkdfSha256, XWing>(
                &OpModeR::Base,
                identity.secret(),
                &enc,
                &info,
                ct,
                &own.hash(),
            )
            .map_err(|_| VoiceError::Unwrap)?,
        );
        let key: [u8; BASE_KEY_LEN] = plain
            .as_slice()
            .try_into()
            .map_err(|_| VoiceError::Unwrap)?;
        Ok(Self(Zeroizing::new(key)))
    }
}

impl fmt::Debug for SenderKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SenderKey(<redacted>)")
    }
}

/// Who wraps, for which channel and epoch: bound into the HPKE `info`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WrapContext {
    /// The community.
    pub community_id: CommunityId,
    /// The voice channel.
    pub channel_id: ChannelId,
    /// The sender.
    pub sender_member: MemberId,
    /// The sender's voice session.
    pub sender_session: VoiceSessionId,
    /// The sender's epoch.
    pub epoch: u32,
}

impl WrapContext {
    fn info(&self, recipient: MemberId, recipient_session: VoiceSessionId) -> Vec<u8> {
        let mut out = Vec::with_capacity(WRAP_LABEL.len() + 1 + 32 + 16 * 5 + 4);
        out.extend_from_slice(WRAP_LABEL);
        out.push(SUITE_V1);
        out.extend_from_slice(self.community_id.as_bytes());
        out.extend_from_slice(self.channel_id.as_bytes());
        out.extend_from_slice(self.sender_member.as_bytes());
        out.extend_from_slice(self.sender_session.as_bytes());
        out.extend_from_slice(&self.epoch.to_be_bytes());
        out.extend_from_slice(recipient.as_bytes());
        out.extend_from_slice(recipient_session.as_bytes());
        out
    }
}

/// A base key wrapped to one recipient: X-Wing `enc` ‖ AES-256-GCM ciphertext ‖ tag.
#[derive(Clone, PartialEq, Eq)]
pub struct WrappedKey([u8; WRAPPED_KEY_LEN]);

impl WrappedKey {
    /// Parses the wire form.
    ///
    /// # Errors
    /// [`VoiceError::Length`] unless exactly [`WRAPPED_KEY_LEN`] bytes.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, VoiceError> {
        bytes
            .try_into()
            .map(Self)
            .map_err(|_| VoiceError::Length("wrapped key"))
    }

    /// The wire form.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; WRAPPED_KEY_LEN] {
        &self.0
    }

    /// `SHA3-256` of the wire form, as signed in [`SenderKeys`].
    #[must_use]
    pub fn hash(&self) -> [u8; 32] {
        content_hash(&self.0)
    }
}

impl fmt::Debug for WrappedKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "WrappedKey(sha3:{})",
            crate::b64::encode(&self.hash()[..8])
        )
    }
}

/// One recipient of a sender's epoch key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecipientEntry {
    /// The recipient.
    pub member_id: MemberId,
    /// The recipient's voice session.
    pub voice_session: VoiceSessionId,
    /// `SHA3-256` of the [`WrappedKey`] made for it.
    pub wrapped_hash: [u8; 32],
}

/// The signed statement of one sender's epoch (see the module table).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SenderKeys {
    /// 2: the voice suite.
    pub suite: u8,
    /// 3: the community.
    pub community_id: CommunityId,
    /// 4: the voice channel.
    pub channel_id: ChannelId,
    /// 5: the sender; its member key signs.
    pub sender_member: MemberId,
    /// 6: the sender's voice session.
    pub sender_session: VoiceSessionId,
    /// 7: the epoch.
    pub epoch: u32,
    /// 8: the SFrame KID of this epoch.
    pub kid: u64,
    /// 9: the recipients, at most [`MAX_RECIPIENTS`], each once.
    pub recipients: Vec<RecipientEntry>,
    /// 10: ms since the epoch.
    pub created_at: u64,
}

impl Encode for SenderKeys {
    fn encode(&self, w: &mut Writer) -> Result<(), EncodeError> {
        w.u8(FORMAT_V1);
        w.u8(self.suite);
        w.put(&self.community_id)?;
        w.fixed(self.channel_id.as_bytes());
        w.fixed(self.sender_member.as_bytes());
        w.fixed(self.sender_session.as_bytes());
        w.u32(self.epoch);
        w.u64(self.kid);
        w.list(&self.recipients, MAX_RECIPIENTS, |w, r| {
            w.fixed(r.member_id.as_bytes());
            w.fixed(r.voice_session.as_bytes());
            w.fixed(&r.wrapped_hash);
            Ok(())
        })?;
        w.u64(self.created_at);
        Ok(())
    }
}

impl Decode for SenderKeys {
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let format = r.u8()?;
        if format != FORMAT_V1 {
            return Err(DecodeError::UnknownFormat(format));
        }
        let suite = r.u8()?;
        if suite != SUITE_V1 {
            return Err(DecodeError::Invalid("suite"));
        }
        let community_id = r.get()?;
        let channel_id = ChannelId::from_bytes(r.array()?);
        let sender_member = MemberId::from_bytes(r.array()?);
        let sender_session = VoiceSessionId::from_bytes(r.array()?);
        let epoch = r.u32()?;
        let kid = r.u64()?;
        let recipients = r.list(MAX_RECIPIENTS, |r| {
            Ok(RecipientEntry {
                member_id: MemberId::from_bytes(r.array()?),
                voice_session: VoiceSessionId::from_bytes(r.array()?),
                wrapped_hash: r.array()?,
            })
        })?;
        if kid != kid_for(&sender_session, epoch) {
            return Err(DecodeError::Invalid("kid"));
        }
        if !distinct(&recipients) {
            return Err(DecodeError::Invalid("recipients"));
        }
        Ok(Self {
            suite,
            community_id,
            channel_id,
            sender_member,
            sender_session,
            epoch,
            kid,
            recipients,
            created_at: r.u64()?,
        })
    }
}

fn distinct(recipients: &[RecipientEntry]) -> bool {
    let mut seen = BTreeSet::new();
    recipients.iter().all(|r| seen.insert(r.voice_session))
}

impl SignedObject for SenderKeys {
    const CONTEXT: Context = Context::VoiceSenderKeys;
}

/// What a recipient expects of a sender-keys message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SenderKeysExpectation {
    /// The community.
    pub community_id: CommunityId,
    /// The voice channel.
    pub channel_id: ChannelId,
    /// The sender the roster names; its member key verifies.
    pub sender_member: MemberId,
    /// The community's minimum signature suite (`0x01` today).
    pub min_suite: u8,
}

/// A sender-keys message whose signature was made here or verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedSenderKeys(Signed<SenderKeys>);

impl SenderKeys {
    /// Signs a sender's epoch over the wrapped keys it made.
    ///
    /// # Errors
    /// [`VoiceError::Recipients`] for too many or repeated recipients; [`VoiceError::Signed`].
    pub fn sign_epoch(
        member_key: &SecretKey,
        ctx: &WrapContext,
        recipients: Vec<RecipientEntry>,
        created_at: u64,
    ) -> Result<SignedSenderKeys, VoiceError> {
        if recipients.len() > MAX_RECIPIENTS || !distinct(&recipients) {
            return Err(VoiceError::Recipients);
        }
        let keys = Self {
            suite: SUITE_V1,
            community_id: ctx.community_id,
            channel_id: ctx.channel_id,
            sender_member: ctx.sender_member,
            sender_session: ctx.sender_session,
            epoch: ctx.epoch,
            kid: kid_for(&ctx.sender_session, ctx.epoch),
            recipients,
            created_at,
        };
        Ok(SignedSenderKeys(keys.sign(member_key)?))
    }

    /// Verifies a sender-keys message from the wire under the sender's member key.
    ///
    /// # Errors
    /// [`VoiceError::Length`], [`VoiceError::Decode`], [`VoiceError::Signed`] (checked
    /// before the body is decoded) or [`VoiceError::Mismatch`].
    pub fn verify(
        wire: &[u8],
        sender_key: &PublicKey,
        expected: &SenderKeysExpectation,
    ) -> Result<SignedSenderKeys, VoiceError> {
        if wire.len() > SENDER_KEYS_WIRE_MAX {
            return Err(VoiceError::Length("sender keys"));
        }
        let mut r = Reader::new(wire);
        let bytes = r.bytes(SENDER_KEYS_BYTES_MAX)?;
        let sig = r.fixed(SIGNATURE_LEN)?;
        r.finish()?;
        let sig = Signature::from_bytes(sig).map_err(|e| VoiceError::Signed(e.into()))?;
        let signed =
            Signed::<Self>::verify_and_decode(bytes, &sig, sender_key, expected.min_suite)?;
        let k = signed.object();
        if k.community_id != expected.community_id {
            return Err(VoiceError::Mismatch("community_id"));
        }
        if k.channel_id != expected.channel_id {
            return Err(VoiceError::Mismatch("channel_id"));
        }
        if k.sender_member != expected.sender_member {
            return Err(VoiceError::Mismatch("sender_member"));
        }
        Ok(SignedSenderKeys(signed))
    }
}

impl SignedSenderKeys {
    /// The statement.
    #[must_use]
    pub const fn keys(&self) -> &SenderKeys {
        self.0.object()
    }

    /// The HPKE context of this epoch.
    #[must_use]
    pub const fn wrap_context(&self) -> WrapContext {
        let k = self.0.object();
        WrapContext {
            community_id: k.community_id,
            channel_id: k.channel_id,
            sender_member: k.sender_member,
            sender_session: k.sender_session,
            epoch: k.epoch,
        }
    }

    /// The entry for `own`, after checking that `wrapped` is the key the sender signed for it.
    ///
    /// # Errors
    /// [`VoiceError::NotARecipient`] or [`VoiceError::WrappedHash`].
    pub fn entry_for(
        &self,
        own: &SignedKeyPackage,
        wrapped: &WrappedKey,
    ) -> Result<&RecipientEntry, VoiceError> {
        let p = own.package();
        let entry = self
            .0
            .object()
            .recipients
            .iter()
            .find(|r| r.voice_session == p.voice_session && r.member_id == p.member_id)
            .ok_or(VoiceError::NotARecipient)?;
        if entry.wrapped_hash != wrapped.hash() {
            return Err(VoiceError::WrappedHash);
        }
        Ok(entry)
    }

    /// The wire form: `u32` length ‖ canonical bytes ‖ signature.
    ///
    /// # Errors
    /// [`VoiceError::Encode`] (never expected: the bytes were checked when made).
    pub fn to_wire(&self) -> Result<Vec<u8>, VoiceError> {
        let mut w = Writer::new();
        w.bytes(self.0.bytes(), SENDER_KEYS_BYTES_MAX)?;
        w.fixed(self.0.signature().as_bytes());
        Ok(w.into_bytes())
    }
}
