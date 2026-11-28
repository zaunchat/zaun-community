//! Why a command or event body was refused, in the terms the envelope layer answers with
//! (specification §11).

use crate::error_code::ErrorCode;

/// A body that cannot be accepted. Each variant maps to one error code of §11; the envelope
/// layer adds `request_id`, the message text and the extra fields.
///
/// SPEC: §11 lets an over-limit field be either `BAD_REQUEST` ("value out of range") or
/// `PAYLOAD_TOO_LARGE` ("an envelope or field exceeds §12"). This crate applies one rule: a
/// text, byte string or list **longer** than a §12 maximum is [`BodyError::PayloadTooLarge`];
/// every other violation (missing, ill-typed, below a minimum, numeric range, rule) is
/// [`BodyError::BadRequest`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BodyError {
    /// `BAD_REQUEST{field?}`: malformed, missing, ill-typed or out-of-range value.
    #[error("bad request{}: {detail}", field.as_deref().map(|f| format!(" ({f})")).unwrap_or_default())]
    BadRequest {
        /// The top-level body field at fault (dotted for nested checks), when known.
        field: Option<String>,
        /// A human-readable explanation; never contains secrets.
        detail: String,
    },
    /// `UNSUPPORTED_COMMAND`: unknown `type`, or a reserved namespace (§13).
    #[error("unsupported command")]
    UnsupportedCommand,
    /// `UNSUPPORTED_FEATURE{feature}`: a known name or value not implemented in v1 (§8.11).
    #[error("unsupported feature {feature}")]
    UnsupportedFeature {
        /// The feature: a reserved command name, `kind.voice`, `attachments`, ….
        feature: String,
    },
    /// `PAYLOAD_TOO_LARGE{limit}`: a field longer than its §12 maximum.
    #[error("{field} exceeds the limit {limit}")]
    PayloadTooLarge {
        /// The field at fault.
        field: String,
        /// The limit, in the field's unit (scalars, bytes or entries).
        limit: u64,
    },
}

impl BodyError {
    /// The §11 error code to answer with.
    #[must_use]
    pub const fn code(&self) -> ErrorCode {
        match self {
            Self::BadRequest { .. } => ErrorCode::BadRequest,
            Self::UnsupportedCommand => ErrorCode::UnsupportedCommand,
            Self::UnsupportedFeature { .. } => ErrorCode::UnsupportedFeature,
            Self::PayloadTooLarge { .. } => ErrorCode::PayloadTooLarge,
        }
    }

    /// The field at fault, when one is known.
    #[must_use]
    pub fn field(&self) -> Option<&str> {
        match self {
            Self::BadRequest { field, .. } => field.as_deref(),
            Self::PayloadTooLarge { field, .. } => Some(field),
            Self::UnsupportedCommand | Self::UnsupportedFeature { .. } => None,
        }
    }

    /// `BAD_REQUEST` blaming `field`.
    #[must_use]
    pub fn bad(field: &str, detail: impl Into<String>) -> Self {
        Self::BadRequest {
            field: Some(field.to_owned()),
            detail: detail.into(),
        }
    }

    /// `PAYLOAD_TOO_LARGE` for `field` with `limit`.
    #[must_use]
    pub fn too_large(field: &str, limit: usize) -> Self {
        Self::PayloadTooLarge {
            field: field.to_owned(),
            limit: u64::try_from(limit).unwrap_or(u64::MAX),
        }
    }

    /// `UNSUPPORTED_FEATURE` for `feature`.
    #[must_use]
    pub fn unsupported(feature: &str) -> Self {
        Self::UnsupportedFeature {
            feature: feature.to_owned(),
        }
    }
}
