//! [`Bridge`]: the bridge thread's state, its loop and its timers.

use std::collections::HashMap;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, select};
use zaun_bot_runtime::{BotInput, Runtime, VoiceNotice};
use zaun_community_protocol::ids::BotId;

use super::watch;
use crate::bots::BotsSetup;
use crate::bots::conn::BotConn;
use crate::bots::link::Request;
use crate::log::Logger;
use crate::runtime::LocalOutbound;

/// A bot's voice notice.
pub(super) type Notice = (BotId, VoiceNotice);

/// How often sessions' retry and ack timers run.
const TIMER_MS: u64 = 100;

pub(in crate::bots) struct Bridge {
    pub(super) setup: BotsSetup,
    pub(super) runtime: Runtime,
    pub(super) req_tx: Sender<Request>,
    pub(super) conns: HashMap<BotId, BotConn>,
    /// Voice notices from bots' voice threads (ADR-0020), for `on-voice-event`.
    pub(super) notices: (Sender<Notice>, Receiver<Notice>),
    pub(super) logs: std::sync::Arc<crate::bots::BotLogs>,
    pub(super) log: Logger,
    /// Interactions handed to bots and not answered yet (`watch.rs`).
    pub(super) watch: watch::Watch,
    /// When engine output for a `bot:` connection the bridge does not know was last logged.
    pub(super) unknown_warned_ms: Option<u64>,
    /// Bots whose thread was logged as stuck in one call, and those whose stream gapped.
    pub(super) busy_warned: watch::Every,
    pub(super) gap_warned: watch::Every,
    /// Review items handed to bots and not answered yet (`review.rs`).
    pub(super) reviews: super::review::Pending,
    /// Log entries not yet handed to the engine (`reports.rs`).
    pub(super) log_lines: Vec<crate::bots::start::LogLine>,
    /// When they last went to the engine.
    pub(super) logs_flushed_ms: u64,
}

impl Bridge {
    pub(in crate::bots) fn new(
        setup: BotsSetup,
        runtime: Runtime,
        req_tx: Sender<Request>,
        logs: std::sync::Arc<crate::bots::BotLogs>,
        log: Logger,
    ) -> Self {
        Self {
            setup,
            runtime,
            req_tx,
            conns: HashMap::new(),
            notices: crossbeam_channel::bounded(1_024),
            logs,
            log,
            watch: watch::Watch::default(),
            unknown_warned_ms: None,
            busy_warned: watch::Every::default(),
            gap_warned: watch::Every::default(),
            reviews: super::review::Pending::default(),
            log_lines: Vec::new(),
            logs_flushed_ms: 0,
        }
    }

    pub(in crate::bots) fn run(
        mut self,
        out: &Receiver<LocalOutbound>,
        reqs: &Receiver<Request>,
        stop: &Receiver<()>,
    ) {
        let reports = self.runtime.reports();
        let notices = self.notices.1.clone();
        loop {
            select! {
                recv(stop) -> _ => break,
                recv(out) -> msg => match msg {
                    Ok(item) => self.engine_output(item),
                    Err(_) => break,
                },
                recv(reqs) -> msg => if let Ok(req) = msg { self.request(req) },
                recv(reports) -> msg => if let Ok(report) = msg { self.report(report) },
                recv(notices) -> msg => if let Ok((bot, n)) = msg {
                    let _ = self.runtime.deliver(&bot.to_b64(), BotInput::Voice(n));
                },
                default(Duration::from_millis(TIMER_MS)) => self.timers(),
            }
        }
        let bots: Vec<BotId> = self.conns.keys().copied().collect();
        for bot in bots {
            self.save_cursors(bot, true);
        }
        for (bot, mut conn) in self.conns.drain() {
            conn.fail_all("host stopping");
            self.runtime.unload(&bot.to_b64());
        }
    }

    fn timers(&mut self) {
        let now = self.setup.clock.now_ms();
        let bots: Vec<BotId> = self.conns.keys().copied().collect();
        for bot in bots {
            let events = match self.conns.get_mut(&bot) {
                Some(c) => c.session.poll_timeouts(now),
                None => continue,
            };
            self.session_events(bot, events);
            self.transmit(bot);
            self.flush_presence(bot);
        }
        self.check_stuck(now);
        self.flush_logs();
    }

    /// Logs the interactions bots were handed and have not answered (`watch.rs`).
    fn check_stuck(&mut self, now: u64) {
        for s in self.watch.stuck(now) {
            let key = s.bot.to_b64();
            let stage = watch::stage(self.runtime.status(&key));
            let others = match s.others {
                0 => String::new(),
                n => format!(" ({n} more of its interactions too)"),
            };
            self.log.warn(format_args!(
                "bot {key}: interaction {} not answered {} s after it was delivered{others};                  stopped at {stage}",
                s.interaction,
                s.age_ms / 1_000,
            ));
        }
        let bots: Vec<BotId> = self.conns.keys().copied().collect();
        for bot in bots {
            let key = bot.to_b64();
            let Some(status) = self.runtime.status(&key) else {
                continue;
            };
            let long = status
                .busy_for
                .is_some_and(|d| d.as_millis() >= u128::from(watch::BUSY_MS));
            if long && self.busy_warned.due(bot, now) {
                self.log
                    .warn(format_args!("bot {key}: {}", watch::stage(Some(status))));
            }
        }
    }
}
