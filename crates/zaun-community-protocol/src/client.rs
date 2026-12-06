//! Sans-IO protocol client (specification §5–§10): one [`Session`] per connection to one host,
//! plus signing helpers for community owners ([`owner`]) and members ([`member`]).
//!
//! The session never performs I/O and never reads a clock: the caller passes every received
//! transport text to [`Session::receive`] with the current time, drains outbound texts with
//! [`Session::poll_transmit`], and calls [`Session::poll_timeouts`] periodically (at least
//! every second or so) to drive retries (§7.3), fragment expiry (§5.2), acks and the
//! keep-alive (§10.5).
//!
//! ```text
//!   app ── hello()/send()/send_signal() ──▶ Session ── poll_transmit() ──▶ transport
//!   app ◀── Vec<ClientEvent> ── receive(text, now_ms) ◀── transport
//!   app ── poll_timeouts(now_ms) ──▶ retries, sync.ack, sync.resume
//! ```
//!
//! Lifecycle: [`Session::hello`] → `session.welcome` verified against the configured host and
//! community ([`ClientEvent::Welcome`]) → commands. After a reconnect the caller calls
//! [`Session::hello`] again; unanswered commands are then resent with the same `request_id`
//! and byte-identical body (§6.3, §7.3), and the caller sends [`Session::resume_request`].

mod ack;
mod config;
mod cursors;
mod decode;
mod error;
mod event;
mod inbound;
mod outbound;
mod pending;
mod retry;
mod session;
mod welcome;

pub mod member;
pub mod owner;

pub use config::{ExpectedHost, SessionConfig};
pub use cursors::{Cursor, CursorTable, Viewing};
pub use decode::decode_response;
pub use error::{BuildError, ClientError, WelcomeError};
pub use event::{ClientEvent, Gap, ProtocolError, ReceivedEvent, Response};
pub use retry::RetryPolicy;
pub use session::{ACK_LINGER_MS, KEEP_ALIVE_MS, RESUME_AFTER_SILENCE_MS, Session, SessionState};
pub use welcome::{Dialled, VerifiedWelcome};

/// Default per-message text budget (§5.1): 13 124, the largest frame text one SimpleX
/// message carries uncompressed to a post-quantum connection with `simplex-client`'s limits.
/// This crate does not depend on `simplex-client`; `zaun-host` checks at compile time that
/// this equals the budget it derives from `simplex_client::limits`.
pub const DEFAULT_TEXT_BUDGET: usize = 13_124;

/// `type` of the coalesced event batch envelope (§10.5).
pub const EVENTS_BATCH_TYPE: &str = "events";

/// Capabilities this client offers in `session.hello` (§6.2): fragment reassembly.
pub const CLIENT_CAPABILITIES: &[&str] = &["frag"];
