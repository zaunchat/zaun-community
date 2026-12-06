//! Hosted bots (ADR-0019): the bridge between the engine's in-process `bot:` connections
//! and the WebAssembly runtime.
//!
//! Each hosted bot gets a protocol client session over the local link, exactly like a member
//! over SimpleX, so the engine checks its commands, sends it events and expects its acks the
//! same way. The bridge thread owns the sessions and the [`Runtime`]; a bot's calls arrive as
//! [`Request`]s from its [`HostLink`](zaun_bot_runtime::HostLink) and wait for the engine's
//! answer.

mod bridge;
mod conn;
mod control;
pub(crate) mod convert;
mod link;
mod logs;
mod packages;
mod update_checks;
mod upload;
mod voice;
pub(crate) mod wx;

use std::sync::Arc;
use std::thread::JoinHandle;

use crossbeam_channel::{Sender, bounded};
use zaun_bot_runtime::{Runtime, RuntimeConfig};
use zaun_community_engine::clock::Clock;
use zaun_community_protocol::keys::PublicKey;

use crate::error::HostError;
use crate::files::Files;
use crate::log::Logger;
use crate::runtime::LocalLink;

pub use control::EngineBotControl;
pub use link::Request;
pub use logs::BotLogs;
pub use packages::AttachmentPackages;
pub use update_checks::{UpdateChecks, until_next};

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
    /// Where crash reports go: the engine's admin queue.
    pub crashed: Box<dyn Fn(zaun_community_protocol::ids::BotId) + Send>,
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

#[cfg(test)]
mod tests {
    #[test]
    fn the_engine_installs_exactly_the_worlds_the_runtime_runs() {
        assert_eq!(
            zaun_community_protocol::signed::SUPPORTED_WORLDS,
            zaun_bot_runtime::SUPPORTED_WORLDS
        );
    }
}
