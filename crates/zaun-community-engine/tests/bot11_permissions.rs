//! `member.permissions` (specification §8.3): the effective permissions the host checks, the
//! actor's own or another member's, community-wide or in a channel; hidden channels and
//! members `NOT_FOUND`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::support;

use admin_common::{channel, seed_role};
use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{ChannelId, RoleId};

fn perms(net: &mut Net, by: &mut Client, body: Value) -> P {
    let got = ok(&by.call(net, "member.permissions", None, body));
    P::from_bits_retain(got["permissions"].as_str().unwrap().parse().unwrap())
}

fn denying(net: &mut Net, owner: &mut Client, name: &str, deny: P) -> ChannelId {
    let overrides = json!([{ "target": { "t": "role", "c": RoleId::EVERYONE },
        "allow": "0", "deny": deny.bits().to_string() }]);
    channel(
        net,
        owner,
        json!({ "kind": { "t": "text" }, "name": name, "overrides": overrides }),
    )
}

#[test]
fn own_and_others_permissions_community_wide_and_in_a_channel() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Perms", 2);
    let c = f.genesis.community_id;
    seed_role(&net, c, f.members[1].member, P::MANAGE_MESSAGES, 1);
    let quiet = denying(&mut net, &mut f.owner, "quiet", P::SEND_MESSAGES);

    // Absent member_id: the actor's own; equal to naming itself.
    let mine = perms(&mut net, &mut f.members[0], json!({}));
    let me = f.members[0].member.unwrap();
    assert_eq!(
        perms(&mut net, &mut f.members[0], json!({ "member_id": me })),
        mine
    );
    assert!(mine.contains(P::VIEW_CHANNEL | P::SEND_MESSAGES));
    assert!(!mine.contains(P::MANAGE_MESSAGES));

    // Another member's, as the host would check them.
    let mod_id = f.members[1].member.unwrap();
    let theirs = perms(&mut net, &mut f.members[0], json!({ "member_id": mod_id }));
    assert!(theirs.contains(P::MANAGE_MESSAGES));
    assert_eq!(theirs, mine | P::MANAGE_MESSAGES);

    // In a channel: the override applies.
    let there = perms(
        &mut net,
        &mut f.members[0],
        json!({ "member_id": mod_id, "channel_id": quiet }),
    );
    assert!(there.contains(P::VIEW_CHANNEL));
    assert!(!there.contains(P::SEND_MESSAGES));
    let own_there = perms(&mut net, &mut f.members[0], json!({ "channel_id": quiet }));
    assert!(!own_there.contains(P::SEND_MESSAGES));

    // The owner holds everything known.
    let owner = f.owner.member.unwrap();
    let all = perms(&mut net, &mut f.members[0], json!({ "member_id": owner }));
    assert_eq!(all, P::KNOWN);

    // A timeout takes the bits away, as the host checks them.
    let until = json!({ "member_id": me, "until": net.clock_now() + 60_000 });
    ok(&f.owner.call(&mut net, "member.timeout", None, until));
    let timed = perms(&mut net, &mut f.members[1], json!({ "member_id": me }));
    assert!(!timed.contains(P::SEND_MESSAGES), "{timed:?}");
}

#[test]
fn a_hidden_channel_or_an_unseen_member_is_not_found() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Hidden", 2);
    let hidden = denying(&mut net, &mut f.owner, "hidden", P::VIEW_CHANNEL);
    let resp = f.members[0].call(
        &mut net,
        "member.permissions",
        None,
        json!({ "channel_id": hidden }),
    );
    assert_eq!(code(&resp), "NOT_FOUND");
    // The owner sees it, and that the member cannot view it.
    let m0 = f.members[0].member.unwrap();
    let theirs = perms(
        &mut net,
        &mut f.owner,
        json!({ "member_id": m0, "channel_id": hidden }),
    );
    assert!(!theirs.contains(P::VIEW_CHANNEL));
    // A member who left is not one `member.get` shows.
    let gone = f.members[1].member.unwrap();
    ok(&f.members[1].call(&mut net, "community.leave", None, json!({})));
    let resp = f.members[0].call(
        &mut net,
        "member.permissions",
        None,
        json!({ "member_id": gone }),
    );
    assert_eq!(code(&resp), "NOT_FOUND");
    let unknown = zaun_community_protocol::ids::MemberId::random().unwrap();
    let resp = f.members[0].call(
        &mut net,
        "member.permissions",
        None,
        json!({ "member_id": unknown }),
    );
    assert_eq!(code(&resp), "NOT_FOUND");
}
