//! Voice event bodies (specification §8.12, §9.2). All are live: pushed to connected members
//! and never stored, because a voice channel's participants only exist while they are
//! connected. `sync.snapshot` lists each voice channel's current participants.

use serde::{Deserialize, Serialize};

use crate::command::object::{Opaque, VoiceParticipant};
use crate::ids::{ChannelId, MemberId, VoiceSessionId};

/// `voice.joined`: a member entered a voice channel. Its `key_package` is present only for the
/// channel's other participants.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceJoined {
    /// The voice channel.
    pub channel_id: ChannelId,
    /// The new participant.
    pub participant: VoiceParticipant,
}

/// `voice.updated`: a participant's mute, deafen or `can_speak` changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceUpdated {
    /// The voice channel.
    pub channel_id: ChannelId,
    /// The participant, without its key package.
    pub participant: VoiceParticipant,
}

/// Why a participant left a voice channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceLeftReason {
    /// `voice.leave`, or a `voice.join` of another channel.
    Left,
    /// The member's connection closed or was replaced.
    Disconnected,
    /// A moderator disconnected the member.
    Disconnect,
    /// A moderator moved the member: `moved_to` names the channel to join.
    Moved,
    /// The member lost access: kicked, banned, suspended, timed out, lockdown, a lost
    /// `VIEW_CHANNEL` or `CONNECT`, or the channel was deleted.
    Access,
}

/// `voice.left`: a member left a voice channel. The member itself receives it too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceLeft {
    /// The voice channel.
    pub channel_id: ChannelId,
    /// Who left.
    pub member_id: MemberId,
    /// The stay that ended.
    pub voice_session: VoiceSessionId,
    /// Why.
    pub reason: VoiceLeftReason,
    /// `moved`: the channel the moderator moved the member to; its client joins it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_to: Option<ChannelId>,
}

/// `voice.signal`: WebRTC signalling from another participant, to this one only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceSignal {
    /// The sender.
    pub from: MemberId,
    /// The sender's stay.
    pub voice_session: VoiceSessionId,
    /// SDP or ICE sealed to this participant (`crypto::voice::SignalRoute`), opaque.
    pub data: Opaque,
}

/// `voice.keys`: another participant's media key for `epoch`: its signed sender-keys message
/// and the key wrapped for this participant only (never another's).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceKeys {
    /// The sender.
    pub from: MemberId,
    /// The sender's stay.
    pub voice_session: VoiceSessionId,
    /// The sender's key epoch (`u32`, as in `voice.keys`).
    pub epoch: u32,
    /// The sender's signed message for this epoch, opaque.
    pub sender_keys: Opaque,
    /// The key, wrapped for the recipient, opaque.
    pub wrapped: Opaque,
}

/// `voice.keys.request`: another participant has no key for this member's current epoch and
/// asks for it again. The client answers with a `voice.keys` naming `from` only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceKeysRequest {
    /// The participant asking.
    pub from: MemberId,
    /// Its stay.
    pub voice_session: VoiceSessionId,
}
