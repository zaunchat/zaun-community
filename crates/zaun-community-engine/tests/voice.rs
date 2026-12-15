//! Voice channels (specification §8.12): joining and leaving, limits and permissions,
//! signalling and keys relayed only to their participant, stays ending on disconnect, bans
//! and lost permissions, moderation with the hierarchy, and a restart ending every stay.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::lockdown_util;
use crate::support;

use lockdown_util::grant;
use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_engine::transport::Inbound;
use zaun_community_engine::{CreationPolicy, EngineConfig, IceCredentialSource, VoiceConfig};
use zaun_community_protocol::b64;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::command::object::{IcePolicy, IceServer};
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::crypto::voice::GroupKeys;
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId, RoleId};
use zaun_community_protocol::limits::{VOICE_BITRATE_DEFAULT, VOICE_SIGNAL_MAX};

fn turn() -> IceServer {
    IceServer {
        urls: vec!["turn:turn.example.net:3478".into()],
        username: Some("zaun".into()),
        credential: Some("not-a-real-secret".into()),
    }
}

fn net_with(voice: Option<VoiceConfig>) -> Net {
    Net::with_config(EngineConfig {
        creation: CreationPolicy::Open,
        voice,
        ..EngineConfig::default()
    })
}

fn net() -> Net {
    net_with(Some(VoiceConfig {
        mesh_max: 4,
        ice_servers: vec![turn()],
        ice_policy: IcePolicy::Relay,
    }))
}

fn bits(p: P) -> String {
    p.bits().to_string()
}

fn voice_channel(net: &mut Net, owner: &mut Client, user_limit: Option<u32>) -> ChannelId {
    let mut body = json!({"kind": {"t": "voice"}, "name": "Lounge"});
    if let Some(n) = user_limit {
        body["user_limit"] = json!(n);
    }
    let ch = ok(&owner.call(net, "channel.create", None, body));
    assert_eq!(ch["kind"], json!({"t": "voice"}));
    serde_json::from_value(ch["channel_id"].clone()).unwrap()
}

fn package(who: &Client) -> String {
    b64::encode(format!("package of {}", who.tref.0).as_bytes())
}

fn join(net: &mut Net, who: &mut Client, ch: ChannelId) -> Value {
    let body = json!({"key_package": package(who)});
    who.call(net, "voice.join", Some(ch), body)
}

fn id(who: &Client) -> MemberId {
    who.member.unwrap()
}

/// The owner and the first `n` members.
fn crowd(f: &mut support::Fixture, n: usize) -> Vec<&mut Client> {
    std::iter::once(&mut f.owner)
        .chain(f.members.iter_mut().take(n))
        .collect()
}

fn drain(net: &mut Net, who: &mut Client) {
    who.pull(net);
    who.events.clear();
}

fn events(net: &mut Net, who: &mut Client, kind: &str) -> Vec<Value> {
    who.pull(net);
    who.events_of(kind)
}

