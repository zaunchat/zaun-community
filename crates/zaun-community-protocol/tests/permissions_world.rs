//! A random community for the property tests (permissions §8.2): up to 12 roles, 8 members,
//! random overrides, timeouts, probation, waiting periods and lockdowns.
#![allow(dead_code, unreachable_pub)]

use proptest::prelude::*;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{MemberId, RoleId};
use zaun_community_protocol::model::{ChannelKind, MembershipState};
use zaun_community_protocol::permissions::{
    Channel, Context, Lockdown, LockdownRestrictions, Override, OverrideTarget, Resolved, Resolver,
    Role, Subject,
};

pub const NOW: u64 = 1_000_000;

/// Proptest settings: `cases` per property, no failure files (integration tests have no
/// `lib.rs` next to them to anchor them).
pub fn config(cases: u32) -> ProptestConfig {
    ProptestConfig {
        cases,
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}
pub const ME: u8 = 1;

pub fn mid(n: u8) -> MemberId {
    MemberId::from_bytes([n; 16])
}

pub fn rid(n: u8) -> RoleId {
    if n == 0 {
        RoleId::EVERYONE
    } else {
        RoleId::from_bytes([n; 16])
    }
}

/// Any bit pattern, unknown bits included, biased towards sparse sets.
pub fn bits() -> impl Strategy<Value = P> {
    prop_oneof![
        any::<u64>().prop_map(P::from_bits_retain),
        (any::<u64>(), any::<u64>()).prop_map(|(a, b)| P::from_bits_retain(a & b)),
        (any::<u64>(), any::<u64>(), any::<u64>())
            .prop_map(|(a, b, c)| P::from_bits_retain(a & b & c)),
    ]
}

pub fn override_() -> impl Strategy<Value = Override> {
    let target = prop_oneof![
        (0u8..=12).prop_map(|n| OverrideTarget::Role(rid(n))),
        (1u8..=8).prop_map(|n| OverrideTarget::Member(mid(n))),
    ];
    (target, bits(), bits()).prop_map(|(target, allow, deny)| Override {
        target,
        allow: allow & P::CHANNEL_SCOPED,
        deny: (deny & P::CHANNEL_SCOPED) - allow,
    })
}

#[derive(Debug, Clone)]
pub struct World {
    pub everyone: P,
    pub roles: Vec<Role>,
    pub held: Vec<Role>,
    pub own: Vec<Override>,
    pub parent: Vec<Override>,
    pub kind: ChannelKind,
    pub locked: bool,
    pub sync: bool,
    pub state: MembershipState,
    pub timeout_until: Option<u64>,
    pub admitted_at: u64,
    pub newcomer: P,
    pub waiting: u64,
    pub lockdown: Option<Lockdown>,
}

fn kind() -> impl Strategy<Value = ChannelKind> {
    prop::sample::select(vec![
        ChannelKind::Category,
        ChannelKind::Text,
        ChannelKind::Announcement,
        ChannelKind::Forum,
        ChannelKind::Voice,
        ChannelKind::Stage,
    ])
}

fn lockdown() -> impl Strategy<Value = Option<Lockdown>> {
    proptest::option::of(
        (any::<u16>(), NOW - 10..NOW + 10, 0..NOW).prop_map(|(r, exp, win)| Lockdown {
            restrictions: LockdownRestrictions::from_bits_truncate(r),
            expires_at_ms: exp,
            newcomer_window_ms: win,
        }),
    )
}

prop_compose! {
    pub fn world()(
        everyone in bits(),
        perms in prop::collection::vec(bits(), 0..=12),
        order in Just((1u32..=12).collect::<Vec<_>>()).prop_shuffle(),
        mask in any::<u16>(),
        own in prop::collection::vec(override_(), 0..8),
        parent in prop::collection::vec(override_(), 0..8),
        kind in kind(),
        (locked, sync, probation) in any::<(bool, bool, bool)>(),
        timeout_until in proptest::option::of(NOW - 10..NOW + 10),
        admitted_at in 0..NOW,
        newcomer in bits(),
        waiting in prop_oneof![Just(0u64), 0..NOW],
        lockdown in lockdown(),
    ) -> World {
        let roles: Vec<Role> = perms.iter().enumerate().map(|(i, p)| Role {
            id: rid(u8::try_from(i + 1).unwrap_or(1)), permissions: *p, position: order[i],
        }).collect();
        let held = roles.iter().enumerate().filter(|(i, _)| mask & (1 << i) != 0).map(|(_, r)| *r).collect();
        let state = if probation { MembershipState::Probation } else { MembershipState::Active };
        let newcomer = newcomer - (P::VIEW_CHANNEL | P::READ_MESSAGE_HISTORY);
        World { everyone, roles, held, own, parent, kind, locked, sync, state, timeout_until,
                admitted_at, newcomer, waiting, lockdown }
    }
}

impl World {
    pub fn subject(&self) -> Subject<'_> {
        Subject {
            id: mid(ME),
            is_owner: false,
            state: self.state,
            roles: &self.held,
            timeout_until_ms: self.timeout_until,
            admitted_at_ms: self.admitted_at,
        }
    }

    pub fn ctx(&self) -> Context<'_> {
        Context {
            now_ms: NOW,
            everyone: self.everyone,
            newcomer_restrictions: self.newcomer,
            waiting_period_ms: self.waiting,
            lockdown: self.lockdown.as_ref(),
        }
    }

    pub fn channel(&self) -> Channel<'_> {
        Channel {
            kind: self.kind,
            overrides: &self.own,
            parent_overrides: Some(&self.parent),
            sync_with_parent: self.sync,
            locked: self.locked,
            participants: None,
        }
    }

    /// No restriction of any kind applies.
    pub fn unrestricted(mut self) -> Self {
        (
            self.state,
            self.timeout_until,
            self.waiting,
            self.lockdown,
            self.locked,
        ) = (MembershipState::Active, None, 0, None, false);
        self
    }

    pub fn cp(&self) -> Resolved {
        Resolver::new(self.subject(), &self.ctx()).community()
    }

    pub fn chp(&self) -> Resolved {
        Resolver::new(self.subject(), &self.ctx()).channel(&self.channel())
    }

    /// The same world with `ADMINISTRATOR` removed from every grant.
    pub fn without_admin(mut self) -> Self {
        self.everyone -= P::ADMINISTRATOR;
        for r in &mut self.held {
            r.permissions -= P::ADMINISTRATOR;
        }
        self
    }

    pub fn is_admin(&self) -> bool {
        self.held
            .iter()
            .fold(self.everyone, |p, r| p | r.permissions)
            .contains(P::ADMINISTRATOR)
    }
}
