//! The dispatcher's watchdog: interactions handed to a bot that it has not answered after
//! [`STUCK_MS`] are logged once, with the stage they stopped at, read from the runtime: the
//! bot is not loaded, its thread has been in one call too long (a handler or a host call that
//! does not return), its queue is not being drained, or it ran and sent nothing.
//!
//! The member already got `interaction.failed{timeout}` from the engine at 3 s; this only makes
//! the next wedge visible in the host log instead of silent.

use std::collections::HashMap;

use zaun_bot_runtime::BotStatus;
use zaun_community_protocol::ids::BotId;

/// How long a delivered interaction may go unanswered before it is logged.
pub(super) const STUCK_MS: u64 = 10_000;
/// How long one is kept at all: the engine forgets interactions after 15 minutes.
const FORGET_MS: u64 = 15 * 60_000;
/// One warning per bot this often at most.
const WARN_EVERY_MS: u64 = 60_000;

struct Pending {
    bot: BotId,
    at_ms: u64,
    warned: bool,
}

/// Interactions delivered and not answered yet.
#[derive(Default)]
pub(super) struct Watch {
    pending: HashMap<String, Pending>,
    warned_at: HashMap<BotId, u64>,
}

/// One interaction that stopped, for the log.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Stuck {
    pub(super) bot: BotId,
    pub(super) interaction: String,
    pub(super) age_ms: u64,
    /// More of the bot's stopped since the last warning.
    pub(super) others: usize,
}

impl Watch {
    /// The runtime took interaction `id` for `bot`.
    pub(super) fn delivered(&mut self, bot: BotId, id: String, now_ms: u64) {
        self.pending.insert(
            id,
            Pending {
                bot,
                at_ms: now_ms,
                warned: false,
            },
        );
    }

    /// The bot sent a command naming interaction `id` (a response, an edit, a follow-up).
    pub(super) fn answered(&mut self, id: &str) {
        self.pending.remove(id);
    }

    /// The bot stopped: nothing it was handed will be answered.
    pub(super) fn forget_bot(&mut self, bot: BotId) {
        self.pending.retain(|_, p| p.bot != bot);
    }

    /// The interactions past [`STUCK_MS`] not logged yet, at most one per bot per
    /// [`WARN_EVERY_MS`]; each is logged once.
    pub(super) fn stuck(&mut self, now_ms: u64) -> Vec<Stuck> {
        self.pending
            .retain(|_, p| now_ms.saturating_sub(p.at_ms) < FORGET_MS);
        let mut by_bot: HashMap<BotId, Vec<(&String, &mut Pending)>> = HashMap::new();
        for (id, p) in &mut self.pending {
            if !p.warned && now_ms.saturating_sub(p.at_ms) >= STUCK_MS {
                by_bot.entry(p.bot).or_default().push((id, p));
            }
        }
        let mut out = Vec::new();
        for (bot, mut list) in by_bot {
            let quiet = self
                .warned_at
                .get(&bot)
                .is_none_or(|t| now_ms.saturating_sub(*t) >= WARN_EVERY_MS);
            if !quiet {
                continue;
            }
            list.sort_by_key(|(_, p)| p.at_ms);
            let others = list.len() - 1;
            let (id, first) = &list[0];
            out.push(Stuck {
                bot,
                interaction: (*id).clone(),
                age_ms: now_ms.saturating_sub(first.at_ms),
                others,
            });
            for (_, p) in &mut list {
                p.warned = true;
            }
            self.warned_at.insert(bot, now_ms);
        }
        out
    }
}

/// A bot thread in one call longer than this is logged even with nothing pending: the
/// runtime's auto-defer answers the interaction a hung handler holds, so only the ones queued
/// behind it would show. A call's wall limit is 30 s by default.
pub(super) const BUSY_MS: u64 = 35_000;

/// One log line per bot per [`WARN_EVERY_MS`] at most.
#[derive(Default)]
pub(super) struct Every(HashMap<BotId, u64>);

