//! A stay that stays while others come and go, through a TURN relay that, like Cloudflare's,
//! serves only so many peer addresses per allocation and silently drops the rest.
//!
//! A browser offers one relay candidate per TURN transport (five with Cloudflare's URLs), and
//! TURN cannot take a permission back: a stay that relayed every peer through one allocation
//! used it up after two browser joins, and everyone after (a refreshed tab is a new join) never
//! heard it. Each peer has its own allocation, as in a browser, so this never runs out.
//!
//! Everything runs on loopback: a fake host relays `voice.*` between the stays and an
//! in-process TURN server (turn-server-proto) relays the media.

#![allow(clippy::unwrap_used, clippy::expect_used)]
#![allow(
    clippy::disallowed_methods,
    reason = "real sockets on loopback run in real time"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, unbounded};
use turn_server_proto::api::{TurnServerApi, TurnServerPollRet};
use turn_server_proto::server::TurnServer as Server;
use turn_server_proto::stun::Instant as TurnInstant;
use turn_server_proto::stun::agent::Transmit;
use turn_server_proto::stun::types::TransportType;
use zaun_community_protocol::command::object::{IcePolicy, IceServer, VoiceParticipant};
use zaun_community_protocol::command::voice::{Join, Joined, Keys, KeysRequest, Signal, Update};
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::event::{
    Event, VoiceJoined, VoiceKeys, VoiceKeysRequest, VoiceLeft, VoiceLeftReason, VoiceSignal,
};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId, VoiceSessionId};
use zaun_voice::{JoinConfig, TrustHost, VoiceEvent, VoiceLink, VoiceOptions, VoiceSession};

const C: CommunityId = CommunityId::from_bytes([7; 32]);
const CH: ChannelId = ChannelId::from_bytes([8; 16]);
const USER: &str = "zaun";
const PASS: &str = "relay-test";
/// Peer addresses one allocation reaches; the rest are dropped (Cloudflare's is about ten).
const CAP: usize = 10;
/// The relay candidates a browser offers besides the one that works.
const EXTRA: usize = 4;

// ---- a TURN relay that serves CAP peer addresses per allocation ----------------------------

struct Relay {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

type Datagram = (SocketAddr, SocketAddr, Vec<u8>);

fn read_into(socket: Arc<UdpSocket>, tx: Sender<Datagram>, stop: Arc<AtomicBool>) {
    let local = socket.local_addr().unwrap();
    socket
        .set_read_timeout(Some(Duration::from_millis(50)))
        .unwrap();
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 2048];
        while !stop.load(Ordering::Relaxed) {
            if let Ok((n, from)) = socket.recv_from(&mut buf)
                && tx.send((local, from, buf[..n].to_vec())).is_err()
            {
                return;
            }
        }
    });
}

fn start_relay() -> Relay {
    let listen = Arc::new(UdpSocket::bind("127.0.0.1:0").unwrap());
    let addr = listen.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = unbounded();
    read_into(Arc::clone(&listen), tx.clone(), Arc::clone(&stop));
    let flag = Arc::clone(&stop);
    std::thread::spawn(move || {
        let mut server = Server::new(TransportType::Udp, addr, "zaun".into());
        server.add_user(USER.into(), PASS.into());
        let mut sockets: BTreeMap<SocketAddr, Arc<UdpSocket>> = BTreeMap::new();
        sockets.insert(addr, listen);
        // The peer addresses each relayed address reached, first come first served.
        let mut reached: BTreeMap<SocketAddr, BTreeSet<SocketAddr>> = BTreeMap::new();
        let mut allowed = |relayed: SocketAddr, peer: SocketAddr| {
            let seen = reached.entry(relayed).or_default();
            seen.contains(&peer) || (seen.len() < CAP && seen.insert(peer))
        };
        let base = std::time::Instant::now();
        let at = |base: std::time::Instant| {
            TurnInstant::from_nanos(i64::try_from(base.elapsed().as_nanos()).unwrap())
        };
        while !flag.load(Ordering::Relaxed) {
            let mut out: Vec<Transmit<Vec<u8>>> = Vec::new();
            if let Ok((local, from, data)) = rx.recv_timeout(Duration::from_millis(10)) {
                let from_peer = local != addr;
                if !from_peer || allowed(local, from) {
                    let t = Transmit::new(data.as_slice(), TransportType::Udp, from, local);
                    if let Some(reply) = server.recv(t, at(base)) {
                        out.push(reply.build());
                    }
                }
            }
            let now = at(base);
            while let TurnServerPollRet::AllocateSocket {
                transport,
                listen_addr,
                client_addr,
                allocation_transport,
                family,
            } = server.poll(now)
            {
                let socket = Arc::new(UdpSocket::bind("127.0.0.1:0").unwrap());
                let relayed = socket.local_addr().unwrap();
                read_into(Arc::clone(&socket), tx.clone(), Arc::clone(&flag));
                sockets.insert(relayed, socket);
                server.allocated_socket(
                    transport,
                    listen_addr,
                    client_addr,
                    allocation_transport,
                    family,
                    Ok(relayed),
                    now,
                );
            }
            while let Some(t) = server.poll_transmit(now) {
                out.push(t);
            }
            for t in out {
                if t.from != addr && !allowed(t.from, t.to) {
                    continue;
                }
                if let Some(socket) = sockets.get(&t.from) {
                    let _ = socket.send_to(&t.data, t.to);
                }
            }
        }
    });
    Relay { addr, stop }
}

