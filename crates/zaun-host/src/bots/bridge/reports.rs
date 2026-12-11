//! What the bridge passes on: sessions' texts to the engine, runtime reports to the logs.

use zaun_bot_runtime::RuntimeReport;
use zaun_community_engine::repo::bot_logs;
use zaun_community_engine::transport::Inbound;
use zaun_community_protocol::client::ClientEvent;
use zaun_community_protocol::command::bot::{LogKind, LogLevel};
use zaun_community_protocol::ids::BotId;

use super::Bridge;
use crate::bots::start::LogLine;

/// Log entries the bridge holds while the engine's queue is full; the oldest go first.
const LOG_BACKLOG: usize = 4_096;
/// Entries that go to the engine at once, in one transaction, without waiting for the timer.
const LOG_BATCH: usize = 64;
/// How long entries wait for a batch at most (the bridge's idle timer flushes them sooner).
const LOG_FLUSH_MS: u64 = 250;

/// The `bot.logs` entry a report makes (specification §8.13): the bot's own lines, and the
/// host's notes on traps, starts, stops, dropped lines and slow handlers.
fn log_line(report: &RuntimeReport, now: u64) -> Option<LogLine> {
    let (bot, level, kind, text) = match report {
        RuntimeReport::Log {
            bot_id,
            level,
            line,
        } => (bot_id, wire_level(*level), None, line.clone()),
        RuntimeReport::Trapped { bot_id, error } => (
            bot_id,
            LogLevel::Error,
            Some(LogKind::Crash),
            format!("trapped: {error}; restarting"),
        ),
        RuntimeReport::Started { bot_id } => (
            bot_id,
            LogLevel::Info,
            Some(LogKind::Restart),
            "instance started".to_owned(),
        ),
        RuntimeReport::Disabled { bot_id, reason } => (
            bot_id,
            LogLevel::Error,
            Some(LogKind::Disabled),
            format!("stopped: {reason}"),
        ),
        RuntimeReport::AutoDeferred {
            bot_id,
            interaction_id,
        } => (
            bot_id,
            LogLevel::Warn,
            Some(LogKind::Slow),
            format!("interaction {interaction_id} still running at 2.5 s: deferred for the bot"),
        ),
        RuntimeReport::LogsDropped { bot_id } => (
            bot_id,
            LogLevel::Warn,
            Some(LogKind::RateLimited),
            "more than 200 log lines in 10 s: the rest of the window is dropped".to_owned(),
        ),
        RuntimeReport::Refused { bot_id, what } => (
            bot_id,
            LogLevel::Warn,
            Some(LogKind::Refused),
            format!("refused: {what}"),
        ),
        RuntimeReport::Limited { bot_id, what } => (
            bot_id,
            LogLevel::Warn,
            Some(LogKind::RateLimited),
            format!("rate limited: {what}"),
        ),
        RuntimeReport::Note { bot_id, line } => {
            (bot_id, LogLevel::Warn, Some(LogKind::Note), line.clone())
        }
        RuntimeReport::Verdict { .. } => return None,
    };
    let bot = BotId::from_b64(bot).ok()?;
    let text = bot_logs::cut(&text).to_owned();
    Some((
        bot,
        bot_logs::NewEntry {
            at: now,
            level,
            kind,
            text,
        },
    ))
}

fn wire_level(level: zaun_bot_runtime::LogLevel) -> LogLevel {
    use zaun_bot_runtime::LogLevel as L;
    match level {
        L::Trace => LogLevel::Trace,
        L::Debug => LogLevel::Debug,
        L::Info => LogLevel::Info,
        L::Warn => LogLevel::Warn,
        L::Error => LogLevel::Error,
    }
}

impl Bridge {
    /// Drains the session's outbound texts into the engine.
    pub(super) fn transmit(&mut self, bot: BotId) {
        let Some(conn) = self.conns.get_mut(&bot) else {
            return;
        };
        let texts = conn.session.drain_transmit();
        for text in texts {
            let input = Inbound::Text(conn.tref.clone(), text);
            if self.setup.link.inbound().send(input).is_err() {
                return;
            }
        }
    }

