//! Camera video and screen share in voice channels (specification §8.12): `voice.update`'s
//! `self_video` and `self_stream`, carried wherever participants are, turned on only with
//! `STREAM` in the channel, and turned off by the host when `STREAM` goes.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::support;

use admin_common::raw;
use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_engine::{CreationPolicy, EngineConfig, VoiceConfig};
use zaun_community_protocol::b64;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::command::object::IcePolicy;
use zaun_community_protocol::ids::{ChannelId, MemberId};

fn net() -> Net {
    Net::with_config(EngineConfig {
        creation: CreationPolicy::Open,
        voice: Some(VoiceConfig {
            mesh_max: 4,
            ice_servers: Vec::new(),
            ice_policy: IcePolicy::All,
        }),
        ..EngineConfig::default()
    })
}

fn bits(p: P) -> String {
    p.bits().to_string()
}

fn voice_channel(net: &mut Net, owner: &mut Client) -> ChannelId {
    let body = json!({"kind": {"t": "voice"}, "name": "Lounge"});
    let ch = ok(&owner.call(net, "channel.create", None, body));
    serde_json::from_value(ch["channel_id"].clone()).unwrap()
}

fn join(net: &mut Net, who: &mut Client, ch: ChannelId) -> Value {
    let body = json!({"key_package": b64::encode(b"package")});
    who.call(net, "voice.join", Some(ch), body)
}

fn update(net: &mut Net, who: &mut Client, body: Value) -> Value {
    who.call(net, "voice.update", None, body)
}

fn id(who: &Client) -> MemberId {
    who.member.unwrap()
}

/// The `voice.updated` participants `who` received about `m`, oldest first.
fn updates(net: &mut Net, who: &mut Client, m: MemberId) -> Vec<Value> {
    who.pull(net);
    let out = who
        .events_of("voice.updated")
        .into_iter()
        .filter(|e| e["body"]["participant"]["member_id"] == json!(m))
        .map(|e| e["body"]["participant"].clone())
        .collect();
    who.events.clear();
    out
}

fn flags(p: &Value) -> (Value, Value) {
    (p["self_video"].clone(), p["self_stream"].clone())
}

