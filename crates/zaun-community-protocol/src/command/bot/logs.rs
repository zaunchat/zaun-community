//! `bot.logs` (§8.13): an installed bot's recent log entries, newest first, for the owner.
//! Read-only, so never idempotency-recorded; every read is audited.

use crate::prelude::*;

use crate::limits::BOT_LOGS_PAGE_MAX;

/// Severity of a log entry, least severe first; `level` in `bot.logs` is the minimum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    /// Fine detail.
    Trace,
    /// Debugging.
    Debug,
    /// Normal operation.
    Info,
    /// Something odd.
    Warn,
    /// A failure.
    Error,
}

impl LogLevel {
    /// The level's number in storage: 0 (trace) to 4 (error).
    #[must_use]
    pub const fn rank(self) -> u8 {
        self as u8
    }

    /// The level stored as `rank`.
    #[must_use]
    pub const fn from_rank(rank: u8) -> Option<Self> {
        Some(match rank {
            0 => Self::Trace,
            1 => Self::Debug,
            2 => Self::Info,
            3 => Self::Warn,
            4 => Self::Error,
            _ => return None,
        })
    }
}

/// Who wrote an entry: the bot (`log.write`), or the host about the bot. A bot cannot write a
/// `host` entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogSource {
    /// The bot's own output.
    Bot,
    /// The host's note about the bot.
    Host,
}

/// What a host entry is about (absent on the bot's own lines). A kind a client does not know
/// reads as a plain note.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogKind {
    /// A call trapped (crash, CPU deadline, memory) or `init` failed.
    Crash,
    /// An instance started again after a crash, an update or new grants.
    Restart,
    /// The host stopped the bot: repeated crashes, or the owner disabled it.
    Disabled,
    /// The owner enabled it.
    Enabled,
    /// One of its commands was refused for want of a permission or a grant (`FORBIDDEN`).
    Refused,
    /// It hit a rate limit: a command answered `RATE_LIMITED`, or log lines dropped.
    RateLimited,
    /// A handler was slow: an interaction was deferred for it ("thinking…").
    Slow,
    /// Anything else the runtime noted.
    Note,
}

/// `bot.logs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Logs {
    /// The bot.
    pub bot_id: BotId,
    /// Entries older than this cursor (a previous page's `next`); absent: the newest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// 1–200 (default 50).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// The least severe level wanted (default: every level).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<LogLevel>,
}

impl Logs {
    /// `before` as the host's sequence number; `None` when absent.
    ///
    /// # Errors
    /// `BAD_REQUEST{field:"before"}` for a cursor no page gave.
    pub fn before_seq(&self) -> Result<Option<i64>, BodyError> {
        self.before
            .as_deref()
            .map(|c| {
                c.parse::<i64>()
                    .ok()
                    .filter(|n| *n > 0 && c == n.to_string())
                    .ok_or_else(|| BodyError::bad("before", "not a cursor"))
            })
            .transpose()
    }
}

impl Validate for Logs {
    fn validate(&self) -> Result<(), BodyError> {
        if let Some(n) = self.limit
            && !(1..=BOT_LOGS_PAGE_MAX).contains(&(n as usize))
        {
            return Err(BodyError::bad("limit", "1–200"));
        }
        self.before_seq().map(drop)
    }
}

/// One log entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    /// Opaque; pass it as `before` to read older entries.
    pub cursor: String,
    /// When, ms.
    pub at: u64,
    /// Severity.
    pub level: LogLevel,
    /// The bot's own line, or the host's note.
    pub source: LogSource,
    /// Host entries: what it is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<LogKind>,
    /// ≤ 1 KiB of UTF-8; longer lines are cut at a character boundary.
    pub text: String,
}

/// `bot.logs` response: newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogPage {
    /// The entries.
    pub entries: Vec<LogEntry>,
    /// The cursor for the next (older) page; absent on the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}
