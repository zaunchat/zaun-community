//! Typed refusals: `FORBIDDEN{missing, reason}`, `BAD_REQUEST`, `CONFLICT`, `NOT_FOUND`.

use crate::bits::Permissions;
use crate::error_code::ErrorCode;

/// Why a permission check failed, when a specific rule caused it (permissions §6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DenialReason {
    /// H1, H2 or H4 (the management hierarchy).
    Hierarchy,
    /// Step 7b: probation newcomer mask or the waiting period.
    Probation,
    /// Step 7c: an active emergency lockdown.
    Lockdown,
    /// Step 7d: the channel `locked` flag.
    ChannelLocked,
    /// Step 7a: the member is timed out.
    Timeout,
}

impl DenialReason {
    /// The `reason` string of a `FORBIDDEN` body, if any.
    #[must_use]
    pub const fn wire(self) -> Option<&'static str> {
        match self {
            Self::Hierarchy => Some("hierarchy"),
            Self::Probation => Some("probation"),
            // SPEC: specification §8.2 calls `locked: true` "a lockdown", so a denial caused
            // by the flag carries reason `lockdown`.
            Self::Lockdown | Self::ChannelLocked => Some("lockdown"),
            Self::Timeout => None,
        }
    }
}

/// A failed permission or hierarchy check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Denial {
    /// Required bits the actor lacks; empty when a non-bit rule failed.
    pub missing: Permissions,
    /// The rule that caused it, when the bits were granted but then restricted, or when a
    /// hierarchy rule failed.
    pub reason: Option<DenialReason>,
}

impl Denial {
    /// A hierarchy denial (H1, H2, H4).
    #[must_use]
    pub const fn hierarchy() -> Self {
        Self {
            missing: Permissions::empty(),
            reason: Some(DenialReason::Hierarchy),
        }
    }

    /// A denial for missing bits with no specific cause.
    #[must_use]
    pub const fn missing(bits: Permissions) -> Self {
        Self {
            missing: bits,
            reason: None,
        }
    }

    /// The response code: `TIMED_OUT` when the timeout caused it (specification §8
    /// preamble), otherwise `FORBIDDEN`.
    #[must_use]
    pub const fn error_code(&self) -> ErrorCode {
        match self.reason {
            Some(DenialReason::Timeout) => ErrorCode::TimedOut,
            _ => ErrorCode::Forbidden,
        }
    }
}

/// A malformed request (`BAD_REQUEST`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Invalid {
    /// An override has a bit in both `allow` and `deny`.
    AllowDenyOverlap,
    /// An override holds a known bit that is not channel-scoped.
    NotChannelScoped,
    /// The command sets an unknown bit that was not already present.
    SetsUnknownBits,
    /// `newcomer_restrictions` contains `VIEW_CHANNEL` or `READ_MESSAGE_HISTORY`.
    NewcomerMaskHidesChannels,
    /// `@everyone` was listed where it may not be (reorder, delete, assign).
    Everyone,
    /// A role appears twice in one request.
    DuplicateRole,
    /// The resulting role positions are not unique, or a position is 0.
    BadPosition,
    /// `pre_approved` together with `requires_approval`.
    PreApprovedWithApproval,
    /// Invitation admission overrides are not stricter than the policy.
    LooserAdmission,
    /// A duration is outside its bounds (timeout, lockdown).
    Duration,
}

/// Why a state transition does not apply (`CONFLICT`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConflictReason {
    /// The target is already an admitted member (`already_member`).
    AlreadyMember,
    /// The target is in another state the command does not apply to (`invalid_state`).
    WrongState,
}

impl ConflictReason {
    /// The `reason` string of a `CONFLICT` body (specification §11): `already_member` or
    /// `invalid_state`.
    #[must_use]
    pub const fn wire(self) -> Option<&'static str> {
        match self {
            Self::AlreadyMember => Some("already_member"),
            Self::WrongState => Some("invalid_state"),
        }
    }
}

/// Every way a pure check can refuse a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Refusal {
    /// `FORBIDDEN`, or `TIMED_OUT` (see [`Denial::error_code`]).
    Forbidden(Denial),
    /// `BAD_REQUEST`.
    BadRequest(Invalid),
    /// `CONFLICT`.
    Conflict(ConflictReason),
    /// `NOT_FOUND` (a listed role does not exist).
    NotFound,
}

impl Refusal {
    /// The response code.
    #[must_use]
    pub const fn error_code(&self) -> ErrorCode {
        match self {
            Self::Forbidden(d) => d.error_code(),
            Self::BadRequest(_) => ErrorCode::BadRequest,
            Self::Conflict(_) => ErrorCode::Conflict,
            Self::NotFound => ErrorCode::NotFound,
        }
    }
}

impl From<Denial> for Refusal {
    fn from(d: Denial) -> Self {
        Self::Forbidden(d)
    }
}

impl From<Invalid> for Refusal {
    fn from(i: Invalid) -> Self {
        Self::BadRequest(i)
    }
}
