//! [`Relay`]: one TURN allocation and its permissions.

use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::{ClientConfig, ClientConnection};
use turn_client_proto::api::{
    SendError, TurnClientApi, TurnConfig, TurnEvent, TurnPollRet, TurnRecvRet,
};
use turn_client_proto::stun::Instant as TurnInstant;
use turn_client_proto::tcp::TurnClientTcp;
use turn_client_proto::types::{TransportType, TurnCredentials};
use turn_client_proto::udp::TurnClientUdp;

use super::server::{Leg, TurnServer};
use super::tcp::{CONNECT_WITHIN, Client, TcpLeg, WRITE_WITHIN};
use super::wire::{RelayNews, Wire};

/// One TURN allocation.
pub(crate) struct Relay {
    client: Client,
    /// str0m's clock and the TURN client's meet here.
    base: Instant,
    relayed: Option<SocketAddr>,
    closed: bool,
    wake: Option<Instant>,
}

impl std::fmt::Debug for Relay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Relay")
            .field("allocated", &self.relayed.is_some())
            .field("closed", &self.closed)
            .finish_non_exhaustive()
    }
}

impl Relay {
    /// Starts allocating on `server`: from the stay's UDP socket (`local`), or over a new TCP
    /// connection, whose clone for reading comes back too. `tls` is needed for `turns:`.
    ///
    /// # Errors
    /// The TCP connection could not be made, or `turns:` without a TLS configuration; the
    /// text names no address.
    pub(crate) fn allocate(
        local: SocketAddr,
        server: &TurnServer,
        base: Instant,
        tls: Option<&Arc<ClientConfig>>,
    ) -> Result<(Self, Option<TcpStream>), &'static str> {
        let creds = TurnCredentials::new(&server.username, &server.credential);
        let config = TurnConfig::new(creds);
        let relay = |client| Self {
            client,
            base,
            relayed: None,
            closed: false,
            wake: None,
        };
        let name = match &server.leg {
            Leg::Udp => {
                let client = TurnClientUdp::allocate(local, server.addr, config);
                return Ok((relay(Client::Udp(Box::new(client))), None));
            }
            Leg::Tcp => None,
            Leg::Tls(name) => Some(name.clone()),
        };
        let unreachable = "the host's TURN relay could not be reached over TCP";
        let stream =
            TcpStream::connect_timeout(&server.addr, CONNECT_WITHIN).map_err(|_| unreachable)?;
        let _ = stream.set_nodelay(true);
        stream
            .set_write_timeout(Some(WRITE_WITHIN))
            .map_err(|_| unreachable)?;
        let reader = stream.try_clone().map_err(|_| unreachable)?;
        let tcp_local = stream.local_addr().map_err(|_| unreachable)?;
        let tls = match name {
            None => None,
            Some(name) => {
                let config = tls.ok_or("no TLS configuration for the host's TURN relay")?;
                Some(
                    ClientConnection::new(Arc::clone(config), name)
                        .map_err(|_| "the TLS connection to the host's TURN relay failed")?,
                )
            }
        };
        let mut leg = TcpLeg {
            turn: TurnClientTcp::allocate(tcp_local, server.addr, config),
            tls,
            stream,
            local: tcp_local,
            server: server.addr,
            failed: None,
        };
        leg.pump();
        Ok((relay(Client::Tcp(Box::new(leg))), Some(reader)))
    }

    fn at(&self, t: Instant) -> TurnInstant {
        let nanos = t.saturating_duration_since(self.base).as_nanos();
        TurnInstant::from_nanos(i64::try_from(nanos).unwrap_or(i64::MAX))
    }

    fn back(&self, t: TurnInstant) -> Instant {
        let nanos = u64::try_from(t.as_nanos()).unwrap_or(0);
        self.base + Duration::from_nanos(nanos)
    }

    /// The relayed address, once allocated.
    pub(crate) const fn relayed(&self) -> Option<SocketAddr> {
        self.relayed
    }

    /// When the relay next wants to be driven.
    pub(crate) const fn wake(&self) -> Option<Instant> {
        self.wake
    }

    /// Why its TCP or TLS connection failed, if it did.
    pub(crate) fn failure(&self) -> Option<&'static str> {
        match &self.client {
            Client::Udp(_) => None,
            Client::Tcp(l) => l.failed,
        }
    }

    /// Runs timers, sends what is due (through `wire`, or on its TCP connection), and reports
    /// what happened.
    pub(crate) fn drive(&mut self, wire: &Wire<'_>, t: Instant) -> Vec<RelayNews> {
        let now = self.at(t);
        let mut news = Vec::new();
        if self.closed {
            return news;
        }
        match self.client.poll(now) {
            TurnPollRet::WaitUntil(w) => self.wake = Some(self.back(w)),
            TurnPollRet::Closed => {
                self.closed = true;
                self.wake = None;
                news.push(RelayNews::Failed);
            }
            TurnPollRet::AllocateTcpSocket { .. } | TurnPollRet::TcpClose { .. } => {}
        }
        match &mut self.client {
            Client::Udp(c) => {
                while let Some(tx) = c.poll_transmit(now) {
                    wire.send(tx.to, tx.data.as_ref());
                }
            }
            Client::Tcp(l) => l.flush(now),
        }
        // Sending may have moved the next timer.
        if let TurnPollRet::WaitUntil(w) = self.client.poll(now) {
            self.wake = Some(self.back(w));
        }
        while let Some(e) = self.client.poll_event() {
            match e {
                TurnEvent::AllocationCreated(TransportType::Udp, addr)
                    if self.relayed.is_none() =>
                {
                    self.relayed = Some(addr);
                    news.push(RelayNews::Allocated(addr));
                }
                TurnEvent::AllocationCreateFailed(_) if self.relayed.is_none() => {
                    news.push(RelayNews::Failed);
                }
                TurnEvent::PermissionCreateFailed(..) => news.push(RelayNews::PermissionRefused),
                _ => {}
            }
        }
        if self.failure().is_some() && !self.closed {
            self.closed = true;
            self.wake = None;
            news.push(RelayNews::Failed);
        }
        news
    }

    /// Asks the server to let `ip` reach the allocation (idempotent).
    pub(crate) fn permit(&mut self, ip: IpAddr, t: Instant) {
        if self.relayed.is_none() || self.client.have_permission(ip) {
            return;
        }
        let now = self.at(t);
        self.client.create_permission(ip, now);
    }

    /// Sends `data` to a peer through the relay. A datagram for a peer without a permission
    /// yet is dropped and the permission requested; ICE retries.
    pub(crate) fn send(&mut self, wire: &Wire<'_>, to: SocketAddr, data: &[u8], t: Instant) {
        let now = self.at(t);
        let sent = match &mut self.client {
            Client::Udp(c) => c.send_to(TransportType::Udp, to, data, now).map(|tx| {
                if let Some(tx) = tx {
                    let tx = tx.build();
                    wire.send(tx.to, &tx.data);
                }
            }),
            Client::Tcp(l) => l.turn.send_to(TransportType::Udp, to, data, now).map(|tx| {
                if let Some(tx) = tx {
                    let tx = tx.build();
                    l.write(&tx.data);
                }
            }),
        };
        if let Err(SendError::NoPermission) = sent {
            self.permit(to.ip(), t);
        }
    }

    /// A datagram from the TURN server over UDP: the peers' datagrams it carried, as
    /// (peer, bytes).
    pub(crate) fn recv(
        &mut self,
        from: SocketAddr,
        local: SocketAddr,
        data: &[u8],
        t: Instant,
    ) -> Vec<(SocketAddr, Vec<u8>)> {
        let now = self.at(t);
        let mut out = Vec::new();
        let Client::Udp(client) = &mut self.client else {
            return out;
        };
        let tx = turn_client_proto::api::Transmit::new(data, TransportType::Udp, from, local);
        if let TurnRecvRet::PeerData(d) = client.recv(tx, now) {
            out.push((d.peer, d.data().to_vec()));
        }
        while let Some(d) = client.poll_recv(now) {
            out.push((d.peer, d.data().to_vec()));
        }
        out
    }

    /// Bytes from the TURN server's TCP connection: the peers' datagrams they carried.
    pub(crate) fn recv_tcp(&mut self, data: &[u8], t: Instant) -> Vec<(SocketAddr, Vec<u8>)> {
        let now = self.at(t);
        let mut out = Vec::new();
        let Client::Tcp(leg) = &mut self.client else {
            return out;
        };
        let plain = leg.read(data);
        if !plain.is_empty() {
            let tx = turn_client_proto::api::Transmit::new(
                plain.as_slice(),
                TransportType::Tcp,
                leg.server,
                leg.local,
            );
            if let TurnRecvRet::PeerData(d) = leg.turn.recv(tx, now) {
                out.push((d.peer, d.data().to_vec()));
            }
            while let Some(d) = leg.turn.poll_recv(now) {
                out.push((d.peer, d.data().to_vec()));
            }
        }
        leg.flush(now);
        out
    }

    /// Releases the allocation (a refresh with lifetime 0), best effort.
    pub(crate) fn release(&mut self, wire: &Wire<'_>, t: Instant) {
        if self.closed {
            return;
        }
        let now = self.at(t);
        match &mut self.client {
            Client::Udp(c) => {
                if c.delete(now).is_ok() {
                    while let Some(tx) = c.poll_transmit(now) {
                        wire.send(tx.to, tx.data.as_ref());
                    }
                }
            }
            Client::Tcp(l) => {
                if l.turn.delete(now).is_ok() {
                    l.flush(now);
                }
                if let Some(tls) = l.tls.as_mut() {
                    tls.send_close_notify();
                }
                l.pump();
            }
        }
        self.closed = true;
    }
}