    pub(super) fn report(&mut self, report: RuntimeReport) {
        let now = self.setup.clock.now_ms();
        if let Some(line) = log_line(&report, now) {
            if self.log_lines.len() >= LOG_BACKLOG {
                self.log_lines.remove(0);
            }
            self.log_lines.push(line);
            if self.log_lines.len() >= LOG_BATCH
                || now.saturating_sub(self.logs_flushed_ms) >= LOG_FLUSH_MS
            {
                self.flush_logs();
            }
        }
        match &report {
            RuntimeReport::Log {
                bot_id,
                level,
                line,
            } => {
                let level = format!("{level:?}").to_lowercase();
                self.logs.push(bot_id, format!("{now} {level} {line}"));
            }
            RuntimeReport::Trapped { bot_id, error } => {
                self.logs.push(bot_id, format!("{now} trap {error}"));
            }
            RuntimeReport::Disabled { bot_id, reason } => {
                self.logs.push(bot_id, format!("{now} disabled {reason}"));
            }
            RuntimeReport::Note { bot_id, line } => {
                self.logs.push(bot_id, format!("{now} note {line}"));
            }
            _ => {}
        }
        match report {
            RuntimeReport::Verdict {
                bot_id,
                review_id,
                verdict,
            } => self.reviewed(&bot_id, review_id, verdict),
            RuntimeReport::Disabled { bot_id, .. } => {
                self.log.warn(format_args!(
                    "bot {bot_id}: disabled after repeated crashes"
                ));
                if let Ok(bot) = BotId::from_b64(&bot_id) {
                    (self.setup.crashed)(bot);
                }
            }
            RuntimeReport::Trapped { bot_id, error } => {
                self.log.warn(format_args!("bot {bot_id}: {error}"));
            }
            other => self.log.debug(format_args!("bots: {other:?}")),
        }
    }

    /// Hands the waiting log entries to the engine, unless its queue is full.
    pub(super) fn flush_logs(&mut self) {
        if self.log_lines.is_empty() {
            return;
        }
        self.logs_flushed_ms = self.setup.clock.now_ms();
        let lines = std::mem::take(&mut self.log_lines);
        if let Err(back) = (self.setup.log_entries)(lines) {
            self.log_lines = back;
        }
    }

    pub(super) fn session_events(&mut self, bot: BotId, events: Vec<ClientEvent>) {
        if events.is_empty() {
            return;
        }
        for event in events {
            self.session_event(bot, event);
        }
        // What was just delivered is written before anything else reaches the bot, so a
        // restart resumes after it (`cursors.rs`).
        self.save_cursors(bot, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_become_bot_and_host_entries() {
        let bot = BotId::from_bytes([7; 16]);
        let id = bot.to_b64();
        let entry = |r: RuntimeReport| log_line(&r, 5).map(|(b, e)| (b, e.level, e.kind, e.text));
        assert_eq!(
            entry(RuntimeReport::Log {
                bot_id: id.clone(),
                level: zaun_bot_runtime::LogLevel::Debug,
                line: "é".repeat(700),
            })
            .map(|(b, l, k, t)| (b, l, k, t.len())),
            Some((bot, LogLevel::Debug, None, 1_024))
        );
        let kind = |r| entry(r).and_then(|(_, _, k, _)| k);
        assert_eq!(
            kind(RuntimeReport::Trapped {
                bot_id: id.clone(),
                error: "out of fuel".into()
            }),
            Some(LogKind::Crash)
        );
        assert_eq!(
            kind(RuntimeReport::Started { bot_id: id.clone() }),
            Some(LogKind::Restart)
        );
        assert_eq!(
            kind(RuntimeReport::Disabled {
                bot_id: id.clone(),
                reason: "5 traps in 10 minutes".into()
            }),
            Some(LogKind::Disabled)
        );
        assert_eq!(
            kind(RuntimeReport::AutoDeferred {
                bot_id: id.clone(),
                interaction_id: "i".into()
            }),
            Some(LogKind::Slow)
        );
        assert_eq!(
            kind(RuntimeReport::Refused {
                bot_id: id.clone(),
                what: "network host example.org is not granted".into()
            }),
            Some(LogKind::Refused)
        );
        assert_eq!(
            kind(RuntimeReport::LogsDropped { bot_id: id.clone() }),
            Some(LogKind::RateLimited)
        );
        assert_eq!(
            kind(RuntimeReport::Limited {
                bot_id: id.clone(),
                what: "http: more than 120 requests a minute; retry after 500 ms".into()
            }),
            Some(LogKind::RateLimited)
        );
        assert_eq!(
            kind(RuntimeReport::Note {
                bot_id: id.clone(),
                line: "3 timers dropped: too many".into()
            }),
            Some(LogKind::Note)
        );
        assert!(
            entry(RuntimeReport::Verdict {
                bot_id: id,
                review_id: 1,
                verdict: zaun_bot_runtime::ReviewVerdict::Allow
            })
            .is_none()
        );
        assert!(
            entry(RuntimeReport::Started {
                bot_id: "not an id".into()
            })
            .is_none()
        );
    }
}
