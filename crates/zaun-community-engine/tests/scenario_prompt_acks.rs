//! `ack.prompt` (specification §10.5): at most `OWED_MAX` messages past a prompt member's last
//! ack or command, and a stall once an ack is `ACK_OVERDUE_MS` late.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::json;
use support::{Client, Fixture, Net, community, ok};
use zaun_community_engine::conn::{ACK_OVERDUE_MS, OWED_MAX};
use zaun_community_engine::{CreationPolicy, EngineConfig};

fn net() -> Net {
    Net::with_config(EngineConfig {
        text_budget: 2_000,
        in_flight_window: 32,
        creation: CreationPolicy::Open,
        ..EngineConfig::default()
    })
}

/// A community whose one member said hello again offering `ack.prompt`, has read and acked
/// everything, and whose clock moved on.
fn prompt_member(net: &mut Net) -> Fixture {
    let mut f = community(net, "Prompt", 1);
    let c = Some(f.genesis.community_id);
    let welcome = f.members[0].hello_with(net, c, &["frag", "ack.prompt"]);
    assert!(
        welcome["capabilities"]
            .as_array()
            .unwrap()
            .contains(&json!("ack.prompt"))
    );
    settle(net, &mut f.members[0]);
    f
}

fn settle(net: &mut Net, m: &mut Client) {
    m.pull(net);
    m.ack(net);
    net.advance(1_000);
}

fn post(net: &mut Net, f: &mut Fixture, n: usize, tag: &str) {
    for i in 0..n {
        ok(&f.owner.call(
            net,
            "message.send",
            Some(f.general),
            json!({ "content": format!("{tag} {i}") }),
        ));
        net.advance(10);
    }
}

fn contents(m: &Client) -> Vec<String> {
    m.events_of("message.created")
        .iter()
        .map(|e| e["body"]["content"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_prompt_member_is_sent_at_most_eight_messages_past_its_last_ack() {
    let mut net = net();
    let mut f = prompt_member(&mut net);
    let before = f.members[0].messages;
    post(&mut net, &mut f, 20, "post");
    f.members[0].pull(&mut net);
    assert_eq!(
        f.members[0].messages - before,
        usize::try_from(OWED_MAX).unwrap()
    );
    assert_eq!(contents(&f.members[0]).len(), 8);
    // Its ack lets the rest go, packed: fewer messages than posts.
    let before = f.members[0].messages;
    f.members[0].ack(&mut net);
    f.members[0].pull(&mut net);
    assert_eq!(contents(&f.members[0]).len(), 20);
    assert!(f.members[0].messages - before < 12);
}

#[test]
fn a_member_without_the_capability_keeps_the_whole_window() {
    let mut net = net();
    let mut f = community(&mut net, "Usual", 1);
    settle(&mut net, &mut f.members[0]);
    post(&mut net, &mut f, 20, "post");
    f.members[0].pull(&mut net);
    assert_eq!(contents(&f.members[0]).len(), 20);
}

#[test]
fn a_prompt_member_whose_ack_is_overdue_stalls_and_catches_up() {
    let mut net = net();
    let mut f = prompt_member(&mut net);
    post(&mut net, &mut f, 20, "away");
    f.members[0].pull(&mut net);
    assert_eq!(contents(&f.members[0]).len(), 8);
    net.advance(ACK_OVERDUE_MS);
    f.members[0].pull(&mut net);
    assert_eq!(
        f.members[0].events_of("sync.resume_hint").len(),
        1,
        "told to catch up at once"
    );
    // Stalled: the queue went, and nothing more is pushed, even after an ack.
    let before = f.members[0].messages;
    f.members[0].ack(&mut net);
    post(&mut net, &mut f, 3, "stalled");
    f.members[0].pull(&mut net);
    assert_eq!(f.members[0].messages, before);
    // `sync.resume` reads what was missed and lifts the stall.
    let resumed = ok(&f.members[0].call(
        &mut net,
        "sync.resume",
        None,
        json!({ "member_after": 0, "channels": [{ "channel_id": f.general, "after": 8 }] }),
    ));
    assert_eq!(
        resumed["channels"][0]["events"].as_array().unwrap().len(),
        15
    );
    net.advance(1_000);
    post(&mut net, &mut f, 1, "live");
    f.members[0].pull(&mut net);
    assert_eq!(contents(&f.members[0]).last().unwrap(), "live 0");
}

#[test]
fn a_prompt_member_that_acks_in_time_is_not_stalled() {
    let mut net = net();
    let mut f = prompt_member(&mut net);
    for round in 0..5 {
        post(&mut net, &mut f, 4, &format!("round {round}"));
        f.members[0].pull(&mut net);
        net.advance(ACK_OVERDUE_MS - 1_000);
        f.members[0].ack(&mut net);
    }
    f.members[0].pull(&mut net);
    assert!(f.members[0].events_of("sync.resume_hint").is_empty());
    assert_eq!(contents(&f.members[0]).len(), 20);
}

#[test]
fn a_prompt_members_own_commands_and_their_answers_are_not_held_back() {
    let mut net = net();
    let mut f = prompt_member(&mut net);
    // Texts of different shapes: the host refuses a run of near-duplicates from a member.
    let words = [
        "lighthouse",
        "marmalade",
        "porcupine",
        "quicksilver",
        "sandstone",
        "telescope",
        "umbrella",
        "vineyard",
        "waterfall",
        "xylophone",
        "yesterday",
        "zeppelin",
    ];
    for word in words {
        ok(&f.members[0].call(
            &mut net,
            "message.send",
            Some(f.general),
            json!({ "content": format!("{word} arrives") }),
        ));
        net.advance(10);
    }
    f.members[0].pull(&mut net);
    assert_eq!(
        contents(&f.members[0]).len(),
        12,
        "each echo with its command"
    );
}
