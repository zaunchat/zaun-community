//! The per-instance store data: WASI context, limits, grants, the host link, storage, log
//! sink, pending timer requests and the auto-defer guard.

use crate::prelude::*;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use wasmtime::StoreLimits;
use wasmtime::component::ResourceTable;
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

use crate::kv::Kv;
use crate::report::{LogLevel, RuntimeReport};

/// Longest log line, bytes.
const LINE_MAX: usize = 2_048;
/// Log lines per window, and the window.
const LOG_BUDGET: (u32, Duration) = (200, Duration::from_secs(10));

/// How often a refused grant is reported at most.
const REFUSAL_EVERY: Duration = Duration::from_secs(10);

/// Rate-limited log output to the host.
#[derive(Debug)]
pub(crate) struct LogSink {
    pub(crate) bot_id: String,
    pub(crate) reports: Sender<RuntimeReport>,
    window: Option<(Instant, u32)>,
    /// When a refusal was last reported.
    refused_at: std::cell::Cell<Option<Instant>>,
    /// When a spent runtime budget was last reported.
    limited_at: std::cell::Cell<Option<Instant>>,
}

impl LogSink {
    pub(crate) fn new(bot_id: String, reports: Sender<RuntimeReport>) -> Self {
        Self {
            bot_id,
            reports,
            window: None,
            refused_at: std::cell::Cell::new(None),
            limited_at: std::cell::Cell::new(None),
        }
    }

    /// Reports a spent runtime budget, at most once per [`REFUSAL_EVERY`].
    pub(crate) fn limited(&self, what: &str) {
        let now = crate::clock::now();
        if self
            .limited_at
            .get()
            .is_some_and(|at| now.duration_since(at) < REFUSAL_EVERY)
        {
            return;
        }
        self.limited_at.set(Some(now));
        let _ = self.reports.try_send(RuntimeReport::Limited {
            bot_id: self.bot_id.clone(),
            what: what.to_owned(),
        });
    }

    /// Reports a refused grant, at most once per [`REFUSAL_EVERY`].
    pub(crate) fn refused(&self, what: &str) {
        let now = crate::clock::now();
        if self
            .refused_at
            .get()
            .is_some_and(|at| now.duration_since(at) < REFUSAL_EVERY)
        {
            return;
        }
        self.refused_at.set(Some(now));
        let _ = self.reports.try_send(RuntimeReport::Refused {
            bot_id: self.bot_id.clone(),
            what: what.to_owned(),
        });
    }

    /// Sends a line unless the budget for this window is spent.
    pub(crate) fn line(&mut self, level: LogLevel, text: &str) {
        let now = crate::clock::now();
        let (start, used) = match self.window {
            Some((start, used)) if now.duration_since(start) < LOG_BUDGET.1 => (start, used),
            _ => (now, 0),
        };
        if used >= LOG_BUDGET.0 {
            // The first line over budget says so; the rest of the window is silent.
            if used == LOG_BUDGET.0 {
                self.window = Some((start, used + 1));
                let _ = self.reports.try_send(RuntimeReport::LogsDropped {
                    bot_id: self.bot_id.clone(),
                });
            }
            return;
        }
        self.window = Some((start, used + 1));
        let mut end = text.len().min(LINE_MAX);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let _ = self.reports.try_send(RuntimeReport::Log {
            bot_id: self.bot_id.clone(),
            level,
            line: text[..end].to_owned(),
        });
    }
}

/// A timer request made during a call; the supervisor applies them after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TimerCmd {
    /// Fire `id` after `after`, then every `every` if set.
    Add {
        id: u64,
        after: Duration,
        every: Option<Duration>,
        tag: String,
    },
    /// Stop `id`.
    Cancel(u64),
}

/// An interaction the bot has not finished handling, shared by the runtime (which adds it
/// as it arrives), the watchdog (which defers it) and the bot's imports (which route a late
/// answer).
#[derive(Debug)]
pub(crate) struct Guard {
    /// A component click (auto-defer with `DEFERRED_UPDATE_MESSAGE`; otherwise with an
    /// ephemeral `DEFERRED_CHANNEL_MESSAGE_WITH_SOURCE`).
    pub(crate) component: bool,
    /// The bot (or the watchdog) has sent the initial response.
    pub(crate) responded: bool,
    /// The watchdog sent the deferred response.
    pub(crate) deferred: bool,
    /// When the watchdog defers it: 2.5 s after it reached the runtime.
    pub(crate) due: Instant,
}

