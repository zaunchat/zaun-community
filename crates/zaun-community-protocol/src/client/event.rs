//! What [`super::Session::receive`] and [`super::Session::poll_timeouts`] report.

use std::fmt;

use serde::de::DeserializeOwned;
use serde_json::value::RawValue;

use super::{ClientError, VerifiedWelcome, WelcomeError, decode_response};
use crate::command::Body;
use crate::command::object::Stream;
use crate::envelope::{ErrorBody, EventEnvelope};
use crate::event::Event;
use crate::framing::DiscardReason;
use crate::ids::{ChannelId, RequestId};

/// One outcome for the application.
#[derive(Debug, Clone)]
pub enum ClientEvent {
    /// The welcome verified: commands may be sent (§6.2).
    Welcome(Box<VerifiedWelcome>),
    /// The welcome failed verification; the session is dead and SHOULD alert the user.
    WelcomeRejected(WelcomeError),
    /// A final response to a command.
    Response(Response),
    /// A transient error (`BUSY`, `RATE_LIMITED`, `SLOWMODE_ACTIVE`, `INTERNAL`): the same
    /// request is resent at `retry_at_ms` (§7.3). For the session's own `sync.ack` refused
    /// with `RATE_LIMITED` (`kind` `"sync.ack"`, a `request_id` the application never saw) a
    /// new ack with the cursors current at `retry_at_ms` is sent instead (§10.5); nothing
    /// needs doing.
    Retrying {
        /// The request.
        request_id: RequestId,
        /// Its command name.
        kind: &'static str,
        /// The transient error.
        error: ErrorBody,
        /// When it is resent.
        retry_at_ms: u64,
    },
    /// No response within the give-up time (24 h, §7.3); the request is abandoned.
    GaveUp {
        /// The request.
        request_id: RequestId,
        /// Its command name.
        kind: &'static str,
    },
    /// A catalogue event applied in stream order (§9.4, §10).
    Event(Box<ReceivedEvent>),
    /// A sequence gap; the session has sent `sync.resume` to repair it (§10).
    Gap(Gap),
    /// A stream is older than the host's retention: take a snapshot (member stream) or page
    /// `message.history` (channel), then reset its cursor (§10.2).
    ResyncRequired {
        /// The stream.
        stream: Stream,
        /// The channel, for a channel stream.
        channel_id: Option<ChannelId>,
    },
    /// Something was received and ignored safely.
    ProtocolError(ProtocolError),
}

/// A final response. `Debug` hides the body, which may embed a secret (an invitation link).
#[derive(Clone)]
pub struct Response {
    /// The request it answers.
    pub request_id: RequestId,
    /// The command name.
    pub kind: &'static str,
    /// The `ok` body exactly as received, or the error.
    pub result: Result<Box<RawValue>, ErrorBody>,
}

impl Response {
    /// Decodes a successful body as `B`'s response type.
    ///
    /// # Errors
    /// `Err(Some(error))` for an error response, `Err(None)` for a body that is not a `B`
    /// response.
    pub fn decode<B: Body>(&self) -> Result<B::Response, Option<ErrorBody>>
    where
        B::Response: DeserializeOwned,
    {
        match &self.result {
            Ok(raw) => decode_response::<B>(raw).map_err(|_| None),
            Err(e) => Err(Some(e.clone())),
        }
    }
}

impl fmt::Debug for Response {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let result: Result<usize, &ErrorBody> = match &self.result {
            Ok(raw) => Ok(raw.get().len()),
            Err(e) => Err(e),
        };
        f.debug_struct("Response")
            .field("request_id", &self.request_id)
            .field("kind", &self.kind)
            .field("result(body_len)", &result)
            .finish()
    }
}

/// A received event: the envelope (sequence, timestamp, actor) and its decoded body.
#[derive(Debug, Clone)]
pub struct ReceivedEvent {
    /// The validated envelope.
    pub envelope: EventEnvelope,
    /// The decoded body.
    pub event: Event,
}

/// A detected gap in a sequenced stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap {
    /// The stream.
    pub stream: Stream,
    /// The channel, for a channel stream.
    pub channel_id: Option<ChannelId>,
    /// The next sequence the client needs.
    pub expected: u64,
    /// The sequence that arrived.
    pub received: u64,
}

/// Input ignored safely (§5.2, §5.3, §1.1, §9.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    /// Text without the `zaun:` prefix.
    NotProtocol,
    /// An unknown frame prefix (`zaun:2:` …).
    UnknownPrefix,
    /// A malformed fragment header.
    MalformedFragment,
    /// A fragment reassembly was discarded.
    FragmentDiscarded(DiscardReason),
    /// An envelope above `max_frame`.
    TooLarge,
    /// Not a valid response, event or batch envelope.
    MalformedEnvelope,
    /// A batch inside a batch, or a batch element for another community.
    BadBatch,
    /// An event whose `v` is not the negotiated version (dropped, §1.1).
    WrongVersion(u16),
    /// An event for another community than the session's.
    WrongCommunity,
    /// A known event type with a malformed body; its cursor still advances.
    MalformedEvent(String),
    /// An error response with `request_id: null` (§5.3).
    UncorrelatedError(ErrorBody),
    /// An event before a verified welcome or after a failed one (dropped).
    NotReady,
    /// A binding response names another community than the one requested; not bound.
    BindingMismatch,
    /// An automatic `sync.resume` or `sync.ack` could not be prepared.
    AutoSend(ClientError),
}
