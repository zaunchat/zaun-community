//! `KEEP_FILES` is granted and taken away only by the owner and `ADMINISTRATOR` holders, on
//! every path that hands it out (permissions §4.1 H5).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "permissions_fixture.rs"]
mod fixture;

use fixture::*;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::model::ChannelKind;
use zaun_community_protocol::permissions::grants::overrides_held;
use zaun_community_protocol::permissions::overrides::{OverrideSubject as OS, override_edit};
use zaun_community_protocol::permissions::{ALL, ChannelOverride, Denial, Grant, Refusal, roles};

const E: P = P::empty();

/// A moderator holding every bit it would hand out, `KEEP_FILES` included, but no
/// `ADMINISTRATOR`.
fn moderator() -> zaun_community_protocol::permissions::Party {
    party(1, 5)
}

fn admin() -> zaun_community_protocol::permissions::Party {
    let mut p = party(2, 5);
    p.is_admin = true;
    p
}

fn needs_admin() -> Refusal {
    Refusal::Forbidden(Denial::missing(P::ADMINISTRATOR))
}

fn held() -> P {
    ALL - P::ADMINISTRATOR
}

#[test]
fn only_the_owner_or_an_admin_puts_keep_files_on_a_role() {
    let r = role(3, P::empty(), 2);
    assert_eq!(
        roles::role_update(&moderator(), held(), &r, P::KEEP_FILES, false),
        Err(needs_admin())
    );
    assert_eq!(
        roles::role_create(&moderator(), held(), P::KEEP_FILES, 5),
        Err(needs_admin())
    );
    assert!(roles::role_update(&admin(), held(), &r, P::KEEP_FILES, false).is_ok());
    assert!(roles::role_update(&owner_party(9), E, &r, P::KEEP_FILES, false).is_ok());
    // Taking it away is the same rule; other bits stay the moderator's to change.
    let kept = role(3, P::KEEP_FILES, 2);
    assert_eq!(
        roles::role_update(&moderator(), held(), &kept, E, false),
        Err(needs_admin())
    );
    let with_more = P::KEEP_FILES | P::SEND_MESSAGES;
    assert!(roles::role_update(&moderator(), held(), &kept, with_more, false).is_ok());
}

#[test]
fn only_the_owner_or_an_admin_assigns_a_role_that_keeps_files() {
    let target = party(7, 1);
    let keeper = role(3, P::KEEP_FILES, 2);
    let grant: Grant<'_> = keeper.into();
    assert_eq!(
        roles::member_role_change(&moderator(), held(), &target, &grant, true),
        Err(needs_admin())
    );
    assert!(roles::member_role_change(&admin(), held(), &target, &grant, true).is_ok());
    // A role whose channel override allows it, likewise.
    let ov = [ChannelOverride {
        allow: P::KEEP_FILES,
        deny: E,
        kind: ChannelKind::Text,
        chp: held(),
    }];
    let grant = Grant {
        role: role(4, E, 2),
        overrides: &ov,
    };
    assert_eq!(
        roles::member_role_change(&moderator(), held(), &target, &grant, true),
        Err(needs_admin())
    );
    assert_eq!(
        overrides_held(&moderator(), &ov),
        Err(needs_admin().into_denial())
    );
    assert!(overrides_held(&admin(), &ov).is_ok());
}

#[test]
fn only_the_owner_or_an_admin_allows_or_denies_keep_files_in_a_channel() {
    let chp = held();
    let allow = override_edit(&moderator(), chp, OS::Role(0), (E, E), (P::KEEP_FILES, E));
    assert_eq!(allow, Err(needs_admin()));
    let deny = override_edit(&moderator(), chp, OS::Role(0), (E, E), (E, P::KEEP_FILES));
    assert_eq!(deny, Err(needs_admin()));
    assert!(override_edit(&admin(), chp, OS::Role(0), (E, E), (P::KEEP_FILES, E)).is_ok());
    assert!(override_edit(&owner_party(9), E, OS::Role(0), (E, E), (P::KEEP_FILES, E)).is_ok());
    // An override an admin gave it stays editable in its other bits.
    let old = (P::KEEP_FILES, E);
    let new = (P::KEEP_FILES | P::SEND_MESSAGES, E);
    assert!(override_edit(&moderator(), chp, OS::Role(0), old, new).is_ok());
}

#[test]
fn keep_files_is_a_channel_bit_that_everyone_lacks_by_default() {
    assert!(P::CHANNEL_SCOPED.contains(P::KEEP_FILES));
    assert_eq!(P::ADMIN_GRANTED, P::KEEP_FILES);
}

trait IntoDenial {
    fn into_denial(self) -> Denial;
}

impl IntoDenial for Refusal {
    fn into_denial(self) -> Denial {
        match self {
            Refusal::Forbidden(d) => d,
            other => panic!("{other:?}"),
        }
    }
}
