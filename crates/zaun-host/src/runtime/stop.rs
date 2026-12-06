//! How a [`Pipeline`] stops, and the queues it hands out while it runs.

use std::sync::Arc;
use std::thread::JoinHandle;

use crossbeam_channel::Sender;

use super::admin::AdminJob;
use super::local::LocalLink;
use super::pipeline::Pipeline;

impl Pipeline {
    /// Stops the engine after the event it is handling, then lets the sender flush every
    /// effect already produced. Idempotent.
    pub(crate) fn stop_engine(&mut self) {
        drop(self.stop.take());
        drop(self.inbound.take());
        drop(self.local.take());
        drop(self.reports.take());
        drop(self.admin.take());
        drop(self.effects.take());
        join(self.engine.take());
        join(self.sender.take());
    }

    /// Waits for the reader thread: it ends when the client closes or exits.
    pub(crate) fn join_reader(&mut self) {
        join(self.reader.take());
    }

    /// Waits for the engine to handle everything the finished reader queued: the reader's
    /// end closed the inbound channel, so the engine returns once it is empty. Without this,
    /// `stop_engine` races the queued inputs (`select!` picks among ready channels at random).
    #[cfg(test)]
    pub(crate) fn drain_engine(&mut self) {
        drop(self.local.take());
        join(self.engine.take());
    }

    /// The link for local transports (hosted bots); `None` once the engine stopped.
    /// The engine's admin queue (operator bot commands, crash reports).
    pub(crate) fn admin(&self) -> Option<Sender<AdminJob>> {
        self.admin.clone()
    }

    pub(crate) fn local_link(&self) -> Option<LocalLink> {
        let inbound = self.local.clone()?;
        Some(LocalLink::new(inbound, Arc::clone(&self.route)))
    }
}

pub(super) fn join(handle: Option<JoinHandle<()>>) {
    if let Some(h) = handle {
        // A panicked thread has already printed its message; there is nothing to recover.
        let _ = h.join();
    }
}
