//! Starting the media thread, its socket readers and the TURN wire helpers.

use crate::prelude::*;

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use str0m::media::MediaKind;
use str0m::{Event, IceConnectionState};

use super::driver::Media;
use super::input::{Allocation, FIRST, Input, Start, now};
use super::link::{Link, Out, Sock, Turn};
use super::stranded::Stranded;
use crate::relay::{RelayNews, Wire};
use crate::stay::Stay;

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
                .and_then(|s| crate::relay::route_ip(s.addr))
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
pub(super) const fn wire(socket: &UdpSocket, paths: Paths, turn: Option<SocketAddr>) -> Wire<'_> {
    Wire {
        socket,
        direct: paths.host,
        turn,
    }
}

/// The way out of socket `sock` for an allocation on `server`: only to the TURN server, but
/// for a direct path on the first socket.
pub(super) fn turn_wire(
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
pub(super) fn drive_turn(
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

pub(super) fn on_event(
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
pub(super) fn spawn_tcp_reader(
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

pub(super) fn spawn_reader(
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
