//! The media thread of one stay: a str0m connection per other participant, the roster and
//! keys, and the frames in and out.
//!
//! str0m is sans-IO: every change to a connection is followed by draining its output until it
//! asks for a timeout. The thread waits on one channel for the network, the host's voice
//! events, the application's frames and the next timeout, whichever comes first.
//!
//! When the stay relays (the default), the thread first takes a TURN allocation, so a join
//! returns only once the relay works. Every connection then relays through an allocation of
//! its own, as a browser's does: the first connection takes the join's, each other one a new
//! allocation on the same server, from its own socket (or TCP connection), released when the
//! connection closes. A connection offers only its relayed address, so it offers or answers
//! once that is up, and every datagram leaves through [`Wire`] to the TURN server.
//!
//! One allocation for every connection runs out: a TURN server may serve only so many peer
//! addresses per allocation (Cloudflare's, about ten, drops the rest without a word), a
//! browser offers a relay candidate per TURN transport (five with Cloudflare's URLs), and
//! TURN cannot take a permission back. A stay that stays, like a hosted bot's, then went
//! silent for everyone who joined after the first two browsers.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::format::Codec;
use str0m::media::{Direction, Frequency, MediaKind, MediaTime, Mid};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input as RtcInput, Output, Rtc, RtcConfig};
use zaun_community_protocol::command::object::{Opaque, VoiceParticipant};
use zaun_community_protocol::command::voice::{Joined, KeysRequest, Signal as SignalBody};
use zaun_community_protocol::event::{VoiceKeys, VoiceKeysRequest, VoiceLeft, VoiceSignal};
use zaun_community_protocol::ids::{MemberId, VoiceSessionId};

use super::VoiceEvent;
use super::keys::StayKeys;
use super::policy::{self, Paths};
use super::relay::{Leg, Relay, RelayNews, TurnServer, Wire};
use super::signal::Signal;
use super::stay::{Act, HostInput, Stay};
use super::worker::Cmd;

mod stranded;

use stranded::Stranded;

/// The longest the thread sleeps without a reason.
const IDLE: Duration = Duration::from_millis(500);
/// How long one TURN server has to give an allocation.
const ALLOCATE_EACH: Duration = Duration::from_secs(4);
/// How long all of them have.
pub(crate) const ALLOCATE_WITHIN: Duration = Duration::from_secs(8);
/// The stay's first socket: the join's allocation and any direct path use it.
const FIRST: u32 = 0;
/// A peer's signals kept while its connection waits for its allocation.
const QUEUED_MAX: usize = 8;
/// A peer's candidates one connection tries, SDP and trickled together: a browser offers a
/// few per network interface and TURN transport, and each one takes a relay permission and
/// connectivity checks, so a peer cannot make this stay probe without end.
const REMOTE_CANDIDATES_MAX: usize = 16;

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
enum Allocation {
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
fn now() -> Instant {
    Instant::now()
}

/// One media connection.
struct Link {
    member: MemberId,
    rtc: Rtc,
    mid: Option<Mid>,
    pending: Option<SdpPendingOffer>,
    connected: bool,
    /// It was connected once in this stay.
    was_up: bool,
    timeout: Instant,
    /// Its TURN allocation, when the stay relays.
    turn: Option<Turn>,
    /// Its allocation is up (or the stay does not relay): it may offer and answer.
    ready: bool,
    /// It makes the offer, once ready.
    offers: bool,
    /// The peer's signals that came before it was ready.
    queued: Vec<Signal>,
    /// The peer's candidates tried so far (at most [`REMOTE_CANDIDATES_MAX`]).
    remote: usize,
}

/// One of the stay's UDP sockets, and the flag that stops its reader.
struct Sock {
    socket: Arc<UdpSocket>,
    local: SocketAddr,
    stop: Arc<AtomicBool>,
}

/// One TURN allocation: a connection's, or the join's until a connection takes it.
struct Turn {
    relay: Relay,
    /// The socket it uses ([`FIRST`] over TCP, where it sends nothing).
    sock: u32,
    /// The TURN server's address, over UDP.
    server: Option<SocketAddr>,
    /// Its TCP connection, over TCP or TLS.
    tcp: Option<u32>,
    /// When it must be up.
    due: Instant,
}

/// Where a connection's output goes.
struct Out<'a> {
    events: &'a Sender<VoiceEvent>,
}

impl Out<'_> {
    fn emit(&self, e: VoiceEvent) {
        // A full queue drops the event: blocking would stall the media of everyone.
        let _ = self.events.try_send(e);
    }
}

