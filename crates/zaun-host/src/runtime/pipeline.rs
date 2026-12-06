//! [`Pipeline`]: the running threads and the channels between them, and how the engine
//! thread starts.

use std::sync::Arc;
use std::thread::JoinHandle;

use crossbeam_channel::{Receiver, Sender, bounded};
use zaun_community_engine::clock::Clock;
use zaun_community_engine::transport::{Effects, Inbound};

use super::admin::{ADMIN_CAPACITY, AdminJob};
use super::core::Core;
use super::local::LocalRoute;
use super::{engine_loop, silence};
use crate::error::HostError;
use crate::log::Logger;

/// Inbound events queued for the engine before the reader waits (backpressure).
pub const INBOUND_CAPACITY: usize = 256;
/// Effect batches queued for the sender before the engine waits.
pub const EFFECTS_CAPACITY: usize = 256;

/// Transfer reports the sender thread may queue for the engine.
pub const REPORTS_CAPACITY: usize = 64;

pub(super) fn spawn(
    name: &str,
    f: impl FnOnce() + Send + 'static,
) -> Result<JoinHandle<()>, HostError> {
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(f)
        .map_err(HostError::Thread)
}

/// The running threads and the channels between them.
#[derive(Debug)]
pub(crate) struct Pipeline {
    pub(super) stop: Option<Sender<()>>,
    pub(super) inbound: Option<Sender<Inbound>>,
    /// The inbound queue as local transports (hosted bots) see it.
    pub(super) local: Option<Sender<Inbound>>,
    pub(super) route: Arc<LocalRoute>,
    pub(super) reports: Option<Sender<Inbound>>,
    pub(super) admin: Option<Sender<AdminJob>>,
    pub(super) effects: Option<Receiver<Effects>>,
    pub(super) engine: Option<JoinHandle<()>>,
    pub(super) sender: Option<JoinHandle<()>>,
    pub(super) reader: Option<JoinHandle<()>>,
    /// When the reader last saw a member frame; the engine thread checks it.
    pub(super) silence: Arc<silence::Silence>,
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
        let (admin_tx, admin_rx) = bounded(ADMIN_CAPACITY);
        let (ready_tx, ready_rx) = bounded(1);
        let silence = Arc::new(silence::Silence::new(Arc::clone(&clock)));
        let engine_silence = Arc::clone(&silence);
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
                &engine_loop::Inputs {
                    inbound: inbound_rx,
                    reports: reports_rx,
                    stop: stop_rx,
                    admin: admin_rx,
                    silence: engine_silence,
                },
                &effects_tx,
                log,
            );
        })?;
        let opened = ready_rx.recv().unwrap_or(Err(HostError::EngineStopped));
        let mut pipeline = Self {
            stop: Some(stop_tx),
            local: Some(inbound_tx.clone()),
            route: Arc::new(LocalRoute::default()),
            inbound: Some(inbound_tx),
            reports: Some(reports_tx),
            admin: Some(admin_tx),
            effects: Some(effects_rx),
            engine: Some(engine),
            sender: None,
            reader: None,
            silence,
        };
        if let Err(e) = opened {
            pipeline.stop_engine();
            return Err(e);
        }
        Ok(pipeline)
    }
}
