//! `voice` (capability `voice`, ADR-0020): checked here, carried out by the host's voice
//! participant through [`HostLink::voice`](crate::HostLink::voice).

use crate::bindings::zaun::bot::types::HostError;
use crate::bindings::zaun::bot::voice::{
    self as wit, LoopMode as WitLoop, PlayerStatus as Status, Source, Track, VoiceEvent,
};
use crate::link::{host_error, not_granted, parse_error};
use crate::state::State;
use crate::voice::{
    LoopMode, VoiceNotice, VoiceOp, VoiceReply, VoiceSource, VoiceState, VoiceStatus, VoiceTrack,
};

/// Largest Ogg Opus bytes a bot hands over in one call.
const OGG_MAX: usize = 16 << 20;
/// Highest volume, percent.
const VOLUME_MAX: u16 = 200;

fn track(t: Track) -> Result<VoiceTrack, HostError> {
    let source = match t.source {
        Source::Url(u) => VoiceSource::Url(u),
        Source::Ogg(bytes) if bytes.len() > OGG_MAX => {
            return Err(host_error("PAYLOAD_TOO_LARGE", Some("ogg")));
        }
        Source::Ogg(bytes) => VoiceSource::Ogg(bytes),
        Source::Pushed => VoiceSource::Stream,
    };
    Ok(VoiceTrack {
        source,
        title: t.title,
    })
}

impl State {
    pub(crate) fn voice(&self, op: VoiceOp) -> Result<VoiceReply, HostError> {
        if !self.grants.capabilities.voice {
            return Err(not_granted("voice"));
        }
        let start = crate::clock::now();
        let r = self.link.voice(op).map_err(|e| parse_error(&e));
        self.waited_since(start);
        r
    }

    /// Fire and forget: these calls have no result.
    fn voice_quiet(&self, op: VoiceOp) {
        let _ = self.voice(op);
    }

    /// Where the bot is and what it plays (idle when unknown).
    pub(crate) fn voice_state(&self) -> VoiceState {
        match self.voice(VoiceOp::State) {
            Ok(VoiceReply::State(s)) => s,
            _ => VoiceState {
                channel: None,
                status: VoiceStatus::Idle,
                current: None,
                queued: Vec::new(),
                loop_mode: LoopMode::Off,
                position_ms: 0,
                duration_ms: None,
                participants: Vec::new(),
            },
        }
    }
}

pub(crate) fn count(r: Result<VoiceReply, HostError>) -> Result<u32, HostError> {
    match r? {
        VoiceReply::Count(n) => Ok(n),
        _ => Ok(0),
    }
}

fn done(r: Result<VoiceReply, HostError>) -> Result<(), HostError> {
    r.map(|_| ())
}

fn status(s: VoiceStatus) -> Status {
    match s {
        VoiceStatus::Idle => Status::Idle,
        VoiceStatus::Playing => Status::Playing,
        VoiceStatus::Paused => Status::Paused,
        VoiceStatus::AutoPaused => Status::AutoPaused,
    }
}

impl wit::Host for State {
    fn join(&mut self, channel: String) -> Result<(), HostError> {
        done(self.voice(VoiceOp::Join { channel }))
    }

    fn leave(&mut self) {
        self.voice_quiet(VoiceOp::Leave);
    }

    fn play(&mut self, t: Track) -> Result<(), HostError> {
        done(self.voice(VoiceOp::Play(track(t)?)))
    }

    fn enqueue(&mut self, t: Track) -> Result<u32, HostError> {
        count(self.voice(VoiceOp::Enqueue(track(t)?)))
    }

    fn skip(&mut self) {
        self.voice_quiet(VoiceOp::Skip);
    }

    fn stop(&mut self) {
        self.voice_quiet(VoiceOp::Stop);
    }

    fn pause(&mut self) {
        self.voice_quiet(VoiceOp::Pause);
    }

    fn resume(&mut self) {
        self.voice_quiet(VoiceOp::Resume);
    }

    fn push(&mut self, packets: Vec<Vec<u8>>) -> Result<u32, HostError> {
        count(self.voice(VoiceOp::Push(packets)))
    }

    fn end_stream(&mut self) {
        self.voice_quiet(VoiceOp::EndStream);
    }

    fn state(&mut self) -> wit::VoiceState {
        let s = self.voice_state();
        wit::VoiceState {
            channel: s.channel,
            status: status(s.status),
            current: s.current,
            queued: s.queued,
            loop_mode: match s.loop_mode {
                LoopMode::Off => WitLoop::Off,
                LoopMode::Track => WitLoop::Track,
                LoopMode::Queue => WitLoop::Queue,
            },
            position_ms: s.position_ms,
            duration_ms: s.duration_ms,
            participants: s.participants,
        }
    }

    fn remove(&mut self, index: u32) -> Result<Option<String>, HostError> {
        match self.voice(VoiceOp::Remove(index))? {
            VoiceReply::Title(t) => Ok(t),
            _ => Ok(None),
        }
    }

    fn move_(&mut self, from: u32, to: u32) -> Result<(), HostError> {
        done(self.voice(VoiceOp::Move { from, to }))
    }

    fn shuffle(&mut self) -> Result<(), HostError> {
        done(self.voice(VoiceOp::Shuffle))
    }

    fn clear_queue(&mut self) -> Result<(), HostError> {
        done(self.voice(VoiceOp::ClearQueue))
    }

    fn set_loop(&mut self, mode: WitLoop) -> Result<(), HostError> {
        let mode = match mode {
            WitLoop::Off => LoopMode::Off,
            WitLoop::Track => LoopMode::Track,
            WitLoop::Queue => LoopMode::Queue,
        };
        done(self.voice(VoiceOp::SetLoop(mode)))
    }

    fn seek(&mut self, ms: u64) -> Result<(), HostError> {
        done(self.voice(VoiceOp::Seek(ms)))
    }

    fn set_volume(&mut self, percent: u16) -> Result<(), HostError> {
        if percent > VOLUME_MAX {
            return Err(host_error("BAD_REQUEST", Some("percent")));
        }
        done(self.voice(VoiceOp::SetVolume(percent)))
    }
}

/// A notice as the guest's `voice-event`.
pub(crate) fn voice_event(n: &VoiceNotice) -> VoiceEvent {
    match n.clone() {
        VoiceNotice::TrackStart(t) => VoiceEvent::TrackStart(t),
        VoiceNotice::TrackEnd(t) => VoiceEvent::TrackEnd(t),
        VoiceNotice::TrackError(e) => VoiceEvent::TrackError(e),
        VoiceNotice::MemberJoined(m) => VoiceEvent::MemberJoined(m),
        VoiceNotice::MemberLeft(m) => VoiceEvent::MemberLeft(m),
        VoiceNotice::Ended(r) => VoiceEvent::Ended(r),
        VoiceNotice::QueueEnded => VoiceEvent::QueueEnded,
        VoiceNotice::AudioLow(ms) => VoiceEvent::AudioLow(ms),
        VoiceNotice::AudioClosed => VoiceEvent::AudioClosed,
    }
}