struct Media {
    /// The roster, keys and rules; this thread is its transport.
    stay: Stay,
    paths: Paths,
    /// The stay's sockets: [`FIRST`], and one per connection relaying over UDP.
    sockets: BTreeMap<u32, Sock>,
    /// The first socket's address.
    local: SocketAddr,
    /// The TURN servers the join tries in order.
    turn: Vec<TurnServer>,
    /// The one that gave the join its allocation: every connection's comes from it too.
    server: Option<TurnServer>,
    tls: Option<Arc<rustls::ClientConfig>>,
    /// The id the next socket or TCP connection gets; another's bytes are stale.
    next_id: u32,
    /// Where the readers hand what they read.
    inputs: Sender<Input>,
    /// The join's allocation, until a connection takes it.
    spare: Option<Turn>,
    /// Why an allocation went away or never came: the stay ends (unless it may go direct).
    relay_lost: Option<&'static str>,
    stranded: Stranded,
    /// The peers' addresses a direct path may try (all when `None`).
    reach: Option<fn(IpAddr) -> bool>,
    rewrite_sdp: Option<fn(String) -> String>,
    /// The TURN client's clock starts here.
    base: Instant,
    links: BTreeMap<VoiceSessionId, Link>,
    refused: Arc<AtomicU64>,
    rtp: u64,
    events: Sender<VoiceEvent>,
    cmds: Sender<Cmd>,
    can_send: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    wall: Box<dyn Fn() -> u64 + Send>,
}

/// Starts the media thread and the socket reader. `ready` hears once whether the stay could
/// start: with a relay, only after the allocation is up.
pub(crate) fn spawn(
    start: Start,
    tx: Sender<Input>,
    rx: Receiver<Input>,
    events: Sender<VoiceEvent>,
    cmds: Sender<Cmd>,
    can_send: Arc<AtomicBool>,
    ready: Sender<Result<(), String>>,
) -> Result<Vec<JoinHandle<()>>, String> {
    // A relayed stay sends from the address that reaches its first TURN server.
    let ip = start
        .host_ip
        .or_else(|| {
            start
                .turn
                .first()
                .filter(|_| start.paths.relay)
                .and_then(|s| super::relay::route_ip(s.addr))
        })
        .or_else(default_ip)
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
    let socket = UdpSocket::bind(SocketAddr::new(ip, 0)).map_err(|e| format!("socket: {e}"))?;
    let local = socket.local_addr().map_err(|e| format!("socket: {e}"))?;
    let socket = Arc::new(socket);
    let stop = Arc::new(AtomicBool::new(false));
    let inputs = tx.clone();
    let reader = spawn_reader(Arc::clone(&socket), tx, FIRST, Arc::clone(&stop))
        .map_err(|e| format!("thread: {e}"))?;
    let turn = start
        .turn
        .into_iter()
        .filter(|s| s.addr.is_ipv4() == local.is_ipv4())
        .collect();
    let stay = Stay::new(
        start.me,
        &start.joined,
        start.keys,
        start.self_mute,
        start.self_deaf,
        start.never_listen,
    );
    let first = Sock {
        socket,
        local,
        stop: Arc::clone(&stop),
    };
    let mut media = Media {
        stay,
        paths: start.paths,
        sockets: BTreeMap::from([(FIRST, first)]),
        local,
        turn,
        server: None,
        tls: start.tls,
        next_id: FIRST + 1,
        inputs,
        spare: None,
        relay_lost: None,
        stranded: Stranded::new(start.stranded),
        reach: start.reach,
        rewrite_sdp: start.rewrite_sdp,
        base: now(),
        links: BTreeMap::new(),
        refused: start.refused,
        rtp: 0,
        events,
        cmds,
        can_send,
        stop: Arc::clone(&stop),
        wall: start.wall,
    };
    let joined = start.joined;
    let mut notice = start.notice;
    let thread = std::thread::Builder::new()
        .name("zaun-voice-media".into())
        .spawn(move || {
            let mut held = Vec::new();
            let started = if media.paths.relay {
                match media.allocate(&rx, &mut held) {
                    Ok(()) => Ok(()),
                    // The application accepted a direct path, and the host allows one.
                    Err(Allocation::Failed(text)) if media.paths.host => {
                        media.paths = Paths::DIRECT;
                        notice = Some(format!("{text}; using the direct path only"));
                        Ok(())
                    }
                    Err(Allocation::Failed(text)) => Err(text),
                    Err(Allocation::Stopped) => {
                        Err("the stay ended while its relay was being set up".into())
                    }
                }
            } else {
                Ok(())
            };
            let ok = started.is_ok();
            let _ = ready.send(started);
            if ok {
                if let Some(text) = notice {
                    media.emit(VoiceEvent::Warning(text));
                }
                media.begin(&joined);
                media.run(&rx, held);
            }
            media.stop.store(true, Ordering::Relaxed);
            media.can_send.store(false, Ordering::Relaxed);
            for session in media.links.keys().copied().collect::<Vec<_>>() {
                media.close(session);
            }
            if let Some(turn) = media.spare.take() {
                media.release(turn);
            }
        })
        .map_err(|e| {
            stop.store(true, Ordering::Relaxed);
            format!("thread: {e}")
        })?;
    Ok(vec![thread, reader])
}

/// The one way out of the socket (see [`Wire`]).
const fn wire(socket: &UdpSocket, paths: Paths, turn: Option<SocketAddr>) -> Wire<'_> {
    Wire {
        socket,
        direct: paths.host,
        turn,
    }
}

/// The way out of socket `sock` for an allocation on `server`: only to the TURN server, but
/// for a direct path on the first socket.
fn turn_wire(
    sockets: &BTreeMap<u32, Sock>,
    paths: Paths,
    sock: u32,
    server: Option<SocketAddr>,
) -> Option<Wire<'_>> {
    sockets.get(&sock).map(|s| Wire {
        socket: &s.socket,
        direct: sock == FIRST && paths.host,
        turn: server,
    })
}

