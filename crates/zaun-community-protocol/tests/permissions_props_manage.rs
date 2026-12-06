//! Property tests for the management hierarchy (permissions §8.2 property 10, and H1).
//! Every accepted command is re-checked against H1–H4 computed independently here.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "permissions_world.rs"]
mod world;

use proptest::prelude::*;
use world::*;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::permissions::overrides::{OverrideSubject, override_edit};
use zaun_community_protocol::permissions::{Party, Role, Top, members, roles};

fn actor() -> impl Strategy<Value = Party> {
    (1u8..=8, any::<bool>(), 0u32..=13).prop_map(|(n, is_admin, top)| Party {
        id: mid(n),
        is_owner: false,
        is_admin,
        top: Top::Position(top),
    })
}

fn role() -> impl Strategy<Value = Role> {
    (1u8..=12, bits(), 0u32..=13).prop_map(|(n, permissions, position)| Role {
        id: rid(n),
        permissions,
        position,
    })
}

fn below(actor: &Party, position: u32) -> bool {
    matches!(actor.top, Top::Position(t) if position < t)
}

fn may_act(actor: &Party, target: &Party) -> bool {
    !target.is_owner && target.top < actor.top
}

proptest! {
    #![proptest_config(config(1024))]

    /// Nobody but the owner acts on the owner, through any member command.
    #[test]
    fn nobody_but_the_owner_acts_on_the_owner(a in actor(), r in role(), cp in bits()) {
        let owner = Party { id: mid(9), is_owner: true, is_admin: false, top: Top::Owner };
        prop_assert!(members::kick_or_ban(&a, &owner).is_err());
        prop_assert!(members::timeout(&a, &owner, false, None, NOW).is_err());
        prop_assert!(members::nickname(&a, &owner).is_err());
        prop_assert!(members::moderate_content(&a, &owner).is_err());
        prop_assert!(members::suspend(&a, &owner, S::Active).is_err());
        prop_assert!(members::approve(&a, cp, &owner, S::Probation, &[]).is_err());
        prop_assert!(roles::member_role_change(&a, cp, &owner, &r.into(), true).is_err());
        prop_assert!(roles::member_role_change(&a, cp, &owner, &r.into(), false).is_err());
        let s = OverrideSubject::Member(owner);
        prop_assert!(override_edit(&a, cp, s, (P::empty(), P::empty()), (P::empty(), P::empty())).is_err());
    }

    /// H2 is strict and ADMINISTRATOR does not lift it.
    #[test]
    fn equal_or_higher_targets_are_untouchable(a in actor(), t in actor()) {
        let ok = members::kick_or_ban(&a, &t).is_ok();
        prop_assert_eq!(ok, a.id != t.id && may_act(&a, &t));
    }

    /// An accepted role update changed only held bits on a role below the actor.
    #[test]
    fn accepted_role_updates_do_not_escalate(a in actor(), cp in bits(), r in role(), new in bits()) {
        if roles::role_update(&a, cp, &r, new, false).is_ok() {
            prop_assert!(below(&a, r.position));
            prop_assert!(a.is_admin || (cp & P::KNOWN).contains(r.permissions ^ new));
            prop_assert!((r.permissions | P::KNOWN).contains(new));
        }
    }

    /// An accepted assignment targets a lower member (or self) with a lower role whose bits
    /// the actor holds.
    #[test]
    fn accepted_assignments_do_not_escalate(a in actor(), t in actor(), cp in bits(), r in role()) {
        if roles::member_role_change(&a, cp, &t, &r.into(), true).is_ok() {
            prop_assert!(a.id == t.id || may_act(&a, &t));
            prop_assert!(below(&a, r.position));
            prop_assert!(a.is_admin || cp.contains(r.permissions & P::KNOWN));
        }
    }

    /// An accepted override edit changed only bits the actor holds in the channel.
    #[test]
    fn accepted_override_edits_do_not_escalate(
        a in actor(), chp in bits(), pos in 0u32..=13, old in (bits(), bits()), new in (bits(), bits()),
    ) {
        if override_edit(&a, chp, OverrideSubject::Role(pos), old, new).is_ok() {
            prop_assert!(below(&a, pos));
            let changed = (old.0 ^ new.0) | (old.1 ^ new.1);
            prop_assert!(a.is_admin || (chp & P::KNOWN).contains(changed));
        }
    }

    /// An accepted reorder moved only roles below the actor, to positions below the actor.
    #[test]
    fn accepted_reorders_stay_below_the_actor(
        a in actor(), table in prop::collection::vec(role(), 1..8), moves in prop::collection::vec((1u8..=12, 1u32..=13), 0..4),
    ) {
        let moves: Vec<_> = moves.into_iter().map(|(n, p)| (rid(n), p)).collect();
        if roles::role_reorder(&a, &table, &moves).is_ok() {
            for (id, to) in &moves {
                let from = table.iter().find(|r| r.id == *id).unwrap().position;
                if from != *to {
                    prop_assert!(below(&a, from) && below(&a, *to));
                }
            }
        }
    }
}
