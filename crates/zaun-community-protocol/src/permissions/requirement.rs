//! The shape of one row of the command table (permissions §6) and its check.

use crate::bits::Permissions;

use super::denial::{Denial, DenialReason};
use super::resolved::Resolved;

/// Who may send the command at all, before any bit is checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Access {
    /// Any connection, bound (in any state the gate lets through) or not: `session.hello`,
    /// `community.rotations`.
    Any,
    /// An unbound connection only.
    Unbound,
    /// Any bound state the gate lets through, `Pending` and `Suspended` included.
    Bound,
    /// A `Probation` or `Active` member.
    Member,
    /// The owner only; no bit substitutes.
    Owner,
}

/// Where the required bits are evaluated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    /// `cp(A)`.
    Community,
    /// `chp(A, ch)` for the command's channel (for `channel.reorder`: each moved channel).
    Channel,
    /// `chp` when the command names a channel, else `cp`.
    ChannelIfGiven,
}

/// What a command requires (permissions §6, specification §8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Requirement {
    /// Who may send it.
    pub access: Access,
    /// Where the bits are evaluated.
    pub scope: Scope,
    /// Bits that must all be effective.
    pub all: Permissions,
    /// When non-empty, at least one of these must be effective as well.
    pub any: Permissions,
    /// When acting on another member's object (message, reaction, nickname, invitation,
    /// report), these bits replace `all`.
    pub others: Option<Permissions>,
    /// Bits needed only for some bodies: the engine passes the ones that apply (attachments,
    /// links, a new emoji, a pre-approved invitation, a channel stream, a full record).
    pub conditional: Permissions,
    /// Refused with `TIMED_OUT` while timed out, even when the bits survive the timeout.
    pub not_timed_out: bool,
    /// Refused with `FORBIDDEN{reason:"probation"}` during the waiting period.
    pub not_waiting: bool,
    /// Reserved (P1/P2): a v1 host answers `UNSUPPORTED_FEATURE` before any check.
    pub reserved: bool,
}

impl Requirement {
    /// A row with no bits.
    #[must_use]
    pub const fn access(access: Access) -> Self {
        Self {
            access,
            scope: Scope::Community,
            all: Permissions::empty(),
            any: Permissions::empty(),
            others: None,
            conditional: Permissions::empty(),
            not_timed_out: false,
            not_waiting: false,
            reserved: false,
        }
    }

    /// A member command needing `all` in `scope`.
    #[must_use]
    pub const fn bits(scope: Scope, all: Permissions) -> Self {
        Self {
            scope,
            all,
            ..Self::access(Access::Member)
        }
    }

    /// Checks the resolved permissions in the requirement's scope. `other` is true when the
    /// actor acts on another member's object; `conditional` holds the conditional bits the
    /// body needs (masked by [`Requirement::conditional`]).
    pub fn check(
        &self,
        resolved: &Resolved,
        other: bool,
        conditional: Permissions,
    ) -> Result<(), Denial> {
        let base = match (other, self.others) {
            (true, Some(o)) => o,
            _ => self.all,
        };
        // Specification §8 preamble: content commands fail with `TIMED_OUT` while timed out.
        if self.not_timed_out && resolved.timed_out {
            return Err(Denial {
                missing: Permissions::empty(),
                reason: Some(DenialReason::Timeout),
            });
        }
        resolved.require(base | (conditional & self.conditional))?;
        resolved.require_any(self.any)?;
        if self.not_waiting && resolved.waiting {
            return Err(Denial {
                missing: Permissions::empty(),
                reason: Some(DenialReason::Probation),
            });
        }
        Ok(())
    }
}
