//! [`VoiceSession`]: a joined voice channel, until it is dropped.

use crate::prelude::*;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender};
use zaun_community_protocol::command::voice::Update;
use zaun_community_protocol::event::Event as Catalogue;

use super::link::VoiceLink;
use crate::error::Result;
use crate::media::Input;
use crate::player::AudioPlayer;
use crate::{ogg, player};

/// One stay in a voice channel. Dropping it leaves the channel.
pub struct VoiceSession {
    pub(super) community: CommunityId,
    pub(super) channel: ChannelId,
    pub(super) session: VoiceSessionId,
    pub(super) input: Sender<Input>,
    pub(super) events: Receiver<VoiceEvent>,
    pub(super) can_send: Arc<AtomicBool>,
    pub(super) refused: Arc<AtomicU64>,
    pub(super) link: Arc<dyn VoiceLink>,
    pub(super) threads: Vec<JoinHandle<()>>,
    /// Who was in the channel when this stay joined, oldest first, this member left out.
    pub(super) present: Vec<MemberId>,
    pub(super) left: bool,
    /// The others in the channel, by stay, as the host last said.
    pub(super) roster: Mutex<BTreeMap<VoiceSessionId, MemberId>>,
    /// The channel's Opus bitrate, bits per second, as the host last said.
    pub(super) bitrate: AtomicU32,
}

impl std::fmt::Debug for VoiceSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VoiceSession")
            .field("community", &self.community)
            .field("channel", &self.channel)
            .field("session", &self.session)
            .finish_non_exhaustive()
    }
}

impl VoiceSession {
    /// The community.
    #[must_use]
    pub const fn community(&self) -> CommunityId {
        self.community
    }

    /// The voice channel.
    #[must_use]
    pub const fn channel(&self) -> ChannelId {
        self.channel
    }

    /// Who was in the channel when this stay joined, oldest first, this member left out;
    /// later arrivals and departures come as [`VoiceEvent`]s.
    #[must_use]
    pub fn present_at_join(&self) -> &[MemberId] {
        &self.present
    }

    /// This stay's voice session, as the host named it.
    #[must_use]
    pub const fn voice_session(&self) -> VoiceSessionId {
        self.session
    }

    /// The channel's Opus bitrate in bits per second (specification §8.12): what `voice.join`
    /// said, then each `channel.updated` of this channel handed to
    /// [`host_event`](Self::host_event). Every participant encodes its audio at it.
    ///
    /// This crate never encodes: [`send_audio`](Self::send_audio) and the [`AudioPlayer`]
    /// send the Opus packets they are given as they are, and a host never starts an encoder
    /// for a bot. Whoever makes the packets encodes them at this bitrate.
    #[must_use]
    pub fn bitrate(&self) -> u32 {
        self.bitrate.load(Ordering::Relaxed)
    }

    /// Hands the stay a host event. Returns whether it was the stay's alone (`voice.signal`,
    /// `voice.keys`, `voice.keys.request`), so nothing else needs it. This channel's
    /// `channel.updated` sets [`bitrate`](Self::bitrate), and is not the stay's alone. Another channel's `voice.joined`,
    /// `voice.updated` and `voice.left` (its viewers hear them too) are not the stay's.
    pub fn host_event(&self, event: &Catalogue) -> bool {
        if let Catalogue::ChannelUpdated(c) = event
            && c.channel_id == self.channel
            && let Some(bps) = c.bitrate
        {
            self.bitrate.store(bps, Ordering::Relaxed);
        }
        let channel = match event {
            Catalogue::VoiceJoined(j) => Some(j.channel_id),
            Catalogue::VoiceUpdated(u) => Some(u.channel_id),
            Catalogue::VoiceLeft(l) => Some(l.channel_id),
            _ => None,
        };
        if channel.is_some_and(|c| c != self.channel) {
            return false;
        }
        self.track(event);
        let input = match event {
            Catalogue::VoiceJoined(j) => Input::Joined(j.participant.clone()),
            Catalogue::VoiceUpdated(u) => Input::Updated(u.participant.clone()),
            Catalogue::VoiceLeft(l) => Input::Left(*l),
            Catalogue::VoiceSignal(s) => Input::Signal(s.clone()),
            Catalogue::VoiceKeys(k) => Input::Keys(k.clone()),
            Catalogue::VoiceKeysRequest(r) => Input::KeysRequest(*r),
            _ => return false,
        };
        let private = matches!(
            input,
            Input::Signal(_) | Input::Keys(_) | Input::KeysRequest(_)
        );
        let _ = self.input.send(input);
        private
    }

