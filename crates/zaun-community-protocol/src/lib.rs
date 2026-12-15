//! Zaun community protocol (`docs/community-protocol/specification.md`).
//!
//! Pure data and functions: identifiers, canonical encoding, RFC 10073 composite post-quantum
//! signatures, signed objects, permissions, envelopes, commands, events and limits. No I/O, no
//! clock (time is always a parameter), no dependency on `simplex-client` (ADR-0001, ADR-0012).

// Shared contract (frozen for parallel work; change only with every stream's agreement).
pub mod b64;
pub mod bits;
pub mod error_code;
pub mod ids;
pub mod json;
pub mod keys;
pub mod limits;
pub mod model;

// Internal: the items most command and event bodies import.
mod prelude;

// Canonical encoding, composite signatures and signed objects (specification §3–4).
pub mod crypto;
pub mod encoding;
pub mod signed;

// Permission resolution and management hierarchy (`permissions.md`).
pub mod permissions;

// Wire: framing, envelopes, commands, events (specification §5–11).
pub mod command;
pub mod envelope;
// Custom emoji and stickers (specification §8.16).
pub mod event;
pub mod expression;
// Member avatars (specification §8.3), on the expression image checks.
pub mod avatar;
// Member and community banners (specification §8.3, §8.1), on the avatars' checks.
pub mod banner;
pub mod framing;

// Sans-IO protocol client: sessions, retries, acks, owner and member signing helpers.
pub mod client;
