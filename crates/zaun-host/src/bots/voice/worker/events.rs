//! The stay's and the player's events, and how a stay ends.

use std::sync::PoisonError;

use zaun_bot_runtime::VoiceNotice;
use zaun_voice::{AudioPlayerEvent, VoiceEvent};

use super::Worker;
use crate::bots::voice::queue::{Next, Queue};

impl Worker {
    pub(super) fn stay_event(&mut self, e: VoiceEvent) {
        match e {
            VoiceEvent::Joined(p) if p.member_id != self.setup.me => {
                if !self.participants.contains(&p.member_id) {
                    self.participants.push(p.member_id);
                }
                self.notify(VoiceNotice::MemberJoined(p.member_id.to_b64()));
            }
            // The list no longer holds the member when the bot hears it left.
            VoiceEvent::Left { member, .. } if member != self.setup.me => {
                self.participants.retain(|m| *m != member);
                self.notify(VoiceNotice::MemberLeft(member.to_b64()));
            }
            VoiceEvent::Ended { reason, moved_to } => self.stay_ended(reason, moved_to),
            _ => {}
        }
    }

    pub(super) fn player_event(&mut self, e: AudioPlayerEvent) {
        match e {
            // The bot's stream is not a track: it hears audio-closed instead.
            AudioPlayerEvent::TrackStart { id, .. } | AudioPlayerEvent::TrackEnd { id, .. }
                if self.stream_id() == Some(id) || self.last_stream == Some(id) =>
            {
                if matches!(e, AudioPlayerEvent::TrackEnd { .. }) {
                    self.stream_closed(true);
                }
            }
            AudioPlayerEvent::TrackStart { title, id } => {
                if self.starting == Some(id) {
                    self.starting = None;
                }
                self.notify(VoiceNotice::TrackStart(title));
            }
            AudioPlayerEvent::TrackEnd { title, id, reason } => {
                self.notify(VoiceNotice::TrackEnd(title));
                if self.skipped_last == Some(id) {
                    self.skipped_last = None;
                    self.notify(VoiceNotice::QueueEnded);
                }
                match self.queue.ended(id, reason) {
                    Some(Next::Play(entry)) => {
                        if let Err(e) = self.start(entry) {
                            self.notify(VoiceNotice::TrackError(e));
                        }
                    }
                    Some(Next::Idle { queue_ended }) => {
                        self.pushed = None;
                        if queue_ended {
                            self.notify(VoiceNotice::QueueEnded);
                        }
                    }
                    None => {}
                }
            }
            AudioPlayerEvent::Error { error, .. } => self.notify(VoiceNotice::TrackError(error)),
            AudioPlayerEvent::StateChange { .. } => {}
        }
    }

    pub(super) fn stream_id(&self) -> Option<u64> {
        self.stream.as_ref().map(|(s, _)| s.id)
    }

    /// The stream ended: `audio-closed`, once. With `go_on`, the queue plays again if the
    /// stream had nothing parked under it.
    pub(super) fn stream_closed(&mut self, go_on: bool) {
        let Some((s, _)) = self.stream.take() else {
            return;
        };
        self.last_stream = Some(s.id);
        self.notify(VoiceNotice::AudioClosed);
        if go_on
            && self.queue.current.is_none()
            && let Some(next) = self.queue.next()
            && let Err(e) = self.start(next)
        {
            self.notify(VoiceNotice::TrackError(e));
        }
    }

    /// Leaves the channel (if in one) and stops playing.
    pub(super) fn end_stay(&mut self) {
        let session = self
            .slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(s) = session {
            s.unsubscribe(&self.player);
            s.leave();
        }
        self.player.stop();
        self.stream_closed(false);
        self.queue = Queue::default();
        self.pushed = None;
        self.starting = None;
        self.skipped_last = None;
        self.channel = None;
        self.participants.clear();
        self.recovery.cancel();
    }
}
