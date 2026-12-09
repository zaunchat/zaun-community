//! `MANAGE_BOTS` (specification §8.13 "Who manages bots", permissions §4.1 H6): only the owner
//! hands it out; a holder installs, updates, grants, configures, enables, disables and removes
//! bots below it, within what it holds, without the owner-granted capabilities; logs stay the
//! owner's.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::bot_kit;
use crate::support;

use bot_kit::{dev_policy, install, manifest, net, package};
use serde_json::{Value, json};
use support::{Client, Fixture, Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;

fn bits(p: P) -> String {
    p.bits().to_string()
}

fn role(net: &mut Net, by: &mut Client, name: &str, p: P) -> Value {
    by.call(
        net,
        "role.create",
        None,
        json!({"name": name, "permissions": bits(p)}),
    )
}

fn assign(net: &mut Net, by: &mut Client, member: &Client, role: &Value) -> Value {
    by.call(
        net,
        "member.roles.update",
        None,
        json!({"member_id": member.member.unwrap(), "add": [role], "remove": []}),
    )
}

fn hierarchy(resp: &Value) {
    assert_eq!(code(resp), "FORBIDDEN", "{resp}");
    assert_eq!(resp["error"]["reason"], "hierarchy", "{resp}");
}

/// Members: 0 the bot manager, 1 an administrator above it, 2 a plain member. Returns the
/// managers' role id.
fn setup(net: &mut Net, f: &mut Fixture) -> Value {
    // The owner's new roles go above every role: a filler at 1, the managers at 2 (so a bot's
    // role at the default position 1 is below them), the administrators at 3.
    ok(&role(net, &mut f.owner, "Members", P::empty()));
    let managers = ok(&role(
        net,
        &mut f.owner,
        "Bot managers",
        P::MANAGE_BOTS | P::KEEP_FILES,
    ))["role_id"]
        .clone();
    let admins = ok(&role(net, &mut f.owner, "Admins", P::ADMINISTRATOR))["role_id"].clone();
    let (owner, members) = (&mut f.owner, &f.members);
    ok(&assign(net, owner, &members[0], &managers));
    ok(&assign(net, owner, &members[1], &admins));
    managers
}

fn ping(app: &str, version: &str, p: P, caps: Value) -> Vec<u8> {
    package(app, version, None, &manifest(app, version, p.bits(), caps))
}

#[test]
fn only_the_owner_hands_out_manage_bots() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "bots", 3);
    let managers = setup(&mut net, &mut f);
    let pkg = ping("org.example.ping", "1.0.0", P::SEND_MESSAGES, json!({}));
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        f.general,
        &pkg,
        json!({}),
    ));
    let admin = &mut f.members[1];
    // An administrator holds every other bit, but not this one, and cannot grant it.
    hierarchy(&role(&mut net, admin, "mine", P::MANAGE_BOTS));
    let plain = ok(&role(&mut net, admin, "plain", P::SEND_MESSAGES))["role_id"].clone();
    hierarchy(&admin.call(
        &mut net,
        "role.update",
        None,
        json!({"role_id": plain, "permissions": bits(P::MANAGE_BOTS)}),
    ));
    let (admin, plain_member) = {
        let (a, b) = f.members.split_at_mut(2);
        (&mut a[1], &b[0])
    };
    hierarchy(&assign(&mut net, admin, plain_member, &managers));
    // Nor take it away: not from the role, not by deleting it.
    hierarchy(&admin.call(
        &mut net,
        "role.update",
        None,
        json!({"role_id": managers, "permissions": bits(P::KEEP_FILES)}),
    ));
    hierarchy(&admin.call(&mut net, "role.delete", None, json!({"role_id": managers})));
    // Its other bits stay an administrator's to edit.
    ok(&admin.call(
        &mut net,
        "role.update",
        None,
        json!({"role_id": managers,
            "permissions": bits(P::MANAGE_BOTS | P::KEEP_FILES | P::SEND_MESSAGES)}),
    ));
    // Nor offer it through an invitation's default roles.
    hierarchy(&admin.call(
        &mut net,
        "invite.create",
        None,
        json!({"max_uses": 0, "expires_in_s": null, "default_role_ids": [managers]}),
    ));
    // The administrator does not manage bots.
    ok(&admin.call(&mut net, "bot.list", None, json!({})));
    let resp = admin.call(
        &mut net,
        "bot.remove",
        None,
        json!({"bot_id": card["bot_id"]}),
    );
    assert_eq!(code(&resp), "FORBIDDEN", "{resp}");
    assert_eq!(resp["error"]["missing"], bits(P::MANAGE_BOTS));
    // The owner gives it and takes it back.
    ok(&assign(&mut net, &mut f.owner, &f.members[2], &managers));
    ok(&f.owner.call(
        &mut net,
        "role.update",
        None,
        json!({"role_id": managers, "permissions": bits(P::KEEP_FILES)}),
    ));
}

