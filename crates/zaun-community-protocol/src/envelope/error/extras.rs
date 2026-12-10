//! Constructors for the error codes that carry extra fields (§11).

use std::borrow::Cow;

use super::{ErrorBody, RateCategory, RateScope, Reason, ReasonField};
use crate::envelope::{Stream, VersionRange};
use crate::error_code::ErrorCode;
use crate::ids::ChannelId;
use crate::limits::BLOCKED_REASON_MAX;

impl ErrorBody {
    /// `BAD_REQUEST`, naming the offending field path when known (`"body.content"`). The
    /// path names a schema field; never put a received value in it.
    #[must_use]
    pub fn bad_request(field: Option<&str>) -> Self {
        let mut e = Self::new(ErrorCode::BadRequest, "malformed request");
        e.extras.field = field.map(str::to_owned);
        e
    }

    /// `PAYLOAD_TOO_LARGE` with the limit exceeded, in bytes or items.
    #[must_use]
    pub fn payload_too_large(limit: u64) -> Self {
        let mut e = Self::new(ErrorCode::PayloadTooLarge, "payload too large");
        e.extras.limit = Some(limit);
        e
    }

    /// `UNSUPPORTED_VERSION` with the host's supported range.
    #[must_use]
    pub fn unsupported_version(supported: VersionRange) -> Self {
        let mut e = Self::new(
            ErrorCode::UnsupportedVersion,
            "unsupported protocol version",
        );
        e.extras.supported = Some(supported);
        e
    }

    /// `UNSUPPORTED_FEATURE` naming the feature (`"attachments"`, `"voice"`, a reserved
    /// command name). The name may be dynamic (`BodyError::UnsupportedFeature`) but must be a
    /// protocol name, never text taken from a secret or another member (§11).
    #[must_use]
    pub fn unsupported_feature(feature: impl Into<Cow<'static, str>>) -> Self {
        let mut e = Self::new(ErrorCode::UnsupportedFeature, "feature not supported");
        e.extras.feature = Some(feature.into().into_owned());
        e
    }

    /// `FORBIDDEN`, with the missing permission bits and the cause when known.
    #[must_use]
    pub fn forbidden(missing: Option<u64>, reason: Option<Reason>) -> Self {
        let mut e = Self::new(ErrorCode::Forbidden, "forbidden");
        e.extras.missing = missing;
        e.extras.reason = reason.map(ReasonField::Code);
        e
    }

    /// `SUSPENDED`, with the end of the suspension when it has one.
    #[must_use]
    pub fn suspended(until: Option<u64>) -> Self {
        let mut e = Self::new(ErrorCode::Suspended, "membership is suspended");
        e.extras.until = until;
        e
    }

    /// `CONFLICT` with its reason.
    #[must_use]
    pub fn conflict(reason: Reason) -> Self {
        let mut e = Self::new(ErrorCode::Conflict, "conflict");
        e.extras.reason = Some(ReasonField::Code(reason));
        e
    }

    /// `BLOCKED`: a review bot refused the post or edit (§8.13 "Review"), with its reason cut
    /// to [`BLOCKED_REASON_MAX`] scalars. The text is the bot's, shown to the sender only.
    #[must_use]
    pub fn blocked(reason: &str) -> Self {
        let mut e = Self::new(ErrorCode::Blocked, "blocked by review");
        let text: String = reason.chars().take(BLOCKED_REASON_MAX).collect();
        e.extras.reason = Some(ReasonField::Text(text));
        e
    }

    /// The `reason` code of a `FORBIDDEN` or `CONFLICT`, if it is one.
    #[must_use]
    pub fn reason(&self) -> Option<Reason> {
        self.extras.reason.as_ref().and_then(ReasonField::code)
    }

    /// `INVALID_SIGNATURE` naming the signed object (`"descriptor"`, `"delegation"`, …).
    #[must_use]
    pub fn invalid_signature(object: &'static str) -> Self {
        let mut e = Self::new(ErrorCode::InvalidSignature, "invalid signature");
        e.extras.object = Some(object.to_owned());
        e
    }

    /// `SLOWMODE_ACTIVE` (message as in the §7.2 example).
    #[must_use]
    pub fn slowmode_active(retry_after_ms: u64) -> Self {
        let mut e = Self::new(ErrorCode::SlowmodeActive, "slowmode is active");
        e.extras.retry_after_ms = Some(retry_after_ms);
        e
    }

    /// `RATE_LIMITED` with the scope and, when one applies, the category.
    #[must_use]
    pub fn rate_limited(
        retry_after_ms: u64,
        scope: RateScope,
        category: Option<RateCategory>,
    ) -> Self {
        let mut e = Self::new(ErrorCode::RateLimited, "rate limited");
        e.extras.retry_after_ms = Some(retry_after_ms);
        e.extras.scope = Some(scope);
        e.extras.category = category;
        e
    }

    /// `RATE_LIMITED` as [`ErrorBody::rate_limited`], with why (`duplicate`, `cooldown`,
    /// `overload`). Older clients read an unknown reason as text.
    #[must_use]
    pub fn rate_limited_because(
        retry_after_ms: u64,
        scope: RateScope,
        category: Option<RateCategory>,
        reason: Reason,
    ) -> Self {
        let mut e = Self::rate_limited(retry_after_ms, scope, category);
        e.extras.reason = Some(ReasonField::Code(reason));
        e
    }

    /// `TIMED_OUT` until the given time.
    #[must_use]
    pub fn timed_out(until: u64) -> Self {
        let mut e = Self::new(ErrorCode::TimedOut, "member is timed out");
        e.extras.until = Some(until);
        e
    }

    /// `BUSY`: the host's bounded queues are full.
    #[must_use]
    pub fn busy(retry_after_ms: u64) -> Self {
        let mut e = Self::new(ErrorCode::Busy, "host is busy");
        e.extras.retry_after_ms = Some(retry_after_ms);
        e
    }

    /// `RESYNC_REQUIRED` for the member stream.
    #[must_use]
    pub fn resync_required_member() -> Self {
        let mut e = Self::new(ErrorCode::ResyncRequired, "resynchronisation required");
        e.extras.stream = Some(Stream::Member);
        e
    }

    /// `RESYNC_REQUIRED` for a channel stream.
    #[must_use]
    pub fn resync_required_channel(channel_id: ChannelId) -> Self {
        let mut e = Self::resync_required_member();
        e.extras.stream = Some(Stream::Channel);
        e.extras.channel_id = Some(channel_id);
        e
    }
}
