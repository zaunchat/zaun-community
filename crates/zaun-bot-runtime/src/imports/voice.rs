//! `voice` (capability `voice`, ADR-0020): checked here, carried out by the host's voice
//! participant through [`HostLink::voice`](crate::HostLink::voice).

use crate::bindings::zaun::bot::types::HostError;
use crate::bindings::zaun::bot::voice::{
    self as wit, PlayerStatus as Status, Source, Track, VoiceEvent,
};
use crate::link::{host_error, not_granted, parse_error};
use crate::state::State;
use crate::voice::{VoiceNotice, VoiceOp, VoiceReply, VoiceSource, VoiceStatus, VoiceTrack};

/// Largest Ogg Opus bytes a bot hands over in one call.
const OGG_MAX: usize = 16 << 20;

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
    fn voice(&self, op: VoiceOp) -> Result<VoiceReply, HostError> {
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
}

fn count(r: Result<VoiceReply, HostError>) -> Result<u32, HostError> {
    match r? {
        VoiceReply::Count(n) => Ok(n),
        _ => Ok(0),
    }
}

impl wit::Host for State {
    fn join(&mut self, channel: String) -> Result<(), HostError> {
        self.voice(VoiceOp::Join { channel }).map(|_| ())
    }

    fn leave(&mut self) {
        self.voice_quiet(VoiceOp::Leave);
    }

    fn play(&mut self, t: Track) -> Result<(), HostError> {
        self.voice(VoiceOp::Play(track(t)?)).map(|_| ())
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
        let idle = wit::VoiceState {
            channel: None,
            status: Status::Idle,
            current: None,
            queued: Vec::new(),
        };
        let Ok(VoiceReply::State(s)) = self.voice(VoiceOp::State) else {
            return idle;
        };
        wit::VoiceState {
            channel: s.channel,
            status: match s.status {
                VoiceStatus::Idle => Status::Idle,
                VoiceStatus::Playing => Status::Playing,
                VoiceStatus::Paused => Status::Paused,
                VoiceStatus::AutoPaused => Status::AutoPaused,
            },
            current: s.current,
            queued: s.queued,
        }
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
    }
}
