//! When a hosted bot's stay ends without anyone asking, the voice thread joins the same
//! channel again, keeping the player (it pauses meanwhile and resumes where it was). Which
//! ends are rejoined, the backoff between attempts and when to give up are decided here,
//! without I/O; `worker/rejoin.rs` carries them out.
//!
//! Rejoined: the relay or the media went away (`Ended` without a reason: the relay ended
//! the allocation, the stay was stranded, the host connection went), and `disconnected`
//! (the engine saw the joining connection close or no longer bind the bot). Never rejoined:
//! the bot left or joined elsewhere (`left`), a moderator disconnected it (`disconnect`), or
//! it lost access (`access`: kicked, `CONNECT` revoked, the channel deleted). A moderator's
//! move (`moved`) joins the channel it names at once, keeping the player and its queue.
//!
//! Attempts wait 1, 2, 4, 8 and 16 s; after [`ATTEMPTS`] the bot hears `ended` as before.
//! A rejoined stay that ends again within [`STABLE_MS`] continues the count, so a stay that
//! keeps failing right after joining gives up too. A refusal by the engine other than a
//! transient one (`BUSY`, `RATE_LIMITED`, `INTERNAL`, no answer) gives up at once.

use zaun_community_protocol::error_code::ErrorCode;
use zaun_community_protocol::event::VoiceLeftReason;
use zaun_community_protocol::ids::{ChannelId, MemberId};

/// Rejoins tried before giving up.
pub(super) const ATTEMPTS: u32 = 5;
/// The wait before the first one; each next one waits twice as long.
const FIRST_MS: u64 = 1_000;
/// How long a rejoined stay must last before a new failure starts the count again.
pub(super) const STABLE_MS: u64 = 120_000;

/// Whether a stay that ended for `reason` is joined again.
pub(super) const fn recoverable(reason: Option<VoiceLeftReason>) -> bool {
    matches!(reason, None | Some(VoiceLeftReason::Disconnected))
}

/// Whether a failed join is worth another attempt: the relay or the media could not start,
/// the engine was busy, or it did not answer. A refusal (forbidden, not found) is final.
pub(super) fn transient(e: &zaun_voice::Error) -> bool {
    match e {
        zaun_voice::Error::Voice(_) => true,
        zaun_voice::Error::Audio(_) => false,
        zaun_voice::Error::Host(text) => {
            let code = serde_json::from_str::<serde_json::Value>(text)
                .ok()
                .and_then(|v| v.get("code").cloned())
                .map(serde_json::from_value::<ErrorCode>);
            match code {
                // Not an error object: the link's own "no answer".
                None => true,
                Some(Ok(code)) => !code.is_recorded(),
                Some(Err(_)) => false,
            }
        }
    }
}

/// The bot's rejoins: at most one pending at a time.
#[derive(Debug, Default)]
pub(super) struct Recovery {
    pending: Option<Pending>,
    /// Attempts made since the last stay that lasted.
    attempts: u32,
    /// When the last rejoin succeeded, ms.
    rejoined_at: Option<u64>,
}

#[derive(Debug)]
struct Pending {
    channel: ChannelId,
    reason: Option<VoiceLeftReason>,
    /// The members the bot was told about, to tell it who came and went meanwhile.
    members: Vec<MemberId>,
    at_ms: u64,
}

impl Recovery {
    /// A stay in `channel` with `members` ended for `reason`: whether a rejoin is scheduled
    /// (otherwise the bot hears `ended`).
    pub(super) fn ended(
        &mut self,
        channel: ChannelId,
        reason: Option<VoiceLeftReason>,
        members: Vec<MemberId>,
        now: u64,
    ) -> bool {
        if !recoverable(reason) {
            self.cancel();
            return false;
        }
        if self
            .rejoined_at
            .is_none_or(|at| now.saturating_sub(at) >= STABLE_MS)
        {
            self.attempts = 0;
        }
        self.schedule(Pending {
            channel,
            reason,
            members,
            at_ms: now,
        })
    }

    /// A moderator moved the bot to `to` (`voice.left{moved}`, specification §8.12: the
    /// client then joins `moved_to`): its join is due at once, and a failed one backs off as
    /// a rejoin does. `members` are the ones the bot was told about in the channel it left.
    pub(super) fn moved(&mut self, to: ChannelId, members: Vec<MemberId>, now: u64) {
        self.attempts = 0;
        self.pending = Some(Pending {
            channel: to,
            reason: Some(VoiceLeftReason::Moved),
            members,
            at_ms: now,
        });
    }

    fn schedule(&mut self, mut p: Pending) -> bool {
        if self.attempts >= ATTEMPTS {
            self.cancel();
            return false;
        }
        p.at_ms = p.at_ms.saturating_add(FIRST_MS << self.attempts);
        self.pending = Some(p);
        true
    }

    /// The channel to join now, when an attempt is due; counts it.
    pub(super) fn due(&mut self, now: u64) -> Option<ChannelId> {
        let channel = self.pending.as_ref().filter(|p| p.at_ms <= now)?.channel;
        self.attempts += 1;
        Some(channel)
    }

    /// The attempt joined; the members the bot was told about before.
    pub(super) fn rejoined(&mut self, now: u64) -> Vec<MemberId> {
        self.rejoined_at = Some(now);
        self.pending.take().map(|p| p.members).unwrap_or_default()
    }

    /// The attempt failed: `Ok` when another is scheduled, else the reason the first stay
    /// ended, for the bot.
    pub(super) fn failed(&mut self, now: u64, retry: bool) -> Result<(), Option<VoiceLeftReason>> {
        let Some(p) = self.pending.take() else {
            return Err(None);
        };
        let reason = p.reason;
        if retry && self.schedule(Pending { at_ms: now, ..p }) {
            Ok(())
        } else {
            Err(reason)
        }
    }

    /// The bot joined, left or stopped: nothing is rejoined.
    pub(super) fn cancel(&mut self) {
        *self = Self::default();
    }
}

/// Who joined and who left between `before` and `after` (both sorted).
pub(super) fn changes(before: &[MemberId], after: &[MemberId]) -> (Vec<MemberId>, Vec<MemberId>) {
    let joined = after
        .iter()
        .filter(|m| before.binary_search(m).is_err())
        .copied()
        .collect();
    let left = before
        .iter()
        .filter(|m| after.binary_search(m).is_err())
        .copied()
        .collect();
    (joined, left)
}

#[cfg(test)]
mod tests;
