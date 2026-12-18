//! Direct-message request event bodies (ADR-0025, `command::dm_request`).

use crate::prelude::*;

use crate::command::object::Opaque;
use crate::ids::DmRequestId;

/// `dm.request.accepted`: the recipient accepted. To the requester's stream with the sealed
/// link and the recipient's member key; to the recipient's own stream without them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DmRequestAccepted {
    /// The request.
    pub request_id: DmRequestId,
    /// The requester.
    pub from: MemberId,
    /// The recipient.
    pub to: MemberId,
    /// The recipient's one-time SimpleX link, sealed to the request's key (requester only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sealed_link: Option<Opaque>,
    /// The recipient's member public key, as the host registered it (requester only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_key: Option<Opaque>,
}

/// Why a request is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DmRequestEnd {
    /// The requester withdrew it.
    Cancelled,
    /// The recipient declined it (told to the recipient only).
    Declined,
    /// It reached `expires_at` unanswered (a declined request too, to the requester).
    Expired,
    /// One of the two left the community or was removed.
    Gone,
}

/// `dm.request.closed`: a pending request is gone, to whichever of its members may know.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DmRequestClosed {
    /// The request.
    pub request_id: DmRequestId,
    /// Why.
    pub reason: DmRequestEnd,
}
