//! The bridge thread: engine output for `bot:` connections, bots' calls, runtime reports.

mod engine_out;
mod presence;
mod requests;
mod watch;

use std::collections::HashMap;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, select};
use zaun_bot_runtime::{BotInput, Runtime, RuntimeReport, VoiceNotice};
use zaun_community_engine::transport::Inbound;
use zaun_community_protocol::client::ClientEvent;
use zaun_community_protocol::ids::BotId;

use super::BotsSetup;
use super::conn::BotConn;
use super::link::Request;
use crate::log::Logger;
use crate::runtime::LocalOutbound;

/// A bot's voice notice.
type Notice = (BotId, VoiceNotice);

/// How often sessions' retry and ack timers run.
const TIMER_MS: u64 = 100;

pub(super) struct Bridge {
    setup: BotsSetup,
    runtime: Runtime,
    req_tx: Sender<Request>,
    conns: HashMap<BotId, BotConn>,
    /// Voice notices from bots' voice threads (ADR-0020), for `on-voice-event`.
    notices: (Sender<Notice>, Receiver<Notice>),
    logs: std::sync::Arc<super::BotLogs>,
    log: Logger,
    /// Interactions handed to bots and not answered yet (`watch.rs`).
    watch: watch::Watch,
    /// When engine output for a `bot:` connection the bridge does not know was last logged.
    unknown_warned_ms: Option<u64>,
    /// Bots whose thread was logged as stuck in one call, and those whose stream gapped.
    busy_warned: watch::Every,
    gap_warned: watch::Every,
}

impl Bridge {
    pub(super) fn new(
        setup: BotsSetup,
        runtime: Runtime,
        req_tx: Sender<Request>,
        logs: std::sync::Arc<super::BotLogs>,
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
        }
    }

    pub(super) fn run(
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
                self.log.warn(format_args!(
                    "bot {key}: {}",
                    watch::stage(Some(status))
                ));
            }
        }
    }

    /// Drains the session's outbound texts into the engine.
    fn transmit(&mut self, bot: BotId) {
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

    fn report(&mut self, report: RuntimeReport) {
        let now = self.setup.clock.now_ms();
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
            _ => {}
        }
        match report {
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

    fn session_events(&mut self, bot: BotId, events: Vec<ClientEvent>) {
        for event in events {
            self.session_event(bot, event);
        }
    }
}
