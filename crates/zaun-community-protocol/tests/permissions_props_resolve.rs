//! Property tests for resolution (permissions §8.2, properties 1–9, 11–15).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::permissions_world as world;

use proptest::prelude::*;
use world::*;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::model::MembershipState;
use zaun_community_protocol::permissions::{
    ALL, LockdownRestrictions as LR, Override, OverrideTarget, Resolver, Subject, TIMEOUT_KEEP,
    all_in,
};

const SEND_DEPS: P = P::ATTACH_FILES
    .union(P::EMBED_LINKS)
    .union(P::MENTION_EVERYONE);

proptest! {
    #![proptest_config(config(512))]

    /// 1. Determinism and order independence of roles and overrides.
    #[test]
    fn permuting_inputs_changes_nothing(w in world()) {
        let mut v = w.clone();
        v.held.reverse();
        v.own.reverse();
        v.parent.reverse();
        prop_assert_eq!(w.cp(), v.cp());
        prop_assert_eq!(w.chp(), v.chp());
    }

    /// 2. The owner gets everything applicable, whatever the overrides and restrictions.
    #[test]
    fn owner_always_gets_everything(w in world()) {
        let s = Subject { is_owner: true, ..w.subject() };
        let r = Resolver::new(s, &w.ctx());
        prop_assert_eq!(r.community().effective, ALL);
        prop_assert_eq!(r.channel(&w.channel()).effective, all_in(w.kind));
    }

    /// 3. An unrestricted administrator gets everything applicable.
    #[test]
    fn administrator_gets_all(w in world()) {
        let w = w.unrestricted();
        prop_assume!(w.is_admin());
        // Every bit but the owner-granted ones, which only a role's own bit gives (§3).
        let owner = P::OWNER_GRANTED;
        prop_assert_eq!(w.cp().effective - owner, ALL - owner);
        prop_assert_eq!(w.chp().effective - owner, all_in(w.kind) - owner);
    }

    /// 4–6. Known mask and dependencies hold for every result; the view gate at channel level.
    #[test]
    fn results_are_known_gated_and_closed(w in world()) {
        let channel = w.chp().effective;
        if !channel.contains(P::VIEW_CHANNEL) {
            prop_assert!(!channel.intersects(P::CHANNEL_SCOPED));
        }
        for p in [w.cp().effective, channel] {
            prop_assert!(P::KNOWN.contains(p));
            if !p.contains(P::SEND_MESSAGES) {
                prop_assert!(!p.intersects(SEND_DEPS));
            }
            if !p.contains(P::CONNECT) {
                prop_assert!(!p.intersects(P::VOICE));
            }
        }
    }

    /// 7. A member deny always beats role allows (non-owner, non-admin).
    #[test]
    fn member_deny_wins(w in world(), deny in any::<u64>(), allow in any::<u64>()) {
        let w = w.without_admin();
        let deny = P::from_bits_retain(deny) & P::CHANNEL_SCOPED;
        let mut w = w;
        w.sync = false;
        w.own.retain(|o| o.target != OverrideTarget::Member(mid(ME)));
        let allow = P::from_bits_retain(allow) & P::CHANNEL_SCOPED;
        w.own.push(Override { target: OverrideTarget::Member(mid(ME)), allow: allow - deny, deny });
        prop_assert!(!w.chp().effective.intersects(deny));
    }

    /// 8. Adding a role never removes a community permission, restrictions included, nor a
    /// channel permission absent overrides and restrictions.
    #[test]
    fn adding_a_role_never_removes(w in world(), extra in any::<u64>()) {
        let extra = zaun_community_protocol::permissions::Role {
            id: rid(13), permissions: P::from_bits_retain(extra), position: 13,
        };
        let mut more = w.clone();
        more.held.push(extra);
        prop_assert!(more.cp().effective.contains(w.cp().effective));
        let (mut w, mut more) = (w.unrestricted(), more.unrestricted());
        (w.own, w.parent, more.own, more.parent) = (vec![], vec![], vec![], vec![]);
        prop_assert!(more.chp().effective.contains(w.chp().effective));
    }

    /// 9. A timed-out non-admin keeps at most VIEW_CHANNEL and READ_MESSAGE_HISTORY.
    #[test]
    fn timeout_mask(w in world()) {
        let w = World { timeout_until: Some(NOW + 1), ..w.without_admin() };
        prop_assert!(TIMEOUT_KEEP.contains(w.chp().effective));
        prop_assert!(TIMEOUT_KEEP.contains(w.cp().effective));
    }

    /// 11. Role positions never change a resolution.
    #[test]
    fn positions_do_not_matter(w in world()) {
        let mut v = w.clone();
        let n = u32::try_from(v.held.len()).unwrap();
        for (i, r) in v.held.iter_mut().enumerate() {
            r.position = n - u32::try_from(i).unwrap();
        }
        prop_assert_eq!(w.chp(), v.chp());
        prop_assert_eq!(w.cp(), v.cp());
    }

    /// 12. A synced child equals an unsynced child holding a copy of the parent's overrides.
    #[test]
    fn sync_equivalence(w in world()) {
        prop_assume!(w.kind != zaun_community_protocol::model::ChannelKind::Category);
        let synced = World { sync: true, ..w.clone() };
        let copied = World { sync: false, own: w.parent.clone(), ..w };
        prop_assert_eq!(synced.chp(), copied.chp());
    }

    /// 13. Probation is never widened by roles (ADMINISTRATOR included) or overrides.
    #[test]
    fn probation_is_never_widened(w in world(), admin in any::<bool>()) {
        let mut w = World { state: MembershipState::Probation, ..w };
        if admin {
            w.held.push(zaun_community_protocol::permissions::Role {
                id: rid(13), permissions: P::ADMINISTRATOR, position: 13,
            });
        }
        prop_assert!(!w.chp().effective.intersects(w.newcomer));
        prop_assert!(!w.cp().effective.intersects(w.newcomer));
    }

    /// 14. An active lockdown binds every non-owner, administrators included.
    #[test]
    fn lockdown_binds_administrators(w in world()) {
        let Some(l) = w.lockdown else { return Ok(()) };
        // The expected mask, restated from specification §8.10 / permissions §3.3.
        let r = l.restrictions;
        let mut mask = P::empty();
        if NOW < l.expires_at_ms {
            for (flag, bit) in [
                (LR::DISABLE_INVITE_CREATE, P::CREATE_INVITE),
                (LR::DISABLE_ATTACHMENTS, P::ATTACH_FILES),
                (LR::DISABLE_LINKS, P::EMBED_LINKS),
                (LR::DISABLE_MASS_MENTIONS, P::MENTION_EVERYONE),
                (LR::RESTRICT_VOICE, P::CONNECT),
            ] {
                if r.contains(flag) {
                    mask |= bit;
                }
            }
            if r.contains(LR::RESTRICT_NEWCOMERS) && NOW - w.admitted_at < l.newcomer_window_ms {
                mask |= w.newcomer;
            }
        }
        prop_assert!(!w.chp().effective.intersects(mask));
        prop_assert!(!w.cp().effective.intersects(mask));
    }

    /// 15. Restrictions only remove: the result is within the grants, and a stated reason
    /// only ever names granted bits.
    #[test]
    fn restrictions_only_remove(w in world(), want in any::<u64>()) {
        for r in [w.cp(), w.chp()] {
            prop_assert!(r.grants.contains(r.effective));
            prop_assert!(r.grants.contains(r.before_lockdown));
            prop_assert!(r.before_lockdown.contains(r.effective));
            if let Err(d) = r.require(P::from_bits_retain(want) & P::KNOWN)
                && d.reason.is_some()
            {
                prop_assert!(r.grants.contains(d.missing));
            }
        }
        let restricted = w.chp().effective;
        let free = w.unrestricted().chp().effective;
        prop_assert!(free.contains(restricted));
    }
}