#[test]
fn members_join_see_each_other_and_leave() {
    let mut net = net();
    let mut f = community(&mut net, "Voice", 2);
    let ch = voice_channel(&mut net, &mut f.owner, None);

    let first = ok(&join(&mut net, &mut f.owner, ch));
    assert_eq!(first["ice_policy"], "relay");
    assert_eq!(first["mesh_max"], 4);
    assert_eq!(
        first["ice_servers"][0]["urls"][0],
        "turn:turn.example.net:3478"
    );
    assert_eq!(first["participants"].as_array().unwrap().len(), 1);
    assert_eq!(first["participants"][0]["key_package"], package(&f.owner));
    drain(&mut net, &mut f.owner);
    let (m0, rest) = f.members.split_at_mut(1);
    let (m0, m1) = (&mut m0[0], &mut rest[0]);
    drain(&mut net, m1);

    let second = ok(&join(&mut net, m0, ch));
    let list = second["participants"].as_array().unwrap();
    assert_eq!(list.len(), 2, "{second}");
    assert_eq!(list[0]["member_id"], json!(id(&f.owner)));
    assert_eq!(list[0]["key_package"], package(&f.owner));
    assert_eq!(list[1]["member_id"], json!(id(m0)));
    assert_eq!(list[1]["can_speak"], true);

    // The participant gets the joiner's key package; a viewer outside voice does not.
    let seen = events(&mut net, &mut f.owner, "voice.joined");
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0]["stream"], "live");
    assert_eq!(seen[0]["channel_id"], json!(ch));
    assert_eq!(seen[0]["body"]["participant"]["key_package"], package(m0));
    // The member key that signed the package comes with it, so participants can verify it.
    assert_eq!(
        seen[0]["body"]["participant"]["member_public_key"],
        json!(m0.key.public_key())
    );
    assert_eq!(
        list[0]["member_public_key"],
        json!(f.owner.key.public_key())
    );
    let seen = events(&mut net, m1, "voice.joined");
    assert_eq!(seen.len(), 1);
    assert!(seen[0]["body"]["participant"].get("key_package").is_none());
    assert!(
        seen[0]["body"]["participant"]
            .get("member_public_key")
            .is_none()
    );

    // The snapshot lists the voice channel's participants, without key packages.
    let snap = ok(&m1.call(
        &mut net,
        "sync.snapshot",
        None,
        json!({"part": "channels", "limit": 50}),
    ));
    let lounge = snap["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["channel_id"] == json!(ch))
        .unwrap_or_else(|| panic!("{snap}"));
    let roster = lounge["voice_participants"].as_array().unwrap();
    assert_eq!(roster.len(), 2);
    assert!(roster[0].get("key_package").is_none());
    assert!(roster[0].get("member_public_key").is_none());

    ok(&m0.call(&mut net, "voice.update", None, json!({"self_mute": true})));
    let up = events(&mut net, &mut f.owner, "voice.updated");
    assert_eq!(up.last().unwrap()["body"]["participant"]["self_mute"], true);

    ok(&m0.call(&mut net, "voice.leave", None, json!({})));
    let leaver = id(m0);
    for who in [&mut f.owner, m1, m0] {
        let left = events(&mut net, who, "voice.left");
        assert_eq!(left.len(), 1, "{left:?}");
        assert_eq!(left[0]["body"]["reason"], "left");
        assert_eq!(left[0]["body"]["member_id"], json!(leaver));
    }
    // Updating outside voice is a conflict; leaving twice is a no-op.
    let r = m0.call(&mut net, "voice.update", None, json!({"self_deaf": true}));
    assert_eq!(code(&r), "CONFLICT");
    ok(&m0.call(&mut net, "voice.leave", None, json!({})));
}

#[test]
fn joining_needs_connect_and_respects_limits() {
    let mut net = net();
    let mut f = community(&mut net, "Limits", 3);
    let full = voice_channel(&mut net, &mut f.owner, Some(1));
    let ch = voice_channel(&mut net, &mut f.owner, None);

    // A text channel is not a voice channel.
    let text = join(&mut net, &mut f.members[0], f.general);
    assert_eq!(code(&text), "BAD_REQUEST");

    // user_limit 1.
    ok(&join(&mut net, &mut f.members[0], full));
    let r = join(&mut net, &mut f.members[1], full);
    assert_eq!(code(&r), "CONFLICT");
    assert_eq!(r["error"]["reason"], "limit_reached");

    // mesh_max 4 (the owner and three members).
    ok(&join(&mut net, &mut f.owner, ch));
    ok(&join(&mut net, &mut f.members[1], ch));
    ok(&join(&mut net, &mut f.members[2], ch));
    // Joining another channel moves the member: it leaves `full`.
    ok(&join(&mut net, &mut f.members[0], ch));
    let left = events(&mut net, &mut f.members[0], "voice.left");
    assert_eq!(left.last().unwrap()["body"]["channel_id"], json!(full));
    let mut extra = net.connect("late");
    let link = support::invite(&mut net, &mut f.owner);
    ok(&extra.redeem(&mut net, f.genesis.community_id, &link, "late"));
    let r = join(&mut net, &mut extra, ch);
    assert_eq!(r["error"]["reason"], "limit_reached", "{r}");

    // Without CONNECT in the channel: FORBIDDEN naming it.
    let deny = json!({"set": [{"target": {"t": "role", "c": RoleId::EVERYONE},
        "allow": bits(P::empty()), "deny": bits(P::CONNECT)}], "remove": []});
    ok(&f
        .owner
        .call(&mut net, "channel.permissions.update", Some(full), deny));
    let r = join(&mut net, &mut extra, full);
    assert_eq!(code(&r), "FORBIDDEN");
    assert_eq!(r["error"]["missing"], bits(P::CONNECT));

    // Timed out: TIMED_OUT.
    let until = net.clock_now() + 600_000;
    let body = json!({"member_id": id(&extra), "until": until});
    ok(&f.owner.call(&mut net, "member.timeout", None, body));
    let other = voice_channel(&mut net, &mut f.owner, None);
    assert_eq!(code(&join(&mut net, &mut extra, other)), "TIMED_OUT");
}

#[test]
fn voice_off_is_unsupported() {
    let mut net = net_with(None);
    let mut f = community(&mut net, "Off", 1);
    let ch = voice_channel(&mut net, &mut f.owner, None);
    let r = join(&mut net, &mut f.members[0], ch);
    assert_eq!(code(&r), "UNSUPPORTED_FEATURE");
    assert_eq!(r["error"]["feature"], "voice");
}

