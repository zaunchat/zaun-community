//! A channel's `typing` setting (specification §8.2, §10.5): `named` sends who is typing,
//! `anonymous` only how many others (capped at 3) and never an id, `off` drops typing.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::membership_kit;
use crate::support;

use membership_kit::signal;
use serde_json::{Value, json};
use support::{Client, Fixture, Net, code, community, ok};

/// `f.owner` and members 1.. view `general`; returns its id as JSON.
fn view_general(net: &mut Net, f: &mut Fixture) -> Value {
    let g = json!(f.general);
    signal(
        net,
        &mut f.owner,
        "signal.presence",
        None,
        json!({ "viewing": g }),
    );
    for m in &mut f.members {
        signal(net, m, "signal.presence", None, json!({ "viewing": g }));
    }
    g
}

fn set_typing(net: &mut Net, f: &mut Fixture, mode: &str) -> Value {
    let general = f.general;
    f.owner.call(
        net,
        "channel.update",
        Some(general),
        json!({ "typing": mode }),
    )
}

fn typed(net: &mut Net, who: &mut Client, g: &Value) {
    signal(net, who, "signal.typing", Some(g), json!({}));
}

fn typing_seen(net: &mut Net, who: &mut Client) -> Vec<Value> {
    who.pull(net);
    who.events_of("signal.typing")
        .into_iter()
        .map(|e| e["body"].clone())
        .collect()
}

#[test]
fn the_setting_is_on_the_channel_and_needs_manage_channels() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Typing", 1);
    let general = f.general;
    let updated = ok(&set_typing(&mut net, &mut f, "anonymous"));
    assert_eq!(updated["typing"], "anonymous");
    let refused = f.members[0].call(
        &mut net,
        "channel.update",
        Some(general),
        json!({ "typing": "off" }),
    );
    assert_eq!(code(&refused), "FORBIDDEN");
    let bad = set_typing(&mut net, &mut f, "secret");
    assert_eq!(code(&bad), "BAD_REQUEST");
    f.members[0].pull(&mut net);
    let events = f.members[0].events_of("channel.updated");
    assert_eq!(events.last().unwrap()["body"]["typing"], "anonymous");
}

#[test]
fn anonymous_typing_never_names_anyone_and_excludes_oneself() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Anon", 5);
    ok(&set_typing(&mut net, &mut f, "anonymous"));
    let g = view_general(&mut net, &mut f);
    typed(&mut net, &mut f.members[0], &g);
    let owner = typing_seen(&mut net, &mut f.owner);
    assert_eq!(owner.len(), 1);
    assert_eq!(
        (&owner[0]["channel_id"], &owner[0]["count"]),
        (&g, &json!(1))
    );
    assert!(owner[0].get("member_ids").is_none());
    // The typer gets nothing about itself.
    assert!(typing_seen(&mut net, &mut f.members[0]).is_empty());
    // Members 1–4 type too: the owner sees 5 capped to 3; a typer counts only the others.
    for m in &mut f.members[1..] {
        typed(&mut net, m, &g);
    }
    net.advance(3_000);
    let owner = typing_seen(&mut net, &mut f.owner);
    let last = owner.last().unwrap();
    assert_eq!(last["count"], 3, "{owner:?}");
    assert!(last.get("member_ids").is_none());
    let typer = typing_seen(&mut net, &mut f.members[1]);
    assert_eq!(
        typer.last().unwrap()["count"],
        3,
        "four typing, minus itself"
    );
    for body in owner.iter().chain(&typer) {
        assert!(body.get("member_ids").is_none(), "{body}");
    }
}

#[test]
fn off_drops_typing_and_named_still_names() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Off", 1);
    let g = view_general(&mut net, &mut f);
    typed(&mut net, &mut f.members[0], &g);
    let named = typing_seen(&mut net, &mut f.owner);
    assert_eq!(named[0]["member_ids"], json!([f.members[0].member]));
    assert!(named[0].get("count").is_none());
    ok(&set_typing(&mut net, &mut f, "off"));
    net.advance(3_000);
    typed(&mut net, &mut f.members[0], &g);
    net.advance(3_000);
    assert_eq!(typing_seen(&mut net, &mut f.owner).len(), 1, "nothing new");
}
