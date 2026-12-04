//! `audio` (capability `voice`): the bot's own audio stream, carried out by the host's voice
//! participant like the player's calls.

use crate::bindings::zaun::bot::audio::{self as wit, AudioFormat as WitFormat, StreamOptions};
use crate::bindings::zaun::bot::types::HostError;
use crate::state::State;
use crate::voice::{AudioFormat, AudioOptions, VoiceOp, VoiceReply};

use super::voice::count;

impl wit::Host for State {
    fn open(&mut self, options: StreamOptions) -> Result<(), HostError> {
        let format = match options.format {
            WitFormat::Opus => AudioFormat::Opus,
            WitFormat::Pcm(p) => AudioFormat::Pcm {
                sample_rate: p.sample_rate,
                channels: p.channels,
            },
        };
        self.voice(VoiceOp::AudioOpen(AudioOptions {
            format,
            low_water_ms: options.low_water_ms,
            title: options.title,
        }))
        .map(|_| ())
    }

    fn write_opus(&mut self, packets: Vec<Vec<u8>>) -> Result<u32, HostError> {
        count(self.voice(VoiceOp::AudioOpus(packets)))
    }

    fn write_pcm(&mut self, samples: Vec<i16>) -> Result<u32, HostError> {
        count(self.voice(VoiceOp::AudioPcm(samples)))
    }

    fn buffered_ms(&mut self) -> u32 {
        match self.voice(VoiceOp::AudioBuffered) {
            Ok(VoiceReply::Count(n)) => n,
            _ => 0,
        }
    }

    fn clear(&mut self) -> Result<(), HostError> {
        self.voice(VoiceOp::AudioClear).map(|_| ())
    }

    fn close(&mut self, drain: bool) {
        let _ = self.voice(VoiceOp::AudioClose { drain });
    }
}
