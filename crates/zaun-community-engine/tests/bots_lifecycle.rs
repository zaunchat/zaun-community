//! A bot's life across updates (specification §8.13, audit A17): a bot whose update waits
//! for approval keeps working, defaults and updates are judged within the operator's ceiling,
//! and an update asking for less narrows the grants and renames the bot.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::bot_kit;
use crate::support;

use bot_kit::{connect_bot, dev_policy, install, manifest, net, package, upload};
use serde_json::json;
use support::{community, ok};

const SEND: u64 = 1 << 16 | 1;
const EMBED: u64 = 1 << 20;

#[test]
fn a_bot_waiting_for_approval_keeps_answering() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "waiting", 1);
    let ch = f.general;
    let c = f.owner.community.unwrap();
    let app = "org.example.ping";
    let caps = json!({"dms": true});
    let v1 = package(app, "1.0.0", None, &manifest(app, "1.0.0", SEND, caps));
    let card = ok(&install(&mut net, &files, &mut f.owner, ch, &v1, json!({})));
    let mut bot = connect_bot(&mut net, &card, c);
    let set = ok(&bot.call(
        &mut net,
        "command.set",
        None,
        json!({"commands": [{"name": "ping", "description": "Ping"}]}),
    ));
    let command = set["commands"][0]["command_id"].clone();

    let wider = json!({"dms": true, "timers": true});
    let v2 = package(app, "2.0.0", None, &manifest(app, "2.0.0", SEND, wider));
    let id = upload(&mut net, &files, &mut f.owner, ch, &v2);
    let pending = ok(&f.owner.call(
        &mut net,
        "bot.update",
        None,
        json!({"bot_id": card["bot_id"], "package": id}),
    ));
    assert_eq!(pending["state"], "pending_approval");

    // Its commands stay listed and invocable, and the bot still gets the interaction.
    let person = &mut f.members[0];
    let listed = ok(&person.call(&mut net, "command.list", None, json!({})));
    assert_eq!(listed["commands"][0]["name"], "ping");
    ok(&person.call(
        &mut net,
        "interaction.create",
        Some(ch),
        json!({"type": 2, "data": {"command_id": command}}),
    ));
    bot.pull(&mut net);
    assert_eq!(bot.events_of("interaction.created").len(), 1);
    person.pull(&mut net);
    assert!(person.events_of("interaction.failed").is_empty());
    // Members can still open a DM with it.
    ok(&person.call(
        &mut net,
        "dm.open",
        None,
        json!({"member_id": card["member_id"]}),
    ));
}

#[test]
fn defaults_and_updates_are_judged_within_the_ceiling() {
    let mut policy = dev_policy();
    policy.ceiling.capabilities.voice = false;
    let (mut net, files) = net(policy);
    let mut f = community(&mut net, "ceiling", 0);
    let ch = f.general;
    let app = "org.example.dj";
    let caps = json!({"voice": true, "timers": true});
    let v1 = package(
        app,
        "1.0.0",
        None,
        &manifest(app, "1.0.0", SEND, caps.clone()),
    );
    // The defaults are what the manifest asks for within the ceiling.
    let card = ok(&install(&mut net, &files, &mut f.owner, ch, &v1, json!({})));
    assert_eq!(card["capabilities"]["voice"], false);
    assert_eq!(card["capabilities"]["timers"], true);
    // An update asking for the same is nothing beyond the grants the ceiling allows.
    let v2 = package(app, "1.1.0", None, &manifest(app, "1.1.0", SEND, caps));
    let id = upload(&mut net, &files, &mut f.owner, ch, &v2);
    let updated = ok(&f.owner.call(
        &mut net,
        "bot.update",
        None,
        json!({"bot_id": card["bot_id"], "package": id}),
    ));
    assert_eq!(updated["state"], "enabled");
    assert_eq!(updated["version"], "1.1.0");
}

#[test]
fn an_update_asking_for_less_narrows_the_grants_and_renames_the_bot() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "narrow", 1);
    let ch = f.general;
    let app = "org.example.ping";
    let v1 = package(
        app,
        "1.0.0",
        None,
        &manifest(
            app,
            "1.0.0",
            SEND | EMBED,
            json!({"dms": true, "timers": true}),
        ),
    );
    let card = ok(&install(&mut net, &files, &mut f.owner, ch, &v1, json!({})));
    assert_eq!(card["capabilities"]["dms"], true);
    let smaller = serde_json::to_vec(&json!({"app_id": app, "version": "2.0.0",
        "name": "Pong", "permissions": SEND.to_string(), "capabilities": {"timers": true}}))
    .unwrap();
    let v2 = package(app, "2.0.0", None, &smaller);
    let id = upload(&mut net, &files, &mut f.owner, ch, &v2);
    f.members[0].pull(&mut net);
    f.members[0].events.clear();
    let updated = ok(&f.owner.call(
        &mut net,
        "bot.update",
        None,
        json!({"bot_id": card["bot_id"], "package": id}),
    ));
    assert_eq!(updated["state"], "enabled");
    assert_eq!(updated["version"], "2.0.0");
    assert_eq!(updated["name"], "Pong");
    assert_eq!(updated["capabilities"]["dms"], false);
    assert_eq!(updated["capabilities"]["timers"], true);
    assert_eq!(updated["permissions"], SEND.to_string());
    // Every member hears the managed role's new name and bits, and the member's new name.
    let person = &mut f.members[0];
    // Member events go in the community's next batch (§10.5), at most every 3 s.
    net.advance(3_000);
    person.pull(&mut net);
    let role = person
        .events_of("role.updated")
        .pop()
        .expect("role.updated");
    assert_eq!(role["body"]["name"], "Pong");
    assert_eq!(role["body"]["permissions"], SEND.to_string());
    let member = person
        .events_of("member.updated")
        .into_iter()
        .find(|e| e["body"]["member_id"] == card["member_id"])
        .expect("member.updated");
    assert_eq!(member["body"]["display_name"], "Pong");
}

#[test]
fn removing_a_bot_with_its_data_deletes_its_storage() {
    use zaun_community_engine::bot_policy::BotEffect;
    use zaun_community_engine::transport::Control;
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "removal", 0);
    let ch = f.general;
    let mut cards = Vec::new();
    for app in ["org.example.a", "org.example.b"] {
        let pkg = package(
            app,
            "1.0.0",
            None,
            &manifest(app, "1.0.0", SEND, json!({"storage_bytes": 1024})),
        );
        cards.push(ok(&install(
            &mut net,
            &files,
            &mut f.owner,
            ch,
            &pkg,
            json!({}),
        )));
    }
    let deletes = |net: &support::Net| -> Vec<String> {
        net.transport
            .controls
            .iter()
            .filter_map(|c| match c {
                Control::Bot(BotEffect::DeleteData { bot_id }) => Some(bot_id.to_b64()),
                _ => None,
            })
            .collect()
    };
    net.transport.controls.clear();
    ok(&f.owner.call(
        &mut net,
        "bot.remove",
        None,
        json!({"bot_id": cards[0]["bot_id"], "delete_data": false}),
    ));
    assert!(deletes(&net).is_empty());
    ok(&f.owner.call(
        &mut net,
        "bot.remove",
        None,
        json!({"bot_id": cards[1]["bot_id"]}),
    ));
    assert_eq!(deletes(&net), [cards[1]["bot_id"].as_str().unwrap()]);
}