/// The bot's interactions by id, and the lock that keeps the bot's own answer and the
/// watchdog's deferral from crossing.
#[derive(Debug, Default)]
pub(crate) struct GuardSet {
    /// One entry is added when an interaction reaches the runtime and removed when its handler
    /// returns; those still queued when the bot unloads go with the set. Held only briefly,
    /// never across a call to the host, so delivering never waits on the bot.
    pub(crate) map: Mutex<HashMap<String, Guard>>,
    /// Held across the initial answer to an interaction (the bot's or the watchdog's).
    pub(crate) answering: Mutex<()>,
}

/// The bot's [`GuardSet`], shared.
pub(crate) type Guards = Arc<GuardSet>;

/// Store data of one bot instance.
pub(crate) struct State {
    pub(crate) wasi: WasiCtx,
    pub(crate) table: ResourceTable,
    pub(crate) limits: StoreLimits,
    pub(crate) link: Arc<dyn HostLink>,
    pub(crate) grants: Arc<Grants>,
    pub(crate) http: Arc<HttpConfig>,
    /// Open `http.fetch-stream` bodies (zaun:bot 1.1.0).
    pub(crate) streams: crate::http::Streams,
    pub(crate) kv: Option<Kv>,
    pub(crate) log: LogSink,
    pub(crate) timers: Vec<TimerCmd>,
    pub(crate) next_timer: u64,
    pub(crate) guards: Guards,
    /// When the current export call started, and the time it has spent waiting on the host
    /// (engine answers, HTTP, joining voice), which does not count against its CPU limit.
    pub(crate) call_started: Instant,
    pub(crate) waited: std::cell::Cell<Duration>,
    /// The current call's own time budget (`on-review`), within the bot's limits.
    pub(crate) budget: Option<Duration>,
    /// The bot's HTTP and storage-write budgets (`pace.rs`), and their sizes per minute.
    pub(crate) paces: crate::pace::SharedPaces,
    pub(crate) pace_limits: (u32, u32),
}

impl State {
    /// Adds the time since `start` to the current call's host waits.
    pub(crate) fn waited_since(&self, start: Instant) {
        let w = crate::clock::now().saturating_duration_since(start);
        self.waited.set(self.waited.get() + w);
    }

    /// Starts counting a new export call.
    pub(crate) fn begin_call(&mut self) {
        self.call_started = crate::clock::now();
        self.waited.set(Duration::ZERO);
    }

    /// The time since the current call started, host waits included.
    pub(crate) fn wall_time(&self) -> Duration {
        crate::clock::now().saturating_duration_since(self.call_started)
    }

    /// The time the current call has run in the guest (wall time minus host waits).
    pub(crate) fn guest_time(&self) -> Duration {
        crate::clock::now()
            .saturating_duration_since(self.call_started)
            .saturating_sub(self.waited.get())
    }
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State")
            .field("bot", &self.log.bot_id)
            .finish_non_exhaustive()
    }
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

impl State {
    /// `NOT_GRANTED` for `capability`, noted in the bot's log (`bot.logs`).
    pub(crate) fn refuse(&self, capability: &str) -> HostError {
        self.log
            .refused(&format!("capability {capability} is not granted"));
        crate::link::not_granted(capability)
    }
}

#[cfg(test)]
mod log_tests {
    use super::*;

    #[test]
    fn a_spent_budget_is_reported_once_per_window() {
        let (tx, rx) = crossbeam_channel::unbounded();
        let mut sink = LogSink::new("b".into(), tx);
        for i in 0..LOG_BUDGET.0 + 50 {
            sink.line(LogLevel::Info, &format!("{i}"));
        }
        let reports: Vec<_> = rx.try_iter().collect();
        let lines = reports
            .iter()
            .filter(|r| matches!(r, RuntimeReport::Log { .. }))
            .count();
        let dropped = reports
            .iter()
            .filter(|r| matches!(r, RuntimeReport::LogsDropped { bot_id } if bot_id == "b"))
            .count();
        assert_eq!(lines, LOG_BUDGET.0 as usize);
        assert_eq!(dropped, 1);
    }

    #[test]
    fn refusals_are_reported_once_per_window() {
        let (tx, rx) = crossbeam_channel::unbounded();
        let sink = LogSink::new("b".into(), tx);
        sink.refused("capability timers is not granted");
        sink.refused("capability timers is not granted");
        let got: Vec<_> = rx.try_iter().collect();
        assert_eq!(
            got,
            [RuntimeReport::Refused {
                bot_id: "b".into(),
                what: "capability timers is not granted".into()
            }]
        );
    }
}
