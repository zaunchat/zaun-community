//! The `error` object of a failed response (§7.2, §11).

use serde::{Deserialize, Serialize};

use super::{RateCategory, RateScope, ReasonField};
use crate::envelope::{Stream, VersionRange};
use crate::error_code::ErrorCode;
use crate::ids::ChannelId;

/// An error object: `code`, `message`, and the code's extra fields placed next to `code`
/// (§7.2, §11). Build it with the constructors (one per [`ErrorCode`], see `errors.rs`); they
/// use fixed messages so no secret, connection detail, member key or other member's data can
/// reach the wire (§11). The extras are boxed to keep `Result<_, ErrorBody>` small.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    /// What went wrong; clients branch on this only.
    pub code: ErrorCode,
    /// Human-readable English text; informative, never branched on.
    pub message: String,
    /// The code's extra fields, serialised next to `code` (absent ones are omitted).
    #[serde(flatten)]
    pub extras: Box<ErrorExtras>,
}

/// The extra fields of §11. Each applies to the codes named on it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorExtras {
    /// `BAD_REQUEST`: the offending field, when known (`"body.content"`, `"request_id"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// `PAYLOAD_TOO_LARGE`: the limit exceeded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
    /// `UNSUPPORTED_VERSION`: the host's range.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supported: Option<VersionRange>,
    /// `UNSUPPORTED_FEATURE`: the feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    /// `FORBIDDEN`: the missing permission bits, as a JSON decimal string.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "opt_decimal")]
    pub missing: Option<u64>,
    /// `FORBIDDEN` (`hierarchy`, `probation`, `lockdown`) or `CONFLICT` reason, or the free
    /// text of a `BLOCKED` refusal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<ReasonField>,
    /// `SUSPENDED` / `TIMED_OUT`: end of the restriction, ms since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
    /// `SLOWMODE_ACTIVE`, `RATE_LIMITED`, `BUSY`: milliseconds to wait.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after_ms: Option<u64>,
    /// `RATE_LIMITED`: the scope whose limit was hit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<RateScope>,
    /// `RATE_LIMITED`: the category, when one applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<RateCategory>,
    /// `RESYNC_REQUIRED`: the stream to resynchronise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<Stream>,
    /// `RESYNC_REQUIRED`: the channel, for a channel stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
    /// `INVALID_SIGNATURE`: which signed object failed (`"descriptor"`, `"delegation"`, …).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<String>,
}

/// `Option<u64>` as an optional canonical decimal string (`json::u64_decimal` takes `u64`).
mod opt_decimal {
    use serde::{Deserialize, Deserializer, Serializer, de::Error as _};

    use crate::json::u64_decimal;

    // serde's `with` calls `serialize(&Option<u64>, _)`, so the reference is required.
    #[allow(clippy::ref_option, clippy::trivially_copy_pass_by_ref)]
    pub(super) fn serialize<S: Serializer>(value: &Option<u64>, s: S) -> Result<S::Ok, S::Error> {
        match value {
            Some(v) => u64_decimal::serialize(v, s),
            None => s.serialize_none(),
        }
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
        let text = Option::<std::borrow::Cow<'de, str>>::deserialize(d)?;
        text.map(|t| {
            u64_decimal::parse(&t)
                .ok_or_else(|| D::Error::custom("expected a canonical decimal string"))
        })
        .transpose()
    }
}
