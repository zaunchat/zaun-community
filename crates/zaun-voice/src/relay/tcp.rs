//! A TURN connection over TCP (or TLS over it), and the client over either transport.

use std::io::{Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream};
use std::time::Duration;

use rustls::ClientConnection;
use turn_client_proto::api::{TurnClientApi, TurnEvent, TurnPollRet};
use turn_client_proto::stun::Instant as TurnInstant;
use turn_client_proto::tcp::TurnClientTcp;
use turn_client_proto::types::TransportType;
use turn_client_proto::udp::TurnClientUdp;

use super::tls::tls_failure;

/// How long connecting to a TURN server over TCP may take.
pub(super) const CONNECT_WITHIN: Duration = Duration::from_secs(3);

/// How long a write to the TURN server's TCP connection may block; past it the relay is lost.
pub(super) const WRITE_WITHIN: Duration = Duration::from_secs(2);

/// The TCP connection to a TURN server, with TLS over it for `turns:`.
pub(super) struct TcpLeg {
    pub(super) turn: TurnClientTcp,
    pub(super) tls: Option<ClientConnection>,
    pub(super) stream: TcpStream,
    pub(super) local: SocketAddr,
    pub(super) server: SocketAddr,
    /// Why it failed, once it did.
    pub(super) failed: Option<&'static str>,
}

impl TcpLeg {
    /// Writes what the TURN client has to send.
    pub(super) fn flush(&mut self, now: TurnInstant) {
        while let Some(tx) = self.turn.poll_transmit(now) {
            self.write(tx.data.as_ref());
        }
        self.pump();
    }

    /// Sends `data` on the connection, through TLS when there is TLS.
    pub(super) fn write(&mut self, data: &[u8]) {
        if self.failed.is_some() {
            return;
        }
        let written = match self.tls.as_mut() {
            Some(tls) => tls.writer().write_all(data),
            None => self.stream.write_all(data),
        };
        if written.is_err() {
            self.failed = Some("the connection to the host's TURN relay broke");
        }
        self.pump();
    }

    /// Writes the TLS records due (the handshake, and data once it is done).
    pub(super) fn pump(&mut self) {
        let Some(tls) = self.tls.as_mut() else {
            return;
        };
        while self.failed.is_none() && tls.wants_write() {
            if tls.write_tls(&mut self.stream).is_err() {
                self.failed = Some("the connection to the host's TURN relay broke");
            }
        }
    }

    /// The bytes that arrived on the connection, decrypted when there is TLS.
    pub(super) fn read(&mut self, data: &[u8]) -> Vec<u8> {
        let Some(tls) = self.tls.as_mut() else {
            return data.to_vec();
        };
        let mut plain = Vec::new();
        let mut rest = data;
        while self.failed.is_none() && !rest.is_empty() {
            match tls.read_tls(&mut rest) {
                Ok(0) => break,
                Ok(_) => {}
                Err(_) => {
                    self.failed = Some("the TLS connection to the host's TURN relay failed");
                    break;
                }
            }
            if let Err(e) = tls.process_new_packets() {
                self.failed = Some(tls_failure(&e));
                break;
            }
            let mut buf = [0u8; 4096];
            loop {
                match tls.reader().read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => plain.extend_from_slice(&buf[..n]),
                    Err(_) => break,
                }
            }
        }
        self.pump();
        plain
    }
}

impl Drop for TcpLeg {
    fn drop(&mut self) {
        // The reader thread holds a clone; this ends its read.
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

pub(super) enum Client {
    Udp(Box<TurnClientUdp>),
    Tcp(Box<TcpLeg>),
}

impl Client {
    pub(super) fn poll(&mut self, now: TurnInstant) -> TurnPollRet {
        match self {
            Self::Udp(c) => c.poll(now),
            Self::Tcp(l) => l.turn.poll(now),
        }
    }

    pub(super) fn poll_event(&mut self) -> Option<TurnEvent> {
        match self {
            Self::Udp(c) => c.poll_event(),
            Self::Tcp(l) => l.turn.poll_event(),
        }
    }

    pub(super) fn have_permission(&self, ip: IpAddr) -> bool {
        match self {
            Self::Udp(c) => c.have_permission(TransportType::Udp, ip),
            Self::Tcp(l) => l.turn.have_permission(TransportType::Udp, ip),
        }
    }

    pub(super) fn create_permission(&mut self, ip: IpAddr, now: TurnInstant) {
        match self {
            Self::Udp(c) => {
                let _ = c.create_permission(TransportType::Udp, ip, now);
            }
            Self::Tcp(l) => {
                let _ = l.turn.create_permission(TransportType::Udp, ip, now);
                l.flush(now);
            }
        }
    }
}