#[test]
fn without_turn_the_policy_is_direct() {
    let mut net = net_with(Some(VoiceConfig::default()));
    let mut f = community(&mut net, "Direct", 0);
    let ch = voice_channel(&mut net, &mut f.owner, None);
    let r = ok(&join(&mut net, &mut f.owner, ch));
    assert_eq!(r["ice_policy"], "direct");
    assert_eq!(r["ice_servers"], json!([]));
}

/// TURN credentials the test changes while the engine runs, as a timer rewrites a file.
#[derive(Clone, Default)]
struct Rotating(std::sync::Arc<std::sync::Mutex<Option<(String, String)>>>);

impl Rotating {
    fn set(&self, username: &str, credential: &str) {
        *self.0.lock().unwrap() = Some((username.to_owned(), credential.to_owned()));
    }
}

impl IceCredentialSource for Rotating {
    fn current(&self) -> Option<(String, String)> {
        self.0.lock().unwrap().clone()
    }
}

#[test]
fn every_join_hands_out_the_current_turn_credentials() {
    let stun = IceServer {
        urls: vec!["stun:stun.example.net:3478".into()],
        username: None,
        credential: None,
    };
    let mut net = net_with(Some(VoiceConfig {
        mesh_max: 4,
        ice_servers: vec![stun, turn()],
        ice_policy: IcePolicy::Relay,
    }));
    let source = Rotating::default();
    net.engine.set_ice_credentials(Box::new(source.clone()));
    let mut f = community(&mut net, "Rotate", 1);
    let ch = voice_channel(&mut net, &mut f.owner, None);
    let creds = |r: &Value, i: usize| {
        let s = &r["ice_servers"][i];
        (s["username"].clone(), s["credential"].clone())
    };

    // No credentials from the source yet: the configured ones.
    let r = ok(&join(&mut net, &mut f.owner, ch));
    assert_eq!(creds(&r, 1), (json!("zaun"), json!("not-a-real-secret")));
    ok(&f.owner.call(&mut net, "voice.leave", None, json!({})));

    // Rotated: the next join gets the new ones, on the TURN server only.
    source.set("1733300000:zaun", "fresh");
    let r = ok(&join(&mut net, &mut f.owner, ch));
    assert_eq!(creds(&r, 1), (json!("1733300000:zaun"), json!("fresh")));
    assert!(
        r["ice_servers"][0]
            .get("username")
            .is_none_or(Value::is_null)
    );
    source.set("1733343200:zaun", "fresher");
    let r = ok(&join(&mut net, &mut f.members[0], ch));
    assert_eq!(creds(&r, 1), (json!("1733343200:zaun"), json!("fresher")));
}

#[test]
fn signals_and_keys_reach_only_their_participant() {
    let mut net = net();
    let mut f = community(&mut net, "Relay", 3);
    let ch = voice_channel(&mut net, &mut f.owner, None);
    let mut sessions = Vec::new();
    for who in crowd(&mut f, 2) {
        let r = ok(&join(&mut net, who, ch));
        sessions.push(r["voice_session"].clone());
    }
    let mut all: Vec<&mut Client> = vec![&mut f.owner];
    all.extend(f.members.iter_mut());
    for who in all {
        drain(&mut net, who);
    }
    let (owner, m) = (&mut f.owner, &mut f.members);
    let target = id(&m[0]);
    let offer = b64::encode(b"v=0 offer");

    ok(&owner.call(
        &mut net,
        "voice.signal",
        None,
        json!({"to": target, "voice_session": sessions[1], "data": offer}),
    ));
    let got = events(&mut net, &mut m[0], "voice.signal");
    assert_eq!(got.len(), 1);
    assert_eq!(got[0]["body"]["from"], json!(id(owner)));
    assert_eq!(got[0]["body"]["voice_session"], sessions[0]);
    assert_eq!(got[0]["body"]["data"], offer);
    assert!(events(&mut net, &mut m[1], "voice.signal").is_empty());
    assert!(events(&mut net, &mut m[2], "voice.signal").is_empty());

    // A stale session, a member outside voice, oneself: NOT_FOUND. Outside voice: CONFLICT.
    let stale = json!({"to": target, "voice_session": sessions[2], "data": offer});
    assert_eq!(
        code(&owner.call(&mut net, "voice.signal", None, stale)),
        "NOT_FOUND"
    );
    let outsider = json!({"to": id(&m[2]), "voice_session": sessions[1], "data": offer});
    assert_eq!(
        code(&owner.call(&mut net, "voice.signal", None, outsider)),
        "NOT_FOUND"
    );
    let me = json!({"to": id(owner), "voice_session": sessions[0], "data": offer});
    assert_eq!(
        code(&owner.call(&mut net, "voice.signal", None, me)),
        "NOT_FOUND"
    );
    let from_outside = json!({"to": target, "voice_session": sessions[1], "data": offer});
    let r = m[2].call(&mut net, "voice.signal", None, from_outside);
    assert_eq!(code(&r), "CONFLICT");

    // Keys: every recipient gets the sender keys and only its own wrapped key.
    let (w0, w1) = (b64::encode(b"for m0"), b64::encode(b"for m1"));
    let sender = b64::encode(b"signed sender keys");
    let body = json!({"epoch": 7, "sender_keys": sender, "keys": [
        {"to": id(&m[0]), "wrapped": w0},
        {"to": id(&m[1]), "wrapped": w1},
        {"to": id(&m[2]), "wrapped": w1},
    ]});
    ok(&owner.call(&mut net, "voice.keys", None, body));
    for (who, wrapped) in [(0, &w0), (1, &w1)] {
        let got = events(&mut net, &mut m[who], "voice.keys");
        assert_eq!(got.len(), 1, "{got:?}");
        let b = &got[0]["body"];
        assert_eq!(b["from"], json!(id(owner)));
        assert_eq!(b["epoch"], 7);
        assert_eq!(b["sender_keys"], sender);
        assert_eq!(&b["wrapped"], wrapped);
    }
    // m2 is not in voice: its entry is dropped.
    assert!(events(&mut net, &mut m[2], "voice.keys").is_empty());
    // Live only: nothing of it reaches the stored streams.
    let stored = ok(&m[0].call(
        &mut net,
        "sync.events",
        None,
        json!({"stream": "member", "after": 0, "limit": 100}),
    ));
    assert!(!stored.to_string().contains("voice."), "{stored}");
}