/// Runs an allocation's timers and sends what it has due.
fn drive_turn(
    turn: &mut Turn,
    sockets: &BTreeMap<u32, Sock>,
    paths: Paths,
    t: Instant,
) -> Vec<RelayNews> {
    match turn_wire(sockets, paths, turn.sock, turn.server) {
        Some(w) => turn.relay.drive(&w, t),
        None => Vec::new(),
    }
}

impl Media {
    fn out(&self) -> Out<'_> {
        Out {
            events: &self.events,
        }
    }

    /// Takes an allocation on the first TURN server that gives one. Inputs that arrive
    /// meanwhile are kept in `held` for [`run`](Self::run); nothing is offered before.
    fn allocate(&mut self, rx: &Receiver<Input>, held: &mut Vec<Input>) -> Result<(), Allocation> {
        let all_by = now() + ALLOCATE_WITHIN;
        let servers = std::mem::take(&mut self.turn);
        if servers.is_empty() {
            return Err(Allocation::Failed(
                "no TURN relay of the host is reachable over this device's network".into(),
            ));
        }
        let mut why = None;
        let Some(socket) = self.sockets.get(&FIRST).map(|s| Arc::clone(&s.socket)) else {
            return Err(Allocation::Stopped);
        };
        for server in &servers {
            let leg = self.next_id;
            self.next_id += 1;
            let (mut relay, reader) =
                match Relay::allocate(self.local, server, self.base, self.tls.as_ref()) {
                    Ok(r) => r,
                    Err(text) => {
                        why = Some(text);
                        continue;
                    }
                };
            let turn_server = (server.leg == Leg::Udp).then_some(server.addr);
            let tcp = reader.is_some().then_some(leg);
            if let Some(stream) = reader
                && spawn_tcp_reader(stream, self.inputs.clone(), leg).is_err()
            {
                why = Some("the TCP connection to the host's TURN relay could not be read");
                continue;
            }
            let give_up = (now() + ALLOCATE_EACH).min(all_by);
            loop {
                let t = now();
                let news = relay.drive(&wire(&socket, self.paths, turn_server), t);
                if news.iter().any(|n| matches!(n, RelayNews::Allocated(_))) {
                    self.spare = Some(Turn {
                        relay,
                        sock: FIRST,
                        server: turn_server,
                        tcp,
                        due: t,
                    });
                    self.server = Some(server.clone());
                    return Ok(());
                }
                if news.contains(&RelayNews::Failed) || t >= give_up {
                    why = relay.failure().or(why);
                    break;
                }
                let wake = relay.wake().unwrap_or(t + IDLE).min(give_up);
                match rx.recv_timeout(wake.saturating_duration_since(t)) {
                    Ok(Input::Udp { sock, from, data })
                        if sock == FIRST && Some(from) == turn_server =>
                    {
                        let _ = relay.recv(from, self.local, &data, now());
                    }
                    Ok(Input::Tcp { leg: l, data }) if Some(l) == tcp => {
                        let _ = relay.recv_tcp(&data, now());
                    }
                    Ok(Input::TcpClosed { leg: l }) if Some(l) == tcp => {
                        why = Some(
                            relay
                                .failure()
                                .unwrap_or("the host's TURN relay closed the TCP connection"),
                        );
                        break;
                    }
                    // Nothing else may reach a stay that has not offered anything yet.
                    Ok(Input::Udp { .. } | Input::Tcp { .. } | Input::TcpClosed { .. })
                    | Err(RecvTimeoutError::Timeout) => {}
                    Ok(Input::Stop) | Err(RecvTimeoutError::Disconnected) => {
                        return Err(Allocation::Stopped);
                    }
                    Ok(other) => held.push(other),
                }
            }
            if now() >= all_by {
                break;
            }
        }
        Err(Allocation::Failed(
            why.unwrap_or(
                "the host's TURN relay gave no allocation (unreachable, or it refused the \
                 credentials)",
            )
            .into(),
        ))
    }

    /// Runs every allocation's timers, sends what they have due, and acts on what they say:
    /// a connection whose allocation came up offers or answers, one that never came or went
    /// away ends the stay (unless it may go direct).
    fn drive_relays(&mut self) {
        let t = now();
        let mut news: Vec<(Option<VoiceSessionId>, RelayNews)> = Vec::new();
        if let Some(turn) = self.spare.as_mut() {
            for n in drive_turn(turn, &self.sockets, self.paths, t) {
                news.push((None, n));
            }
        }
        for (session, link) in &mut self.links {
            let Some(turn) = link.turn.as_mut() else {
                continue;
            };
            for n in drive_turn(turn, &self.sockets, self.paths, t) {
                news.push((Some(*session), n));
            }
            if !link.ready && turn.relay.relayed().is_none() && turn.due <= t {
                news.push((Some(*session), RelayNews::Failed));
            }
        }
        for (session, n) in news {
            match (session, n) {
                (Some(session), RelayNews::Allocated(_)) => self.link_ready(session),
                (_, RelayNews::Allocated(_)) => {}
                (_, RelayNews::PermissionRefused) => self.emit(VoiceEvent::Warning(
                    "the media relay refused to reach a participant".into(),
                )),
                (Some(session), RelayNews::Failed) => self.turn_failed(session),
                (None, RelayNews::Failed) => {
                    self.relay_lost = Some("the media relay ended the allocation");
                }
            }
        }
    }

    /// A connection's allocation never came, or went away.
    fn turn_failed(&mut self, session: VoiceSessionId) {
        let Some(link) = self.links.get_mut(&session) else {
            return;
        };
        let up = link.ready;
        if self.paths.host {
            // The application accepted a direct path: the connection goes on without a relay.
            if let Some(turn) = link.turn.take() {
                self.release(turn);
            }
            if !up {
                self.link_ready(session);
            }
            return;
        }
        self.relay_lost = Some(if up {
            "the media relay ended the allocation"
        } else {
            "the media relay gave no allocation for a participant"
        });
    }

    /// An allocation for a new connection: the join's, if no connection took it yet, else a
    /// new one on the same server from a socket (or TCP connection) of its own.
    fn new_turn(&mut self) -> Result<Turn, &'static str> {
        if let Some(turn) = self.spare.take() {
            return Ok(turn);
        }
        let Some(server) = self.server.clone() else {
            return Err("the stay has no TURN relay to allocate on");
        };
        let id = self.next_id;
        self.next_id += 1;
        let due = now() + ALLOCATE_EACH;
        if server.leg == Leg::Udp {
            let socket = UdpSocket::bind(SocketAddr::new(self.local.ip(), 0))
                .map_err(|_| "a socket for the media relay could not be opened")?;
            let local = socket
                .local_addr()
                .map_err(|_| "a socket for the media relay could not be opened")?;
            let socket = Arc::new(socket);
            let (relay, _) = Relay::allocate(local, &server, self.base, self.tls.as_ref())?;
            let stop = Arc::new(AtomicBool::new(false));
            spawn_reader(
                Arc::clone(&socket),
                self.inputs.clone(),
                id,
                Arc::clone(&stop),
            )
            .map_err(|_| "a socket for the media relay could not be read")?;
            self.sockets.insert(
                id,
                Sock {
                    socket,
                    local,
                    stop,
                },
            );
            return Ok(Turn {
                relay,
                sock: id,
                server: Some(server.addr),
                tcp: None,
                due,
            });
        }
        let (relay, reader) = Relay::allocate(self.local, &server, self.base, self.tls.as_ref())?;
        if let Some(stream) = reader {
            spawn_tcp_reader(stream, self.inputs.clone(), id)
                .map_err(|_| "the TCP connection to the host's TURN relay could not be read")?;
        }
        Ok(Turn {
            relay,
            sock: FIRST,
            server: None,
            tcp: Some(id),
            due,
        })
    }

    /// Gives up an allocation (best effort) and stops its socket's reader.
    fn release(&mut self, mut turn: Turn) {
        if let Some(w) = turn_wire(&self.sockets, self.paths, turn.sock, turn.server) {
            turn.relay.release(&w, now());
        }
        if turn.sock != FIRST
            && let Some(sock) = self.sockets.remove(&turn.sock)
        {
            sock.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Closes a connection and gives up its allocation.
    fn close(&mut self, session: VoiceSessionId) {
        if let Some(mut link) = self.links.remove(&session) {
            link.rtc.disconnect();
            if let Some(turn) = link.turn.take() {
                self.release(turn);
            }
        }
    }

    /// A connection's allocation is up (or it goes without one): it offers its relayed
    /// address, and makes its offer or answers the one that came meanwhile.
    fn link_ready(&mut self, session: VoiceSessionId) {
        let paths = self.paths;
        let Some(link) = self.links.get_mut(&session) else {
            return;
        };
        if link.ready {
            return;
        }
        link.ready = true;
        if let Some(turn) = link.turn.as_ref()
            && let Some(relayed) = turn.relay.relayed()
            && let Some(base) = self.sockets.get(&turn.sock).map(|s| s.local)
            && let Ok(c) = Candidate::relayed(relayed, base, "udp")
            && policy::admits(paths, &c)
        {
            link.rtc.add_local_candidate(c);
        }
        let offers = link.offers;
        let queued = std::mem::take(&mut link.queued);
        if offers {
            self.offer(session);
        }
        for signal in queued {
            self.on_signal(session, signal);
        }
    }

    /// Lets every address in a peer's candidates reach its connection's allocation.
    fn permit(&mut self, session: VoiceSessionId, candidates: &[Candidate]) {
        if let Some(turn) = self.links.get_mut(&session).and_then(|l| l.turn.as_mut()) {
            let t = now();
            for c in candidates {
                turn.relay.permit(c.addr().ip(), t);
            }
        }
    }

    fn emit(&self, e: VoiceEvent) {
        self.out().emit(e);
    }

    fn update_can_send(&self) {
        self.can_send.store(self.stay.can_send(), Ordering::Relaxed);
    }

    fn wall(&self) -> u64 {
        (self.wall)()
    }

    /// The participants already in the channel: verify each and offer it a connection.
    fn begin(&mut self, joined: &Joined) {
        self.update_can_send();
        let acts = self.stay.begin(joined, self.wall());
        self.act(acts);
    }

    /// Carries out what the stay decided; `false` once the stay is over.
    fn act(&mut self, acts: Vec<Act>) -> bool {
        for a in acts {
            match a {
                Act::Open {
                    session,
                    member,
                    offer,
                } => {
                    let turn = if self.paths.relay {
                        match self.new_turn() {
                            Ok(turn) => Some(turn),
                            Err(_) if self.paths.host => None,
                            Err(why) => {
                                self.relay_lost = Some(why);
                                continue;
                            }
                        }
                    } else {
                        None
                    };
                    // The join's allocation is up already; a new one comes up in a moment.
                    let up = turn.as_ref().is_none_or(|t| t.relay.relayed().is_some());
                    let link = Link {
                        member,
                        rtc: self.new_rtc(),
                        mid: None,
                        pending: None,
                        connected: false,
                        was_up: false,
                        timeout: now(),
                        turn,
                        ready: false,
                        offers: offer,
                        queued: Vec::new(),
                        remote: 0,
                    };
                    self.close(session);
                    self.links.insert(session, link);
                    if up {
                        self.link_ready(session);
                    }
                }
                Act::Close(session) => self.close(session),
                Act::Signal(session, signal) => self.on_signal(session, signal),
                Act::Tell {
                    session,
                    member,
                    signal,
                } => self.send_signal(member, session, &signal),
                Act::Keys(body) => {
                    let _ = self.cmds.send(Cmd::Keys(body));
                }
                Act::RequestKeys(to) => {
                    let _ = self.cmds.send(Cmd::KeysRequest(KeysRequest { to }));
                }
                Act::Event(e) => self.emit(e),
                Act::End(e) => {
                    self.emit(e);
                    return false;
                }
            }
        }
        self.update_can_send();
        true
    }

    /// A connection with this stay's host candidate, if direct paths are allowed; its relayed
    /// one comes with its allocation ([`link_ready`](Self::link_ready)).
    fn new_rtc(&self) -> Rtc {
        let mut rtc = RtcConfig::new()
            .clear_codecs()
            .enable_opus(true, false)
            .build(now());
        if let Ok(c) = Candidate::host(self.local, "udp")
            && policy::admits(self.paths, &c)
        {
            rtc.add_local_candidate(c);
        }
        rtc
    }

    /// Seals `s` for `session`'s peer and has the worker send it.
    fn send_signal(&mut self, to: MemberId, session: VoiceSessionId, s: &Signal) {
        let rewritten = self.rewrite_sdp.and_then(|f| match s {
            Signal::Offer { sdp } => Some(Signal::Offer {
                sdp: f(sdp.clone()),
            }),
            Signal::Answer { sdp } => Some(Signal::Answer {
                sdp: f(sdp.clone()),
            }),
            Signal::Candidate { .. } | Signal::Keyed { .. } => None,
        });
        let data = match self
            .stay
            .seal_signal(&session, rewritten.as_ref().unwrap_or(s))
        {
            Ok(data) => data,
            Err(why) => return self.emit(VoiceEvent::Warning(why)),
        };
        let _ = self.cmds.send(Cmd::Signal(SignalBody {
            to,
            voice_session: session,
            data: Opaque(data),
        }));
    }

    /// The newcomer offers a connection to a participant already there.
    fn offer(&mut self, session: VoiceSessionId) {
        let paths = self.paths;
        let Some(link) = self.links.get_mut(&session) else {
            return;
        };
        let mut change = link.rtc.sdp_api();
        let mid = change.add_media(MediaKind::Audio, Direction::SendRecv, None, None, None);
        let Some((offer, pending)) = change.apply() else {
            return;
        };
        link.mid = Some(mid);
        link.pending = Some(pending);
        let sdp = policy::filter_sdp(paths, &offer.to_sdp_string());
        let member = link.member;
        self.drain(session);
        self.send_signal(member, session, &Signal::Offer { sdp });
    }

    fn run(&mut self, rx: &Receiver<Input>, held: Vec<Input>) {
        for input in held {
            if !self.step(input) {
                return;
            }
        }
        loop {
            self.drive_relays();
            if let Some(why) = self.relay_lost.filter(|_| !self.paths.host) {
                // Never fall back to a direct path: the stay ends.
                self.emit(VoiceEvent::Warning(why.into()));
                return self.emit(VoiceEvent::Ended {
                    reason: None,
                    moved_to: None,
                });
            }
            let t = now();
            if self.stranded(t) {
                self.emit(VoiceEvent::Warning(
                    "no participant was reachable for a while; the media relay is likely gone"
                        .into(),
                ));
                return self.emit(VoiceEvent::Ended {
                    reason: None,
                    moved_to: None,
                });
            }
            let activate = (self.stay.next_deadline())
                .map(|at| t + Duration::from_millis(at.saturating_sub(self.wall())));
            let turns = self
                .links
                .values()
                .filter_map(|l| l.turn.as_ref())
                .chain(self.spare.as_ref());
            let relays: Vec<Instant> = turns
                .flat_map(|turn| {
                    let due = turn.relay.relayed().is_none().then_some(turn.due);
                    turn.relay.wake().into_iter().chain(due)
                })
                .collect();
            let deadline = self
                .links
                .values()
                .map(|l| l.timeout)
                .chain(activate)
                .chain(relays)
                .min()
                .unwrap_or(t + IDLE)
                .min(t + IDLE);
            let wait = deadline.saturating_duration_since(t);
            match rx.recv_timeout(wait) {
                Ok(input) => {
                    if !self.step(input) {
                        return;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.on_time();
        }
    }

    /// Whether every connection that was up is down, long enough (see [`Stranded`]).
    fn stranded(&mut self, t: Instant) -> bool {
        let up = self.links.values().filter(|l| l.connected).count();
        let were_up = self
            .links
            .values()
            .filter(|l| l.was_up && !l.connected)
            .count();
        self.stranded.check(up, were_up, t)
    }

    /// Acts on one input; `false` when the stay is over.
    fn step(&mut self, input: Input) -> bool {
        let host = match input {
            Input::Stop => return false,
            Input::Udp { sock, from, data } => {
                self.on_udp(sock, from, &data);
                return true;
            }
            Input::Tcp { leg, data } => {
                self.on_tcp(leg, &data);
                return true;
            }
            Input::TcpClosed { leg } => {
                let spare = self.spare.as_ref().is_some_and(|t| t.tcp == Some(leg));
                let link = self
                    .links
                    .iter()
                    .find(|(_, l)| l.turn.as_ref().is_some_and(|t| t.tcp == Some(leg)))
                    .map(|(s, _)| *s);
                if spare {
                    self.relay_lost = Some("the host's TURN relay closed the TCP connection");
                } else if let Some(session) = link {
                    self.turn_failed(session);
                }
                return true;
            }
            Input::Audio { frame, samples } => {
                self.send_frame(&frame, samples);
                return true;
            }
            Input::SetSelf { mute, deaf } => {
                self.stay.set_self(mute, deaf);
                self.update_can_send();
                return true;
            }
            Input::HostGone => HostInput::Gone,
            Input::Joined(p) => HostInput::Joined(p),
            Input::Updated(p) => HostInput::Updated(p),
            Input::Left(l) => HostInput::Left(l),
            Input::Signal(s) => HostInput::Signal(s),
            Input::Keys(k) => HostInput::Keys(k),
            Input::KeysRequest(r) => HostInput::KeysRequest(r),
        };
        let acts = self.stay.on_host(host, self.wall());
        self.act(acts)
    }

    fn on_signal(&mut self, session: VoiceSessionId, signal: Signal) {
        let paths = self.paths;
        let Some(link) = self.links.get_mut(&session) else {
            return;
        };
        if !link.ready {
            // Answered (and its candidates permitted) once the allocation is up.
            if link.queued.len() < QUEUED_MAX {
                link.queued.push(signal);
            }
            return;
        }
        // A peer's candidates are its own choice: this stay tries only so many, directly only
        // where it may reach, and the relay needs a permission for each.
        let room = REMOTE_CANDIDATES_MAX.saturating_sub(link.remote);
        let reach = self.reach.filter(|_| paths.host);
        let (signal, theirs) = match signal {
            Signal::Offer { sdp } => {
                let (sdp, theirs) = policy::remote_sdp(&sdp, reach, room);
                (Signal::Offer { sdp }, theirs)
            }
            Signal::Answer { sdp } => {
                let (sdp, theirs) = policy::remote_sdp(&sdp, reach, room);
                (Signal::Answer { sdp }, theirs)
            }
            Signal::Candidate { c } => match policy::remote_candidate(&c, reach, room) {
                Some(cand) => (Signal::Candidate { c }, vec![cand]),
                None => return,
            },
            // The stay's own; never handed to a connection.
            Signal::Keyed { .. } => return,
        };
        link.remote += theirs.len();
        self.permit(session, &theirs);
        let Some(link) = self.links.get_mut(&session) else {
            return;
        };
        let member = link.member;
        let reply = match signal {
            Signal::Offer { sdp } => {
                match SdpOffer::from_sdp_string(&sdp)
                    .map_err(|e| e.to_string())
                    .and_then(|o| {
                        link.rtc
                            .sdp_api()
                            .accept_offer(o)
                            .map_err(|e| e.to_string())
                    }) {
                    Ok(answer) => Some(Signal::Answer {
                        sdp: policy::filter_sdp(paths, &answer.to_sdp_string()),
                    }),
                    Err(e) => {
                        self.emit(VoiceEvent::Warning(format!("an offer was refused: {e}")));
                        return;
                    }
                }
            }
            Signal::Answer { sdp } => {
                let Some(pending) = link.pending.take() else {
                    return;
                };
                if let Err(e) = SdpAnswer::from_sdp_string(&sdp)
                    .map_err(|e| e.to_string())
                    .and_then(|a| {
                        link.rtc
                            .sdp_api()
                            .accept_answer(pending, a)
                            .map_err(|e| e.to_string())
                    })
                {
                    self.emit(VoiceEvent::Warning(format!("an answer was refused: {e}")));
                    return;
                }
                None
            }
            Signal::Candidate { c } => {
                if let Ok(cand) = Candidate::from_sdp_string(&c) {
                    link.rtc.add_remote_candidate(cand);
                }
                None
            }
            Signal::Keyed { .. } => None,
        };
        self.drain(session);
        if let Some(reply) = reply {
            self.send_signal(member, session, &reply);
        }
    }

    /// A datagram on socket `sock`: from the TURN server, for the allocation there (the peers'
    /// datagrams go to its connection), or on a direct path.
    fn on_udp(&mut self, sock: u32, from: SocketAddr, data: &[u8]) {
        let Some(local) = self.sockets.get(&sock).map(|s| s.local) else {
            return;
        };
        let ours = |t: &Turn| t.sock == sock && t.server == Some(from);
        let owner = self
            .links
            .iter()
            .find(|(_, l)| l.turn.as_ref().is_some_and(ours))
            .map(|(s, _)| *s);
        if let Some(session) = owner {
            let Some(turn) = self.links.get_mut(&session).and_then(|l| l.turn.as_mut()) else {
                return;
            };
            let relayed = turn.relay.relayed();
            let got = turn.relay.recv(from, local, data, now());
            if let Some(relayed) = relayed {
                for (peer, bytes) in got {
                    self.feed_link(session, peer, relayed, &bytes);
                }
            }
            return;
        }
        if let Some(turn) = self.spare.as_mut().filter(|t| ours(t)) {
            // Nobody to hand a peer's datagram to yet; the server's answers keep it up.
            let _ = turn.relay.recv(from, local, data, now());
            return;
        }
        // Relayed only: nothing but the TURN server may reach this stay.
        if self.paths.host && sock == FIRST {
            self.feed(from, self.local, data);
        }
    }

    /// Bytes from TCP connection `leg` to the TURN server: the peers' datagrams it relayed.
    fn on_tcp(&mut self, leg: u32, data: &[u8]) {
        let owner = self
            .links
            .iter()
            .find(|(_, l)| l.turn.as_ref().is_some_and(|t| t.tcp == Some(leg)))
            .map(|(s, _)| *s);
        let Some(session) = owner else {
            if let Some(turn) = self.spare.as_mut().filter(|t| t.tcp == Some(leg)) {
                let _ = turn.relay.recv_tcp(data, now());
            }
            return;
        };
        let Some(turn) = self.links.get_mut(&session).and_then(|l| l.turn.as_mut()) else {
            return;
        };
        let relayed = turn.relay.relayed();
        let got = turn.relay.recv_tcp(data, now());
        if let Some(relayed) = relayed {
            for (peer, bytes) in got {
                self.feed_link(session, peer, relayed, &bytes);
            }
        }
    }

    /// A datagram a connection's own allocation relayed from its peer.
    fn feed_link(
        &mut self,
        session: VoiceSessionId,
        from: SocketAddr,
        to: SocketAddr,
        data: &[u8],
    ) {
        let Ok(r) = Receive::new(Protocol::Udp, from, to, data) else {
            return;
        };
        if let Some(link) = self.links.get_mut(&session) {
            // A stray or damaged datagram is the network's, not a reason to end the stay.
            let _ = link.rtc.handle_input(RtcInput::Receive(now(), r));
        }
        self.drain(session);
    }

    /// Hands a datagram that arrived at `to` (the socket, or the relayed address) to its
    /// connection.
    fn feed(&mut self, from: SocketAddr, to: SocketAddr, data: &[u8]) {
        let t = now();
        let Ok(r) = Receive::new(Protocol::Udp, from, to, data) else {
            return;
        };
        let input = RtcInput::Receive(t, r);
        let Some(session) = self
            .links
            .iter()
            .find(|(_, l)| l.rtc.accepts(&input))
            .map(|(s, _)| *s)
        else {
            return;
        };
        if let Some(link) = self.links.get_mut(&session)
            && link.rtc.handle_input(input).is_err()
        {
            // A stray or damaged datagram is the network's, not a reason to end the stay.
        }
        self.drain(session);
    }

    fn on_time(&mut self) {
        let t = now();
        let wall = self.wall();
        let acts = self.stay.on_time(wall);
        self.act(acts);
        let due: Vec<VoiceSessionId> = self
            .links
            .iter()
            .filter(|(_, l)| l.timeout <= t)
            .map(|(s, _)| *s)
            .collect();
        for session in due {
            if let Some(link) = self.links.get_mut(&session) {
                let _ = link.rtc.handle_input(RtcInput::Timeout(t));
            }
            self.drain(session);
        }
    }

    fn send_frame(&mut self, frame: &[u8], samples: u32) {
        if !self.can_send.load(Ordering::Relaxed) {
            return;
        }
        let Some(sealed) = self.stay.seal(frame) else {
            // No epoch active yet: the first key is still on its way to the peers.
            return;
        };
        let time = MediaTime::new(self.rtp, Frequency::FORTY_EIGHT_KHZ);
        self.rtp = self.rtp.wrapping_add(u64::from(samples));
        let sealed: Arc<[u8]> = sealed.into();
        let t = now();
        let sessions: Vec<VoiceSessionId> = self
            .links
            .iter()
            .filter(|(s, l)| l.connected && l.mid.is_some() && self.stay.sends_to(s))
            .map(|(s, _)| *s)
            .collect();
        for session in sessions {
            if let Some(link) = self.links.get_mut(&session)
                && let Some(mid) = link.mid
                && let Some(writer) = link.rtc.writer(mid)
            {
                let pt = writer
                    .payload_params()
                    .find(|p| p.spec().codec == Codec::Opus)
                    .map(|p| p.pt());
                if let Some(pt) = pt {
                    let _ = writer.write(pt, t, time, Arc::clone(&sealed));
                }
            }
            self.drain(session);
        }
    }

    /// Runs one connection until it wants a timeout: sends what it sends, acts on its events.
    fn drain(&mut self, session: VoiceSessionId) {
        let wall = (self.wall)();
        let Media {
            links,
            stay,
            refused,
            sockets,
            local,
            paths,
            events,
            ..
        } = self;
        let out = Out { events };
        let Some(link) = links.get_mut(&session) else {
            return;
        };
        loop {
            match link.rtc.poll_output() {
                Ok(Output::Timeout(t)) => {
                    link.timeout = t;
                    return;
                }
                Ok(Output::Transmit(t)) => {
                    match link.turn.as_mut() {
                        Some(turn) if turn.relay.relayed() == Some(t.source) => {
                            if let Some(w) = turn_wire(sockets, *paths, turn.sock, turn.server) {
                                turn.relay.send(&w, t.destination, &t.contents, now());
                            }
                        }
                        // Refused by the wire unless a direct path was accepted.
                        _ if t.source == *local => {
                            if let Some(w) = turn_wire(sockets, *paths, FIRST, None) {
                                w.send(t.destination, &t.contents);
                            }
                        }
                        _ => {}
                    }
                }
                Ok(Output::Event(e)) => {
                    on_event(link, &session, stay, refused, &out, e, wall);
                }
                Err(_) => {
                    link.connected = false;
                    link.timeout = now() + IDLE;
                    return;
                }
            }
        }
    }
}

fn on_event(
    link: &mut Link,
    session: &VoiceSessionId,
    stay: &mut Stay,
    refused: &AtomicU64,
    out: &Out<'_>,
    e: Event,
    wall: u64,
) {
    match e {
        Event::Connected => {
            link.connected = true;
            link.was_up = true;
            out.emit(VoiceEvent::Connected(link.member));
        }
        Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
            link.connected = false;
        }
        // ICE came back after a drop; `Connected` fires only once, for the first DTLS
        // handshake, so without this a short drop would silence the peer for good.
        Event::IceConnectionStateChange(
            IceConnectionState::Connected | IceConnectionState::Completed,
        ) => {
            link.connected = link.rtc.is_connected();
        }
        Event::MediaAdded(m) if m.kind == MediaKind::Audio => link.mid = Some(m.mid),
        // An empty payload (a sender's padding, bandwidth probes) carries nothing to open, and
        // a peer that is not played (deafened here, or server-muted or without SPEAK there)
        // is dropped before decrypting, uncounted.
        Event::MediaData(d)
            if Some(d.mid) == link.mid && stay.plays(session) && !d.data.is_empty() =>
        {
            match stay.open(session, &d.data, wall) {
                Some((member, frame)) => out.emit(VoiceEvent::Audio { member, frame }),
                None => {
                    refused.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        _ => {}
    }
}

/// The address of the default route, found without sending anything.
fn default_ip() -> Option<IpAddr> {
    let probe = UdpSocket::bind("0.0.0.0:0").ok()?;
    // TEST-NET-1 (RFC 5737): connecting a UDP socket sends nothing.
    probe.connect("192.0.2.1:9").ok()?;
    let ip = probe.local_addr().ok()?.ip();
    (!ip.is_unspecified()).then_some(ip)
}

/// The socket's reader: every datagram goes to the media thread.
/// Reads the TCP connection to a TURN server until it closes; `leg` names the attempt.
fn spawn_tcp_reader(
    mut stream: std::net::TcpStream,
    tx: Sender<Input>,
    leg: u32,
) -> std::io::Result<JoinHandle<()>> {
    use std::io::Read;
    std::thread::Builder::new()
        .name("zaun-voice-turn".into())
        .spawn(move || {
            let mut buf = vec![0u8; 16 * 1024];
            loop {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => {
                        let _ = tx.send(Input::TcpClosed { leg });
                        return;
                    }
                    Ok(n) => {
                        let data = buf[..n].to_vec();
                        if tx.send(Input::Tcp { leg, data }).is_err() {
                            return;
                        }
                    }
                }
            }
        })
}

fn spawn_reader(
    socket: Arc<UdpSocket>,
    tx: Sender<Input>,
    sock: u32,
    stop: Arc<AtomicBool>,
) -> std::io::Result<JoinHandle<()>> {
    socket.set_read_timeout(Some(Duration::from_millis(200)))?;
    std::thread::Builder::new()
        .name("zaun-voice-net".into())
        .spawn(move || {
            let mut buf = vec![0u8; 2048];
            while !stop.load(Ordering::Relaxed) {
                match socket.recv_from(&mut buf) {
                    Ok((n, from)) => {
                        let data = buf[..n].to_vec();
                        if tx.send(Input::Udp { sock, from, data }).is_err() {
                            return;
                        }
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) => {}
                    Err(_) => return,
                }
            }
        })
}
