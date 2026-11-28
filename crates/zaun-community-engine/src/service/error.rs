//! Handler errors and their mapping to §11 error bodies.

use zaun_community_protocol::command::BodyError;
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::permissions::{ConflictReason, Denial, DenialReason, Refusal};

/// Why a handler did not produce a response body.
#[derive(Debug)]
pub enum ServiceError {
    /// Answer with this error (recorded for idempotency when its code is recorded).
    Reply(ErrorBody),
    /// An unexpected failure: answered `INTERNAL`; the text stays on the host.
    Internal(String),
}

impl From<ErrorBody> for ServiceError {
    fn from(e: ErrorBody) -> Self {
        Self::Reply(e)
    }
}

macro_rules! internal_from {
    ($($t:ty),*) => {$(
        impl From<$t> for ServiceError {
            fn from(e: $t) -> Self {
                Self::Internal(e.to_string())
            }
        }
    )*};
}
internal_from!(
    rusqlite::Error,
    serde_json::Error,
    zaun_community_protocol::ids::RngError,
    zaun_community_protocol::signed::SignedError,
    zaun_community_protocol::encoding::EncodeError
);

/// The error body of a state-free body check.
#[must_use]
pub fn body_error(e: &BodyError) -> ErrorBody {
    match e {
        BodyError::BadRequest { field, .. } => ErrorBody::bad_request(field.as_deref()),
        BodyError::UnsupportedCommand => ErrorBody::unsupported_command(),
        BodyError::UnsupportedFeature { feature } => {
            ErrorBody::unsupported_feature(feature.clone())
        }
        BodyError::PayloadTooLarge { limit, .. } => ErrorBody::payload_too_large(*limit),
    }
}

/// The error body of a permission denial. `timeout_until` is the actor's timeout end, for
/// `TIMED_OUT`.
#[must_use]
pub fn denial(d: &Denial, timeout_until: Option<u64>) -> ErrorBody {
    if d.reason == Some(DenialReason::Timeout) {
        return ErrorBody::timed_out(timeout_until.unwrap_or(0));
    }
    let reason = d.reason.and_then(DenialReason::wire).map(|w| match w {
        "hierarchy" => Reason::Hierarchy,
        "probation" => Reason::Probation,
        _ => Reason::Lockdown,
    });
    let missing = (!d.missing.is_empty()).then(|| d.missing.bits());
    ErrorBody::forbidden(missing, reason)
}

/// The error body of a refused management check.
#[must_use]
pub fn refusal(r: &Refusal, timeout_until: Option<u64>) -> ErrorBody {
    match r {
        Refusal::Forbidden(d) => denial(d, timeout_until),
        Refusal::BadRequest(_) => ErrorBody::bad_request(None),
        Refusal::Conflict(ConflictReason::AlreadyMember) => {
            ErrorBody::conflict(Reason::AlreadyMember)
        }
        Refusal::Conflict(ConflictReason::WrongState) => ErrorBody::conflict(Reason::InvalidState),
        Refusal::NotFound => ErrorBody::not_found(),
    }
}
