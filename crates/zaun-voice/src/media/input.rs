//! What the media thread is told and started with, and its timing limits.

use crate::prelude::*;

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::{Duration, Instant};

use zaun_community_protocol::command::voice::Joined;
use zaun_community_protocol::event::{VoiceKeys, VoiceKeysRequest, VoiceLeft, VoiceSignal};

use crate::relay::TurnServer;

/// The longest the thread sleeps without a reason.
pub(super) const IDLE: Duration = Duration::from_millis(500);

/// How long one TURN server has to give an allocation.
pub(super) const ALLOCATE_EACH: Duration = Duration::from_secs(4);

/// How long all of them have.
pub(crate) const ALLOCATE_WITHIN: Duration = Duration::from_secs(8);

/// The stay's first socket: the join's allocation and any direct path use it.
pub(super) const FIRST: u32 = 0;

/// A peer's signals kept while its connection waits for its allocation.
pub(super) const QUEUED_MAX: usize = 8;

/// A peer's candidates one connection tries, SDP and trickled together: a browser offers a
/// few per network interface and TURN transport, and each one takes a relay permission and
/// connectivity checks, so a peer cannot make this stay probe without end.
pub(super) const REMOTE_CANDIDATES_MAX: usize = 16;

/// What the media thread hears.
pub(crate) enum Input {
    /// A datagram on the stay's socket `sock`.
    Udp {
        sock: u32,
        from: SocketAddr,
        data: Vec<u8>,
    },
    /// Bytes from the TCP connection to the TURN server `leg` (an allocation's).
    Tcp {
        leg: u32,
        data: Vec<u8>,
    },
    /// That connection closed.
    TcpClosed {
        leg: u32,
    },
    Joined(VoiceParticipant),
    Updated(VoiceParticipant),
    Left(VoiceLeft),
    Signal(VoiceSignal),
    Keys(VoiceKeys),
    KeysRequest(VoiceKeysRequest),
    /// One Opus packet and the samples (48 kHz) it holds.
    Audio {
        frame: Vec<u8>,
        samples: u32,
    },
    SetSelf {
        mute: Option<bool>,
        deaf: Option<bool>,
    },
    HostGone,
    Stop,
}

/// Why no allocation was taken.
pub(super) enum Allocation {
    /// Every server failed or timed out; the text names no address or secret.
    Failed(String),
    /// The stay ended first.
    Stopped,
}

/// What a stay starts with.
pub(crate) struct Start {
    /// Counts frames that arrived and did not open.
    pub(crate) refused: Arc<AtomicU64>,
    pub(crate) me: MemberId,
    pub(crate) joined: Joined,
    pub(crate) keys: StayKeys,
    pub(crate) paths: Paths,
    /// The TURN servers to try in order, when `paths.relay`.
    pub(crate) turn: Vec<TurnServer>,
    /// The TLS configuration for `turns:` servers, when one is listed.
    pub(crate) tls: Option<Arc<rustls::ClientConfig>>,
    /// Said to the application once the stay begins (a relay this client cannot use).
    pub(crate) notice: Option<String>,
    pub(crate) host_ip: Option<IpAddr>,
    pub(crate) self_mute: bool,
    pub(crate) self_deaf: bool,
    /// Never undeafened, and no peer's keys installed (a hosted bot's stay).
    pub(crate) never_listen: bool,
    /// Wall time in ms (key packages and sender keys are stamped with it).
    pub(crate) wall: Box<dyn Fn() -> u64 + Send>,
    /// End the stay once every participant it reached was unreachable this long.
    pub(crate) stranded: Option<Duration>,
    /// The peers' addresses a direct path may try (all when `None`).
    pub(crate) reach: Option<fn(IpAddr) -> bool>,
    /// Rewrites this stay's SDP before it is sealed (tests only).
    pub(crate) rewrite_sdp: Option<fn(String) -> String>,
}

#[allow(
    clippy::disallowed_methods,
    reason = "str0m is driven by std Instants; the media thread keeps its own time"
)]
pub(super) fn now() -> Instant {
    Instant::now()
}
