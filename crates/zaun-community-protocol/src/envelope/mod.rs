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

mod batch;
mod command;
mod error;
mod event;
mod idempotency;
mod inbound;
mod raw;
mod response;
mod stream;
mod version;

pub use batch::{BatchError, EVENTS_TYPE, EventsBatch};
pub use command::CommandEnvelope;
pub use error::{ErrorBody, ErrorExtras, RateCategory, RateScope, Reason, ReasonField};
pub use event::{EventEnvelope, EventError, MAX_JSON_INTEGER};
pub use idempotency::{BodyHash, IdempotencyKey, Replay, is_mutating, is_recorded, replay};
pub use inbound::{Rejection, command_limit, parse_command};
pub use response::{Outcome, RESPONSE_TYPE, ResponseEnvelope};
pub use stream::Stream;
pub use version::{VersionRange, check_version, negotiate};
