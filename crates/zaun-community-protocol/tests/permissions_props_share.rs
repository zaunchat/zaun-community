//! `Resolver::share_key` (the engine's fan-out cache): members of one community with equal
//! keys in a channel get equal results there, and the key is withheld exactly where the
//! member's id matters (a DM, a member override that applies to it).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "permissions_world.rs"]
mod world;

use proptest::prelude::*;
use world::*;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::model::{ChannelKind, MembershipState as S};
use zaun_community_protocol::permissions::{
    Channel, Context, Lockdown, LockdownRestrictions as LR, Override, OverrideTarget, Resolver,
    Role, Subject, WAITING_MASK,
};

/// One member's own inputs, drawn from small domains so that members often coincide.
#[derive(Debug, Clone)]
struct Member {
    owner: bool,
    state: S,
    held: u8,
    timeout: Option<u64>,
    admitted_at: u64,
    newcomer: P,
    waiting: u64,
}

fn member() -> impl Strategy<Value = Member> {
    let state = prop::sample::select(vec![
        S::Pending,
        S::Probation,
        S::Active,
        S::Suspended,
        S::Banned,
        S::Left,
    ]);
    let times = prop::sample::select(vec![None, Some(NOW - 1), Some(NOW), Some(NOW + 1)]);
    let admitted = prop::sample::select(vec![0, NOW - 100, NOW - 51, NOW - 50, NOW - 49, NOW]);
    // The last one covers the waiting mask: only the `waiting` flag tells such members apart.
    let newcomer = prop::sample::select(vec![
        P::empty(),
        P::ATTACH_FILES,
        P::SEND_MESSAGES,
        WAITING_MASK | P::ATTACH_FILES,
    ]);
    let waiting = prop::sample::select(vec![0, 50, 100]);
    (
        prop::bool::weighted(0.1),
        state,
        0u8..8,
        times,
        admitted,
        newcomer,
        waiting,
    )
        .prop_map(
            |(owner, state, held, timeout, admitted_at, newcomer, waiting)| Member {
                owner,
                state,
                held,
                timeout,
                admitted_at,
                newcomer,
                waiting,
            },
        )
}

#[derive(Debug, Clone)]
struct Community {
    everyone: P,
    roles: Vec<Role>,
    own: Vec<Override>,
    parent: Vec<Override>,
    kind: ChannelKind,
    locked: bool,
    sync: bool,
    dm: bool,
    lockdown: Option<Lockdown>,
    members: Vec<Member>,
}

prop_compose! {
    fn community()(
        everyone in bits(),
        perms in prop::collection::vec(bits(), 3),
        own in prop::collection::vec(override_(), 0..6),
        parent in prop::collection::vec(override_(), 0..6),
        kind in prop::sample::select(vec![ChannelKind::Category, ChannelKind::Text, ChannelKind::Voice]),
        (locked, sync, dm) in (any::<bool>(), any::<bool>(), prop::bool::weighted(0.1)),
        lockdown in proptest::option::of((any::<u16>(), NOW..NOW + 2, 0..100u64).prop_map(|(r, exp, win)| Lockdown {
            restrictions: LR::from_bits_truncate(r), expires_at_ms: exp, newcomer_window_ms: win,
        })),
        members in prop::collection::vec(member(), 8),
    ) -> Community {
        let roles = perms.iter().enumerate().map(|(i, p)| Role {
            id: rid(u8::try_from(i + 1).unwrap()), permissions: *p, position: u32::try_from(i + 1).unwrap(),
        }).collect();
        Community { everyone, roles, own, parent, kind, locked, sync, dm, lockdown, members }
    }
}

impl Community {
    fn held(&self, m: &Member) -> Vec<Role> {
        let mut held: Vec<Role> = self
            .roles
            .iter()
            .enumerate()
            .filter(|(i, _)| m.held & (1 << i) != 0)
            .map(|(_, r)| *r)
            .collect();
        // Role order is not an input.
        if m.held % 2 == 1 {
            held.reverse();
        }
        held
    }

