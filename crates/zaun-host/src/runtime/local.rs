//! Local connections inside the host process (ADR-0019): a hosted bot's connection is
//! `TransportRef("bot:<id>")`. Its input goes straight into the engine's inbound queue, and the
//! engine's texts and controls for it come back here instead of going to SimpleX.

use std::sync::{Arc, Mutex, PoisonError};

use crossbeam_channel::Sender;
use zaun_community_engine::transport::{Control, Effects, Inbound, TransportRef};

/// The prefix of every local connection's [`TransportRef`].
pub const LOCAL_PREFIX: &str = "bot:";

/// Whether `to` names a local connection.
#[must_use]
pub fn is_local(to: &TransportRef) -> bool {
    to.0.starts_with(LOCAL_PREFIX)
}

/// What the engine wants done on a local connection, in the engine's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalOutbound {
    /// A frame for the connection `to`.
    Text {
        /// The local connection.
        to: TransportRef,
        /// One frame (`zaun:1:…`).
        text: String,
    },
    /// A control naming a local connection (`Close`, `ReceiveFile`, `SendFile`).
    Control(Control),
}

/// Where local outbound goes: at most one receiver, registered by the bot runtime.
#[derive(Debug, Default)]
pub(crate) struct LocalRoute {
    slot: Mutex<Option<Sender<LocalOutbound>>>,
}

impl LocalRoute {
    fn set(&self, tx: Option<Sender<LocalOutbound>>) {
        *self.slot.lock().unwrap_or_else(PoisonError::into_inner) = tx;
    }

    /// Delivers one item; `false` when nobody is registered or the receiver is gone.
    fn deliver(&self, item: LocalOutbound) -> bool {
        let slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        slot.as_ref().is_some_and(|tx| tx.send(item).is_ok())
    }

    /// Moves every text and control of `batch` that names a local connection to the
    /// registered receiver, texts first, then controls (the order the engine requires).
    /// Returns how many items had no receiver.
    pub(crate) fn take_local(&self, batch: &mut Effects) -> usize {
        let mut dropped = 0;
        let (local, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut batch.send)
            .into_iter()
            .partition(|o| is_local(&o.to));
        batch.send = rest;
        for out in local {
            let item = LocalOutbound::Text {
                to: out.to,
                text: out.text,
            };
            dropped += usize::from(!self.deliver(item));
        }
        let (local, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut batch.control)
            .into_iter()
            .partition(control_is_local);
        batch.control = rest;
        for control in local {
            dropped += usize::from(!self.deliver(LocalOutbound::Control(control)));
        }
        dropped
    }
}

fn control_is_local(control: &Control) -> bool {
    match control {
        Control::Close(to) | Control::SendFile { to, .. } | Control::SendImage { to, .. } => {
            is_local(to)
        }
        Control::ReceiveFile { from, .. } => is_local(from),
        Control::RemoveFile(_)
        | Control::PrepareFile(_)
        | Control::DeleteRelay { .. }
        | Control::ForgetRelay(_)
        | Control::FetchRelay { .. }
        | Control::DropImage { .. } => false,
        // Hosted bots are loaded and stopped by the bot runtime, never by SimpleX.
        Control::Bot(_) => true,
    }
}

/// A handle for a local transport (the bot runtime): it feeds the engine and receives the
/// engine's output for `bot:` connections.
#[derive(Debug, Clone)]
pub struct LocalLink {
    inbound: Sender<Inbound>,
    route: Arc<LocalRoute>,
}

impl LocalLink {
    pub(crate) const fn new(inbound: Sender<Inbound>, route: Arc<LocalRoute>) -> Self {
        Self { inbound, route }
    }

    /// The engine's inbound queue. Send only `bot:` refs on it (`Opened`, `Text`, `Closed`,
    /// file reports); it is bounded, so a send waits while the engine is busy.
    #[must_use]
    pub const fn inbound(&self) -> &Sender<Inbound> {
        &self.inbound
    }

    /// Registers the receiver of local output, replacing any earlier one.
    pub fn attach(&self, tx: Sender<LocalOutbound>) {
        self.route.set(Some(tx));
    }

    /// Unregisters it: local output is dropped until the next [`LocalLink::attach`].
    pub fn detach(&self) {
        self.route.set(None);
    }

    #[cfg(test)]
    pub(crate) fn route_for_tests(&self) -> Arc<LocalRoute> {
        Arc::clone(&self.route)
    }
}
