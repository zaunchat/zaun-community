//! Plain-data inputs of the resolution algorithm (permissions.md §2–3).
//!
//! Nothing here touches storage: the engine fills these from its snapshot and passes borrowed
//! slices, so resolving one member over many channels allocates nothing.

use crate::bits::Permissions;
use crate::ids::{MemberId, RoleId};
use crate::model::{ChannelKind, MembershipState};

use super::lockdown::Lockdown;

/// A role as the resolver sees it (permissions §2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Role {
    /// The role id; [`RoleId::EVERYONE`] for `@everyone`.
    pub id: RoleId,
    /// Granted bits, unknown bits retained.
    pub permissions: Permissions,
    /// Position: 0 is `@everyone`, higher means more authority. Used only by §4.
    pub position: u32,
}

/// Whom an override applies to (permissions §2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OverrideTarget {
    /// Every holder of the role (`@everyone` included).
    Role(RoleId),
    /// One member.
    Member(MemberId),
}

/// A permission override on one channel or category (permissions §2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Override {
    /// The role or member it applies to.
    pub target: OverrideTarget,
    /// Bits explicitly allowed.
    pub allow: Permissions,
    /// Bits explicitly denied.
    pub deny: Permissions,
}

/// The channel context of a channel-level resolution.
#[derive(Debug, Clone, Copy)]
pub struct Channel<'a> {
    /// The channel kind; it decides which bits apply (§1.3).
    pub kind: ChannelKind,
    /// The channel's own stored overrides.
    pub overrides: &'a [Override],
    /// The parent category's overrides, when the channel has a parent.
    pub parent_overrides: Option<&'a [Override]>,
    /// Whether the channel follows its parent's overrides (§2.4).
    pub sync_with_parent: bool,
    /// The channel `locked` flag (§3.3, 7d).
    pub locked: bool,
    /// A `dm` channel's two members (§8.15): only they get anything in it, owner and
    /// administrators included.
    pub participants: Option<[MemberId; 2]>,
}

impl<'a> Channel<'a> {
    /// The overrides that apply (§2.4): the parent's while synced, else the channel's own.
    /// A category never syncs.
    #[must_use]
    pub fn effective_overrides(&self) -> &'a [Override] {
        match self.parent_overrides {
            Some(parent) if self.sync_with_parent && self.kind != ChannelKind::Category => parent,
            _ => self.overrides,
        }
    }
}

/// The member whose permissions are resolved.
#[derive(Debug, Clone, Copy)]
pub struct Subject<'a> {
    /// The member id (matches member overrides).
    pub id: MemberId,
    /// Whether this member is the owner bound in the current descriptor.
    pub is_owner: bool,
    /// The lifecycle state (§3.0).
    pub state: MembershipState,
    /// The roles the member holds, joined from the role table. `@everyone` need not be
    /// listed (its permissions come from [`Context::everyone`]); listing it is harmless.
    pub roles: &'a [Role],
    /// `members.timeout_until` in ms since the epoch.
    pub timeout_until_ms: Option<u64>,
    /// When the member was admitted (left `Pending`), in ms since the epoch. Drives the
    /// waiting period (specification §6.4) and a lockdown's `restrict_newcomers` window.
    pub admitted_at_ms: u64,
}

/// Community-wide inputs shared by every resolution in one request.
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    /// The current time in ms since the epoch.
    pub now_ms: u64,
    /// The `@everyone` role's permissions.
    pub everyone: Permissions,
    /// The admission policy's `newcomer_restrictions` (step 7b).
    pub newcomer_restrictions: Permissions,
    /// The admission policy's `waiting_period_s`, in ms (specification §6.4).
    pub waiting_period_ms: u64,
    /// The community's lockdown row, if any; ignored once expired.
    pub lockdown: Option<&'a Lockdown>,
}
