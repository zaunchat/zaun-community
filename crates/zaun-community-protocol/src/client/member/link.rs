//! Invitation links (§8.6): `zaun://join/<base64url(InvitePayload)>`.

use zeroize::Zeroizing;

use crate::b64;
use crate::client::{Dialled, ExpectedHost, SessionConfig};
use crate::command::object::InviteLink;
use crate::encoding::{DecodeError, EncodeError, Reader, Writer};
use crate::envelope::VersionRange;
use crate::ids::{CommunityId, HostId, InviteSecret};
use crate::signed::FORMAT_V1;

/// The link scheme and path.
pub const INVITE_LINK_PREFIX: &str = "zaun://join/";
/// Largest `host_address` in bytes.
const ADDRESS_BYTES: usize = 2_048;

/// The canonical `InvitePayload` (§8.6). Unsigned: after connecting, the welcome must show a
/// descriptor deriving `community_id`, a delegation naming `host_id`, and a host proof —
/// which [`InvitePayload::session_config`] makes the session check.
///
/// `Debug` never shows the secret ([`InviteSecret`] is redacted); it is zeroized on drop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvitePayload {
    /// The community.
    pub community_id: CommunityId,
    /// The host to connect to.
    pub host_id: HostId,
    /// The host's SimpleX contact address, ≤ 2 048 bytes.
    pub host_address: String,
    /// The invitation secret.
    pub invite_secret: InviteSecret,
    /// Expiry, ms; none = never.
    pub expires_at: Option<u64>,
    /// Lowest protocol version of the community.
    pub protocol_min: u16,
    /// Highest protocol version of the community.
    pub protocol_max: u16,
}

/// A link that is not a valid invitation. Carries no part of the input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    /// Not `zaun://join/…`.
    #[error("not a Zaun invitation link")]
    Prefix,
    /// Not strict base64url.
    #[error("invitation link is not valid base64url")]
    Encoding,
    /// Not a canonical `InvitePayload`.
    #[error("invitation payload is malformed")]
    Payload,
    /// The host address is empty or too long, or the version range is invalid.
    #[error("invitation payload has an invalid field")]
    Field,
}

impl From<DecodeError> for LinkError {
    fn from(_: DecodeError) -> Self {
        Self::Payload
    }
}

impl From<EncodeError> for LinkError {
    fn from(_: EncodeError) -> Self {
        Self::Field
    }
}

impl InvitePayload {
    /// Parses a link strictly: prefix, canonical base64url, canonical payload, no trailing
    /// bytes. Decoded bytes are zeroized.
    ///
    /// # Errors
    /// [`LinkError`], which never echoes the input.
    pub fn parse(link: &str) -> Result<Self, LinkError> {
        let encoded = link
            .strip_prefix(INVITE_LINK_PREFIX)
            .ok_or(LinkError::Prefix)?;
        let bytes = Zeroizing::new(b64::decode(encoded).map_err(|_| LinkError::Encoding)?);
        let mut r = Reader::new(&bytes);
        if r.u8()? != FORMAT_V1 {
            return Err(LinkError::Payload);
        }
        let community_id = CommunityId::from_bytes(r.array()?);
        let host_id = HostId::from_bytes(r.array()?);
        let host_address = r.string(ADDRESS_BYTES)?.to_owned();
        let secret = Zeroizing::new(r.array::<32>()?);
        let payload = Self {
            community_id,
            host_id,
            host_address,
            invite_secret: InviteSecret::from_bytes(*secret),
            expires_at: r.option(Reader::u64)?,
            protocol_min: r.u16()?,
            protocol_max: r.u16()?,
        };
        r.finish()?;
        payload.check()?;
        Ok(payload)
    }

    /// Formats the link. The intermediate bytes are zeroized; the returned link is redacted
    /// in `Debug`.
    ///
    /// # Errors
    /// [`LinkError::Field`] for an empty or oversized address or a bad version range.
    pub fn to_link(&self) -> Result<InviteLink, LinkError> {
        self.check()?;
        let mut w = Writer::new();
        w.u8(FORMAT_V1);
        w.fixed(self.community_id.as_bytes());
        w.fixed(self.host_id.as_bytes());
        w.string(&self.host_address, ADDRESS_BYTES)?;
        w.fixed(self.invite_secret.expose());
        w.option(self.expires_at.as_ref(), |w, v| {
            w.u64(*v);
            Ok(())
        })?;
        w.u16(self.protocol_min);
        w.u16(self.protocol_max);
        let bytes = Zeroizing::new(w.into_bytes());
        let encoded = Zeroizing::new(b64::encode(&bytes));
        Ok(InviteLink::new(format!(
            "{INVITE_LINK_PREFIX}{}",
            encoded.as_str()
        )))
    }

    fn check(&self) -> Result<(), LinkError> {
        let address = (1..=ADDRESS_BYTES).contains(&self.host_address.len());
        let versions = self.protocol_min >= 1 && self.protocol_max >= self.protocol_min;
        if address && versions {
            Ok(())
        } else {
            Err(LinkError::Field)
        }
    }

    /// Whether the invitation has expired at `now_ms`.
    #[must_use]
    pub fn is_expired(&self, now_ms: u64) -> bool {
        self.expires_at.is_some_and(|at| now_ms > at)
    }

    /// Whether the community's version range overlaps `ours`.
    #[must_use]
    pub const fn supports(&self, ours: VersionRange) -> bool {
        self.protocol_min <= ours.max && ours.min <= self.protocol_max
    }

    /// A session configuration that pins the link's host and community (§8.6), dialled at
    /// the link's `host_address`: the welcome's delegation must list it (§4.2 field 5).
    #[must_use]
    pub fn session_config(&self) -> SessionConfig {
        let mut config =
            SessionConfig::new(ExpectedHost::Id(self.host_id), Some(self.community_id));
        config.dialled = Dialled::Address(self.host_address.clone());
        config
    }
}
