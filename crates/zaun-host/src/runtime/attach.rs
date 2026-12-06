//! [`Pipeline::attach`]: the transport threads, started once the client is up.

use std::sync::Arc;

use super::pipeline::{Pipeline, spawn};
use super::transport_loops;
use crate::error::HostError;
use crate::files::Files;
use crate::log::Logger;
use crate::transport::{Port, TransportEvent};

impl Pipeline {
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
        let route = Arc::clone(&self.route);
        let silence = Arc::clone(&self.silence);
        self.sender = Some(spawn("zaun-transport-tx", move || {
            let out = transport_loops::Out {
                port: &*tx_port,
                files: &tx_files,
                route: &route,
            };
            transport_loops::send(&effects, &out, &reports, log);
        })?);
        self.reader = Some(spawn("zaun-transport-rx", move || {
            let gate = transport_loops::Limits {
                max_connections,
                silence: &silence,
            };
            transport_loops::read(events, &*port, &files, &inbound, &gate, log);
        })?);
        Ok(())
    }
}
