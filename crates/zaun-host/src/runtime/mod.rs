//! Threads joined by bounded channels (ADR-0002): `zaun-transport-rx` reads client events,
//! `zaun-engine` owns the engine, `zaun-transport-tx` performs its effects.

mod core;
mod engine_loop;
#[cfg(test)]
mod fakes;
#[cfg(test)]
mod tests;
mod transport_loops;

use std::sync::Arc;
use std::thread::JoinHandle;

use crossbeam_channel::{Receiver, Sender, bounded};
use zaun_community_engine::clock::Clock;
use zaun_community_engine::transport::{Effects, Inbound};

pub use core::Core;
pub use engine_loop::TICK_MS;

use crate::error::HostError;
use crate::files::Files;
use crate::log::Logger;
use crate::transport::{Port, TransportEvent};

/// Inbound events queued for the engine before the reader waits (backpressure).
pub const INBOUND_CAPACITY: usize = 256;
/// Effect batches queued for the sender before the engine waits.
pub const EFFECTS_CAPACITY: usize = 256;

/// Transfer reports the sender thread may queue for the engine.
pub const REPORTS_CAPACITY: usize = 64;

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) -> Result<JoinHandle<()>, HostError> {
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(f)
        .map_err(HostError::Thread)
}

/// The running threads and the channels between them.
#[derive(Debug)]
pub(crate) struct Pipeline {
    stop: Option<Sender<()>>,
    inbound: Option<Sender<Inbound>>,
    reports: Option<Sender<Inbound>>,
    effects: Option<Receiver<Effects>>,
    engine: Option<JoinHandle<()>>,
    sender: Option<JoinHandle<()>>,
    reader: Option<JoinHandle<()>>,
}

impl Pipeline {
    /// Starts the engine thread, which opens the core with `open`, and waits until it is open.
    pub(crate) fn start_engine<C, F>(
        open: F,
        clock: Arc<dyn Clock>,
        log: Logger,
    ) -> Result<Self, HostError>
    where
        C: Core,
        F: FnOnce() -> Result<C, HostError> + Send + 'static,
    {
        let (stop_tx, stop_rx) = bounded::<()>(1);
        let (inbound_tx, inbound_rx) = bounded(INBOUND_CAPACITY);
        // Transfer reports from the sender thread: a channel of their own, so the engine
        // still stops when the reader's `inbound` closes.
        let (reports_tx, reports_rx) = bounded(REPORTS_CAPACITY);
        let (effects_tx, effects_rx) = bounded(EFFECTS_CAPACITY);
        let (ready_tx, ready_rx) = bounded(1);
        let engine = spawn("zaun-engine", move || {
            let core = match open() {
                Ok(core) => core,
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            let _ = ready_tx.send(Ok(()));
            engine_loop::run(
                core,
                &clock,
                &inbound_rx,
                &reports_rx,
                &stop_rx,
                &effects_tx,
                log,
            );
        })?;
        let opened = ready_rx.recv().unwrap_or(Err(HostError::EngineStopped));
        let mut pipeline = Self {
            stop: Some(stop_tx),
            inbound: Some(inbound_tx),
            reports: Some(reports_tx),
            effects: Some(effects_rx),
            engine: Some(engine),
            sender: None,
            reader: None,
        };
        if let Err(e) = opened {
            pipeline.stop_engine();
            return Err(e);
        }
        Ok(pipeline)
    }

    /// Starts the transport threads: the sender over `port`, the reader over `events`.
    pub(crate) fn attach<P: Port>(
        &mut self,
        port: Arc<P>,
        events: impl Iterator<Item = TransportEvent> + Send + 'static,
        files: Arc<Files>,
        max_connections: usize,
        log: Logger,
    ) -> Result<(), HostError> {
        let (Some(inbound), Some(effects), Some(reports)) = (
            self.inbound.take(),
            self.effects.take(),
            self.reports.take(),
        ) else {
            return Err(HostError::EngineStopped);
        };
        let tx_port = Arc::clone(&port);
        let tx_files = Arc::clone(&files);
        self.sender = Some(spawn("zaun-transport-tx", move || {
            transport_loops::send(&effects, &*tx_port, &tx_files, &reports, log);
        })?);
        self.reader = Some(spawn("zaun-transport-rx", move || {
            transport_loops::read(events, &*port, &files, &inbound, max_connections, log);
        })?);
        Ok(())
    }

    /// Stops the engine after the event it is handling, then lets the sender flush every
    /// effect already produced. Idempotent.
    pub(crate) fn stop_engine(&mut self) {
        drop(self.stop.take());
        drop(self.inbound.take());
        drop(self.reports.take());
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
        join(self.engine.take());
    }
}

fn join(handle: Option<JoinHandle<()>>) {
    if let Some(h) = handle {
        // A panicked thread has already printed its message; there is nothing to recover.
        let _ = h.join();
    }
}
