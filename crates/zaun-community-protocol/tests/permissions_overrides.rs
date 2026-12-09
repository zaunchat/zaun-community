//! Override validation and override edits (permissions §1.2, §2.2, §2.4, §4.4).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::permissions_fixture as fixture;

use fixture::*;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::permissions::overrides::{
    OverrideSubject as OS, OverrideWrite, adopt_parent, override_edit, validate_override,
};
use zaun_community_protocol::permissions::{ALL, Denial, Invalid, Party, Refusal};

const E: P = P::empty();
const UNKNOWN: P = P::from_bits_retain(1 << 63);

fn hierarchy() -> Refusal {
    Refusal::Forbidden(Denial::hierarchy())
}

#[test]
fn override_validation() {
    let both = validate_override(None, P::SEND_MESSAGES, P::SEND_MESSAGES);
    assert_eq!(both, Err(Invalid::AllowDenyOverlap));
    assert_eq!(
        validate_override(None, P::KICK_MEMBERS, E),
        Err(Invalid::NotChannelScoped)
    );
    assert_eq!(
        validate_override(None, UNKNOWN, E),
        Err(Invalid::SetsUnknownBits)
    );
    let kept = validate_override(Some((UNKNOWN, E)), UNKNOWN | P::SEND_MESSAGES, E);
    assert_eq!(kept, Ok(OverrideWrite::Store));
    assert_eq!(
        validate_override(Some((P::SEND_MESSAGES, E)), E, E),
        Ok(OverrideWrite::Delete)
    );
}

#[test]
fn override_edit_applies_h3_against_the_channel() {
    let a = party(1, 5);
    let chp = P::VIEW_CHANNEL | P::MANAGE_ROLES | P::SEND_MESSAGES;
    assert_eq!(
        override_edit(&a, chp, OS::Role(0), (E, E), (E, P::SEND_MESSAGES)),
        Ok(())
    );
    let err = override_edit(&a, chp, OS::Role(0), (E, E), (E, P::ATTACH_FILES)).unwrap_err();
    assert_eq!(err, Refusal::Forbidden(Denial::missing(P::ATTACH_FILES)));
    // Removing a bit one does not hold is a change too.
    let err = override_edit(&a, chp, OS::Role(0), (E, P::ATTACH_FILES), (E, E));
    assert!(err.is_err());
}

#[test]
fn override_edit_targets_follow_h1_h2_h4_and_admins_skip_only_h3() {
    let admin = Party {
        is_admin: true,
        ..party(1, 5)
    };
    let all = ALL - P::OWNER_GRANTED;
    assert_eq!(
        override_edit(&admin, E, OS::Role(4), (E, E), (all, E)),
        Ok(())
    );
    // H6 binds administrators: `MANAGE_BOTS` is the owner's (it is community-scoped, so an
    // override holding it is refused anyway; the hierarchy says so first).
    assert_eq!(
        override_edit(&admin, E, OS::Role(4), (E, E), (P::MANAGE_BOTS, E)),
        Err(hierarchy())
    );
    assert_eq!(
        override_edit(&admin, E, OS::Role(5), (E, E), (E, E)),
        Err(hierarchy())
    );
    let owner = owner_party(9);
    assert_eq!(
        override_edit(&admin, E, OS::Member(owner), (E, E), (E, E)),
        Err(hierarchy())
    );
    assert_eq!(
        override_edit(&admin, E, OS::Member(party(2, 5)), (E, E), (E, E)),
        Err(hierarchy())
    );
    // Self-targeting is allowed; H3 still prevents escalation.
    let me = party(3, 1);
    let held = P::VIEW_CHANNEL;
    assert_eq!(
        override_edit(&me, held, OS::Member(me), (E, E), (E, held)),
        Ok(())
    );
    assert!(override_edit(&me, held, OS::Member(me), (E, E), (P::SEND_MESSAGES, E)).is_err());
}

#[test]
fn enabling_sync_is_checked_against_the_adopted_overrides() {
    let own = [ov_role(0, E, P::SEND_MESSAGES)];
    let parent = [ov_role(0, E, P::ATTACH_FILES)];
    let chp = P::VIEW_CHANNEL | P::MANAGE_ROLES | P::SEND_MESSAGES;
    let subj = |_: &_| Some(OS::Role(0));
    assert!(adopt_parent(&party(1, 5), chp, &own, &parent, subj).is_err());
    let chp = chp | P::ATTACH_FILES;
    assert_eq!(adopt_parent(&party(1, 5), chp, &own, &parent, subj), Ok(()));
}
