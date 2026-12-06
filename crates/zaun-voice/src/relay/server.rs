//! TURN servers from the host's ICE list: their URLs, transports and the default ports.

use std::net::{SocketAddr, ToSocketAddrs};

use rustls::pki_types::ServerName;
use zaun_community_protocol::command::object::IceServer;
use zeroize::Zeroizing;

/// The TURN port when a URL names none (RFC 8656 §3.1).
const TURN_PORT: u16 = 3478;

/// The `turns:` port when a URL names none.
const TURNS_PORT: u16 = 5349;

/// How the stay reaches a TURN server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Leg {
    /// `turn:` over the stay's UDP socket.
    Udp,
    /// `turn:…?transport=tcp`: its own TCP connection.
    Tcp,
    /// `turns:`: TLS over its own TCP connection, to this name.
    Tls(ServerName<'static>),
}

/// A TURN server this client can use, with credentials.
#[derive(Clone)]
pub(crate) struct TurnServer {
    pub(crate) addr: SocketAddr,
    pub(crate) leg: Leg,
    pub(super) username: Zeroizing<String>,
    pub(super) credential: Zeroizing<String>,
}

impl std::fmt::Debug for TurnServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TurnServer(<redacted>)")
    }
}

/// Why no listed TURN server can be used; the text names no address or secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NoServer {
    /// None listed.
    NoneListed,
    /// Only servers over DTLS (`turns:…?transport=udp`), which this client does not speak.
    Unsupported,
    /// A `turn:` server without the username and credential TURN requires.
    NoCredentials,
    /// The servers' names did not resolve.
    Unresolved,
}

impl NoServer {
    pub(crate) const fn text(self) -> &'static str {
        match self {
            Self::NoneListed => "the host lists no TURN relay",
            Self::Unsupported => {
                "the host's TURN relays all use DTLS, which this client does not speak (it speaks \
                 turn: over UDP or TCP, and turns: over TLS)"
            }
            Self::NoCredentials => "the host's TURN relay came without a username and credential",
            Self::Unresolved => "the host's TURN relay could not be resolved",
        }
    }
}

/// What a TURN URL asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Udp,
    Tcp,
    Tls,
}

/// `host`, port and transport of a `turn:` or `turns:` URL; `None` for DTLS or a malformed
/// URL.
fn parse_turn_url(url: &str) -> Option<(String, u16, Kind)> {
    let (rest, tls) = match url.strip_prefix("turns:") {
        Some(rest) => (rest, true),
        None => (url.strip_prefix("turn:")?, false),
    };
    let (hostport, query) = rest.split_once('?').unwrap_or((rest, ""));
    let mut kind = if tls { Kind::Tls } else { Kind::Udp };
    for param in query.split('&').filter(|p| !p.is_empty()) {
        match (param.split_once('='), tls) {
            (Some(("transport", "udp")), false) => kind = Kind::Udp,
            (Some(("transport", "tcp")), false) => kind = Kind::Tcp,
            (Some(("transport", "tcp")), true) => {}
            (Some(("transport", _)), _) => return None,
            _ => {}
        }
    }
    let default = if tls { TURNS_PORT } else { TURN_PORT };
    let (host, port) = split_host_port(hostport, default)?;
    Some((host, port, kind))
}

/// `host[:port]`, an IPv6 address in brackets.
fn split_host_port(hostport: &str, default: u16) -> Option<(String, u16)> {
    if let Some(v6) = hostport.strip_prefix('[') {
        let (ip, after) = v6.split_once(']')?;
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse().ok()?,
            None if after.is_empty() => default,
            None => return None,
        };
        return Some((ip.to_owned(), port));
    }
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h, p.parse().ok()?),
        None => (hostport, default),
    };
    (!host.is_empty() && !host.contains(':')).then(|| (host.to_owned(), port))
}

/// The usable TURN servers, in the host's order, resolved (a blocking DNS lookup each).
pub(crate) fn servers(ice: &[IceServer]) -> Result<Vec<TurnServer>, NoServer> {
    let mut why = NoServer::NoneListed;
    let mut out = Vec::new();
    for server in ice {
        for url in &server.urls {
            if !url.starts_with("turn:") && !url.starts_with("turns:") {
                continue;
            }
            let Some((host, port, kind)) = parse_turn_url(url) else {
                if why == NoServer::NoneListed {
                    why = NoServer::Unsupported;
                }
                continue;
            };
            let (Some(username), Some(credential)) = (&server.username, &server.credential) else {
                why = NoServer::NoCredentials;
                continue;
            };
            let Some(addr) = (host.as_str(), port)
                .to_socket_addrs()
                .ok()
                .and_then(|mut a| a.next())
            else {
                why = NoServer::Unresolved;
                continue;
            };
            let leg = match kind {
                Kind::Udp => Leg::Udp,
                Kind::Tcp => Leg::Tcp,
                Kind::Tls => match ServerName::try_from(host.clone()) {
                    Ok(name) => Leg::Tls(name),
                    Err(_) => {
                        why = NoServer::Unresolved;
                        continue;
                    }
                },
            };
            out.push(TurnServer {
                addr,
                leg,
                username: Zeroizing::new(username.clone()),
                credential: Zeroizing::new(credential.clone()),
            });
        }
    }
    if out.is_empty() { Err(why) } else { Ok(out) }
}

#[cfg(test)]
mod tests {
    use std::net::UdpSocket;
    use std::time::Duration;

