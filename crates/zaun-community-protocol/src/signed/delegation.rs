//! `HostDelegation` (specification §4.2, ctx `zaun/v1/delegation`).

use super::fields::{Rule, decode_checked, encode_checked, ensure, get_strings, put_strings};
use super::object::{FORMAT_V1, SignedObject, read_format};
use crate::crypto::{self, Context};
use crate::encoding::{Decode, DecodeError, Encode, EncodeError, Reader, Writer};
use crate::ids::{CommunityId, HostId};
use crate::keys::PublicKey;

/// At most this many host addresses.
const ADDRESSES_MAX: usize = 4;
/// Bytes per host address.
const ADDRESS_BYTES: usize = 2_048;

bitflags::bitflags! {
    /// Delegation scopes (field 6). Unknown bits are kept for re-encoding, are ignored and
    /// grant nothing.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct Scopes: u64 {
        /// Bit 0: serve the descriptor, run sessions, order events.
        const OPERATE = 1 << 0;
        /// Bit 1: redeem invitations and bind connections.
        const ADMIT_MEMBERS = 1 << 1;
        /// Bit 2: store and serve messages and history.
        const STORE_CONTENT = 1 << 2;
        /// Bit 3: apply bans, kicks, timeouts decided by authorised members.
        const ENFORCE_MODERATION = 1 << 3;
    }
}

impl Scopes {
    /// Bits 0–3: a version-1 host refuses a delegation lacking any of them (§4.2).
    pub const V1_HOST: Self = Self::all();
}

/// The root key's authorisation of one host to operate the community.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostDelegation {
    /// 2: the community.
    pub community_id: CommunityId,
    /// 3: MUST equal the derivation from `host_public_key`.
    pub host_id: HostId,
    /// 4: the host key.
    pub host_public_key: PublicKey,
    /// 5: 1–4 SimpleX contact addresses of the host, each ≤ 2 048 bytes.
    pub host_addresses: Vec<String>,
    /// 6: scopes.
    pub scopes: Scopes,
    /// 7: ≥ 1.
    pub epoch: u64,
    /// 8: ms.
    pub not_before: u64,
    /// 9: ms; none = until replaced or revoked.
    pub expires_at: Option<u64>,
    /// 10: ms.
    pub issued_at: u64,
}

impl HostDelegation {
    fn rules(&self) -> Rule {
        ensure(
            self.host_id == crypto::host_id(&self.host_public_key),
            "host_id",
        )?;
        ensure(
            (1..=ADDRESSES_MAX).contains(&self.host_addresses.len()),
            "host_addresses",
        )?;
        // SPEC: §4.2 bounds each address at 2 048 bytes but gives no minimum; an empty
        // contact address is meaningless, so we require at least one byte.
        let sizes = self
            .host_addresses
            .iter()
            .all(|a| (1..=ADDRESS_BYTES).contains(&a.len()));
        ensure(sizes, "host_addresses")?;
        ensure(self.epoch >= 1, "epoch")
    }

    /// Whether the delegation grants every scope in `required` (unknown bits never count).
    #[must_use]
    pub fn grants(&self, required: Scopes) -> bool {
        self.scopes.contains(required)
    }
}

impl Encode for HostDelegation {
    fn encode(&self, w: &mut Writer) -> Result<(), EncodeError> {
        encode_checked(self.rules())?;
        w.u8(FORMAT_V1);
        w.put(&self.community_id)?;
        w.put(&self.host_id)?;
        w.put(&self.host_public_key)?;
        put_strings(w, &self.host_addresses, ADDRESSES_MAX, ADDRESS_BYTES)?;
        w.u64(self.scopes.bits());
        w.u64(self.epoch);
        w.u64(self.not_before);
        w.option(self.expires_at.as_ref(), Writer::put)?;
        w.u64(self.issued_at);
        Ok(())
    }
}

impl Decode for HostDelegation {
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        read_format(r)?;
        let value = Self {
            community_id: r.get()?,
            host_id: r.get()?,
            host_public_key: r.get()?,
            host_addresses: get_strings(r, ADDRESSES_MAX, ADDRESS_BYTES)?,
            scopes: Scopes::from_bits_retain(r.u64()?),
            epoch: r.u64()?,
            not_before: r.u64()?,
            expires_at: r.option(Reader::get)?,
            issued_at: r.u64()?,
        };
        decode_checked(value, Self::rules)
    }
}

impl SignedObject for HostDelegation {
    const CONTEXT: Context = Context::Delegation;
}
