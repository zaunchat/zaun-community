//! The bot's voice calls.

use std::sync::Arc;

use zaun_bot_runtime::{
    VoiceNotice, VoiceOp, VoiceReply, VoiceSource, VoiceState, VoiceStatus, VoiceTrack,
};
use zaun_community_protocol::ids::ChannelId;
use zaun_voice::{AudioPlayerStatus, AudioResource, SeekError, TrackEndReason};

use super::{Worker, refuse};
use crate::bots::voice::queue::{Entry, Next, Src};
use crate::bots::voice::source::{self, Pushed};

/// Highest volume, percent.
const VOLUME_MAX: u16 = 200;

fn count(n: usize) -> VoiceReply {
    VoiceReply::Count(u32::try_from(n).unwrap_or(u32::MAX))
}

/// A uniform number in `0..n` from the system's random source.
fn below(n: usize) -> usize {
    let mut b = [0u8; 8];
    if getrandom::fill(&mut b).is_err() || n == 0 {
        return 0;
    }
    let n = u64::try_from(n).unwrap_or(u64::MAX);
    usize::try_from(u64::from_le_bytes(b) % n).unwrap_or(0)
}

impl Worker {
    pub(super) fn op(&mut self, op: VoiceOp) -> Result<VoiceReply, String> {
        match op {
            VoiceOp::Join { channel } => self.join(&channel).map(|()| VoiceReply::Done),
            VoiceOp::Leave => {
                self.end_stay();
                Ok(VoiceReply::Done)
            }
            VoiceOp::Play(_) | VoiceOp::Skip | VoiceOp::Seek(_) if self.stream.is_some() => {
                // The bot's stream plays over the music: close it first.
                Err(refuse("CONFLICT", Some("invalid_state")))
            }
            VoiceOp::Play(track) => {
                let entry = self.entry(track)?;
                // It replaces the playing track.
                let replaced = self.queue.current.as_ref().map_or(0, |(_, e)| e.ogg_len());
                self.within_budget(replaced, &entry)?;
                self.start(entry).map(|()| VoiceReply::Done)
            }
            VoiceOp::Enqueue(track) => {
                let entry = self.entry(track)?;
                self.within_budget(0, &entry)?;
                if self.queue.current.is_none() && self.stream.is_none() {
                    // Nothing plays: it starts at once, and the queue stays empty.
                    return self.start(entry).map(|()| count(0));
                }
                let n = self
                    .queue
                    .push(entry)
                    .ok_or_else(|| refuse("CONFLICT", Some("limit_reached")))?;
                Ok(VoiceReply::Count(n))
            }
            VoiceOp::Skip => {
                self.skip();
                Ok(VoiceReply::Done)
            }
            VoiceOp::Stop => {
                self.queue.clear();
                self.queue.current = None;
                self.pushed = None;
                self.starting = None;
                self.skipped_last = None;
                self.player.stop();
                self.stream_closed(false);
                Ok(VoiceReply::Done)
            }
            VoiceOp::Pause => {
                self.player.pause();
                Ok(VoiceReply::Done)
            }
            VoiceOp::Resume => {
                self.player.unpause();
                Ok(VoiceReply::Done)
            }
            VoiceOp::Push(packets) => match &self.pushed {
                Some(p) => p
                    .push(packets)
                    .map(VoiceReply::Count)
                    .map_err(|c| refuse(c, None)),
                None => Err(refuse("CONFLICT", Some("invalid_state"))),
            },
            VoiceOp::EndStream => {
                self.pushed = None;
                Ok(VoiceReply::Done)
            }
            VoiceOp::State => Ok(VoiceReply::State(self.state())),
            VoiceOp::Remove(i) => self
                .queue
                .remove(i)
                .map(|e| VoiceReply::Title(e.title))
                .ok_or_else(|| refuse("NOT_FOUND", None)),
            VoiceOp::Move { from, to } => {
                if self.queue.move_to(from, to) {
                    Ok(VoiceReply::Done)
                } else {
                    Err(refuse("NOT_FOUND", None))
                }
            }
            VoiceOp::Shuffle => {
                self.queue.shuffle(below);
                Ok(VoiceReply::Done)
            }
            VoiceOp::ClearQueue => {
                self.queue.clear();
                Ok(VoiceReply::Done)
            }
            VoiceOp::SetLoop(mode) => {
                self.queue.mode = mode;
                Ok(VoiceReply::Done)
            }
            VoiceOp::Seek(ms) => {
                if self.queue.current.is_none() {
                    return Err(refuse("CONFLICT", Some("invalid_state")));
                }
                self.player
                    .seek(ms)
                    .map(|()| VoiceReply::Done)
                    .map_err(|e| match e {
                        SeekError::NothingPlays => refuse("CONFLICT", Some("invalid_state")),
                        SeekError::Unsupported => refuse("UNSUPPORTED", None),
                        SeekError::Failed(why) => refuse("INTERNAL", Some(&why)),
                    })
            }
            VoiceOp::SetVolume(p) if p > VOLUME_MAX => Err(refuse("BAD_REQUEST", Some("percent"))),
            VoiceOp::AudioOpen(o) => self.audio_open(o),
            VoiceOp::AudioOpus(packets) => self.audio_opus(packets),
            VoiceOp::AudioPcm(_) => self.audio_pcm(),
            VoiceOp::AudioBuffered => Ok(self.audio_buffered()),
            VoiceOp::AudioClear => self.audio_clear(),
            VoiceOp::AudioClose { drain } => Ok(self.audio_close(drain)),
            // Not carried out by this host yet: the bot falls back to 0.1.0 behaviour.
            _ => Err(refuse("UNSUPPORTED", None)),
        }
    }