    /// The other members in the channel, as the host last said (this stay's join and the
    /// `voice.joined` and `voice.left` events handed to it since).
    #[must_use]
    pub fn members(&self) -> Vec<MemberId> {
        let roster = self.roster.lock().unwrap_or_else(PoisonError::into_inner);
        let mut members: Vec<MemberId> = roster.values().copied().collect();
        members.sort_unstable();
        members.dedup();
        members
    }

    fn track(&self, event: &Catalogue) {
        let mut roster = self.roster.lock().unwrap_or_else(PoisonError::into_inner);
        match event {
            Catalogue::VoiceJoined(j) if j.participant.voice_session != self.session => {
                roster.insert(j.participant.voice_session, j.participant.member_id);
            }
            Catalogue::VoiceLeft(l) => {
                roster.remove(&l.voice_session);
            }
            _ => {}
        }
    }

    /// The host connection is gone: the stay ends.
    pub fn host_gone(&self) {
        let _ = self.input.send(Input::HostGone);
    }

    /// Sends one Opus packet now; the caller keeps the time.
    pub fn send_audio(&self, frame: &[u8]) {
        if self.can_send.load(Ordering::Relaxed) {
            let samples = ogg::packet_samples(frame).unwrap_or(960);
            let _ = self.input.send(Input::Audio {
                frame: frame.to_vec(),
                samples,
            });
        }
    }

    /// Sends what `player` plays, instead of any player subscribed before.
    pub fn subscribe(&self, player: &AudioPlayer) {
        player.subscribe(player::Sink {
            session: self.session,
            input: self.input.clone(),
            can_send: Arc::clone(&self.can_send),
        });
    }

    /// Stops sending what `player` plays.
    pub fn unsubscribe(&self, player: &AudioPlayer) {
        player.unsubscribe(self.session);
    }

    /// Frames from participants that did not open.
    #[must_use]
    pub fn frames_refused(&self) -> u64 {
        self.refused.load(Ordering::Relaxed)
    }

    /// Whether frames are sent now (not muted, allowed to speak).
    #[must_use]
    pub fn can_send(&self) -> bool {
        self.can_send.load(Ordering::Relaxed)
    }

    /// The next event, or `None` within `timeout` or after the session ended.
    #[must_use]
    pub fn next_event(&self, timeout: Duration) -> Option<VoiceEvent> {
        self.events.recv_timeout(timeout).ok()
    }

    /// The event queue itself, to `select!` on with other channels.
    #[must_use]
    pub fn event_receiver(&self) -> Receiver<VoiceEvent> {
        self.events.clone()
    }

    /// Mutes or deafens this member (`voice.update`).
    ///
    /// # Errors
    /// The host refused.
    pub fn set_self(&self, mute: Option<bool>, deaf: Option<bool>) -> Result<()> {
        let body = Update {
            self_mute: mute,
            self_deaf: deaf,
            ..Update::default()
        };
        // Undeafened before the host hears it: peers rekey for this stay once it announces
        // the change, and keys that came while the stay was still deafened would be dropped.
        // (Refused, the host still lists it deafened, so no peer wraps it anything.)
        if deaf == Some(false) {
            let _ = self.input.send(Input::SetSelf {
                mute: None,
                deaf: Some(false),
            });
        }
        self.link.update(body).map_err(crate::Error::Host)?;
        let _ = self.input.send(Input::SetSelf { mute, deaf });
        Ok(())
    }

    /// Leaves the channel and closes every media connection.
    pub fn leave(mut self) {
        self.left = true;
        self.stop();
        self.link.leave();
    }

    fn stop(&mut self) {
        let _ = self.input.send(Input::Stop);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for VoiceSession {
    fn drop(&mut self) {
        if !self.left {
            self.stop();
            self.link.leave();
        }
    }
}