/// The voice participants of `ch` in a `sync.snapshot`.
fn roster(net: &mut Net, who: &mut Client, ch: ChannelId) -> Vec<Value> {
    let snap = ok(&who.call(
        net,
        "sync.snapshot",
        None,
        json!({"part": "channels", "limit": 50}),
    ));
    snap["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["channel_id"] == json!(ch))
        .unwrap()["voice_participants"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

#[test]
fn video_and_screen_share_flags_reach_every_participant_list() {
    let mut net = net();
    let mut f = community(&mut net, "Video", 2);
    let ch = voice_channel(&mut net, &mut f.owner);
    let joined = ok(&join(&mut net, &mut f.owner, ch));
    assert_eq!(
        flags(&joined["participants"][0]),
        (json!(false), json!(false))
    );
    let m0 = &mut f.members[0];
    ok(&join(&mut net, m0, ch));
    updates(&mut net, &mut f.owner, id(m0));

    ok(&update(&mut net, m0, json!({"self_video": true})));
    let seen = updates(&mut net, &mut f.owner, id(m0));
    assert_eq!(flags(&seen[0]), (json!(true), json!(false)));
    ok(&update(&mut net, m0, json!({"self_stream": true})));
    let seen = updates(&mut net, &mut f.owner, id(m0));
    assert_eq!(flags(&seen[0]), (json!(true), json!(true)));

    // A joiner's participant list and a snapshot carry them too.
    let late = ok(&join(&mut net, &mut f.members[1], ch));
    let listed = late["participants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["member_id"] == json!(id(&f.members[0])))
        .unwrap()
        .clone();
    assert_eq!(flags(&listed), (json!(true), json!(true)));
    let snap = roster(&mut net, &mut f.owner, ch);
    let entry = snap
        .iter()
        .find(|p| p["member_id"] == json!(id(&f.members[0])))
        .unwrap();
    assert_eq!(flags(entry), (json!(true), json!(true)));

    // Off again; mute and deafen are untouched.
    ok(&update(
        &mut net,
        &mut f.members[0],
        json!({"self_video": false, "self_stream": false}),
    ));
    let seen = updates(&mut net, &mut f.owner, id(&f.members[0]));
    assert_eq!(flags(&seen[0]), (json!(false), json!(false)));
    assert_eq!(seen[0]["self_mute"], false);
    // An empty update is still refused.
    let r = update(&mut net, &mut f.members[0], json!({}));
    assert_eq!(code(&r), "BAD_REQUEST");
}

#[test]
fn turning_either_on_needs_stream_and_turning_it_off_does_not() {
    let mut net = net();
    let mut f = community(&mut net, "Gate", 1);
    let ch = voice_channel(&mut net, &mut f.owner);
    let m = id(&f.members[0]);
    ok(&join(&mut net, &mut f.members[0], ch));
    ok(&update(
        &mut net,
        &mut f.members[0],
        json!({"self_stream": true}),
    ));
    // STREAM denied to the member in this channel: on is refused with the bit, off is fine.
    let deny = json!({"set": [{"target": {"t": "member", "c": m},
        "allow": bits(P::empty()), "deny": bits(P::STREAM)}], "remove": []});
    ok(&f
        .owner
        .call(&mut net, "channel.permissions.update", Some(ch), deny));
    for body in [json!({"self_video": true}), json!({"self_stream": true})] {
        let r = update(&mut net, &mut f.members[0], body);
        assert_eq!(
            (code(&r), r["error"]["missing"].clone()),
            ("FORBIDDEN".into(), json!(bits(P::STREAM)))
        );
    }
    ok(&update(
        &mut net,
        &mut f.members[0],
        json!({"self_video": false, "self_mute": true}),
    ));
}

#[test]
fn losing_stream_turns_both_off_and_tells_the_channel() {
    let mut net = net();
    let mut f = community(&mut net, "Revoke", 2);
    let ch = voice_channel(&mut net, &mut f.owner);
    ok(&join(&mut net, &mut f.owner, ch));
    for i in 0..2 {
        ok(&join(&mut net, &mut f.members[i], ch));
        ok(&update(
            &mut net,
            &mut f.members[i],
            json!({"self_video": true, "self_stream": true}),
        ));
    }
    let (m0, m1) = (id(&f.members[0]), id(&f.members[1]));
    updates(&mut net, &mut f.owner, m0);

    // By a channel override on one member: that member's flags go off, the stay stays.
    let deny = json!({"set": [{"target": {"t": "member", "c": m0},
        "allow": bits(P::empty()), "deny": bits(P::STREAM)}], "remove": []});
    ok(&f
        .owner
        .call(&mut net, "channel.permissions.update", Some(ch), deny));
    f.owner.pull(&mut net);
    assert!(f.owner.events_of("voice.left").is_empty());
    let seen: Vec<Value> = f
        .owner
        .events_of("voice.updated")
        .into_iter()
        .map(|e| e["body"]["participant"].clone())
        .collect();
    f.owner.events.clear();
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert_eq!(seen[0]["member_id"], json!(m0));
    assert_eq!(flags(&seen[0]), (json!(false), json!(false)));
    assert_eq!(seen[0]["can_speak"], true);

    // By the @everyone role: the other member's go off too.
    let everyone = b64::encode(&[0u8; 16]);
    let perms: i64 = raw(&net)
        .query_row(
            "SELECT permissions FROM roles WHERE role_id = zeroblob(16)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let all = P::from_bits_retain(u64::from_ne_bytes(perms.to_ne_bytes()));
    assert!(all.contains(P::STREAM), "a new community grants it");
    ok(&f.owner.call(
        &mut net,
        "role.update",
        None,
        json!({"role_id": everyone, "permissions": bits(all - P::STREAM)}),
    ));
    let seen = updates(&mut net, &mut f.owner, m1);
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert_eq!(flags(&seen[0]), (json!(false), json!(false)));
    // Nothing more once they are off.
    net.advance(2_000);
    assert!(updates(&mut net, &mut f.owner, m1).is_empty());
}
