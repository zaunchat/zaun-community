//! [`Bots`]: the runtime and the bridge thread, started together and stopped on drop.

use std::sync::Arc;
use std::thread::JoinHandle;

use crossbeam_channel::{Sender, bounded};
use zaun_bot_runtime::{Runtime, RuntimeConfig};
use zaun_community_engine::clock::Clock;
use zaun_community_engine::repo::bot_logs::NewEntry;

/// A bot's log entry on its way to the engine.
pub type LogLine = (zaun_community_protocol::ids::BotId, NewEntry);

/// Hands log entries to the engine without waiting; gives them back when it cannot.
pub type LogSender = Box<dyn Fn(Vec<LogLine>) -> Result<(), Vec<LogLine>> + Send>;

/// The `LogSender` onto the engine's admin queue (`AdminJob::BotLogs`).
pub fn log_sender(admin: Sender<crate::runtime::AdminJob>) -> LogSender {
    use crate::runtime::AdminJob;
    Box::new(
        move |lines| match admin.try_send(AdminJob::BotLogs(lines)) {
            Ok(()) => Ok(()),
            Err(e) => match e.into_inner() {
                AdminJob::BotLogs(lines) => Err(lines),
                _ => Ok(()),
            },
        },
    )
}
use zaun_community_protocol::keys::PublicKey;

use super::bridge;
use super::logs::BotLogs;
use crate::prelude::*;
use crate::runtime::LocalLink;

/// The running bridge; dropping it stops the bridge and every bot.
#[derive(Debug)]
pub struct Bots {
    logs: Arc<BotLogs>,
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

/// What the bridge needs.
#[allow(missing_debug_implementations)]
pub struct BotsSetup {
    /// The engine's local link.
    pub link: LocalLink,
    /// The runtime's settings (cache, storage, HTTP).
    pub runtime: RuntimeConfig,
    /// The host key welcomes must prove.
    pub host_key: PublicKey,
    /// Attachment storage, for bots' uploads.
    pub files: Arc<Files>,
    /// The host clock.
    pub clock: Arc<dyn Clock>,
    /// `[bots] voice_direct`: bots may send voice media without a relay.
    pub voice_direct: bool,
    /// `[bots] review_timeout_ms`: how long a review bot's `on-review` may take.
    pub review_timeout_ms: u64,
    /// Where crash reports go: the engine's admin queue.
    pub crashed: Box<dyn Fn(zaun_community_protocol::ids::BotId) + Send>,
    /// Where log entries go for `bot.logs`: the engine's admin queue, never waiting. A full
    /// queue hands them back, and the bridge tries again on its next timer.
    pub log_entries: LogSender,
    /// Each bot's HTTP and storage-write budgets.
    pub budgets: crate::bots::convert::BotBudgets,
}

impl Bots {
    /// Starts the runtime and the bridge thread, and attaches to the local link.
    ///
    /// # Errors
    /// [`HostError::Bots`] when the runtime cannot start.
    pub fn start(setup: BotsSetup, log: Logger) -> Result<Self, HostError> {
        let runtime =
            Runtime::start(setup.runtime.clone()).map_err(|e| HostError::Bots(e.to_string()))?;
        let (out_tx, out_rx) = bounded(1_024);
        let (req_tx, req_rx) = bounded(1_024);
        let (stop_tx, stop_rx) = bounded::<()>(0);
        setup.link.attach(out_tx);
        let logs = Arc::new(BotLogs::default());
        let bridge_logs = Arc::clone(&logs);
        let thread = std::thread::Builder::new()
            .name("zaun-bots".to_owned())
            .spawn(move || {
                bridge::Bridge::new(setup, runtime, req_tx, bridge_logs, log)
                    .run(&out_rx, &req_rx, &stop_rx);
            })
            .map_err(|e| HostError::Bots(e.to_string()))?;
        Ok(Self {
            logs,
            stop: Some(stop_tx),
            thread: Some(thread),
        })
    }
}

impl Bots {
    /// Every bot's recent log lines.
    #[must_use]
    pub fn logs(&self) -> Arc<BotLogs> {
        Arc::clone(&self.logs)
    }
}

impl Drop for Bots {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
