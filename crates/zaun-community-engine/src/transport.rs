//! The transport seam (ADR-0003, ADR-0012).
//!
//! The engine is sans-IO: a transport adapter turns its native events into [`Inbound`] values,
//! feeds them to [`crate::Engine`], and delivers the [`Outbound`] texts the engine returns. The
//! standalone host wraps `simplex-client` this way (`zaun-host`); tests use [`MemoryTransport`].
//!
//! A connection is one authenticated, encrypted pairwise channel to one client (a SimpleX
//! contact). The adapter names it with a stable [`TransportRef`] string; the engine assigns its
//! own connection id.

use std::collections::VecDeque;

/// The adapter's stable name for a connection (for SimpleX: the contact id as text).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TransportRef(pub String);

/// What a transport reports to the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inbound {
    /// A new pairwise connection finished connecting.
    Opened(TransportRef),
    /// A text message arrived on a connection.
    Text(TransportRef, String),
    /// The connection was removed by either side.
    Closed(TransportRef),
}

/// A text the engine wants delivered on a connection, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outbound {
    /// The connection.
    pub to: TransportRef,
    /// One transport message (a whole frame or one fragment, specification §5).
    pub text: String,
}

/// An engine decision about a connection that the adapter must carry out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    /// Remove the pairwise connection (ban, unbound deadline, rejection), after flushing the
    /// texts queued before this control.
    Close(TransportRef),
}

/// Everything the engine wants the adapter to do after one input.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Effects {
    /// Texts to send, in order.
    pub send: Vec<Outbound>,
    /// Connection controls, applied after `send`.
    pub control: Vec<Control>,
}

impl Effects {
    /// Appends `other`.
    pub fn extend(&mut self, other: Effects) {
        self.send.extend(other.send);
        self.control.extend(other.control);
    }

    /// Whether there is nothing to do.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.send.is_empty() && self.control.is_empty()
    }
}

/// The per-message text budget of the transport, in UTF-8 bytes (framing's `budget`).
///
/// For SimpleX this comes from `simplex_client::limits` in the host; the engine never depends
/// on `simplex-client`.
pub trait TextBudget {
    /// The largest text one transport message may carry.
    fn text_budget(&self) -> usize;
}

/// An in-memory transport for tests: a queue of inbound events and a log of what was sent.
#[derive(Debug, Default)]
pub struct MemoryTransport {
    /// Events waiting to be fed to the engine.
    pub inbound: VecDeque<Inbound>,
    /// Every text the engine sent, in order.
    pub sent: Vec<Outbound>,
    /// Every control the engine issued, in order.
    pub controls: Vec<Control>,
}

impl MemoryTransport {
    /// Records the engine's effects.
    pub fn apply(&mut self, effects: Effects) {
        self.sent.extend(effects.send);
        self.controls.extend(effects.control);
    }

    /// Removes and returns the texts sent to `to`, in order.
    pub fn take_for(&mut self, to: &TransportRef) -> Vec<String> {
        let (mine, rest): (Vec<_>, Vec<_>) = self.sent.drain(..).partition(|o| &o.to == to);
        self.sent = rest;
        mine.into_iter().map(|o| o.text).collect()
    }
}
