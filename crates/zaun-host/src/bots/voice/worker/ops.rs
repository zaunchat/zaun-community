//! The bot's voice calls.

use zaun_bot_runtime::{VoiceOp, VoiceReply};
use zaun_voice::SeekError;

use super::{Worker, refuse};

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
}
