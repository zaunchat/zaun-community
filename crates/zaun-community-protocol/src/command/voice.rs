//! Voice commands (specification §8.12, "Voice channels").
//!
//! Media never travels through the host. Participants connect to each other with WebRTC (a
//! mesh of at most `mesh_max`), and the host only:
//! - decides who may be in which voice channel (`CONNECT`, `SPEAK`, the moderation bits,
//!   timeouts, lockdown, `user_limit`);
//! - relays `voice.signal` (SDP and ICE, sealed to one participant), `voice.keys` (media
//!   keys wrapped for one participant) and `voice.keys.request` (asking a participant to send
//!   its keys again) to the one participant they name, live and never stored;
//! - tells clients its ICE servers and whether direct paths are allowed ([`IcePolicy`]).
//!
//! Key packages and wrapped keys are opaque here: their format and cryptography are the
//! media layer's (`crypto::voice`).
//!
//! [`IcePolicy`]: super::object::IcePolicy

use crate::prelude::*;

use super::object::{IcePolicy, IceServer, Opaque, VoiceParticipant};
use super::{BodyError, Validate, check};
use crate::ids::VoiceSessionId;
use crate::limits::{
    VOICE_KEY_PACKAGE_MAX, VOICE_MESH_MAX, VOICE_SENDER_KEYS_MAX, VOICE_SIGNAL_MAX,
    VOICE_WRAPPED_KEY_MAX,
};

fn opaque(field: &str, value: &Opaque, max: usize) -> Result<(), BodyError> {
    if value.is_empty() {
        return Err(BodyError::bad(field, "empty"));
    }
    if value.len() > max {
        return Err(BodyError::too_large(field, max));
    }
    Ok(())
}

/// `voice.join`: enter a voice channel (leaving any other one).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Join {
    /// The voice channel (or on the envelope).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
    /// The member's key package for this stay, at most 6 KiB.
    pub key_package: Opaque,
    /// Join muted.
    #[serde(default)]
    pub self_mute: bool,
    /// Join deafened.
    #[serde(default)]
    pub self_deaf: bool,
}

/// The `voice.join` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Joined {
    /// The voice channel.
    pub channel_id: ChannelId,
    /// The joiner's new stay.
    pub voice_session: VoiceSessionId,
    /// Everyone in the channel, the joiner included, oldest first, with key packages.
    pub participants: Vec<VoiceParticipant>,
    /// ICE servers to use.
    pub ice_servers: Vec<IceServer>,
    /// Which candidates to use.
    pub ice_policy: IcePolicy,
    /// The host's participant cap for any voice channel.
    pub mesh_max: u32,
    /// The channel's Opus bitrate in bits per second (its `bitrate`, §8.2): every
    /// participant encodes its audio at it. A later change arrives in `channel.updated`.
    pub bitrate: u32,
}

/// `voice.leave`: leave the voice channel the member is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Leave {}

/// `voice.update`: the member's own mute, deafen, camera and screen share.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Update {
    /// New self-mute.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_mute: Option<bool>,
    /// New self-deafen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_deaf: Option<bool>,
    /// Camera video on or off; `true` needs `STREAM` in the channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_video: Option<bool>,
    /// Screen share on or off; `true` needs `STREAM` in the channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_stream: Option<bool>,
}

/// `voice.signal`: WebRTC signalling for one other participant of the same channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signal {
    /// The participant it is for.
    pub to: MemberId,
    /// That participant's current stay; a stale one is refused.
    pub voice_session: VoiceSessionId,
    /// SDP or ICE sealed to that participant (`crypto::voice::SignalRoute`), opaque, at most
    /// [`VOICE_SIGNAL_MAX`] bytes.
    pub data: Opaque,
}

/// One entry of `voice.keys`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyFor {
    /// The participant it is for.
    pub to: MemberId,
    /// The sender's media key wrapped for that participant, opaque, at most 1.5 KiB.
    pub wrapped: Opaque,
}

/// `voice.keys`: the sender's media key for `epoch`, wrapped for each other participant.
/// A whole mesh always fits in one command, so an epoch is never split.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keys {
    /// The sender's key epoch: the media layer's `u32`, one per rekey of a voice session.
    pub epoch: u32,
    /// The sender's signed message for this epoch, the same for every recipient (it covers
    /// every wrapped key), opaque, at most 6 KiB. Each recipient receives it.
    pub sender_keys: Opaque,
    /// One entry per recipient, at most `mesh_max − 1` and each recipient once.
    pub keys: Vec<KeyFor>,
}

/// `voice.keys.request`: asks another participant of the same channel to send this member
/// its current epoch again (a `voice.keys` that never arrived). The host relays it live to
/// `to`, whose client answers with a `voice.keys` naming only the requester.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeysRequest {
    /// The participant whose key is missing.
    pub to: MemberId,
}

/// `voice.moderate`: server mute or deafen, move or disconnect another member.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moderate {
    /// The member acted on.
    pub member_id: MemberId,
    /// Server mute (`MUTE_MEMBERS`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_mute: Option<bool>,
    /// Server deafen (`DEAFEN_MEMBERS`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_deaf: Option<bool>,
    /// Move to this voice channel (`MOVE_MEMBERS` in both channels).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub move_to: Option<ChannelId>,
    /// Disconnect from voice (`MOVE_MEMBERS`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disconnect: bool,
}

impl Validate for Join {
    fn validate(&self) -> Result<(), BodyError> {
        opaque("key_package", &self.key_package, VOICE_KEY_PACKAGE_MAX)
    }
}

impl Validate for Leave {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

impl Validate for Update {
    fn validate(&self) -> Result<(), BodyError> {
        if self.self_mute.is_none()
            && self.self_deaf.is_none()
            && self.self_video.is_none()
            && self.self_stream.is_none()
        {
            return Err(BodyError::bad("body", "nothing to update"));
        }
        Ok(())
    }
}

impl Validate for Signal {
    fn validate(&self) -> Result<(), BodyError> {
        opaque("data", &self.data, VOICE_SIGNAL_MAX)
    }
}

impl Validate for Keys {
    fn validate(&self) -> Result<(), BodyError> {
        opaque("sender_keys", &self.sender_keys, VOICE_SENDER_KEYS_MAX)?;
        if self.keys.is_empty() {
            return Err(BodyError::bad("keys", "empty"));
        }
        check::count("keys", self.keys.len(), VOICE_MESH_MAX as usize - 1)?;
        check::unique("keys", self.keys.iter().map(|k| &k.to))?;
        self.keys
            .iter()
            .try_for_each(|k| opaque("keys", &k.wrapped, VOICE_WRAPPED_KEY_MAX))
    }
}

impl Validate for KeysRequest {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

impl Validate for Moderate {
    fn validate(&self) -> Result<(), BodyError> {
        let moves = usize::from(self.move_to.is_some()) + usize::from(self.disconnect);
        if moves > 1 {
            return Err(BodyError::bad("move_to", "move or disconnect, not both"));
        }
        if moves == 0 && self.server_mute.is_none() && self.server_deaf.is_none() {
            return Err(BodyError::bad("body", "nothing to do"));
        }
        Ok(())
    }
}
