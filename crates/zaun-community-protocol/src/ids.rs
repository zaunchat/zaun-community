//! Identifiers (specification §2).
//!
//! Ids are opaque byte strings, base64url in JSON. `CommunityId` and `HostId` are derived from
//! public keys by the `crypto` module; the 16-byte ids are random and host-assigned (except
//! `RequestId`, which the client assigns).

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::b64;

/// The operating system's CSPRNG failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the system random number generator failed")]
pub struct RngError;

/// Fills `buf` from the operating system CSPRNG.
///
/// # Errors
/// [`RngError`] when `getrandom` fails.
pub fn fill_random(buf: &mut [u8]) -> Result<(), RngError> {
    getrandom::fill(buf).map_err(|_| RngError)
}

macro_rules! byte_id {
    ($(#[$doc:meta])* $name:ident, $len:literal) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name([u8; $len]);

        impl $name {
            /// Length in bytes.
            pub const LEN: usize = $len;

            /// Wraps raw bytes.
            #[must_use]
            pub const fn from_bytes(bytes: [u8; $len]) -> Self {
                Self(bytes)
            }

            /// The raw bytes.
            #[must_use]
            pub const fn as_bytes(&self) -> &[u8; $len] {
                &self.0
            }

            /// Parses a byte slice of exactly [`Self::LEN`] bytes.
            #[must_use]
            pub fn from_slice(bytes: &[u8]) -> Option<Self> {
                bytes.try_into().ok().map(Self)
            }

            /// Strict base64url (specification §2).
            ///
            /// # Errors
            /// A non-canonical encoding or a wrong length.
            pub fn from_b64(text: &str) -> Result<Self, b64::B64Error> {
                b64::decode_array(text).map(Self)
            }

            /// Base64url without padding.
            #[must_use]
            pub fn to_b64(&self) -> String {
                b64::encode(&self.0)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", stringify!($name), self.to_b64())
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.to_b64())
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(&self.to_b64())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let text = <std::borrow::Cow<'de, str>>::deserialize(d)?;
                Self::from_b64(&text).map_err(|_| {
                    D::Error::custom(concat!("invalid ", stringify!($name)))
                })
            }
        }
    };
}