    use super::*;
    use crate::relay::tls::{ALPN, tls_config};
    use crate::relay::wire::Wire;

    fn ice(urls: &[&str], creds: bool) -> IceServer {
        IceServer {
            urls: urls.iter().map(|u| (*u).to_owned()).collect(),
            username: creds.then(|| "user".to_owned()),
            credential: creds.then(|| "pass".to_owned()),
        }
    }

    #[test]
    fn turn_urls_are_parsed_with_their_transport_and_dtls_is_not() {
        let p = |u: &str| parse_turn_url(u);
        assert_eq!(
            p("turn:127.0.0.1"),
            Some(("127.0.0.1".into(), 3478, Kind::Udp))
        );
        assert_eq!(
            p("turn:turn.example.net:3479?transport=udp"),
            Some(("turn.example.net".into(), 3479, Kind::Udp))
        );
        assert_eq!(p("turn:[::1]:5000"), Some(("::1".into(), 5000, Kind::Udp)));
        assert_eq!(p("turn:[::1]"), Some(("::1".into(), 3478, Kind::Udp)));
        assert_eq!(
            p("turn:turn.example.net?transport=tcp"),
            Some(("turn.example.net".into(), 3478, Kind::Tcp))
        );
        assert_eq!(
            p("turns:turn.example.net"),
            Some(("turn.example.net".into(), 5349, Kind::Tls))
        );
        assert_eq!(
            p("turns:turn.example.net:443?transport=tcp"),
            Some(("turn.example.net".into(), 443, Kind::Tls))
        );
        assert_eq!(p("turns:turn.example.net?transport=udp"), None);
        assert_eq!(p("turn:host?transport=sctp"), None);
        assert_eq!(p("turn:"), None);
        assert_eq!(p("turns:"), None);
        assert_eq!(p("turn:host:notaport"), None);
        assert_eq!(p("turn:[::1]x"), None);
    }

    #[test]
    fn servers_need_credentials_and_say_why_not_without_naming_them() {
        let one = servers(&[ice(&["stun:127.0.0.1:3478", "turn:127.0.0.1:3478"], true)]).unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].addr, "127.0.0.1:3478".parse().unwrap());
        assert_eq!(one[0].leg, Leg::Udp);
        assert!(!format!("{:?}", one[0]).contains("pass"));
        let legs: Vec<Leg> = servers(&[ice(
            &["turns:127.0.0.1:5349", "turn:127.0.0.1?transport=tcp"],
            true,
        )])
        .unwrap()
        .into_iter()
        .map(|s| s.leg)
        .collect();
        assert_eq!(
            legs,
            vec![
                Leg::Tls(ServerName::try_from("127.0.0.1").unwrap()),
                Leg::Tcp
            ]
        );
        assert_eq!(servers(&[]).unwrap_err(), NoServer::NoneListed);
        assert_eq!(
            servers(&[ice(&["stun:127.0.0.1"], true)]).unwrap_err(),
            NoServer::NoneListed
        );
        assert_eq!(
            servers(&[ice(&["turns:127.0.0.1:5349?transport=udp"], true)]).unwrap_err(),
            NoServer::Unsupported
        );
        assert_eq!(
            servers(&[ice(&["turn:127.0.0.1"], false)]).unwrap_err(),
            NoServer::NoCredentials
        );
        for why in [
            NoServer::NoneListed,
            NoServer::Unsupported,
            NoServer::NoCredentials,
            NoServer::Unresolved,
        ] {
            assert!(!why.text().contains("127.0.0.1") && !why.text().contains("pass"));
        }
    }

    #[test]
    fn the_tls_configuration_offers_only_the_hybrid_key_exchange() {
        let config = tls_config(&[]).unwrap();
        let groups: Vec<_> = config
            .crypto_provider()
            .kx_groups
            .iter()
            .map(|g| g.name())
            .collect();
        assert_eq!(groups, vec![rustls::NamedGroup::X25519MLKEM768]);
        assert_eq!(config.alpn_protocols, vec![ALPN.to_vec()]);
        assert!(tls_config(&[b"not a certificate".to_vec()]).is_err());
    }

    #[test]
    fn without_a_direct_path_the_wire_only_reaches_the_turn_server() {
        let lo = |s: &UdpSocket| s.local_addr().unwrap();
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let turn = UdpSocket::bind("127.0.0.1:0").unwrap();
        let peer = UdpSocket::bind("127.0.0.1:0").unwrap();
        for s in [&turn, &peer] {
            s.set_read_timeout(Some(Duration::from_millis(200)))
                .unwrap();
        }
        let wire = Wire {
            socket: &socket,
            direct: false,
            turn: Some(lo(&turn)),
        };
        assert!(!wire.send(lo(&peer), b"to a peer"));
        assert!(wire.send(lo(&turn), b"to the relay"));
        let mut buf = [0u8; 64];
        assert_eq!(turn.recv(&mut buf).unwrap(), 12);
        assert!(peer.recv(&mut buf).is_err(), "nothing reached the peer");
        let none = Wire {
            socket: &socket,
            direct: false,
            turn: None,
        };
        assert!(!none.send(lo(&turn), b"no relay yet"));
        let direct = Wire {
            socket: &socket,
            direct: true,
            turn: Some(lo(&turn)),
        };
        assert!(direct.send(lo(&peer), b"accepted"));
        assert_eq!(peer.recv(&mut buf).unwrap(), 8);
    }
}