#[test]
fn sealed_signals_are_relayed_as_they_came_without_the_host_reading_them() {
    let mut net = net();
    let mut f = community(&mut net, "Sealed", 1);
    let ch = voice_channel(&mut net, &mut f.owner, None);
    let mut sessions = Vec::new();
    for who in crowd(&mut f, 1) {
        let r = ok(&join(&mut net, who, ch));
        sessions.push(r["voice_session"].clone());
    }
    let (owner, m) = (&mut f.owner, &mut f.members);
    drain(&mut net, owner);
    drain(&mut net, &mut m[0]);

    // The two participants' media keys: the host holds none of them.
    let community = CommunityId::from_bytes([3; 32]);
    let (ka, kb) = (
        SecretKey::generate().unwrap(),
        SecretKey::generate().unwrap(),
    );
    let mut a = GroupKeys::new(&ka, community, ch, id(owner), 1, 0).unwrap();
    let mut b = GroupKeys::new(&kb, community, ch, id(&m[0]), 1, 0).unwrap();
    a.add_peer(id(&m[0]), &kb.public_key(), &b.key_package().to_wire())
        .unwrap();
    b.add_peer(id(owner), &ka.public_key(), &a.key_package().to_wire())
        .unwrap();
    let sdp = br#"{"t":"offer","sdp":"v=0\r\na=candidate:1 1 udp 1 192.0.2.7 4242 typ host\r\n"}"#;
    let sealed = a.seal_signal(&ka, &b.voice_session(), sdp).unwrap();
    let to = json!(id(&m[0]));
    let body = json!({"to": to, "voice_session": sessions[1], "data": b64::encode(&sealed)});
    ok(&owner.call(&mut net, "voice.signal", None, body));
    let got = events(&mut net, &mut m[0], "voice.signal");
    assert_eq!(got.len(), 1);
    let data = b64::decode(got[0]["body"]["data"].as_str().unwrap()).unwrap();
    assert_eq!(data, sealed, "relayed byte for byte");
    assert!(!got[0].to_string().contains("192.0.2.7"));
    assert_eq!(*b.open_signal(&a.voice_session(), &data).unwrap(), sdp);
    drain(&mut net, &mut m[0]);

    // Any bytes up to the sealed limit go through untouched; one more is refused.
    let max: Vec<u8> = (0..VOICE_SIGNAL_MAX)
        .map(|i| u8::try_from(i * 131 % 251).unwrap())
        .collect();
    let body = json!({"to": to, "voice_session": sessions[1], "data": b64::encode(&max)});
    ok(&owner.call(&mut net, "voice.signal", None, body));
    let got = events(&mut net, &mut m[0], "voice.signal");
    let data = b64::decode(got[0]["body"]["data"].as_str().unwrap()).unwrap();
    assert_eq!(data, max);
    drain(&mut net, &mut m[0]);
    let over = vec![0x5a; VOICE_SIGNAL_MAX + 1];
    let body = json!({"to": to, "voice_session": sessions[1], "data": b64::encode(&over)});
    assert_eq!(
        code(&owner.call(&mut net, "voice.signal", None, body)),
        "PAYLOAD_TOO_LARGE"
    );
    assert!(events(&mut net, &mut m[0], "voice.signal").is_empty());
}