impl Every {
    /// Whether a line for `bot` may go now (and it counts as gone).
    pub(super) fn due(&mut self, bot: BotId, now_ms: u64) -> bool {
        let quiet = self
            .0
            .get(&bot)
            .is_none_or(|t| now_ms.saturating_sub(*t) >= WARN_EVERY_MS);
        if quiet {
            self.0.insert(bot, now_ms);
        }
        quiet
    }
}

/// Where an unanswered interaction stopped, from the bot thread's status.
pub(super) fn stage(status: Option<BotStatus>) -> String {
    match status {
        None => "the bot is not loaded (stopped, or disabled after crashes)".to_owned(),
        Some(BotStatus {
            busy_for: Some(d),
            queued,
        }) => format!(
            "the bot's thread has been in one call for {} s (a handler or a host call that does \
             not return), {queued} inputs waiting",
            d.as_secs()
        ),
        Some(BotStatus {
            busy_for: None,
            queued: q @ 1..,
        }) => format!("the bot's queue: {q} inputs waiting and its thread idle"),
        Some(BotStatus {
            busy_for: None,
            queued: 0,
        }) => "the bot: it handled the interaction and sent no answer, or its answer failed (see \
               its log)"
            .to_owned(),
    }
}

/// The `interaction_id` a bot's command names, if any.
pub(super) fn interaction_of(kind: &str, body: &str) -> Option<String> {
    if !kind.starts_with("interaction.") {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    v.get("interaction_id")?.as_str().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn bot(n: u8) -> BotId {
        BotId::from_bytes([n; 16])
    }

    #[test]
    fn an_unanswered_interaction_is_logged_once_after_the_limit() {
        let mut w = Watch::default();
        w.delivered(bot(1), "a".into(), 1_000);
        w.delivered(bot(1), "b".into(), 2_000);
        w.delivered(bot(2), "c".into(), 1_000);
        w.answered("c");
        assert!(w.stuck(1_000 + STUCK_MS - 1).is_empty());
        let got = w.stuck(2_000 + STUCK_MS);
        assert_eq!(
            got,
            [Stuck {
                bot: bot(1),
                interaction: "a".into(),
                age_ms: STUCK_MS + 1_000,
                others: 1,
            }]
        );
        // Logged once, and the next one waits for the bot's quiet period.
        w.delivered(bot(1), "d".into(), 3_000);
        assert!(w.stuck(3_000 + STUCK_MS).is_empty());
        assert_eq!(w.stuck(2_000 + STUCK_MS + WARN_EVERY_MS).len(), 1);
        assert!(w.stuck(2_000 + STUCK_MS + 2 * WARN_EVERY_MS).is_empty());
        w.forget_bot(bot(1));
        assert!(w.pending.is_empty());
    }

    #[test]
    fn lines_per_bot_are_rate_limited() {
        let mut e = Every::default();
        assert!(e.due(bot(1), 0));
        assert!(!e.due(bot(1), WARN_EVERY_MS - 1));
        assert!(e.due(bot(2), 1));
        assert!(e.due(bot(1), WARN_EVERY_MS));
    }

    #[test]
    fn the_stage_comes_from_the_bot_threads_status() {
        assert!(stage(None).contains("not loaded"));
        let busy = Some(BotStatus {
            queued: 3,
            busy_for: Some(Duration::from_secs(42)),
        });
        assert!(stage(busy).contains("one call for 42 s"));
        let idle = |queued| {
            Some(BotStatus {
                queued,
                busy_for: None,
            })
        };
        assert!(stage(idle(2)).contains("2 inputs waiting and its thread idle"));
        assert!(stage(idle(0)).contains("sent no answer"));
    }

    #[test]
    fn answers_name_their_interaction() {
        assert_eq!(
            interaction_of("interaction.respond", r#"{"interaction_id":"x","type":4}"#),
            Some("x".into())
        );
        assert_eq!(
            interaction_of("message.send", r#"{"interaction_id":"x"}"#),
            None
        );
        assert_eq!(interaction_of("interaction.respond", "nope"), None);
    }
}
