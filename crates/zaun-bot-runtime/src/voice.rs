//! A bot's voice calls and notices in the host's terms (ADR-0020). The runtime checks the
//! `voice` capability and hands the call to [`HostLink::voice`](crate::HostLink::voice); the
//! host's voice participant does the rest.

/// Where a track's audio comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceSource {
    /// An `https://` Ogg Opus file or stream, fetched by the host under the bot's grant.
    Url(String),
    /// Ogg Opus bytes the bot holds.
    Ogg(Vec<u8>),
    /// Opus packets the bot pushes.
    Stream,
}

/// Something to play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceTrack {
    /// The audio.
    pub source: VoiceSource,
    /// Its title, if the bot gave one.
    pub title: Option<String>,
}

/// One voice call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceOp {
    /// Join voice channel `channel` (base64url id).
    Join {
        /// The channel.
        channel: String,
    },
    /// Leave.
    Leave,
    /// Play now.
    Play(VoiceTrack),
    /// Add to the queue.
    Enqueue(VoiceTrack),
    /// End the current track.
    Skip,
    /// End the current track and clear the queue.
    Stop,
    /// Pause.
    Pause,
    /// Resume.
    Resume,
    /// Opus packets for the current stream track.
    Push(Vec<Vec<u8>>),
    /// The stream track ends after its buffered packets.
    EndStream,
    /// Where the bot is and what it plays.
    State,
}

/// What the player is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceStatus {
    /// Nothing to play.
    Idle,
    /// Playing.
    Playing,
    /// Paused by the bot.
    Paused,
    /// Paused because nobody can hear (muted, or not allowed to speak).
    AutoPaused,
}

/// The answer to [`VoiceOp::State`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceState {
    /// The voice channel (base64url id), when in one.
    pub channel: Option<String>,
    /// The player.
    pub status: VoiceStatus,
    /// The current track's title.
    pub current: Option<String>,
    /// The queued tracks' titles.
    pub queued: Vec<Option<String>>,
}

/// The answer to a voice call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceReply {
    /// Done.
    Done,
    /// A count: the queue's length (`Enqueue`), or ms buffered (`Push`).
    Count(u32),
    /// The state.
    State(VoiceState),
}

/// Something that happened in the bot's stay or player, for `on-voice-event`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceNotice {
    /// A track started.
    TrackStart(Option<String>),
    /// A track ended.
    TrackEnd(Option<String>),
    /// A track could not be read.
    TrackError(String),
    /// A member (base64url id) joined the bot's channel.
    MemberJoined(String),
    /// A member left it.
    MemberLeft(String),
    /// The stay ended.
    Ended(Option<String>),
}
