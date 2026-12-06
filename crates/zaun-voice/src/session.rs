//! One stay in a voice channel over a [`VoiceLink`].

mod join;

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender};
use zaun_community_protocol::command::voice::{Join, Joined, Keys, KeysRequest, Signal, Update};
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::event::Event as Catalogue;
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId, VoiceSessionId};

use crate::error::Result;
use crate::media::Input;
use crate::ogg;
use crate::pins::Pins;
use crate::player::{self, AudioPlayer};
use crate::stay::VoiceEvent;

/// How a stay talks to its host: the member's (or bot's) connection. Calls may block until
/// the host answers; they are made from the stay's own threads, never the media thread.
pub trait VoiceLink: Send + Sync + 'static {
    /// `voice.join` in the join's channel.
    ///
    /// # Errors
    /// The host's refusal, as text.
    fn join(&self, body: Join) -> std::result::Result<Joined, String>;
    /// `voice.signal`.
    ///
    /// # Errors
    /// The host's refusal.
    fn signal(&self, body: Signal) -> std::result::Result<(), String>;
    /// `voice.keys`.
    ///
    /// # Errors
    /// The host's refusal.
    fn keys(&self, body: Keys) -> std::result::Result<(), String>;
    /// `voice.keys.request`: ask a participant to send its keys again.
    ///
    /// # Errors
    /// The host's refusal.
    fn keys_request(&self, body: KeysRequest) -> std::result::Result<(), String>;
    /// `voice.update`.
    ///
    /// # Errors
    /// The host's refusal.
    fn update(&self, body: Update) -> std::result::Result<(), String>;
    /// `voice.leave` (best effort).
    fn leave(&self);
}

/// How a voice session connects. By default media goes through the host's TURN relay.
#[derive(Debug, Clone, Default)]
pub struct VoiceOptions {
    /// Also offer peers a direct path, when the host allows it.
    pub allow_direct: bool,
    /// The address the socket binds to; `None` takes the one that reaches the relay.
    pub host_ip: Option<IpAddr>,
    /// Join muted.
    pub self_mute: bool,
    /// Join deafened: incoming audio is dropped, peers wrap this stay none of their keys, and
    /// keys that reach it anyway are not installed.
    pub self_deaf: bool,
    /// Never listen: join deafened and stay so whatever [`VoiceSession::set_self`] says. A
    /// hosted bot's stay runs inside the host, which must never hold members' media keys
    /// (ADR-0020).
    pub never_listen: bool,
    /// Extra certificate authorities (DER) for `turns:` relays.
    pub turn_tls_roots: Vec<Vec<u8>>,
    /// End the stay ([`VoiceEvent::Ended`] without a reason) once every participant it
    /// reached has been unreachable this long, so the application can join again. A TURN
    /// server that restarts forgets the allocation silently, and the stay would only learn
    /// at the next refresh, up to half an hour later. A participant never reached, or an
    /// empty channel, does not count. `None` (the default) never ends the stay for this:
    /// one participant's network failing looks the same.
    pub end_when_stranded: Option<Duration>,
    /// The peers' candidate addresses a direct path may try; `None` tries all of them. A
    /// stay that runs inside a server (a hosted bot's) passes a check for public addresses, so
    /// a peer cannot make the server probe its own network. Paths through the relay are the
    /// TURN server's to police.
    pub direct_peers: Option<fn(IpAddr) -> bool>,
    /// Rewrites this stay's SDP offers and answers before they are sealed. Tests only: the
    /// host cannot read signals, so a test that stands in for a browser's SDP does it here.
    #[doc(hidden)]
    pub rewrite_sdp: Option<fn(String) -> String>,
}

/// What a stay needs besides its link.
pub struct JoinConfig {
    /// The member's signing key: key packages and sender keys are signed with it.
    pub member_key: SecretKey,
    /// The community.
    pub community: CommunityId,
    /// The voice channel.
    pub channel: ChannelId,
    /// This member.
    pub me: MemberId,
    /// Connection choices.
    pub options: VoiceOptions,
    /// How peers' member keys are trusted.
    pub pins: Box<dyn Pins>,
    /// Wall time in ms (key packages are stamped with it).
    pub wall: Box<dyn Fn() -> u64 + Send>,
}

impl std::fmt::Debug for JoinConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JoinConfig")
            .field("community", &self.community)
            .field("channel", &self.channel)
            .field("me", &self.me)
            .finish_non_exhaustive()
    }
}

/// One stay in a voice channel. Dropping it leaves the channel.
pub struct VoiceSession {
    community: CommunityId,
    channel: ChannelId,
    session: VoiceSessionId,
    input: Sender<Input>,
    events: Receiver<VoiceEvent>,
    can_send: Arc<AtomicBool>,
    refused: Arc<AtomicU64>,
    link: Arc<dyn VoiceLink>,
    threads: Vec<JoinHandle<()>>,
    /// Who was in the channel when this stay joined, oldest first, this member left out.
    present: Vec<MemberId>,
    left: bool,
    /// The others in the channel, by stay, as the host last said.
    roster: Mutex<BTreeMap<VoiceSessionId, MemberId>>,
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

    /// Hands the stay a host event. Returns whether it was the stay's alone (`voice.signal`,
    /// `voice.keys`, `voice.keys.request`), so nothing else needs it. Another channel's `voice.joined`,
    /// `voice.updated` and `voice.left` (its viewers hear them too) are not the stay's.
    pub fn host_event(&self, event: &Catalogue) -> bool {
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