    /// Ends the current track and moves the queue on now, by the loop rules, so a `state`
    /// in the same bot call already shows the next track (or idle). The player's `TrackEnd`
    /// for the skipped track still tells the bot `track-end`.
    fn skip(&mut self) {
        let Some(id) = self.queue.current.as_ref().map(|(id, _)| *id) else {
            self.player.skip();
            return;
        };
        match self.queue.ended(id, TrackEndReason::Skipped) {
            // `play` replaces the skipped track at once.
            Some(Next::Play(entry)) => {
                if let Err(e) = self.start(entry) {
                    self.notify(VoiceNotice::TrackError(e));
                }
            }
            Some(Next::Idle { queue_ended }) => {
                self.pushed = None;
                self.starting = None;
                self.player.skip();
                if queue_ended {
                    self.skipped_last = Some(id);
                }
            }
            None => self.player.skip(),
        }
    }

    fn state(&self) -> VoiceState {
        let status = match self.player.status() {
            _ if self.queue.current.is_none() && self.stream.is_none() => VoiceStatus::Idle,
            AudioPlayerStatus::Idle => VoiceStatus::Idle,
            AudioPlayerStatus::Playing => VoiceStatus::Playing,
            AudioPlayerStatus::Paused => VoiceStatus::Paused,
            AudioPlayerStatus::AutoPaused => VoiceStatus::AutoPaused,
        };
        VoiceState {
            channel: self.channel.map(|c| c.to_b64()),
            status,
            current: match &self.stream {
                Some((_, title)) => title.clone(),
                None => self
                    .queue
                    .current
                    .as_ref()
                    .and_then(|(_, e)| e.title.clone()),
            },
            queued: self.queue.titles(),
            loop_mode: self.queue.mode,
            position_ms: if status == VoiceStatus::Idle || self.starting.is_some() {
                0
            } else {
                self.player.position_ms()
            },
            duration_ms: if status == VoiceStatus::Idle || self.starting.is_some() {
                None
            } else {
                self.player.duration_ms()
            },
            participants: self.participants.iter().map(|m| m.to_b64()).collect(),
        }
    }

    /// `entry` fits the bot's Ogg budget once `freed` bytes are let go, else
    /// `CONFLICT{limit_reached}`.
    fn within_budget(&self, freed: usize, entry: &Entry) -> Result<(), String> {
        let held = self.queue.ogg_bytes().saturating_sub(freed);
        if held.saturating_add(entry.ogg_len()) > self.setup.ogg_budget {
            return Err(refuse("CONFLICT", Some("limit_reached")));
        }
        Ok(())
    }

    /// The track as a queue entry; only while in a voice channel.
    fn entry(&self, track: VoiceTrack) -> Result<Entry, String> {
        if self.channel.is_none() {
            return Err(refuse("CONFLICT", Some("not_in_voice")));
        }
        let src = match track.source {
            // http:// only for a local_network address; the fetch checks that.
            VoiceSource::Url(url) if url.starts_with("https://") || url.starts_with("http://") => {
                Src::Url(url)
            }
            VoiceSource::Url(_) => return Err(refuse("BAD_REQUEST", Some("url"))),
            VoiceSource::Ogg(bytes) => Src::Ogg(Arc::new(bytes)),
            VoiceSource::Stream => Src::Stream,
        };
        Ok(Entry {
            src,
            title: track.title,
        })
    }

    /// Plays `entry` now, replacing the current track (the queue stays).
    pub(super) fn start(&mut self, entry: Entry) -> Result<(), String> {
        let r = match &entry.src {
            Src::Url(url) => source::url(
                url.clone(),
                Arc::clone(&self.setup.http),
                self.setup.caps.clone(),
            ),
            Src::Ogg(bytes) => source::ogg(Arc::clone(bytes)),
            Src::Stream => {
                let (resource, pushed) = Pushed::new();
                self.pushed = Some(pushed);
                resource
            }
        };
        let r: AudioResource = match &entry.title {
            Some(t) => r.with_title(t.clone()),
            None => r,
        };
        self.queue.current = Some((r.id(), entry));
        self.starting = Some(r.id());
        // A new track: the queue no longer ended with a skipped one.
        self.skipped_last = None;
        self.player.play(r);
        Ok(())
    }

    /// Joins `channel` as the bot (leaving another one first); returns once media can flow.
    fn join(&mut self, channel: &str) -> Result<(), String> {
        let channel =
            ChannelId::from_b64(channel).map_err(|_| refuse("BAD_REQUEST", Some("channel")))?;
        self.end_stay();
        self.connect(channel).map_err(|e| match e {
            // The engine's refusal is already an error object.
            zaun_voice::Error::Host(json) if json.starts_with('{') => json,
            // No TURN relay and `[bots] voice_direct` is off.
            zaun_voice::Error::Voice(text) if text.contains("no media relay") => {
                refuse("CONFLICT", Some("no_relay"))
            }
            other => refuse("INTERNAL", Some(&other.to_string())),
        })
    }
}
