//! The bot's voice calls.

use std::sync::{Arc, PoisonError};

use zaun_bot_runtime::{
    LoopMode, VoiceOp, VoiceReply, VoiceSource, VoiceState, VoiceStatus, VoiceTrack,
};
use zaun_community_protocol::ids::ChannelId;
use zaun_voice::{
    AudioPlayerStatus, AudioResource, JoinConfig, TrustHost, VoiceOptions, VoiceSession,
};

use super::super::source::{self, Pushed};
use super::{Worker, refuse};

/// Tracks a bot may queue.
const QUEUE_MAX: usize = 100;

impl Worker {
    pub(super) fn op(&mut self, op: VoiceOp) -> Result<VoiceReply, String> {
        match op {
            VoiceOp::Join { channel } => self.join(&channel).map(|()| VoiceReply::Done),
            VoiceOp::Leave => {
                self.end_stay();
                Ok(VoiceReply::Done)
            }
            VoiceOp::Play(track) => {
                let resource = self.resource(track)?;
                self.direct = true;
                self.player.play(resource);
                Ok(VoiceReply::Done)
            }
            VoiceOp::Enqueue(track) => {
                if self.queued.len() >= QUEUE_MAX {
                    return Err(refuse("CONFLICT", Some("limit_reached")));
                }
                let title = track.title.clone();
                let resource = self.resource(track)?;
                self.queued.push_back(title);
                self.player.enqueue(resource);
                Ok(VoiceReply::Count(
                    u32::try_from(self.queued.len()).unwrap_or(u32::MAX),
                ))
            }
            VoiceOp::Skip => {
                self.player.skip();
                Ok(VoiceReply::Done)
            }
            VoiceOp::Stop => {
                self.player.stop();
                self.queued.clear();
                self.pushed = None;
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
            // Not carried out by this host yet: the bot falls back to 0.1.0 behaviour.
            _ => Err(refuse("UNSUPPORTED", None)),
        }
    }

    fn state(&self) -> VoiceState {
        VoiceState {
            channel: self.channel.map(|c| c.to_b64()),
            status: match self.player.status() {
                AudioPlayerStatus::Idle => VoiceStatus::Idle,
                AudioPlayerStatus::Playing => VoiceStatus::Playing,
                AudioPlayerStatus::Paused => VoiceStatus::Paused,
                AudioPlayerStatus::AutoPaused => VoiceStatus::AutoPaused,
            },
            current: self.current.clone().flatten(),
            queued: self.queued.iter().cloned().collect(),
            loop_mode: LoopMode::Off,
            position_ms: 0,
            duration_ms: None,
            participants: self.participants.iter().map(|m| m.to_b64()).collect(),
        }
    }

    /// The player's resource for `track`; only while in a voice channel.
    fn resource(&mut self, track: VoiceTrack) -> Result<AudioResource, String> {
        if self.channel.is_none() {
            return Err(refuse("CONFLICT", Some("not_in_voice")));
        }
        let r = match track.source {
            VoiceSource::Url(url) => {
                // http:// only for a local_network address; the fetch checks that.
                if !url.starts_with("https://") && !url.starts_with("http://") {
                    return Err(refuse("BAD_REQUEST", Some("url")));
                }
                source::url(url, Arc::clone(&self.setup.http), self.setup.caps.clone())
            }
            VoiceSource::Ogg(bytes) => source::ogg(bytes),
            VoiceSource::Stream => {
                let (resource, pushed) = Pushed::new();
                self.pushed = Some(pushed);
                resource
            }
        };
        Ok(match track.title {
            Some(t) => r.with_title(t),
            None => r,
        })
    }

    /// Joins `channel` as the bot (leaving another one first); returns once media can flow.
    fn join(&mut self, channel: &str) -> Result<(), String> {
        let channel =
            ChannelId::from_b64(channel).map_err(|_| refuse("BAD_REQUEST", Some("channel")))?;
        self.end_stay();
        let clock = Arc::clone(&self.setup.clock);
        let config = JoinConfig {
            member_key: self.setup.key.clone(),
            community: self.setup.community,
            channel,
            me: self.setup.me,
            // A music bot listens to nobody: incoming audio is never decrypted.
            options: VoiceOptions {
                self_deaf: true,
                allow_direct: self.setup.direct,
                ..VoiceOptions::default()
            },
            pins: Box::new(TrustHost::default()),
            wall: Box::new(move || clock.now_ms()),
        };
        let link: Arc<dyn zaun_voice::VoiceLink> = Arc::clone(&self.link) as _;
        let session = VoiceSession::join(link, config).map_err(|e| match e {
            // The engine's refusal is already an error object.
            zaun_voice::Error::Host(json) if json.starts_with('{') => json,
            // No TURN relay and `[bots] voice_direct` is off.
            zaun_voice::Error::Voice(text) if text.contains("no media relay") => {
                refuse("CONFLICT", Some("no_relay"))
            }
            other => refuse("INTERNAL", Some(&other.to_string())),
        })?;
        session.subscribe(&self.player);
        self.channel = Some(session.channel());
        self.participants = session.present_at_join().to_vec();
        *self.slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(session);
        Ok(())
    }
}
