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
