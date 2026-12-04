//! Direct-message channels (specification §8.15): only the two participants get anything in
//! them, whatever their roles; the owner and administrators included.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "permissions_fixture.rs"]
mod fixture;

use fixture::*;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::model::ChannelKind;
use zaun_community_protocol::permissions::{Channel, DM_GRANTS};

fn dm(a: u8, b: u8) -> Channel<'static> {
    Channel {
        participants: Some([mid(a), mid(b)]),
        ..chan(ChannelKind::Dm, &[])
    }
}

#[test]
fn outsiders_get_nothing_even_owner_and_admin() {
    let c = ctx(P::VIEW_CHANNEL | P::SEND_MESSAGES);
    let admin = [role(1, P::ADMINISTRATOR, 1)];
    assert_eq!(chp(subject(9, &admin), &c, &dm(1, 2)), P::empty());
    assert_eq!(chp(owner(9), &c, &dm(1, 2)), P::empty());
    assert_eq!(chp(subject(3, &[]), &c, &dm(1, 2)), P::empty());
}

#[test]
fn participants_get_the_fixed_set_and_links_only_when_granted() {
    let c = ctx(P::empty());
    let p = chp(subject(1, &[]), &c, &dm(1, 2));
    assert!(p.contains(DM_GRANTS));
    assert!(!p.contains(P::EMBED_LINKS) && !p.contains(P::MANAGE_MESSAGES));
    let links = [role(1, P::EMBED_LINKS | P::SEND_MESSAGES, 1)];
    assert!(chp(subject(2, &links), &c, &dm(1, 2)).contains(P::EMBED_LINKS));
    // An administrator who is a participant still gets only the DM set.
    let admin = [role(1, P::ADMINISTRATOR, 1)];
    assert!(!chp(subject(2, &admin), &c, &dm(1, 2)).contains(P::MANAGE_MESSAGES));
}
