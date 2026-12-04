//! A bot's voice calls and notices in the host's terms (ADR-0020). The runtime checks the
//! `voice` capability and hands the call to [`HostLink::voice`](crate::HostLink::voice); the
//! host's voice participant does the rest.

/// Where a track's audio comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceSource {
    /// An Ogg Opus or WebM Opus file or stream, fetched by the host under the bot's grant
    /// (`https://`, or `http://` to a `local_network` address).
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
    /// Removes the queued track at this index (0 plays next).
    Remove(u32),
    /// Moves the queued track at `from` to `to`.
    Move {
        /// Its index now.
        from: u32,
        /// Its index after (clamped to the end).
        to: u32,
    },
    /// Puts the queue in a random order.
    Shuffle,
    /// Empties the queue.
    ClearQueue,
    /// What happens when a track plays out.
    SetLoop(LoopMode),
    /// Jumps to this many ms into the current track.
    Seek(u64),
    /// Playback volume, 0-200 %.
    SetVolume(u16),
    /// Opens the bot's audio stream (the `audio` interface).
    AudioOpen(AudioOptions),
    /// Opus packets for the stream.
    AudioOpus(Vec<Vec<u8>>),
    /// Interleaved 16-bit PCM for the stream.
    AudioPcm(Vec<i16>),
    /// The stream's buffered audio, ms.
    AudioBuffered,
    /// Drops the stream's buffer.
    AudioClear,
    /// Closes the stream, after its buffer plays (`drain`) or at once.
    AudioClose {
        /// Play out what is buffered first.
        drain: bool,
    },
}

/// What happens when a track plays out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LoopMode {
    /// Go on to the next one.
    #[default]
    Off,
    /// Play it again.
    Track,
    /// Put it at the end of the queue.
    Queue,
}

/// How the bot's audio stream is encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioFormat {
    /// Opus packets, sent as they are.
    Opus,
    /// Signed 16-bit PCM the host encodes.
    Pcm {
        /// Hz.
        sample_rate: u32,
        /// 1 or 2.
        channels: u8,
    },
}

/// `audio.open`'s options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioOptions {
    /// The encoding.
    pub format: AudioFormat,
    /// `audio-low` below this, ms (20-2000; default 200).
    pub low_water_ms: Option<u32>,
    /// Shown as the current title while the stream plays.
    pub title: Option<String>,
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
    /// What happens when a track plays out.
    pub loop_mode: LoopMode,
    /// Media time of the current track sent to listeners, ms (0 when idle).
    pub position_ms: u64,
    /// The current track's length, ms, when known.
    pub duration_ms: Option<u64>,
    /// The members in the bot's voice channel (base64url ids, join order), the bot left out.
    pub participants: Vec<String>,
}

/// The answer to a voice call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceReply {
    /// Done.
    Done,
    /// A count: the queue's length (`Enqueue`), or ms buffered (`Push`, audio writes).
    Count(u32),
    /// A removed track's title (`Remove`).
    Title(Option<String>),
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
    /// The last track played out with nothing queued: the player is idle.
    QueueEnded,
    /// The audio stream's buffer fell below its low-water mark (ms still buffered).
    AudioLow(u32),
    /// The audio stream closed.
    AudioClosed,
}