macro_rules! random_id {
    ($(#[$doc:meta])* $name:ident, $len:literal) => {
        byte_id!($(#[$doc])* $name, $len);

        impl $name {
            /// A fresh id from the OS CSPRNG; never all-zero (all-zero is reserved, §2).
            ///
            /// # Errors
            /// [`RngError`] when the CSPRNG fails.
            pub fn random() -> Result<Self, RngError> {
                loop {
                    let mut bytes = [0u8; $len];
                    fill_random(&mut bytes)?;
                    if bytes != [0u8; $len] {
                        return Ok(Self(bytes));
                    }
                }
            }
        }
    };
}

byte_id!(
    /// `SHA3-256("zaun/community-id/v2" ‖ 0x00 ‖ genesis root public key ‖ genesis_next_hash)`.
    CommunityId, 32
);
byte_id!(
    /// `SHA3-256("zaun/host-id/v1" ‖ 0x00 ‖ host public key)`.
    HostId, 32
);
byte_id!(
    /// `SHA3-256` of a signed descriptor's bytes (§3.2). The descriptor names its delegation's
    /// hash, so this identifies the descriptor/delegation pair.
    DescriptorHash, 32
);
random_id!(
    /// A community-scoped member identity, host-assigned.
    MemberId, 16
);
random_id!(
    /// A channel or category.
    ChannelId, 16
);
random_id!(
    /// A role. [`RoleId::EVERYONE`] is the reserved all-zero id.
    RoleId, 16
);
random_id!(
    /// A message.
    MessageId, 16
);
random_id!(
    /// An invitation (public handle; the secret is [`InviteSecret`]).
    InviteId, 16
);
random_id!(
    /// A ban record.
    BanId, 16
);
random_id!(
    /// An audit-log entry.
    AuditId, 16
);
random_id!(
    /// An attachment.
    AttachmentId, 16
);
random_id!(
    /// A member report.
    ReportId, 16
);
random_id!(
    /// An emergency lockdown.
    LockdownId, 16
);
random_id!(
    /// An installed bot (specification §8.13).
    BotId, 16
);
random_id!(
    /// An application command of a bot (specification §8.14).
    CommandId, 16
);
random_id!(
    /// An interaction: one use of a command, component or modal (specification §8.14).
    InteractionId, 16
);
random_id!(
    /// A community's custom emoji or sticker (specification §8.16).
    ExpressionId, 16
);
random_id!(
    /// A community's AutoMod rule (specification §8.17).
    AutomodRuleId, 16
);
random_id!(
    /// A member's direct-message request to another member (ADR-0025).
    DmRequestId, 16
);
byte_id!(
    /// `SHA3-256("zaun/publisher-id/v1" ‖ 0x00 ‖ publisher public key)` (specification §4.9).
    PublisherId, 32
);
random_id!(
    /// Correlates a command with its response; client-assigned.
    RequestId, 16
);
random_id!(
    /// One stay of a member in a voice channel, host-assigned at `voice.join`.
    VoiceSessionId, 16
);
random_id!(
    /// A single-use value in signed objects.
    Nonce, 32
);
random_id!(
    /// A host-issued challenge that a signed proof must echo.
    Challenge, 32
);
random_id!(
    /// One life of a host database (`host_meta` `incarnation`): new on first start, after
    /// `zaun-host restore` and after `zaun-host import`. A client whose stored incarnation
    /// differs drops its cursors and resyncs (specification §6.3).
    Incarnation, 16
);

impl ChannelId {
    /// "Every channel" in a command permission override (specification §8.14): the reserved
    /// all-zero id, which no channel has (random ids are never all-zero).
    pub const ALL: Self = Self([0u8; 16]);

    /// Whether this is [`ChannelId::ALL`].
    #[must_use]
    pub fn is_all(&self) -> bool {
        *self == Self::ALL
    }
}

impl RoleId {
    /// The `@everyone` role of every community (specification §2, permissions §2.1).
    pub const EVERYONE: Self = Self([0u8; 16]);

    /// Whether this is the `@everyone` role.
    #[must_use]
    pub fn is_everyone(&self) -> bool {
        *self == Self::EVERYONE
    }
}

/// An invitation secret: 32 random bytes, shown once. Never logged: `Debug` is redacted and
/// it has no `Display`. Zeroized on drop.
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct InviteSecret([u8; 32]);

impl InviteSecret {
    /// Wraps raw bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// A fresh secret.
    ///
    /// # Errors
    /// [`RngError`] when the CSPRNG fails.
    pub fn random() -> Result<Self, RngError> {
        let mut bytes = [0u8; 32];
        fill_random(&mut bytes)?;
        Ok(Self(bytes))
    }

    /// The raw bytes (for hashing before storage; hosts store only a hash).
    #[must_use]
    pub const fn expose(&self) -> &[u8; 32] {
        &self.0
    }

    /// Base64url, for the one place it is shown: the invitation link.
    #[must_use]
    pub fn expose_b64(&self) -> String {
        b64::encode(&self.0)
    }

    /// Strict base64url.
    ///
    /// # Errors
    /// A non-canonical encoding or a wrong length.
    pub fn from_b64(text: &str) -> Result<Self, b64::B64Error> {
        b64::decode_array(text).map(Self)
    }
}

impl fmt::Debug for InviteSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("InviteSecret(<redacted>)")
    }
}

impl Serialize for InviteSecret {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.expose_b64())
    }
}

impl<'de> Deserialize<'de> for InviteSecret {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        Self::from_b64(&text).map_err(|_| D::Error::custom("invalid InviteSecret"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip_and_strictness() {
        let id = MemberId::random().unwrap();
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json.len(), 22 + 2);
        assert_eq!(serde_json::from_str::<MemberId>(&json).unwrap(), id);
        assert!(serde_json::from_str::<MemberId>("\"AAAAAAAAAAAAAAAAAAAAAA==\"").is_err());
        assert!(serde_json::from_str::<CommunityId>("\"AAAAAAAAAAAAAAAAAAAAAA\"").is_err());
        assert!(serde_json::from_str::<MemberId>("12").is_err());
    }

    #[test]
    fn everyone_role_is_reserved_zero() {
        assert_eq!(RoleId::EVERYONE.to_b64(), "AAAAAAAAAAAAAAAAAAAAAA");
        assert!(!RoleId::random().unwrap().is_everyone());
    }

    #[test]
    fn invite_secret_is_redacted() {
        let secret = InviteSecret::random().unwrap();
        let shown = format!("{secret:?}");
        assert_eq!(shown, "InviteSecret(<redacted>)");
        assert!(!shown.contains(&secret.expose_b64()));
    }
}
