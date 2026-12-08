//! `bot_logs` (migration 0032, specification §8.13 `bot.logs`): each bot's recent log
//! entries, at most [`KEEP`] and [`MAX_AGE_MS`] per bot.

use rusqlite::{Connection, params};
use zaun_community_protocol::command::bot::{LogEntry, LogKind, LogLevel, LogSource};
use zaun_community_protocol::ids::{BotId, CommunityId};

/// Entries kept per bot.
pub const KEEP: usize = 1_000;
/// How long an entry is kept: 24 hours.
pub const MAX_AGE_MS: u64 = 24 * 60 * 60 * 1_000;
/// The most bytes of text an entry keeps; longer text is cut at a character boundary.
pub const TEXT_MAX: usize = 1_024;

/// An entry to store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEntry {
    /// When, ms.
    pub at: u64,
    /// Severity.
    pub level: LogLevel,
    /// The bot's line (`None`) or a host note of this kind.
    pub kind: Option<LogKind>,
    /// The text; cut to [`TEXT_MAX`] bytes.
    pub text: String,
}

/// `text` cut to at most [`TEXT_MAX`] bytes at a character boundary.
#[must_use]
pub fn cut(text: &str) -> &str {
    let mut end = text.len().min(TEXT_MAX);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn kind_text(kind: LogKind) -> &'static str {
    match kind {
        LogKind::Crash => "crash",
        LogKind::Restart => "restart",
        LogKind::Disabled => "disabled",
        LogKind::Enabled => "enabled",
        LogKind::Refused => "refused",
        LogKind::RateLimited => "rate_limited",
        LogKind::Slow => "slow",
        LogKind::Note => "note",
    }
}

fn kind_of(text: &str) -> LogKind {
    match text {
        "crash" => LogKind::Crash,
        "restart" => LogKind::Restart,
        "disabled" => LogKind::Disabled,
        "enabled" => LogKind::Enabled,
        "refused" => LogKind::Refused,
        "rate_limited" => LogKind::RateLimited,
        "slow" => LogKind::Slow,
        _ => LogKind::Note,
    }
}

fn ms(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

/// Adds `entry` for bot `bot` of `c` when that bot is installed (a report that arrives after
/// the bot was removed adds nothing), then drops its entries beyond [`KEEP`] and older than
/// [`MAX_AGE_MS`] before `now`. Returns whether it was stored.
///
/// # Errors
/// SQLite errors.
pub fn insert(
    conn: &Connection,
    c: CommunityId,
    bot: BotId,
    entry: &NewEntry,
    now: u64,
) -> rusqlite::Result<bool> {
    let (source, kind) = match entry.kind {
        None => ("bot", None),
        Some(k) => ("host", Some(kind_text(k))),
    };
    let added = conn
        .prepare_cached(
            "INSERT INTO bot_logs (community_id, bot_id, at, level, source, kind, text) \
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7 WHERE EXISTS \
               (SELECT 1 FROM bots WHERE community_id = ?1 AND bot_id = ?2)",
        )?
        .execute(params![
            c.as_bytes(),
            bot.as_bytes(),
            ms(entry.at),
            entry.level.rank(),
            source,
            kind,
            cut(&entry.text)
        ])?;
    if added == 0 {
        return Ok(false);
    }
    conn.prepare_cached(
        "DELETE FROM bot_logs WHERE community_id = ?1 AND bot_id = ?2 AND (at < ?3 OR seq < \
           (SELECT seq FROM bot_logs WHERE community_id = ?1 AND bot_id = ?2 \
            ORDER BY seq DESC LIMIT 1 OFFSET ?4))",
    )?
    .execute(params![
        c.as_bytes(),
        bot.as_bytes(),
        ms(now.saturating_sub(MAX_AGE_MS)),
        i64::try_from(KEEP - 1).unwrap_or(i64::MAX)
    ])?;
    Ok(true)
}

/// Up to `limit` entries of bot `bot` newer than `MAX_AGE_MS` before `now`, at `min` or above,
/// older than `before` (a `seq`), newest first; and whether more follow.
///
/// # Errors
/// SQLite errors.
pub fn page(
    conn: &Connection,
    c: CommunityId,
    bot: BotId,
    before: Option<i64>,
    limit: usize,
    min: LogLevel,
    now: u64,
) -> rusqlite::Result<(Vec<LogEntry>, bool)> {
    let mut rows: Vec<LogEntry> = conn
        .prepare_cached(
            "SELECT seq, at, level, source, kind, text FROM bot_logs \
             WHERE community_id = ?1 AND bot_id = ?2 AND seq < ?3 AND level >= ?4 AND at >= ?5 \
             ORDER BY seq DESC LIMIT ?6",
        )?
        .query_map(
            params![
                c.as_bytes(),
                bot.as_bytes(),
                before.unwrap_or(i64::MAX),
                min.rank(),
                ms(now.saturating_sub(MAX_AGE_MS)),
                i64::try_from(limit + 1).unwrap_or(i64::MAX)
            ],
            |r| {
                let seq: i64 = r.get(0)?;
                let at: i64 = r.get(1)?;
                let level: u8 = r.get(2)?;
                let source: String = r.get(3)?;
                let kind: Option<String> = r.get(4)?;
                Ok(LogEntry {
                    cursor: seq.to_string(),
                    at: u64::try_from(at).unwrap_or(0),
                    level: LogLevel::from_rank(level).unwrap_or(LogLevel::Error),
                    source: if source == "host" {
                        LogSource::Host
                    } else {
                        LogSource::Bot
                    },
                    kind: kind.as_deref().map(kind_of),
                    text: r.get(5)?,
                })
            },
        )?
        .collect::<rusqlite::Result<_>>()?;
    let more = rows.len() > limit;
    rows.truncate(limit);
    Ok((rows, more))
}

/// Drops every bot's entries older than [`MAX_AGE_MS`] before `now`.
///
/// # Errors
/// SQLite errors.
pub fn sweep(conn: &Connection, now: u64) -> rusqlite::Result<usize> {
    conn.prepare_cached("DELETE FROM bot_logs WHERE at < ?1")?
        .execute(params![ms(now.saturating_sub(MAX_AGE_MS))])
}