// ---- a host that relays voice.* between the stays -------------------------------------------

#[derive(Default)]
struct Host {
    ice: Vec<IceServer>,
    stays: Mutex<BTreeMap<MemberId, VoiceParticipant>>,
    boxes: Mutex<BTreeMap<MemberId, Sender<Event>>>,
    /// Each member's key: a member that joins again (a refreshed tab) keeps it.
    keys: Mutex<BTreeMap<MemberId, SecretKey>>,
}

impl Host {
    fn deliver(&self, to: MemberId, e: Event) {
        if let Some(tx) = self.boxes.lock().unwrap().get(&to) {
            let _ = tx.send(e);
        }
    }

    fn session_of(&self, m: MemberId) -> VoiceSessionId {
        self.stays.lock().unwrap()[&m].voice_session
    }
}

/// Sockets that stand for a browser's other relay candidates: nothing answers there.
static SINKS: Mutex<Vec<UdpSocket>> = Mutex::new(Vec::new());
/// SDPs that went out with them.
static INJECTED: AtomicUsize = AtomicUsize::new(0);

/// An offer or answer as a browser makes it: `EXTRA` more relay candidates before the one
/// that works, each at its own address. The host cannot read sealed signals, so the stays
/// rewrite their own SDP before sealing it.
fn like_a_browser(sdp: String) -> String {
    let Some(first) = sdp.find("a=candidate:") else {
        return sdp;
    };
    let mut extra = String::new();
    let mut sinks = SINKS.lock().unwrap();
    for i in 0..EXTRA {
        let sink = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = sink.local_addr().unwrap().port();
        sinks.push(sink);
        extra.push_str(&format!(
            "a=candidate:{} 1 udp {} 127.0.0.1 {port} typ relay raddr 0.0.0.0 rport 0 generation 0\r\n",
            900 + i,
            58_532_607 - i,
        ));
    }
    INJECTED.fetch_add(1, Ordering::Relaxed);
    format!("{}{extra}{}", &sdp[..first], &sdp[first..])
}

struct Link {
    host: Arc<Host>,
    me: MemberId,
    key: SecretKey,
}

impl VoiceLink for Link {
    fn join(&self, body: Join) -> Result<Joined, String> {
        let p = VoiceParticipant {
            member_id: self.me,
            voice_session: VoiceSessionId::random().unwrap(),
            key_package: Some(body.key_package),
            member_public_key: Some(self.key.public_key()),
            self_mute: body.self_mute,
            self_deaf: body.self_deaf,
            server_mute: false,
            server_deaf: false,
            can_speak: true,
            self_video: false,
            self_stream: false,
        };
        let others: Vec<VoiceParticipant> = {
            let mut stays = self.host.stays.lock().unwrap();
            let others = stays.values().cloned().collect();
            stays.insert(self.me, p.clone());
            others
        };
        for o in &others {
            let participant = p.clone();
            self.host.deliver(
                o.member_id,
                Event::VoiceJoined(VoiceJoined {
                    channel_id: CH,
                    participant,
                }),
            );
        }
        let voice_session = p.voice_session;
        let mut participants = others;
        participants.push(p);
        Ok(Joined {
            channel_id: CH,
            voice_session,
            participants,
            ice_servers: self.host.ice.clone(),
            ice_policy: IcePolicy::Relay,
            mesh_max: 8,
            bitrate: 64_000,
        })
    }

