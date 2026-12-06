//! Read-only views of a [`Resolver`]'s per-member state.

use crate::bits::Permissions;

use super::Resolver;
use crate::permissions::hierarchy::{Party, Top};

impl Resolver<'_> {
    /// `base(m)` (steps 1–2), before any restriction; empty for a non-admitted member.
    #[must_use]
    pub const fn base(&self) -> Permissions {
        self.base
    }

    /// Whether the member is the owner.
    #[must_use]
    pub const fn is_owner(&self) -> bool {
        self.owner
    }

    /// Whether the member holds `ADMINISTRATOR` (and is admitted); false for the owner.
    #[must_use]
    pub const fn is_admin(&self) -> bool {
        self.admin && !self.owner
    }

    /// Whether step 7a applies (never to the owner or an administrator).
    #[must_use]
    pub const fn is_timed_out(&self) -> bool {
        self.timed_out
    }

    /// Whether the admission policy's waiting period still applies.
    #[must_use]
    pub const fn in_waiting_period(&self) -> bool {
        self.waiting
    }

    /// The member as the management hierarchy sees it (§4).
    #[must_use]
    pub fn party(&self) -> Party {
        Party {
            id: self.subject.id,
            is_owner: self.owner,
            is_admin: self.is_admin(),
            top: Top::of(self.owner, self.subject.roles),
        }
    }
}
