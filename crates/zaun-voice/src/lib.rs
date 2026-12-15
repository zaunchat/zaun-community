//! A Zaun voice participant (specification §8.12, ADR-0018): an end-to-end encrypted mesh of
//! WebRTC connections, one per other participant, over any transport to the host, and an
//! Opus [`AudioPlayer`] that keeps real time.
//!
//! The host relays signalling and keys and never sees media. Every frame is sealed with
//! SFrame under a key that only reaches the other participants inside X-Wing (post-quantum
//! hybrid) wrappings, signed with this member's key; WebRTC's own DTLS-SRTP runs underneath.
//! Media is relayed through the host's TURN server by default.
//!
//! A voice channel has an Opus bitrate (specification §8.12) that every participant encodes
//! its audio at; [`VoiceSession::bitrate`] follows it. Nothing here encodes or transcodes:
//! the session and the player send the Opus packets they are given, as they are (a hosted
//! bot's are read from files or streams, and the host never starts an encoder for a bot), so
//! whoever makes the packets picks their bitrate.
//!
//! This is zaun-client's voice core (str0m, sans-IO, on our own threads) with its transport
//! made a trait, [`VoiceLink`], so the same code runs in a member's client over SimpleX and,
//! for hosted bots (ADR-0020), inside `zaun-host` over the bot's in-process connection.
//!
//! ```text
//! let session = VoiceSession::join(link, JoinConfig { .. })?;   // voice.join, keys, media
//! loop { session.host_event(&event); }                           // voice.* events from the host
//! let player = AudioPlayer::new()?;
//! session.subscribe(&player);
//! player.play(AudioResource::ogg(reader));                       // Ogg Opus, no transcoding
//! ```

mod error;
mod keys;
mod media;
mod ogg;
mod pins;
mod player;
mod policy;
mod prelude;
mod relay;
mod session;
mod signal;
mod stay;
mod track;
mod webm;
mod worker;

pub use error::{Error, Result};
pub use ogg::packet_samples;
pub use pins::{KeyHash, Pins, Seen, TrustHost, key_hash};
pub use player::{
    AudioPlayer, AudioPlayerEvent, AudioPlayerStatus, AudioResource, LATE, OPUS_PACKET_MAX,
    TrackEndReason,
};
pub use session::{JoinConfig, VoiceLink, VoiceOptions, VoiceSession};
pub use stay::VoiceEvent;
pub use track::{RangeSource, SeekError};
