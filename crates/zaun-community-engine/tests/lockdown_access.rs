//! `moderation.lockdown.*` permission and hierarchy rules (specification §8.10, permissions
//! §4.6): who may read, enable, replace and lift a lockdown.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::lockdown_util;
use crate::support;

use lockdown_util::{grant, time_out};
use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;

fn enable(net: &mut Net, who: &mut Client, restrictions: &[&str]) -> Value {
    let list: Vec<Value> = restrictions.iter().map(|t| json!({ "t": t })).collect();
    who.call(
        net,
        "moderation.lockdown.enable",
        None,
        json!({ "restrictions": list, "expires_in_s": 3600 }),
    )
}

fn lockdown(net: &mut Net, who: &mut Client) -> Value {
    ok(&who.call(net, "moderation.lockdown.get", None, json!({})))["lockdown"].clone()
}

#[test]
fn get_is_null_without_a_lockdown_and_full_or_public_with_one() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Get", 2);
    assert_eq!(lockdown(&mut net, &mut f.members[0]), Value::Null);
    grant(&net, &f.members[1], P::MANAGE_SAFETY, 1);
    let full = ok(&enable(
        &mut net,
        &mut f.owner,
        &["disable_attachments", "pause_joins"],
    ));
    assert_eq!(full["actor_id"], json!(f.owner.member));
    assert_eq!(full["expires_at"], json!(support::T0 + 3_600_000));
    let public = lockdown(&mut net, &mut f.members[0]);
    assert_eq!(public["active"], true);
    assert_eq!(public["expires_at"], full["expires_at"]);
    // pause_joins binds joiners, not members.
    assert_eq!(
        public["restrictions_affecting_you"],
        json!([{ "t": "disable_attachments" }])
    );
    assert!(public.get("lockdown_id").is_none());
    assert_eq!(lockdown(&mut net, &mut f.members[1]), full);
}

#[test]
fn enabling_needs_manage_safety_and_valid_bodies() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Perm", 1);
    let resp = enable(&mut net, &mut f.members[0], &["pause_joins"]);
    assert_eq!(code(&resp), "FORBIDDEN");
    let bad = f.owner.call(&mut net, "moderation.lockdown.enable", None,
        json!({ "restrictions": [{ "t": "pause_joins" }], "expires_in_s": 3600, "newcomer_window_s": 60 }));
    assert_eq!(code(&bad), "BAD_REQUEST");
    let bad = f.owner.call(
        &mut net,
        "moderation.lockdown.enable",
        None,
        json!({ "restrictions": [{ "t": "pause_joins" }], "expires_in_s": 604_801 }),
    );
    assert_eq!(code(&bad), "BAD_REQUEST");
    let resp = f.members[0].call(&mut net, "moderation.lockdown.disable", None, json!({}));
    assert_eq!(code(&resp), "FORBIDDEN");
}

#[test]
fn a_lower_moderator_cannot_lift_or_replace_a_higher_ones_lockdown() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Rank", 2);
    grant(&net, &f.members[0], P::MANAGE_SAFETY, 5);
    grant(&net, &f.members[1], P::MANAGE_SAFETY, 2);
    let (mut high, mut low) = (f.members.remove(0), f.members.remove(0));
    let first = ok(&enable(&mut net, &mut high, &["disable_attachments"]));
    let lift = low.call(&mut net, "moderation.lockdown.disable", None, json!({}));
    assert_eq!(code(&lift), "FORBIDDEN");
    assert_eq!(lift["error"]["reason"], "hierarchy");
    let swap = enable(&mut net, &mut low, &["disable_invite_create"]);
    assert_eq!(swap["error"]["reason"], "hierarchy");
    assert_eq!(
        lockdown(&mut net, &mut high)["lockdown_id"],
        first["lockdown_id"]
    );
    ok(&high.call(&mut net, "moderation.lockdown.disable", None, json!({})));
    // A lower moderator's lockdown is replaced by a higher one, and the owner lifts anyone's.
    let mine = ok(&enable(&mut net, &mut low, &["disable_invite_create"]));
    let replaced = ok(&enable(&mut net, &mut high, &["disable_attachments"]));
    assert_ne!(mine["lockdown_id"], replaced["lockdown_id"]);
    ok(&f
        .owner
        .call(&mut net, "moderation.lockdown.disable", None, json!({})));
    assert_eq!(lockdown(&mut net, &mut high), Value::Null);
    let actions = lockdown_util::audit_actions(&net, &f.owner);
    let want = ["lockdown.enable", "lockdown.disable", "lockdown.update"];
    assert!(
        want.iter().all(|a| actions.iter().any(|x| x == a)),
        "{actions:?}"
    );
}

#[test]
fn only_bits_held_before_the_lockdown_step_count() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Bits", 1);
    grant(&net, &f.members[0], P::MANAGE_SAFETY, 1);
    // Without CONNECT on @everyone, the moderator cannot restrict voice (H3).
    let everyone = zaun_community_protocol::ids::RoleId::EVERYONE;
    let bits = (P::VIEW_CHANNEL
        | P::READ_MESSAGE_HISTORY
        | P::SEND_MESSAGES
        | P::EMBED_LINKS
        | P::CREATE_INVITE)
        .bits();
    ok(&f.owner.call(
        &mut net,
        "role.update",
        None,
        json!({ "role_id": everyone, "permissions": bits.to_string() }),
    ));
    let resp = enable(&mut net, &mut f.members[0], &["restrict_voice"]);
    assert_eq!(code(&resp), "FORBIDDEN");
    assert_eq!(
        resp["error"]["missing"],
        json!(P::CONNECT.bits().to_string())
    );
    // A lockdown removing CREATE_INVITE never prevents its own management.
    ok(&enable(
        &mut net,
        &mut f.members[0],
        &["disable_invite_create"],
    ));
    ok(&enable(
        &mut net,
        &mut f.members[0],
        &["disable_invite_create", "disable_links"],
    ));
    ok(&f.members[0].call(&mut net, "moderation.lockdown.disable", None, json!({})));
    // Disabling with nothing active is a no-op.
    ok(&f.members[0].call(&mut net, "moderation.lockdown.disable", None, json!({})));
    // The owner is exempt from H3.
    ok(&enable(&mut net, &mut f.owner, &["restrict_voice"]));
}

#[test]
fn a_timed_out_moderator_cannot_manage_lockdowns() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Timeout", 1);
    grant(&net, &f.members[0], P::MANAGE_SAFETY, 1);
    time_out(&net, &f.members[0], support::T0 + 600_000);
    let resp = enable(&mut net, &mut f.members[0], &["pause_joins"]);
    assert_eq!(code(&resp), "TIMED_OUT");
}

#[test]
fn an_administrator_cannot_lift_or_replace_the_owners_lockdown() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Owner", 1);
    grant(&net, &f.members[0], P::ADMINISTRATOR, 9);
    ok(&enable(&mut net, &mut f.owner, &["disable_attachments"]));
    let lift = f.members[0].call(&mut net, "moderation.lockdown.disable", None, json!({}));
    assert_eq!(lift["error"]["reason"], "hierarchy");
    let swap = enable(&mut net, &mut f.members[0], &["pause_joins"]);
    assert_eq!(swap["error"]["reason"], "hierarchy");
    // The public envelope does not name the moderator; the full form does.
    f.members[0].pull(&mut net);
    let events = f.members[0].events_of("moderation.lockdown.updated");
    assert_eq!(events[0]["actor_id"], json!(f.owner.member));
}
