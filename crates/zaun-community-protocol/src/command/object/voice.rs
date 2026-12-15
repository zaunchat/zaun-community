//! Voice objects (specification §8.12, "Voice channels"): participants, ICE servers and the
//! host's ICE policy.
//!
//! The host never touches media. It authorises who may be in a voice channel, relays the
//! WebRTC signalling and the members' media keys, and tells clients which ICE servers to use.
//! Key packages and wrapped keys are opaque bytes to the host.

use crate::prelude::*;

use std::fmt;

use crate::ids::VoiceSessionId;
use crate::keys::PublicKey;

/// Opaque bytes, base64url on the wire (key packages, wrapped keys, signalling data).
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Opaque(#[serde(with = "crate::b64::bytes")] pub Vec<u8>);

impl Opaque {
    /// The bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// Their length.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for Opaque {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Opaque({} bytes)", self.0.len())
    }
}

/// One member in a voice channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceParticipant {
    /// The member.
    pub member_id: MemberId,
    /// This stay in the channel; a rejoin gets a new one.
    pub voice_session: VoiceSessionId,
    /// The member's key package for this stay (opaque to the host). Only participants of the
    /// same channel receive it; other viewers see the participant without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_package: Option<Opaque>,
    /// The member's public key, sent with `key_package`: the key that signed it (ADR-0018).
    /// Participants verify the key package and the member's sender keys under it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_public_key: Option<PublicKey>,
    /// Muted by the member.
    pub self_mute: bool,
    /// Deafened by the member.
    pub self_deaf: bool,
    /// Muted by a moderator (`MUTE_MEMBERS`); kept across stays.
    pub server_mute: bool,
    /// Deafened by a moderator (`DEAFEN_MEMBERS`); kept across stays.
    pub server_deaf: bool,
    /// Whether the member holds `SPEAK` in the channel. Clients do not play the audio of a
    /// participant who may not speak or is server-muted.
    pub can_speak: bool,
    /// The member sends camera video (`voice.update`, needs `STREAM`). Absent: `false`.
    #[serde(default)]
    pub self_video: bool,
    /// The member shares a screen or a window (`voice.update`, needs `STREAM`). Absent:
    /// `false`.
    #[serde(default)]
    pub self_stream: bool,
}

/// One ICE server, in the shape of WebRTC's `RTCIceServer`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IceServer {
    /// `stun:`, `turn:` or `turns:` URLs.
    pub urls: Vec<String>,
    /// TURN username, from the operator's credentials file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// TURN credential, from the operator's credentials file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
}

impl fmt::Debug for IceServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IceServer")
            .field("urls", &self.urls)
            .field("username", &self.username.as_ref().map(|_| "<set>"))
            .field(
                "credential",
                &self.credential.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

/// Which ICE candidates clients may use.
///
/// Peer-to-peer media shows each participant's IP address to the others. Only `relay` hides
/// it: every packet goes through a TURN server, which sees addresses but not media.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IcePolicy {
    /// TURN relays only (`iceTransportPolicy: "relay"`): no participant learns another's
    /// address.
    Relay,
    /// Relays and direct paths: direct paths reveal addresses to other participants.
    All,
    /// The host has no TURN server: media can only go peer to peer, which reveals each
    /// participant's IP address to the others. Clients must ask the user before joining.
    Direct,
}