    fn signal(&self, body: Signal) -> Result<(), String> {
        // Sealed: relayed as it came, as a host does.
        self.host.deliver(
            body.to,
            Event::VoiceSignal(VoiceSignal {
                from: self.me,
                voice_session: self.host.session_of(self.me),
                data: body.data,
            }),
        );
        Ok(())
    }

    fn keys(&self, body: Keys) -> Result<(), String> {
        let voice_session = self.host.session_of(self.me);
        for k in body.keys {
            self.host.deliver(
                k.to,
                Event::VoiceKeys(VoiceKeys {
                    from: self.me,
                    voice_session,
                    epoch: body.epoch,
                    sender_keys: body.sender_keys.clone(),
                    wrapped: k.wrapped,
                }),
            );
        }
        Ok(())
    }

    fn keys_request(&self, body: KeysRequest) -> Result<(), String> {
        let voice_session = self.host.session_of(self.me);
        self.host.deliver(
            body.to,
            Event::VoiceKeysRequest(VoiceKeysRequest {
                from: self.me,
                voice_session,
            }),
        );
        Ok(())
    }

    fn update(&self, _body: Update) -> Result<(), String> {
        Ok(())
    }

    fn leave(&self) {
        let Some(p) = self.host.stays.lock().unwrap().remove(&self.me) else {
            return;
        };
        let rest: Vec<MemberId> = self.host.stays.lock().unwrap().keys().copied().collect();
        for m in rest {
            self.host.deliver(
                m,
                Event::VoiceLeft(VoiceLeft {
                    channel_id: CH,
                    member_id: self.me,
                    voice_session: p.voice_session,
                    reason: VoiceLeftReason::Left,
                    moved_to: None,
                }),
            );
        }
    }
}

static WALL: AtomicUsize = AtomicUsize::new(1_800_000_000_000);

fn join(host: &Arc<Host>, n: u8, deaf: bool) -> (Arc<VoiceSession>, Receiver<VoiceEvent>) {
    let me = MemberId::from_bytes([n; 16]);
    let key = host
        .keys
        .lock()
        .unwrap()
        .entry(me)
        .or_insert_with(|| SecretKey::generate().unwrap())
        .clone();
    let (tx, rx) = unbounded();
    host.boxes.lock().unwrap().insert(me, tx);
    let link = Arc::new(Link {
        host: Arc::clone(host),
        me,
        key: key.clone(),
    });
    let config = JoinConfig {
        member_key: key,
        community: C,
        channel: CH,
        me,
        options: VoiceOptions {
            self_deaf: deaf,
            rewrite_sdp: Some(like_a_browser),
            ..VoiceOptions::default()
        },
        pins: Box::new(TrustHost::default()),
        // Key packages and sender keys only need a clock that moves forward.
        wall: Box::new(|| WALL.fetch_add(1, Ordering::Relaxed) as u64),
    };
    let session = Arc::new(VoiceSession::join(link, config).unwrap());
    // Weak: dropping the session leaves the channel.
    let pump = Arc::downgrade(&session);
    std::thread::spawn(move || {
        while let Ok(e) = rx.recv() {
            let Some(s) = pump.upgrade() else { return };
            s.host_event(&e);
        }
    });
    let events = session.event_receiver();
    (session, events)
}