#[test]
fn stays_end_on_disconnect_ban_and_lost_permissions() {
    let mut net = net();
    let mut f = community(&mut net, "End", 3);
    let ch = voice_channel(&mut net, &mut f.owner, None);
    for who in crowd(&mut f, 3) {
        ok(&join(&mut net, who, ch));
    }
    drain(&mut net, &mut f.owner);
    let reason_for = |left: &[Value], m: MemberId| {
        left.iter()
            .find(|e| e["body"]["member_id"] == json!(m))
            .map(|e| e["body"]["reason"].clone())
    };

    // The connection closes.
    net.feed(Inbound::Closed(f.members[0].tref.clone()));
    let left = events(&mut net, &mut f.owner, "voice.left");
    assert_eq!(
        reason_for(&left, id(&f.members[0])),
        Some(json!("disconnected"))
    );

    // A ban.
    let body = json!({"member_id": id(&f.members[1]), "reason": "spam", "delete_messages_s": 0});
    ok(&f.owner.call(&mut net, "member.ban", None, body));
    let left = events(&mut net, &mut f.owner, "voice.left");
    assert_eq!(reason_for(&left, id(&f.members[1])), Some(json!("access")));

    // CONNECT removed by an override on the channel.
    let deny = json!({"set": [{"target": {"t": "member", "c": id(&f.members[2])},
        "allow": bits(P::empty()), "deny": bits(P::CONNECT)}], "remove": []});
    ok(&f
        .owner
        .call(&mut net, "channel.permissions.update", Some(ch), deny));
    let left = events(&mut net, &mut f.owner, "voice.left");
    assert_eq!(reason_for(&left, id(&f.members[2])), Some(json!("access")));
    let own = events(&mut net, &mut f.members[2], "voice.left");
    let m2 = id(&f.members[2]);
    assert_eq!(
        reason_for(&own, m2),
        Some(json!("access")),
        "the member hears it too"
    );

    // The channel is deleted.
    ok(&f
        .owner
        .call(&mut net, "channel.delete", Some(ch), json!({})));
    let left = events(&mut net, &mut f.owner, "voice.left");
    assert_eq!(reason_for(&left, id(&f.owner)), Some(json!("access")));
}

#[test]
fn a_restricting_lockdown_ends_stays_and_blocks_joins() {
    let mut net = net();
    let mut f = community(&mut net, "Lock", 1);
    let ch = voice_channel(&mut net, &mut f.owner, None);
    ok(&join(&mut net, &mut f.members[0], ch));
    let body = json!({"restrictions": [{"t": "restrict_voice"}], "expires_in_s": 600});
    ok(&f
        .owner
        .call(&mut net, "moderation.lockdown.enable", None, body));
    let left = events(&mut net, &mut f.members[0], "voice.left");
    assert_eq!(left.len(), 1);
    assert_eq!(left[0]["body"]["reason"], "access");
    assert_eq!(code(&join(&mut net, &mut f.members[0], ch)), "FORBIDDEN");
    // The owner is not restricted.
    ok(&join(&mut net, &mut f.owner, ch));
}

