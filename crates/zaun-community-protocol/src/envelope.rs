//! Envelopes (specification §7) and error bodies (§11).
//!
//! Bodies stay raw JSON ([`RawValue`]) here: the `command` and `event` modules parse them by
//! `type`, and the idempotency body hash (§7.3) is taken over the body text exactly as received.
//!
//! - [`parse_command`] turns a whole or reassembled envelope text into a [`CommandEnvelope`] or
//!   a [`Rejection`] carrying the `BAD_REQUEST` / `PAYLOAD_TOO_LARGE` /
//!   `UNSUPPORTED_VERSION` response to send.
//! - [`ResponseEnvelope`] and [`ErrorBody`] (one constructor per [`ErrorCode`], fixed messages,
//!   no caller-supplied free text) build every response.
//! - [`EventEnvelope`] validates the stream/sequence rules of §7.4; [`EventsBatch`] the
//!   `events` batch of §10.5.
//! - [`is_mutating`], [`IdempotencyKey`] and [`BodyHash`] implement §7.3.
//!
//! [`RawValue`]: serde_json::value::RawValue
//! [`ErrorCode`]: crate::error_code::ErrorCode

mod command_envelope;
mod error_body;
mod error_enums;
mod error_extras;
mod errors;
mod event_envelope;
mod events_batch;
mod idempotency;
mod inbound;
mod raw;
mod response;
mod version;

use serde::{Deserialize, Serialize};

pub use command_envelope::CommandEnvelope;
pub use error_body::{ErrorBody, ErrorExtras};
pub use error_enums::{RateCategory, RateScope, Reason};
pub use event_envelope::{EventEnvelope, EventError, MAX_JSON_INTEGER};
pub use events_batch::{BatchError, EVENTS_TYPE, EventsBatch};
pub use idempotency::{BodyHash, IdempotencyKey, Replay, is_mutating, is_recorded, replay};
pub use inbound::{Rejection, command_limit, parse_command};
pub use response::{Outcome, ResponseEnvelope};
pub use version::{check_version, negotiate};

/// The `type` of every response envelope.
pub const RESPONSE_TYPE: &str = "response";

/// An inclusive protocol version range (`session.hello.versions`, `UNSUPPORTED_VERSION`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct VersionRange {
    /// Lowest supported version.
    pub min: u16,
    /// Highest supported version.
    pub max: u16,
}

impl VersionRange {
    /// The range this crate implements: exactly [`crate::limits::PROTOCOL_VERSION`].
    pub const CURRENT: Self = Self {
        min: crate::limits::PROTOCOL_VERSION,
        max: crate::limits::PROTOCOL_VERSION,
    };

    /// Whether `v` lies in the range.
    #[must_use]
    pub const fn contains(&self, v: u16) -> bool {
        self.min <= v && v <= self.max
    }
}

/// An event stream (§7.4, §9.1); also the `stream` of `RESYNC_REQUIRED`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stream {
    /// A channel's gapless `channel_seq` stream.
    Channel,
    /// The member's gapless `member_seq` stream.
    Member,
    /// Unsequenced live events (signals, `member.removed`, …).
    Live,
}
