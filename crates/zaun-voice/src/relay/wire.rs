//! [`Wire`]: the one place a datagram leaves the stay's socket, and what the relay reports.

use std::net::{IpAddr, SocketAddr, UdpSocket};

/// The local address the kernel would send to `to` from, found without sending anything.
pub(crate) fn route_ip(to: SocketAddr) -> Option<IpAddr> {
    let any: SocketAddr = if to.is_ipv4() {
        (std::net::Ipv4Addr::UNSPECIFIED, 0).into()
    } else {
        (std::net::Ipv6Addr::UNSPECIFIED, 0).into()
    };
    let probe = UdpSocket::bind(any).ok()?;
    probe.connect(to).ok()?;
    let ip = probe.local_addr().ok()?.ip();
    (!ip.is_unspecified()).then_some(ip)
}

/// The only way out of the stay's socket. Without a direct path, every datagram goes to the
/// TURN server or nowhere.
pub(crate) struct Wire<'a> {
    pub(crate) socket: &'a UdpSocket,
    /// Whether datagrams may go anywhere but the TURN server.
    pub(crate) direct: bool,
    pub(crate) turn: Option<SocketAddr>,
}

impl Wire<'_> {
    /// Sends `data` to `to` if the stay's paths allow it; returns whether it was sent.
    pub(crate) fn send(&self, to: SocketAddr, data: &[u8]) -> bool {
        if !self.direct && Some(to) != self.turn {
            return false;
        }
        self.socket.send_to(data, to).is_ok()
    }
}

/// What the relay says after it was driven.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RelayNews {
    /// The allocation is up at this relayed address.
    Allocated(SocketAddr),
    /// The server refused or never answered: no allocation.
    Failed,
    /// A permission for a peer's address was refused.
    PermissionRefused,
}
