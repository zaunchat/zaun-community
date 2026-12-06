//! The bot's `audio` calls: its own Opus stream over its music (see [`AudioStream`]).

use zaun_bot_runtime::{AudioFormat, AudioOptions, VoiceNotice, VoiceReply};

use super::{Worker, refuse};
use crate::bots::voice::stream::{AudioStream, Refusal};

/// Opus's own sample rates (nothing is resampled).
const RATES: [u32; 5] = [8_000, 12_000, 16_000, 24_000, 48_000];

fn refused((code, retry): Refusal) -> String {
    match retry {
        Some(ms) => serde_json::json!({ "code": code, "retry_after_ms": ms }).to_string(),
        None => refuse(code, None),
    }
}

impl Worker {
    pub(super) fn audio_open(&mut self, o: AudioOptions) -> Result<VoiceReply, String> {
        if let AudioFormat::Pcm {
            sample_rate,
            channels,
        } = o.format
            && (!RATES.contains(&sample_rate) || !(1..=2).contains(&channels))
        {
            return Err(refuse("BAD_REQUEST", Some("format")));
        }
        let low = o.low_water_ms.unwrap_or(200);
        if !(20..=2_000).contains(&low) {
            return Err(refuse("BAD_REQUEST", Some("low_water_ms")));
        }
        if self.channel.is_none() {
            return Err(refuse("CONFLICT", Some("not_in_voice")));
        }
        if self.stream.is_some() {
            return Err(refuse("CONFLICT", Some("invalid_state")));
        }
        if matches!(o.format, AudioFormat::Pcm { .. }) {
            // PCM needs an Opus encoder, which this host does not have.
            return Err(refuse("UNSUPPORTED", None));
        }
        let (tx, bot) = (self.setup.notices.clone(), self.setup.bot);
        let notice = Box::new(move |ms| {
            let _ = tx.try_send((bot, VoiceNotice::AudioLow(ms)));
        });
        let (stream, resource) = AudioStream::open(low, o.title.clone(), notice);
        self.stream = Some((stream, o.title));
        self.player.interject(resource);
        Ok(VoiceReply::Done)
    }

    pub(super) fn audio_opus(&self, packets: Vec<Vec<u8>>) -> Result<VoiceReply, String> {
        let (s, _) = self
            .stream
            .as_ref()
            .ok_or_else(|| refuse("CONFLICT", Some("invalid_state")))?;
        s.write(packets).map(VoiceReply::Count).map_err(refused)
    }

    /// PCM streams cannot be opened here, so every PCM write is out of place.
    pub(super) fn audio_pcm(&self) -> Result<VoiceReply, String> {
        Err(refuse("CONFLICT", Some("invalid_state")))
    }

    pub(super) fn audio_buffered(&self) -> VoiceReply {
        VoiceReply::Count(self.stream.as_ref().map_or(0, |(s, _)| s.buffered_ms()))
    }

    pub(super) fn audio_clear(&self) -> Result<VoiceReply, String> {
        let (s, _) = self
            .stream
            .as_ref()
            .ok_or_else(|| refuse("CONFLICT", Some("invalid_state")))?;
        s.clear();
        Ok(VoiceReply::Done)
    }

    /// Ends the stream; `audio-closed` follows when the player is done with it.
    pub(super) fn audio_close(&mut self, drain: bool) -> VoiceReply {
        if let Some((s, _)) = self.stream.as_mut() {
            s.close(drain);
        }
        VoiceReply::Done
    }
}
