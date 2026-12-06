//! Playback behind the calls: skipping, the state report, queue entries within budget,
//! starting a track and joining a channel.

use std::sync::Arc;

use zaun_bot_runtime::{VoiceNotice, VoiceSource, VoiceState, VoiceStatus, VoiceTrack};
use zaun_community_protocol::ids::ChannelId;
use zaun_voice::{AudioPlayerStatus, AudioResource, TrackEndReason};

use super::{Worker, refuse};
use crate::bots::voice::queue::{Entry, Next, Src};
use crate::bots::voice::source::{self, Pushed};

impl Worker {
    /// Ends the current track and moves the queue on now, by the loop rules, so a `state`
    /// in the same bot call already shows the next track (or idle). The player's `TrackEnd`
    /// for the skipped track still tells the bot `track-end`.
    pub(super) fn skip(&mut self) {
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

    pub(super) fn state(&self) -> VoiceState {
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
    pub(super) fn within_budget(&self, freed: usize, entry: &Entry) -> Result<(), String> {
        let held = self.queue.ogg_bytes().saturating_sub(freed);
        if held.saturating_add(entry.ogg_len()) > self.setup.ogg_budget {
            return Err(refuse("CONFLICT", Some("limit_reached")));
        }
        Ok(())
    }

    /// The track as a queue entry; only while in a voice channel.
    pub(super) fn entry(&self, track: VoiceTrack) -> Result<Entry, String> {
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
    pub(super) fn join(&mut self, channel: &str) -> Result<(), String> {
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