#[test]
fn moderation_needs_its_bits_and_the_hierarchy_and_is_audited() {
    let mut net = net();
    let mut f = community(&mut net, "Mod", 2);
    let ch = voice_channel(&mut net, &mut f.owner, None);
    let other = voice_channel(&mut net, &mut f.owner, None);
    for who in crowd(&mut f, 2) {
        ok(&join(&mut net, who, ch));
    }
    let (m0, m1) = (id(&f.members[0]), id(&f.members[1]));

    // Without MUTE_MEMBERS.
    let mute = |m: MemberId| json!({"member_id": m, "server_mute": true});
    let r = f.members[1].call(&mut net, "voice.moderate", None, mute(m0));
    assert_eq!(code(&r), "FORBIDDEN");
    assert_eq!(r["error"]["missing"], bits(P::MUTE_MEMBERS));

    // A moderator cannot act on the owner (H1), nor above its rank.
    grant(&net, &f.members[1], P::MUTE_MEMBERS | P::MOVE_MEMBERS, 1);
    let owner_id = id(&f.owner);
    let r = f.members[1].call(&mut net, "voice.moderate", None, mute(owner_id));
    assert_eq!(r["error"]["reason"], "hierarchy", "{r}");

    // The owner server-mutes m0: everyone sees it, and it survives a rejoin.
    drain(&mut net, &mut f.members[1]);
    ok(&f.owner.call(&mut net, "voice.moderate", None, mute(m0)));
    let up = events(&mut net, &mut f.members[1], "voice.updated");
    assert_eq!(
        up.last().unwrap()["body"]["participant"]["server_mute"],
        true
    );
    let again = ok(&join(&mut net, &mut f.members[0], ch));
    let me = again["participants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["member_id"] == json!(m0))
        .unwrap();
    assert_eq!(me["server_mute"], true);

    // The moderator moves m0 to another voice channel but cannot disconnect the owner (H1).
    drain(&mut net, &mut f.members[0]);
    let body = json!({"member_id": m0, "move_to": other});
    ok(&f.members[1].call(&mut net, "voice.moderate", None, body));
    let left = events(&mut net, &mut f.members[0], "voice.left");
    assert_eq!(left.len(), 1);
    assert_eq!(left[0]["body"]["reason"], "moved");
    assert_eq!(left[0]["body"]["moved_to"], json!(other));
    let body = json!({"member_id": owner_id, "disconnect": true});
    let r = f.members[1].call(&mut net, "voice.moderate", None, body);
    assert_eq!(r["error"]["reason"], "hierarchy");
    // Moving someone outside voice is a conflict.
    let body = json!({"member_id": m0, "disconnect": true});
    assert_eq!(
        code(&f.members[1].call(&mut net, "voice.moderate", None, body)),
        "CONFLICT"
    );
    // The owner disconnects the moderator.
    let body = json!({"member_id": m1, "disconnect": true});
    ok(&f.owner.call(&mut net, "voice.moderate", None, body));
    let left = events(&mut net, &mut f.members[1], "voice.left");
    assert_eq!(left.last().unwrap()["body"]["reason"], "disconnect");

    let actions = lockdown_util::audit_actions(&net, &f.owner);
    assert_eq!(
        actions.iter().filter(|a| *a == "voice.moderate").count(),
        3,
        "{actions:?}"
    );
}

#[test]
fn a_restart_ends_every_stay() {
    let mut net = net();
    let mut f = community(&mut net, "Restart", 1);
    let ch = voice_channel(&mut net, &mut f.owner, None);
    ok(&join(&mut net, &mut f.owner, ch));
    ok(&join(&mut net, &mut f.members[0], ch));
    net.restart();
    let conn = lockdown_util::db(&net);
    let n: i64 = conn
        .query_row("SELECT count(*) FROM voice_participants", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0);
}

#[test]
fn user_limit_is_shown_and_only_for_voice_channels() {
    let mut net = net();
    let mut f = community(&mut net, "Limit", 0);
    let ch = voice_channel(&mut net, &mut f.owner, Some(5));
    let body = json!({"channel_id": ch, "user_limit": 3});
    let up = ok(&f.owner.call(&mut net, "channel.update", Some(ch), body));
    assert_eq!(up["user_limit"], 3);
    let body = json!({"channel_id": ch, "user_limit": null});
    let up = ok(&f.owner.call(&mut net, "channel.update", Some(ch), body));
    assert!(up.get("user_limit").is_none(), "{up}");
    let body = json!({"channel_id": f.general, "user_limit": 3});
    let r = f
        .owner
        .call(&mut net, "channel.update", Some(f.general), body);
    assert_eq!(code(&r), "BAD_REQUEST");
}

#[test]
fn bitrate_has_a_default_and_only_managers_set_it_on_voice_channels() {
    let mut net = net();
    let mut f = community(&mut net, "Bitrate", 1);
    // Absent on create: the default, shown on every voice channel object.
    let ch = voice_channel(&mut net, &mut f.owner, None);
    let body = json!({"channel_id": ch, "name": "Lounge 2"});
    let up = ok(&f.owner.call(&mut net, "channel.update", Some(ch), body));
    assert_eq!(up["bitrate"], VOICE_BITRATE_DEFAULT, "{up}");
    // A text channel has none.
    let general = ok(&f.owner.call(
        &mut net,
        "channel.update",
        Some(f.general),
        json!({"channel_id": f.general, "topic": "t"}),
    ));
    assert!(general.get("bitrate").is_none(), "{general}");

    // Set on create.
    let body = json!({"kind": {"t": "voice"}, "name": "Music", "bitrate": 128_000});
    let music = ok(&f.owner.call(&mut net, "channel.create", None, body));
    assert_eq!(music["bitrate"], 128_000);
    let body = json!({"kind": {"t": "text"}, "name": "t", "bitrate": 64_000});
    let r = f.owner.call(&mut net, "channel.create", None, body);
    assert_eq!(code(&r), "BAD_REQUEST");

    // Changed, out of bounds, and back to the default with `null`.
    let body = json!({"channel_id": ch, "bitrate": 24_000});
    let up = ok(&f.owner.call(&mut net, "channel.update", Some(ch), body));
    assert_eq!(up["bitrate"], 24_000);
    let body = json!({"channel_id": ch, "bitrate": 256_000});
    let r = f.owner.call(&mut net, "channel.update", Some(ch), body);
    assert_eq!(code(&r), "BAD_REQUEST");
    let body = json!({"channel_id": ch, "bitrate": null});
    let up = ok(&f.owner.call(&mut net, "channel.update", Some(ch), body));
    assert_eq!(up["bitrate"], VOICE_BITRATE_DEFAULT);
    let body = json!({"channel_id": f.general, "bitrate": 32_000});
    let r = f
        .owner
        .call(&mut net, "channel.update", Some(f.general), body);
    assert_eq!(code(&r), "BAD_REQUEST");

    // Without MANAGE_CHANNELS it is refused, and nothing changes.
    let body = json!({"channel_id": ch, "bitrate": 16_000});
    let r = f.members[0].call(&mut net, "channel.update", Some(ch), body);
    assert_eq!(code(&r), "FORBIDDEN");
    let joined = ok(&join(&mut net, &mut f.members[0], ch));
    assert_eq!(joined["bitrate"], VOICE_BITRATE_DEFAULT);

    // Each change is audited like any other channel setting.
    let body = json!({"limit": 10, "action": "channel.update"});
    let page = ok(&f.owner.call(&mut net, "audit.list", None, body));
    let changes: Vec<Value> = page["entries"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|e| e["changes"].as_array().unwrap().clone())
        .filter(|c| c["field"] == "bitrate")
        .collect();
    assert_eq!(
        changes,
        [
            json!({"field": "bitrate", "old": 24_000, "new": VOICE_BITRATE_DEFAULT}),
            json!({"field": "bitrate", "old": VOICE_BITRATE_DEFAULT, "new": 24_000}),
        ]
    );
}

#[test]
fn participants_learn_the_bitrate_at_join_and_when_it_changes() {
    let mut net = net();
    let mut f = community(&mut net, "Heard", 1);
    let body = json!({"kind": {"t": "voice"}, "name": "Lounge", "bitrate": 48_000});
    let ch = ok(&f.owner.call(&mut net, "channel.create", None, body));
    let ch: ChannelId = serde_json::from_value(ch["channel_id"].clone()).unwrap();
    let joined = ok(&join(&mut net, &mut f.members[0], ch));
    assert_eq!(joined["bitrate"], 48_000);
    drain(&mut net, &mut f.members[0]);

    let body = json!({"channel_id": ch, "bitrate": 96_000});
    ok(&f.owner.call(&mut net, "channel.update", Some(ch), body));
    let updated: Vec<Value> = events(&mut net, &mut f.members[0], "channel.updated")
        .into_iter()
        .filter(|e| e["body"]["channel_id"] == json!(ch))
        .collect();
    assert_eq!(updated.len(), 1, "{updated:?}");
    assert_eq!(updated[0]["body"]["bitrate"], 96_000);
    // The next joiner gets the new one.
    let joined = ok(&join(&mut net, &mut f.owner, ch));
    assert_eq!(joined["bitrate"], 96_000);
}

#[test]
fn a_timeout_or_a_kick_ends_the_stay() {
    let mut net = net();
    let mut f = community(&mut net, "Out", 2);
    let ch = voice_channel(&mut net, &mut f.owner, None);
    for who in crowd(&mut f, 2) {
        ok(&join(&mut net, who, ch));
    }
    drain(&mut net, &mut f.owner);
    let until = net.clock_now() + 600_000;
    let body = json!({"member_id": id(&f.members[0]), "until": until});
    ok(&f.owner.call(&mut net, "member.timeout", None, body));
    let body = json!({"member_id": id(&f.members[1])});
    ok(&f.owner.call(&mut net, "member.kick", None, body));
    let left = events(&mut net, &mut f.owner, "voice.left");
    let who: Vec<Value> = left
        .iter()
        .map(|e| e["body"]["member_id"].clone())
        .collect();
    assert_eq!(who, [json!(id(&f.members[0])), json!(id(&f.members[1]))]);
    assert!(left.iter().all(|e| e["body"]["reason"] == "access"));
}

#[test]
fn a_member_whose_tab_closed_leaves_voice_and_one_still_there_stays() {
    let mut net = net();
    let mut f = community(&mut net, "Gone", 1);
    let ch = voice_channel(&mut net, &mut f.owner, None);
    ok(&join(&mut net, &mut f.owner, ch));
    ok(&join(&mut net, &mut f.members[0], ch));
    for who in crowd(&mut f, 1) {
        drain(&mut net, who);
        who.ack(&mut net);
    }
    let ghost = id(&f.members[0]);
    // The member's tab closed: its connection stays open but never answers again. The owner
    // reads and acks what arrives, as a client does (§10.5), and sends nothing else.
    let mut left_at = None;
    let mut probes = 0;
    for step in 1..=40 {
        net.advance(5_000);
        f.owner.pull(&mut net);
        probes += f
            .owner
            .events_of("voice.updated")
            .iter()
            .filter(|e| e["body"]["participant"]["member_id"] == json!(id(&f.owner)))
            .count();
        let left = f.owner.events_of("voice.left");
        if left_at.is_none() && !left.is_empty() {
            assert_eq!(left[0]["body"]["member_id"], json!(ghost), "{left:?}");
            assert_eq!(left[0]["body"]["reason"], "disconnected");
            left_at = Some(step * 5_000);
        }
        assert!(
            left.iter().all(|e| e["body"]["member_id"] == json!(ghost)),
            "a member that acks stays: {left:?}"
        );
        if !f.owner.events.is_empty() {
            f.owner.events.clear();
            f.owner.ack(&mut net);
        }
    }
    // Probed after 30 s of quiet, unreachable 60 s after that.
    let at = left_at.expect("the silent member's stay ends");
    assert!((90_000..=100_000).contains(&at), "ended after {at} ms");
    assert!(probes >= 3, "the quiet owner was probed ({probes})");
    let snap = ok(&f.owner.call(
        &mut net,
        "sync.snapshot",
        None,
        json!({"part": "channels", "limit": 50}),
    ));
    let lounge = snap["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["channel_id"] == json!(ch))
        .unwrap()
        .clone();
    let roster = lounge["voice_participants"].as_array().unwrap();
    assert_eq!(roster.len(), 1);
    assert_eq!(roster[0]["member_id"], json!(id(&f.owner)));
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
fn a_retried_join_after_the_stay_ended_joins_again() {
    let mut net = net();
    let mut f = community(&mut net, "Retry", 0);
    let ch = voice_channel(&mut net, &mut f.owner, None);
    let rid = zaun_community_protocol::ids::RequestId::random().unwrap();
    let body = json!({"key_package": package(&f.owner)});
    let c = f.owner.community;
    let first = ok(&f
        .owner
        .call_with(&mut net, "voice.join", rid, c, Some(ch), &body));
    ok(&f.owner.call(&mut net, "voice.leave", None, json!({})));
    assert!(roster(&mut net, &mut f.owner, ch).is_empty());
    net.advance(zaun_community_engine::conn::REPEAT_QUIET_MS);
    // Not idempotency-recorded: the retry joins again, with a new stay.
    let again = ok(&f
        .owner
        .call_with(&mut net, "voice.join", rid, c, Some(ch), &body));
    assert_ne!(again["voice_session"], first["voice_session"]);
    let now = roster(&mut net, &mut f.owner, ch);
    assert_eq!(now.len(), 1, "the retry is in the channel");
    assert_eq!(now[0]["voice_session"], again["voice_session"]);
}

#[test]
fn voice_keys_for_more_than_the_mesh_are_refused() {
    let mut net = net();
    let mut f = community(&mut net, "Mesh", 0);
    let ch = voice_channel(&mut net, &mut f.owner, None);
    ok(&join(&mut net, &mut f.owner, ch));
    // mesh_max is 4 here: at most 3 other participants, though the protocol allows 9.
    let wrapped = b64::encode(b"w");
    let keys: Vec<Value> = (1..=4u8)
        .map(|n| json!({"to": MemberId::from_bytes([n; 16]), "wrapped": wrapped}))
        .collect();
    let body = json!({"epoch": 1, "sender_keys": b64::encode(b"s"), "keys": keys});
    let r = f.owner.call(&mut net, "voice.keys", None, body);
    assert_eq!(code(&r), "BAD_REQUEST", "{r}");
    assert_eq!(r["error"]["field"], "keys", "{r}");
}

fn welcome_of(net: &mut Net) -> Value {
    let mut c = net.connect("probe");
    ok(&c.call(
        net,
        "session.hello",
        None,
        json!({"versions": {"min": 1, "max": 1},
            "client_nonce": zaun_community_protocol::ids::Nonce::random().unwrap(),
            "capabilities": ["frag"], "community_id": null}),
    ))
}

#[test]
fn the_welcome_names_mesh_max_and_ice_policy_only_while_voice_is_on() {
    assert_eq!(
        welcome_of(&mut net())["voice"],
        json!({"mesh_max": 4, "ice_policy": "relay"})
    );
    // Without a TURN server, `voice.join` answers `direct`, and so does the welcome.
    let direct = Some(VoiceConfig {
        mesh_max: 6,
        ice_servers: Vec::new(),
        ice_policy: IcePolicy::Relay,
    });
    assert_eq!(
        welcome_of(&mut net_with(direct))["voice"],
        json!({"mesh_max": 6, "ice_policy": "direct"})
    );
    assert!(welcome_of(&mut net_with(None)).get("voice").is_none());
}
