//! TURN (RFC 8656) for a stay: one UDP allocation, shared by every media connection, so peers
//! only ever see the relay's address. The stay talks to the server over its UDP socket
//! (`turn:`), or over a TCP connection of its own (`turn:…?transport=tcp`, and `turns:` with
//! TLS, RFC 6062 framing).
//!
//! The TURN client is sans-IO (`turn-client-proto`), driven from the media thread like str0m.
//! TLS is rustls over that TCP connection: TLS 1.3 with the hybrid X25519MLKEM768 key
//! exchange only (a relay without it is refused), and the server's certificate checked
//! against the Mozilla roots and any the application added.
//! TURN's own authentication (long-term credentials, HMAC-SHA1 message integrity) is the
//! protocol's and protects only the allocation; the relay sees addresses and SFrame
//! ciphertext, never media.
//!
//! The TURN crates log through `tracing`: at `info` they name relayed and peer addresses,
//! and their credential types print the password in `Debug`. An application that installs a
//! `tracing` subscriber should keep the `turn_client_proto`, `stun_proto` and `stun_types`
//! targets at `warn` or quieter.
//!
//! [`Wire`] is the one place a datagram leaves the stay's socket. With no direct path it sends
//! only to the TURN server, whatever str0m or a peer's signal asked for.

mod allocation;
mod server;
mod tcp;
mod tls;
mod wire;

pub(crate) use allocation::Relay;
pub(crate) use server::{Leg, TurnServer, servers};
pub(crate) use tls::tls_config;
pub(crate) use wire::{RelayNews, Wire, route_ip};