    fn channel(&self) -> Channel<'_> {
        Channel {
            kind: self.kind,
            overrides: &self.own,
            parent_overrides: Some(&self.parent),
            sync_with_parent: self.sync,
            locked: self.locked,
            participants: self.dm.then(|| [mid(1), mid(2)]),
        }
    }
}

/// For random communities, every pair of members with equal keys has equal results; across
/// the cases, members of different ids really share keys.
#[test]
fn equal_keys_give_equal_results() {
    let shared = std::sync::atomic::AtomicUsize::new(0);
    let mut runner = proptest::test_runner::TestRunner::new(config(512));
    runner
        .run(&community(), |c| {
            let ch = c.channel();
            let held: Vec<Vec<Role>> = c.members.iter().map(|m| c.held(m)).collect();
            let mut seen = Vec::new();
            for (i, m) in c.members.iter().enumerate() {
                let id = mid(u8::try_from(i + 1).unwrap());
                let subject = Subject {
                    id,
                    is_owner: m.owner,
                    state: m.state,
                    roles: &held[i],
                    timeout_until_ms: m.timeout,
                    admitted_at_ms: m.admitted_at,
                };
                let ctx = Context {
                    now_ms: NOW,
                    everyone: c.everyone,
                    newcomer_restrictions: m.newcomer,
                    waiting_period_ms: m.waiting,
                    lockdown: c.lockdown.as_ref(),
                };
                let r = Resolver::new(subject, &ctx);
                let own = ch
                    .effective_overrides()
                    .iter()
                    .any(|o| o.target == OverrideTarget::Member(id));
                let key = r.share_key(&ch);
                prop_assert_eq!(key.is_none(), c.dm || own);
                if let Some(key) = key {
                    seen.push((key, r.channel(&ch)));
                }
            }
            for (i, (a, ra)) in seen.iter().enumerate() {
                for (b, rb) in &seen[i + 1..] {
                    if a == b {
                        shared.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        prop_assert_eq!(ra, rb);
                    }
                }
            }
            Ok(())
        })
        .unwrap();
    assert!(shared.into_inner() > 100, "members shared keys");
}

/// Two members with the same inputs but their ids share a key; a newcomer-window or
/// override difference separates them.
#[test]
fn members_alike_share_and_differences_separate() {
    let roles = [Role {
        id: rid(1),
        permissions: P::VIEW_CHANNEL,
        position: 1,
    }];
    let lockdown = Lockdown {
        restrictions: LR::RESTRICT_NEWCOMERS,
        expires_at_ms: NOW + 1,
        newcomer_window_ms: 50,
    };
    let ctx = Context {
        now_ms: NOW,
        everyone: P::SEND_MESSAGES,
        newcomer_restrictions: P::SEND_MESSAGES,
        waiting_period_ms: 0,
        lockdown: Some(&lockdown),
    };
    let own = [Override {
        target: OverrideTarget::Member(mid(3)),
        allow: P::empty(),
        deny: P::VIEW_CHANNEL,
    }];
    let ch = Channel {
        kind: ChannelKind::Text,
        overrides: &own,
        parent_overrides: None,
        sync_with_parent: false,
        locked: false,
        participants: None,
    };
    let key = |id: u8, admitted_at_ms: u64| {
        let s = Subject {
            id: mid(id),
            is_owner: false,
            state: S::Active,
            roles: &roles,
            timeout_until_ms: None,
            admitted_at_ms,
        };
        Resolver::new(s, &ctx).share_key(&ch)
    };
    assert!(key(1, 0).is_some());
    assert_eq!(key(1, 0), key(2, 0));
    assert_ne!(
        key(1, 0),
        key(2, NOW - 10),
        "inside the lockdown's newcomer window"
    );
    assert_eq!(key(3, 0), None, "its own member override");
}
