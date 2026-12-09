//! What a bot learns of members' voice channels (zaun:bot 0.2.0 `member.voice-channel`): the
//! invoker's channel comes with the interaction, and member reads carry it, only when the
//! bot can see that channel.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::ix_support;
use crate::support;

use ix_support::World;
use serde_json::{Value, json};
use support::ok;
use zaun_community_protocol::b64;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::RoleId;

fn voice_channel(w: &mut World, name: &str, hidden: bool) -> Value {
    let mut body = json!({"kind": {"t": "voice"}, "name": name});
    if hidden {
        body["overrides"] = json!([{ "target": { "t": "role", "c": RoleId::EVERYONE },
            "allow": "0", "deny": P::VIEW_CHANNEL.bits().to_string() }]);
    }
    ok(&w.call(2, "channel.create", body))["channel_id"].clone()
}

fn join(w: &mut World, who: usize, channel: &Value) {
    let client = match who {
        1 => &mut w.fx.members[1],
        _ => &mut w.fx.owner,
    };
    let ch = serde_json::from_value(channel.clone()).unwrap();
    ok(&client.call(
        &mut w.net,
        "voice.join",
        Some(ch),
        json!({"key_package": b64::encode(b"kp")}),
    ));
}

#[test]
fn the_invokers_voice_channel_reaches_the_bot_when_it_can_see_it() {
    let mut w = World::with_voice();
    let cmd =
        w.set_commands(json!([{"name": "play", "description": "Play"}]))[0]["command_id"].clone();
    let lounge = voice_channel(&mut w, "Lounge", false);
    let staff = voice_channel(&mut w, "Staff", true);
    // Not in voice: nothing.
    w.invoke(1, &cmd, json!([]));
    let got = w.last(0, "interaction.created").unwrap();
    assert!(got["body"]["member"].get("voice_channel_id").is_none());
    join(&mut w, 1, &lounge);
    w.invoke(1, &cmd, json!([]));
    let got = w.last(0, "interaction.created").unwrap();
    assert_eq!(got["body"]["member"]["voice_channel_id"], lounge);
    // A member's read shows it too, and people never see it.
    let person = w.fx.members[1].member.unwrap();
    let read = ok(&w.call(0, "member.get", json!({"member_id": person})));
    assert_eq!(read["voice_channel_id"], lounge);
    let by_owner = ok(&w.call(2, "member.get", json!({"member_id": person})));
    assert!(by_owner.get("voice_channel_id").is_none());
    // A channel the bot cannot see stays hidden.
    join(&mut w, 2, &staff);
    w.invoke(2, &cmd, json!([]));
    let got = w.last(0, "interaction.created").unwrap();
    assert!(
        got["body"]["member"].get("voice_channel_id").is_none(),
        "{got}"
    );
}
