//! When two members' channel permissions are the same computation: a key over everything
//! [`Resolver::channel`] reads of the member, for callers that resolve many members in one
//! channel at one instant (the engine's fan-out).

use crate::bits::Permissions;
use crate::ids::RoleId;
use crate::model::ChannelKind;

use super::Resolver;
use crate::permissions::input::{Channel, OverrideTarget};

/// Every per-member input of [`Resolver::channel`] in one channel, after phase one: two
/// resolvers with equal keys give equal [`Resolved`](super::Resolved) results there.
///
/// The key holds the resolver's own phase-one state (the state gate, `base(m)`, the
/// administrator and owner flags, and the step 7 timeout, waiting, probation and lockdown
/// masks at the resolver's `now`) and the sorted ids of the roles held, which match role
/// overrides; the channel's kind and `locked` flag are added for safety. What it leaves out
/// is the member id, so [`Resolver::share_key`] gives no key where the id matters. The
/// channel's overrides and participants are not in the key: a key is only meaningful among
/// resolutions in the same channel, with the same community-wide context.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ShareKey {
    owner: bool,
    admitted: bool,
    admin: bool,
    base: Permissions,
    timed_out: bool,
    waiting: bool,
    probation: Permissions,
    lockdown: Permissions,
    roles: Vec<RoleId>,
    kind: ChannelKind,
    locked: bool,
}

impl Resolver<'_> {
    /// The key under which [`Resolver::channel`] in `ch` may be shared with other members;
    /// `None` when the result depends on who the member is: a DM channel (only its
    /// participants get anything) or a member override for this member among the overrides
    /// that apply (the parent's while synced).
    #[must_use]
    pub fn share_key(&self, ch: &Channel<'_>) -> Option<ShareKey> {
        if ch.participants.is_some() {
            return None;
        }
        let own = OverrideTarget::Member(self.subject.id);
        if ch.effective_overrides().iter().any(|o| o.target == own) {
            return None;
        }
        let mut roles: Vec<RoleId> = self.subject.roles.iter().map(|r| r.id).collect();
        roles.sort_unstable();
        Some(ShareKey {
            owner: self.owner,
            admitted: self.admitted,
            admin: self.admin,
            base: self.base,
            timed_out: self.timed_out,
            waiting: self.waiting,
            probation: self.probation,
            lockdown: self.lockdown,
            roles,
            kind: ch.kind,
            locked: ch.locked,
        })
    }
}
