//! What bots' copies of message and reaction events carry for zaun:bot 1.2's `event-members`:
//! `body.members`, the author or the member who reacted (id, bot id for bots, display name,
//! roles), live and on `sync.events` pages; people's copies carry none.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::bot_kit;
use crate::support;

use bot_kit::{Files, connect_bot, dev_policy, install, net, package};
use serde_json::{Value, json};
use support::{Client, Fixture, Net, community, ok};

const READ: u64 = 1 | 1 << 16 | 1 << 17 | 1 << 6;

/// Installs bot `app` subscribed to every event, without `message_content`, and connects it.
fn bot(net: &mut Net, files: &Files, f: &mut Fixture, app: &str) -> (Client, Value) {
    let mut m: Value =
        serde_json::from_slice(&bot_kit::manifest(app, "1.0.0", READ, json!({}))).unwrap();
    m["events"] = json!(["*"]);
    let pkg = package(app, "1.0.0", None, &serde_json::to_vec(&m).unwrap());
    let card = ok(&install(
        net,
        files,
        &mut f.owner,
        f.general,
        &pkg,
        json!({}),
    ));
    let c = f.owner.community.unwrap();
    (connect_bot(net, &card, c), card)
}

#[test]
fn bots_learn_who_wrote_or_reacted_with_the_event() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "named", 1);
    let ch = f.general;
    let (mut watcher, _) = bot(&mut net, &files, &mut f, "org.example.watcher");
    let (mut poster, card) = bot(&mut net, &files, &mut f, "org.example.poster");

    let said = json!({ "content": "hello" });
    let id = ok(&f.members[0].call(&mut net, "message.send", Some(ch), said))["message_id"].clone();
    let by_bot = json!({ "content": "beep" });
    ok(&poster.call(&mut net, "message.send", Some(ch), by_bot));
    let react = json!({ "message_id": id, "emoji": "👍" });
    ok(&f.members[0].call(&mut net, "reaction.add", Some(ch), react));

    watcher.pull(&mut net);
    let created = watcher.events_of("message.created");
    assert_eq!(created.len(), 2, "{created:?}");
    let person = &created[0]["body"]["members"][0];
    assert_eq!(person["member_id"], json!(f.members[0].member));
    assert_eq!(person["display_name"], "member 0");
    assert_eq!(person["role_ids"], json!([]));
    assert!(
        person.get("bot_id").is_none(),
        "a person has no bot id: {person}"
    );
    assert_eq!(
        created[0]["body"]["content"], "",
        "still stripped without message_content"
    );
    let bot = &created[1]["body"]["members"][0];
    assert_eq!(bot["bot_id"], card["bot_id"], "{bot}");
    let reacted = watcher.events_of("reaction.added");
    assert_eq!(
        reacted[0]["body"]["members"][0]["member_id"],
        json!(f.members[0].member)
    );

    // A resumed page carries them too.
    let page = ok(&watcher.call(
        &mut net,
        "sync.events",
        None,
        json!({"stream": "channel", "channel_id": ch, "after": 0, "limit": 50}),
    ));
    let paged: Vec<&Value> = page["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["type"] == "message.created")
        .collect();
    assert_eq!(paged[0]["body"]["members"][0]["display_name"], "member 0");

    // People's copies are unchanged.
    f.owner.pull(&mut net);
    for e in f.owner.events_of("message.created") {
        assert!(e["body"].get("members").is_none(), "{e}");
    }
}
