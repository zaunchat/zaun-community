//! A minimal leveled logger to standard error (systemd and containers add timestamps).
//!
//! Policy (`hosting.md`, "Logging"): never log message content, invitation secrets, keys,
//! passphrases or SimpleX links. Callers pass ids, counts and error codes only.

use std::fmt;
use std::io::Write;

use serde::Deserialize;

/// How much the host logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Nothing at all.
    Off,
    /// Failures that stop the host or a connection.
    Error,
    /// Recoverable problems.
    Warn,
    /// Start, stop and bots loaded (the default). Nothing per connection: when members come
    /// and go is theirs, not the operator's log.
    #[default]
    Info,
    /// Every transport event, by id only, connections opened and closed included.
    Debug,
}

impl Level {
    /// The level's name as the config spells it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
        }
    }
}

/// A cheap, copyable logger writing one line per entry to standard error.
#[derive(Debug, Clone, Copy, Default)]
pub struct Logger {
    level: Level,
}

impl Logger {
    /// A logger that writes entries at `level` and more severe.
    #[must_use]
    pub const fn new(level: Level) -> Self {
        Self { level }
    }

    /// The configured level.
    #[must_use]
    pub const fn level(self) -> Level {
        self.level
    }

    /// Whether an entry at `level` would be written.
    #[must_use]
    pub fn enabled(self, level: Level) -> bool {
        level != Level::Off && level <= self.level
    }

    /// Writes one entry at `level`.
    pub fn log(self, level: Level, args: fmt::Arguments<'_>) {
        if self.enabled(level) {
            let mut err = std::io::stderr().lock();
            // A failed write to stderr has nowhere better to go.
            let _ = writeln!(err, "zaun-host {}: {args}", level.name());
        }
    }

    /// Logs at [`Level::Error`].
    pub fn error(self, args: fmt::Arguments<'_>) {
        self.log(Level::Error, args);
    }

    /// Logs at [`Level::Warn`].
    pub fn warn(self, args: fmt::Arguments<'_>) {
        self.log(Level::Warn, args);
    }

    /// Logs at [`Level::Info`].
    pub fn info(self, args: fmt::Arguments<'_>) {
        self.log(Level::Info, args);
    }

    /// Logs at [`Level::Debug`].
    pub fn debug(self, args: fmt::Arguments<'_>) {
        self.log(Level::Debug, args);
    }
}

/// The sink handed to `simplex_client::ClientBuilder::log`: its lines become `warn` entries
/// prefixed `simplex:`. Its lines carry error kinds, not message content, contact or
/// connection ids, or relay hosts (the fork leaves those out of its log).
#[derive(Debug)]
pub struct SimplexLogSink {
    logger: Logger,
    line: Vec<u8>,
}

impl SimplexLogSink {
    /// A sink logging through `logger`.
    #[must_use]
    pub const fn new(logger: Logger) -> Self {
        Self {
            logger,
            line: Vec::new(),
        }
    }
}

impl Write for SimplexLogSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        for &b in buf {
            if b == b'\n' {
                let text = String::from_utf8_lossy(&self.line);
                self.logger.warn(format_args!("simplex: {text}"));
                self.line.clear();
            } else if self.line.len() < 4096 {
                self.line.push(b);
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_filter_by_severity() {
        let log = Logger::new(Level::Warn);
        assert!(log.enabled(Level::Error));
        assert!(log.enabled(Level::Warn));
        assert!(!log.enabled(Level::Info));
        assert!(!Logger::new(Level::Off).enabled(Level::Error));
        assert!(!Logger::new(Level::Debug).enabled(Level::Off));
    }
}