/// Sends `from`'s frames until `to` hears one, for up to `within`.
fn hears(from: &VoiceSession, to: &Receiver<VoiceEvent>, within: Duration) -> bool {
    // An Opus packet of silence (20 ms).
    let frame = [0xf8u8, 0xff, 0xfe];
    let until = std::time::Instant::now() + within;
    while std::time::Instant::now() < until {
        from.send_audio(&frame);
        while let Ok(e) = to.try_recv() {
            if matches!(e, VoiceEvent::Audio { .. }) {
                return true;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn a_stay_that_stays_is_heard_by_every_browser_that_joins_after_it() {
    let relay = start_relay();
    let host = Arc::new(Host {
        ice: vec![IceServer {
            urls: vec![format!("turn:{}", relay.addr)],
            username: Some(USER.into()),
            credential: Some(PASS.into()),
        }],
        ..Host::default()
    });
    // A music bot: deafened, in the channel first, never leaving.
    let (bot, _bot_events) = join(&host, 1, true);
    // Browsers join one after another, each leaving once it heard the bot: with every peer on
    // the bot's one allocation, the third was never heard (2 × 5 addresses fill CAP).
    for n in 0..4u8 {
        let (listener, events) = join(&host, 10 + n, false);
        assert!(
            hears(&bot, &events, Duration::from_secs(10)),
            "listener {n} never heard the bot"
        );
        drop(listener);
    }
    drop(bot);
    assert!(
        INJECTED.load(Ordering::Relaxed) > 0,
        "no browser SDP went out"
    );
}

#[test]
fn a_stay_that_joins_browsers_already_there_reaches_them_and_those_after() {
    let relay = start_relay();
    let host = Arc::new(Host {
        ice: vec![IceServer {
            urls: vec![format!("turn:{}", relay.addr)],
            username: Some(USER.into()),
            credential: Some(PASS.into()),
        }],
        ..Host::default()
    });
    // Three browsers in the channel; the bot joins and offers to each of them.
    let there: Vec<_> = (0..3u8).map(|n| join(&host, 20 + n, false)).collect();
    let (bot, _bot_events) = join(&host, 1, true);
    for (n, (_, events)) in there.iter().enumerate() {
        assert!(
            hears(&bot, events, Duration::from_secs(10)),
            "listener {n}, there before the bot, never heard it"
        );
    }
    // One of them refreshes: it leaves and joins again as a new stay.
    let mut there = there;
    drop(there.remove(0));
    let (again, events) = join(&host, 20, false);
    assert!(
        hears(&bot, &events, Duration::from_secs(10)),
        "the refreshed listener never heard the bot"
    );
    for n in 0..3u8 {
        let (listener, events) = join(&host, 30 + n, false);
        assert!(
            hears(&bot, &events, Duration::from_secs(10)),
            "listener {n}, after the bot, never heard it"
        );
        drop(listener);
    }
    drop(again);
    drop(there);
    drop(bot);
    assert!(
        INJECTED.load(Ordering::Relaxed) > 0,
        "no browser SDP went out"
    );
}

/// A `channel.updated` of `channel` with `bitrate`.
fn channel_updated(channel: ChannelId, bitrate: u32) -> Event {
    let channel = serde_json::json!({
        "channel_id": channel, "kind": {"t": "voice"}, "name": "Lounge", "topic": null,
        "parent_id": null, "position": 0, "slowmode_s": 0, "locked": false,
        "retention": {"max_age_s": null, "max_count": null}, "sync_with_parent": false,
        "history": {"t": "full"}, "history_rev": 1, "distribution": {"t": "direct_simplex"},
        "overrides": [], "bitrate": bitrate,
    });
    Event::ChannelUpdated(Box::new(serde_json::from_value(channel).unwrap()))
}

#[test]
fn a_stay_follows_its_channels_bitrate_and_no_other() {
    let relay = start_relay();
    let host = Arc::new(Host {
        ice: vec![IceServer {
            urls: vec![format!("turn:{}", relay.addr)],
            username: Some(USER.into()),
            credential: Some(PASS.into()),
        }],
        ..Host::default()
    });
    let (stay, _events) = join(&host, 40, true);
    assert_eq!(stay.bitrate(), 64_000, "what voice.join said");
    assert!(
        !stay.host_event(&channel_updated(CH, 96_000)),
        "not the stay's alone"
    );
    assert_eq!(stay.bitrate(), 96_000);
    stay.host_event(&channel_updated(ChannelId::from_bytes([9; 16]), 8_000));
    assert_eq!(stay.bitrate(), 96_000, "another channel's bitrate");
}
