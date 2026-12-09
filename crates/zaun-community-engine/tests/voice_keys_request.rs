//! `voice.keys.request` (specification §8.12): relayed live to the one participant named,
//! never stored, refused outside the requester's voice channel, and held to its own budget
//! per (requester, target) inside `voice` (§12: 10 per minute).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_engine::{CreationPolicy, EngineConfig, VoiceConfig};
use zaun_community_protocol::b64;
use zaun_community_protocol::command::object::IcePolicy;
use zaun_community_protocol::ids::{ChannelId, MemberId};

fn net() -> Net {
    Net::with_config(EngineConfig {
        creation: CreationPolicy::Open,
        voice: Some(VoiceConfig {
            mesh_max: 4,
            ice_servers: Vec::new(),
            ice_policy: IcePolicy::Direct,
        }),
        ..EngineConfig::default()
    })
}

fn voice_channel(net: &mut Net, owner: &mut Client) -> ChannelId {
    let body = json!({"kind": {"t": "voice"}, "name": "Lounge"});
    let ch = ok(&owner.call(net, "channel.create", None, body));
    serde_json::from_value(ch["channel_id"].clone()).unwrap()
}

fn join(net: &mut Net, who: &mut Client, ch: ChannelId) -> Value {
    let body = json!({"key_package": b64::encode(b"package")});
    ok(&who.call(net, "voice.join", Some(ch), body))
}

fn id(who: &Client) -> MemberId {
    who.member.unwrap()
}

fn requests(net: &mut Net, who: &mut Client) -> Vec<Value> {
    who.pull(net);
    let got = who.events_of("voice.keys.request");
    who.events.clear();
    got
}

fn ask(net: &mut Net, who: &mut Client, to: MemberId) -> Value {
    who.call(net, "voice.keys.request", None, json!({"to": to}))
}

#[test]
fn a_keys_request_reaches_only_the_participant_it_names() {
    let mut net = net();
    let mut f = community(&mut net, "Keys", 2);
    let ch = voice_channel(&mut net, &mut f.owner);
    join(&mut net, &mut f.owner, ch);
    let mine = join(&mut net, &mut f.members[0], ch)["voice_session"].clone();
    for who in std::iter::once(&mut f.owner).chain(f.members.iter_mut()) {
        requests(&mut net, who);
    }
    let (owner, m) = (&mut f.owner, &mut f.members);

    ok(&ask(&mut net, &mut m[0], id(owner)));
    let got = requests(&mut net, owner);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0]["body"]["from"], json!(id(&m[0])));
    assert_eq!(got[0]["body"]["voice_session"], mine);
    assert!(requests(&mut net, &mut m[1]).is_empty());

    // Someone outside the channel, or oneself: NOT_FOUND. From outside voice: CONFLICT.
    assert_eq!(code(&ask(&mut net, owner, id(&m[1]))), "NOT_FOUND");
    assert_eq!(code(&ask(&mut net, owner, id(owner))), "NOT_FOUND");
    assert_eq!(code(&ask(&mut net, &mut m[1], id(owner))), "CONFLICT");

    // Live only: nothing reaches the stored streams, and a retry is relayed again.
    ok(&ask(&mut net, &mut m[0], id(owner)));
    assert_eq!(requests(&mut net, owner).len(), 1);
    let page = json!({"stream": "member", "after": 0, "limit": 100});
    let stored = ok(&owner.call(&mut net, "sync.events", None, page));
    assert!(!stored.to_string().contains("voice.keys"), "{stored}");
}

#[test]
fn keys_requests_have_a_budget_per_target_inside_voice() {
    let mut net = net();
    let mut f = community(&mut net, "Budget", 0);
    let to = |n: u8| MemberId::from_bytes([n; 16]);
    let mut sent = 0;
    let refused = loop {
        let r = ask(&mut net, &mut f.owner, to(1));
        if r["error"]["code"] == "RATE_LIMITED" {
            break r;
        }
        sent += 1;
        assert!(sent <= 100, "never limited");
    };
    assert_eq!(sent, 10);
    assert_eq!(refused["error"]["scope"], "member", "{refused}");
    assert_eq!(refused["error"]["category"], "voice", "{refused}");
    // Another participant has a budget of its own.
    let other = ask(&mut net, &mut f.owner, to(2));
    assert_ne!(other["error"]["code"], "RATE_LIMITED", "{other}");
    assert!(
        net.engine
            .set_rate_limit("member_keys_request.voice", 5, 60_000)
    );
}
