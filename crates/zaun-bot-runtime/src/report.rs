//! What the host gives a bot, and what the runtime tells the host.

/// An input for a bot, as JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BotInput {
    /// An event envelope the bot subscribed to: `{"type", "channel_id"?, "sequence"?,
    /// "timestamp"?, "body"}` (§9.2).
    Event(String),
    /// The body of `interaction.created` (§8.14). Autocomplete interactions (type 4) call
    /// `on-autocomplete` and are answered with its choices.
    Interaction(String),
    /// Something in the bot's voice stay or player (`on-voice-event`, ADR-0020).
    Voice(crate::voice::VoiceNotice),
    /// An event envelope the bot did not subscribe to that the runtime still follows for its
    /// own state: `dm.created`, so messages in a new DM say `is-dm`. Never reaches the bot.
    Track(String),
    /// A held post or edit (`on-review`, §8.13 "Review"), answered with
    /// [`RuntimeReport::Verdict`]. It goes before queued events, and the call gets what is
    /// left of `within` (the host's review timeout) counted from its delivery.
    Review {
        /// The engine's id of the held item.
        review_id: u64,
        /// The item's JSON (the engine's `ReviewItem`).
        item: String,
        /// How long the host waits for the verdict.
        within: std::time::Duration,
    },
}

/// A review bot's answer about a held post or edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReviewVerdict {
    /// Publish it.
    Allow,
    /// Refuse it with this reason.
    Block(String),
    /// Publish it and report it with this reason.
    Flag(String),
    /// No answer: the call trapped or ran out of time, the bot has no `on-review` (built
    /// before 0.4.0), or it was not running or too busy to take the item.
    Unavailable,
}

/// Severity of a log line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LogLevel {
    /// Fine detail.
    Trace,
    /// Debugging.
    Debug,
    /// Normal operation.
    Info,
    /// Something odd.
    Warn,
    /// A failure; the runtime's own notes about a bot use this too.
    Error,
}

/// Something the host should know about a bot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeReport {
    /// An instance started and `init` returned.
    Started {
        /// The bot.
        bot_id: String,
    },
    /// An export trapped (crash, CPU deadline, memory) or `init` failed; the instance is
    /// dropped and restarted with backoff.
    Trapped {
        /// The bot.
        bot_id: String,
        /// What happened, without guest data.
        error: String,
    },
    /// The bot crashed too often (5 traps in 10 minutes) or could not be compiled; its
    /// thread stopped and it receives nothing until loaded again.
    Disabled {
        /// The bot.
        bot_id: String,
        /// Why.
        reason: String,
    },
    /// The runtime answered an interaction with a deferred response because the handler
    /// was still running at 2.5 s.
    AutoDeferred {
        /// The bot.
        bot_id: String,
        /// The interaction.
        interaction_id: String,
    },
    /// A review bot's verdict on held item `review_id`, every [`BotInput::Review`] gets one
    /// (unless the bot is unloaded first, or the report queue is full).
    Verdict {
        /// The bot.
        bot_id: String,
        /// The engine's id of the held item.
        review_id: u64,
        /// The answer.
        verdict: ReviewVerdict,
    },
    /// The runtime's own note about a bot (timers dropped, an answer refused, input it could
    /// not read): the host's words, never the guest's.
    Note {
        /// The bot.
        bot_id: String,
        /// What happened, without guest data.
        line: String,
    },
    /// The bot asked for something its grants do not allow (a capability, a network host).
    /// Sent at most once per 10 s; the call itself is refused either way.
    Refused {
        /// The bot.
        bot_id: String,
        /// What it asked for, without guest data beyond the host name.
        what: String,
    },
    /// The bot spent one of its runtime budgets (HTTP requests, storage writes per minute):
    /// the call failed with a wait. Sent at most once per 10 s.
    Limited {
        /// The bot.
        bot_id: String,
        /// Which budget, and the wait the bot was given.
        what: String,
    },
    /// The bot spent its log budget (200 lines per 10 s); its lines are dropped until the
    /// window ends. Sent once per window.
    LogsDropped {
        /// The bot.
        bot_id: String,
    },
    /// A log line (the `log` import, or the guest's stderr), rate-limited.
    Log {
        /// The bot.
        bot_id: String,
        /// Severity.
        level: LogLevel,
        /// At most 2 KiB.
        line: String,
    },
}