#[test]
fn a_manager_installs_within_what_it_holds_and_never_the_owners_capabilities() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "bots", 3);
    setup(&mut net, &mut f);
    let ch = f.general;
    let caps = json!({"message_content": true, "timers": true, "network": ["api.example.org"]});
    let asks = P::SEND_MESSAGES | P::BAN_MEMBERS | P::MANAGE_BOTS;
    let greedy = ping("org.example.greedy", "1.0.0", asks, caps);
    let m = &mut f.members[0];
    // Explicit grants beyond what the manager holds, or an owner-granted capability: refused.
    let ban = json!({"grants": {"permissions": bits(P::BAN_MEMBERS), "capabilities": {}}});
    let resp = install(&mut net, &files, m, ch, &greedy, ban);
    assert_eq!(resp["error"]["missing"], bits(P::BAN_MEMBERS), "{resp}");
    let content =
        json!({"grants": {"permissions": "0", "capabilities": {"message_content": true}}});
    hierarchy(&install(&mut net, &files, m, ch, &greedy, content));
    // Placing its role at or above the manager's own: refused (H4).
    hierarchy(&install(
        &mut net,
        &files,
        m,
        ch,
        &greedy,
        json!({"role_position": 2}),
    ));
    // The defaults narrow to what the manager may hand out.
    let card = ok(&install(&mut net, &files, m, ch, &greedy, json!({})));
    assert_eq!(card["permissions"], bits(P::SEND_MESSAGES));
    assert_eq!(card["capabilities"]["timers"], true);
    assert_eq!(card["capabilities"]["message_content"], false);
    assert_eq!(card["capabilities"]["network"], json!([]));
    assert_eq!(card["installed_by"], json!(m.member.unwrap()));
    let bot = card["bot_id"].clone();
    // A plain member manages nothing.
    let plain = f.members[2].call(&mut net, "bot.disable", None, json!({"bot_id": bot}));
    assert_eq!(plain["error"]["missing"], bits(P::MANAGE_BOTS), "{plain}");
    let m = &mut f.members[0];
    // Adding an owner-granted capability stays the owner's; the owner does it.
    let grant = |caps: Value| json!({"bot_id": bot, "capabilities": caps});
    hierarchy(&m.call(
        &mut net,
        "bot.grant",
        None,
        grant(json!({"timers": true, "message_content": true})),
    ));
    ok(&f.owner.call(
        &mut net,
        "bot.grant",
        None,
        grant(json!({"timers": true, "message_content": true})),
    ));
    let m = &mut f.members[0];
    // Taking it away is the manager's to do; so are the other capabilities and held bits.
    let card = ok(&m.call(&mut net, "bot.grant", None, grant(json!({"timers": true}))));
    assert_eq!(card["capabilities"]["message_content"], false);
    let resp = m.call(
        &mut net,
        "bot.grant",
        None,
        json!({"bot_id": bot, "permissions": bits(P::SEND_MESSAGES | P::BAN_MEMBERS)}),
    );
    assert_eq!(resp["error"]["missing"], bits(P::BAN_MEMBERS), "{resp}");
    // MANAGE_BOTS for a bot is the owner's to give (H6), though the manager holds it.
    hierarchy(&m.call(
        &mut net,
        "bot.grant",
        None,
        json!({"bot_id": bot, "permissions": bits(P::SEND_MESSAGES | P::MANAGE_BOTS)}),
    ));
}

#[test]
fn a_manager_runs_the_bots_below_it_but_not_their_logs() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "bots", 3);
    setup(&mut net, &mut f);
    let ch = f.general;
    let low = ping("org.example.low", "1.0.0", P::SEND_MESSAGES, json!({}));
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.members[0],
        ch,
        &low,
        json!({}),
    ));
    let bot = json!({"bot_id": card["bot_id"]});
    let m = &mut f.members[0];
    for kind in ["bot.disable", "bot.enable"] {
        ok(&m.call(&mut net, kind, None, bot.clone()));
    }
    ok(&m.call(&mut net, "bot.get", None, bot.clone()));
    let configure = json!({"bot_id": card["bot_id"], "set": {}});
    ok(&m.call(&mut net, "bot.configure", None, configure));
    // An update from the same publisher with a higher version.
    let newer = ping("org.example.low", "1.0.1", P::SEND_MESSAGES, json!({}));
    let id = bot_kit::upload(&mut net, &files, m, ch, &newer);
    let updated = ok(&m.call(
        &mut net,
        "bot.update",
        None,
        json!({"bot_id": card["bot_id"], "package": id}),
    ));
    assert_eq!(updated["version"], "1.0.1");
    // Logs are the owner's alone.
    let logs = m.call(&mut net, "bot.logs", None, bot.clone());
    assert_eq!(code(&logs), "FORBIDDEN", "{logs}");
    // The audit log names the manager.
    let page = ok(&f.owner.call(
        &mut net,
        "audit.list",
        None,
        json!({"limit": 10, "action": "bot.install"}),
    ));
    assert_eq!(
        page["entries"][0]["actor_id"],
        json!(f.members[0].member.unwrap())
    );
    // A bot the owner placed above the manager is out of its reach.
    let high = ping("org.example.high", "1.0.0", P::SEND_MESSAGES, json!({}));
    let above = json!({"role_position": 100});
    let owners = ok(&install(&mut net, &files, &mut f.owner, ch, &high, above));
    let theirs = json!({"bot_id": owners["bot_id"]});
    let m = &mut f.members[0];
    for kind in ["bot.disable", "bot.remove"] {
        hierarchy(&m.call(&mut net, kind, None, theirs.clone()));
    }
    // The manager's own bot goes.
    ok(&m.call(&mut net, "bot.remove", None, bot));
}

#[test]
fn a_manager_registers_only_members_below_it() {
    let (mut net, _) = net(dev_policy());
    let mut f = community(&mut net, "bots", 3);
    setup(&mut net, &mut f);
    let (admin, plain) = (f.members[1].member.unwrap(), f.members[2].member.unwrap());
    let me = f.members[0].member.unwrap();
    let m = &mut f.members[0];
    for above in [admin, me] {
        hierarchy(&m.call(&mut net, "bot.register", None, json!({"member_id": above})));
    }
    let card = ok(&m.call(
        &mut net,
        "bot.register",
        None,
        json!({"member_id": plain, "name": "relay"}),
    ));
    assert_eq!(card["kind"], "external");
}
