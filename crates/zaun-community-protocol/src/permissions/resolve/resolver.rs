//! The two-phase resolver and step 7 restrictions (permissions §3, §3.3).

use crate::bits::Permissions;
use crate::ids::MemberId;
use crate::model::MembershipState;

use super::resolved::{Resolved, Steps};
use super::unrestricted::{
    ALL, LOCK_MASK, TIMEOUT_KEEP, all_in, base, channel_grants, community_dependencies,
    dependencies,
};
use crate::permissions::input::{Channel, Context, Subject};

/// Bits the admission policy's waiting period withholds: posting, reacting and creating
/// invitations (specification §6.4).
// permissions §3.3. SPEC: specification §6.4 names "messages, reactions or invitations"
// without bits.
pub const WAITING_MASK: Permissions = Permissions::SEND_MESSAGES
    .union(Permissions::SEND_MESSAGES_IN_THREADS)
    .union(Permissions::CREATE_THREADS)
    .union(Permissions::ADD_REACTIONS)
    .union(Permissions::CREATE_INVITE);

/// What both participants of a `dm` channel may always do (specification §8.15). Either may
/// pin, as on Discord.
pub const DM_GRANTS: Permissions = Permissions::VIEW_CHANNEL
    .union(Permissions::SEND_MESSAGES)
    .union(Permissions::READ_MESSAGE_HISTORY)
    .union(Permissions::ADD_REACTIONS)
    .union(Permissions::USE_APPLICATION_COMMANDS)
    .union(Permissions::PIN_MESSAGES);

/// What a participant may do in a `dm` channel only when its roles grant it in the community.
pub const DM_IF_GRANTED: Permissions = Permissions::EMBED_LINKS.union(Permissions::ATTACH_FILES);

/// Per-member state computed once; then [`Resolver::community`] and [`Resolver::channel`]
/// are cheap enough to call for every channel of a snapshot.
#[derive(Debug, Clone, Copy)]
pub struct Resolver<'a> {
    pub(super) subject: Subject<'a>,
    pub(super) owner: bool,
    admitted: bool,
    pub(super) base: Permissions,
    pub(super) admin: bool,
    pub(super) timed_out: bool,
    pub(super) waiting: bool,
    probation: Permissions,
    lockdown: Permissions,
}

impl<'a> Resolver<'a> {
    /// Phase one: the membership gate, `base(m)` and the member's restriction masks.
    #[must_use]
    pub fn new(subject: Subject<'a>, ctx: &Context<'_>) -> Self {
        let owner = subject.is_owner;
        // §3.0: roles of a non-admitted member grant nothing. The owner is always Active.
        let admitted = owner || subject.state.is_admitted();
        let base = match (owner, admitted) {
            (true, _) => ALL,
            (false, true) => base(ctx.everyone, subject.roles),
            (false, false) => Permissions::empty(),
        };
        let admin = admitted && base.contains(Permissions::ADMINISTRATOR);
        let now = ctx.now_ms;
        let exempt = owner || !admitted;
        let timed_out = !exempt && !admin && subject.timeout_until_ms.is_some_and(|t| t > now);
        // SPEC: specification §6.4 does not say whether the waiting period binds
        // administrators; as a step 7b restriction it does (never the owner).
        let waiting = !exempt && now < subject.admitted_at_ms.saturating_add(ctx.waiting_period_ms);
        let mut probation = Permissions::empty();
        if !exempt && subject.state == MembershipState::Probation {
            probation |= ctx.newcomer_restrictions;
        }
        if waiting {
            probation |= WAITING_MASK;
        }
        let lockdown = match ctx.lockdown {
            Some(l) if !exempt => {
                l.mask_for(subject.admitted_at_ms, ctx.newcomer_restrictions, now)
            }
            _ => Permissions::empty(),
        };
        Self {
            subject,
            owner,
            admitted,
            base,
            admin,
            timed_out,
            waiting,
            probation,
            lockdown,
        }
    }

    /// `community_permissions(m, ctx)`: `cp(A)` of §4.
    #[must_use]
    pub fn community(&self) -> Resolved {
        if self.owner {
            return Resolved::unrestricted(ALL);
        }
        if !self.admitted {
            return Resolved::unrestricted(Permissions::empty());
        }
        self.restrict(community_dependencies(self.base), None)
    }

    /// `channel_permissions(m, ch, ctx)`: `chp(A, ch)` of §4.
    #[must_use]
    pub fn channel(&self, ch: &Channel<'_>) -> Resolved {
        if let Some(pair) = ch.participants {
            return self.dm(pair);
        }
        if self.owner {
            return Resolved::unrestricted(all_in(ch.kind));
        }
        if !self.admitted {
            return Resolved::unrestricted(Permissions::empty());
        }
        let grants = if self.admin {
            // An administrator holds an owner-granted bit only when a role gives it (§3).
            all_in(ch.kind).difference(Permissions::OWNER_GRANTED.difference(self.base))
        } else {
            channel_grants(self.base, self.subject.id, self.subject.roles, ch)
        };
        self.restrict(grants, Some(ch.locked))
    }

    /// A `dm` channel (specification §8.15): nothing for anyone but its two participants,
    /// whatever their roles (the owner and administrators included); for them, a fixed set
    /// plus links and files when their roles allow those, then the usual restrictions
    /// (timeout, newcomer restrictions, lockdown). The owner's own grants are never
    /// restricted.
    fn dm(&self, pair: [MemberId; 2]) -> Resolved {
        if !self.admitted || !pair.contains(&self.subject.id) {
            return Resolved::unrestricted(Permissions::empty());
        }
        let grants = DM_GRANTS | (self.base & DM_IF_GRANTED);
        if self.owner {
            return Resolved::unrestricted(dependencies(grants));
        }
        self.restrict(grants, Some(false))
    }

    /// Step 7 on a non-owner, admitted member's grants; `locked` is `None` at community level,
    /// where the `VIEW_CHANNEL` gate does not apply (permissions §3.1).
    fn restrict(&self, grants: Permissions, locked: Option<bool>) -> Resolved {
        let close = |p| {
            if locked.is_some() {
                dependencies(p)
            } else {
                community_dependencies(p)
            }
        };
        let timeout = if self.timed_out {
            ALL - TIMEOUT_KEEP
        } else {
            Permissions::empty()
        };
        let before_lockdown = close(grants - timeout - self.probation);
        let mut p = grants - timeout - self.probation - self.lockdown;
        let lock = locked == Some(true) && !self.admin && !p.contains(Permissions::MANAGE_CHANNELS);
        let lock = if lock {
            LOCK_MASK
        } else {
            Permissions::empty()
        };
        p -= lock;
        let steps = Steps {
            timeout,
            probation: self.probation,
            lockdown: self.lockdown,
            lock,
        };
        Resolved {
            effective: close(p),
            grants,
            before_lockdown,
            steps,
            timed_out: self.timed_out,
            waiting: self.waiting,
        }
    }
}
