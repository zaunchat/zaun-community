//! One peer link and the sockets and TURN allocations under it.

use crate::prelude::*;

use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use crossbeam_channel::Sender;
use str0m::Rtc;
use str0m::change::SdpPendingOffer;
use str0m::media::Mid;

use crate::relay::Relay;

/// One media connection.
pub(super) struct Link {
    pub(super) member: MemberId,
    pub(super) rtc: Rtc,
    pub(super) mid: Option<Mid>,
    pub(super) pending: Option<SdpPendingOffer>,
    pub(super) connected: bool,
    /// It was connected once in this stay.
    pub(super) was_up: bool,
    pub(super) timeout: Instant,
    /// Its TURN allocation, when the stay relays.
    pub(super) turn: Option<Turn>,
    /// Its allocation is up (or the stay does not relay): it may offer and answer.
    pub(super) ready: bool,
    /// It makes the offer, once ready.
    pub(super) offers: bool,
    /// The peer's signals that came before it was ready.
    pub(super) queued: Vec<Signal>,
    /// The peer's candidates tried so far (at most [`REMOTE_CANDIDATES_MAX`](super::input::REMOTE_CANDIDATES_MAX)).
    pub(super) remote: usize,
}

/// One of the stay's UDP sockets, and the flag that stops its reader.
pub(super) struct Sock {
    pub(super) socket: Arc<UdpSocket>,
    pub(super) local: SocketAddr,
    pub(super) stop: Arc<AtomicBool>,
}

/// One TURN allocation: a connection's, or the join's until a connection takes it.
pub(super) struct Turn {
    pub(super) relay: Relay,
    /// The socket it uses ([`FIRST`](super::input::FIRST) over TCP, where it sends nothing).
    pub(super) sock: u32,
    /// The TURN server's address, over UDP.
    pub(super) server: Option<SocketAddr>,
    /// Its TCP connection, over TCP or TLS.
    pub(super) tcp: Option<u32>,
    /// When it must be up.
    pub(super) due: Instant,
}

/// Where a connection's output goes.
pub(super) struct Out<'a> {
    pub(super) events: &'a Sender<VoiceEvent>,
}

impl Out<'_> {
    pub(super) fn emit(&self, e: VoiceEvent) {
        // A full queue drops the event: blocking would stall the media of everyone.
        let _ = self.events.try_send(e);
    }
}
