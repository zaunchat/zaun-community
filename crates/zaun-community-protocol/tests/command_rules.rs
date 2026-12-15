//! State-free spec rules beyond plain limits: permission bits, `@everyone`, duplicates,
//! conflicts and v1-unsupported features.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::{BodyError, Command};

const A: &str = "Kc9vQ1uN2mR8sT0pW4yZ6A";
const B: &str = "q8c2mD3nXyQe7pLs1aB0vw";
const EVERYONE: &str = "AAAAAAAAAAAAAAAAAAAAAA";

fn parse(name: &str, body: &Value) -> Result<Command, BodyError> {
    Command::parse(name, &body.to_string())
}

fn bad(name: &str, body: Value, field: &str) {
    match parse(name, &body) {
        Err(BodyError::BadRequest { field: Some(f), .. }) if f == field => {}
        other => panic!("{name} {body}: expected BAD_REQUEST({field}), got {other:?}"),
    }
}

fn unsupported(name: &str, body: Value, feature: &str) {
    let want = BodyError::UnsupportedFeature {
        feature: feature.into(),
    };
    assert_eq!(parse(name, &body).err(), Some(want), "{name} {body}");
}

fn bits(p: Permissions) -> String {
    p.bits().to_string()
}

#[test]
fn override_bits() {
    let set = |allow: String, deny: String| json!({"set": [{"target": {"t": "role", "c": EVERYONE}, "allow": allow, "deny": deny}], "remove": []});
    let send = bits(Permissions::SEND_MESSAGES);
    parse(
        "channel.permissions.update",
        &set(send.clone(), bits(Permissions::VIEW_CHANNEL)),
    )
    .unwrap();
    parse("channel.permissions.update", &set("0".into(), "0".into())).unwrap();
    bad("channel.permissions.update", set(send.clone(), send), "set");
    bad(
        "channel.permissions.update",
        set(bits(Permissions::ADMINISTRATOR), "0".into()),
        "set",
    );
    // An unknown bit passes the body check: the host rejects only newly set ones, as
    // stored unknown bits pass through unchanged (permissions §1.2, §2.2).
    parse(
        "channel.permissions.update",
        &set("0".into(), (1u64 << 60).to_string()),
    )
    .unwrap();
    let twice = json!({"set": [{"target": {"t": "member", "c": A}, "allow": "1", "deny": "0"}], "remove": [{"t": "member", "c": A}]});
    bad("channel.permissions.update", twice, "remove");
    bad(
        "channel.permissions.update",
        json!({"set": [], "remove": []}),
        "body",
    );
    let create = json!({"kind": {"t": "text"}, "name": "n", "overrides": [{"target": {"t": "member", "c": A}, "allow": "0", "deny": bits(Permissions::BAN_MEMBERS)}]});
    bad("channel.create", create, "overrides");
}

#[test]
fn role_permission_bits() {
    parse(
        "role.create",
        &json!({"name": "r", "permissions": bits(Permissions::KNOWN)}),
    )
    .unwrap();
    bad(
        "role.create",
        json!({"name": "r", "permissions": (1u64 << 63).to_string()}),
        "permissions",
    );
    // Unknown bits may pass through an update unchanged (permissions §1.2): not refused here.
    parse(
        "role.update",
        &json!({"role_id": A, "permissions": (1u64 << 63).to_string()}),
    )
    .unwrap();
    parse(
        "role.update",
        &json!({"role_id": EVERYONE, "permissions": "1"}),
    )
    .unwrap();
    bad(
        "role.update",
        json!({"role_id": EVERYONE, "name": "all"}),
        "role_id",
    );
}

#[test]
fn everyone_role_rules() {
    bad("role.delete", json!({"role_id": EVERYONE}), "role_id");
    bad(
        "role.reorder",
        json!({"positions": [{"role_id": EVERYONE, "position": 1}]}),
        "positions",
    );
    bad(
        "role.reorder",
        json!({"positions": [{"role_id": A, "position": 0}]}),
        "positions",
    );
    bad(
        "role.reorder",
        json!({"positions": [{"role_id": A, "position": 2}, {"role_id": B, "position": 2}]}),
        "positions",
    );
    bad(
        "role.reorder",
        json!({"positions": [{"role_id": A, "position": 2}, {"role_id": A, "position": 3}]}),
        "positions",
    );
    bad("role.reorder", json!({"positions": []}), "positions");
    bad(
        "member.roles.update",
        json!({"member_id": A, "add": [EVERYONE], "remove": []}),
        "add",
    );
    bad(
        "member.roles.update",
        json!({"member_id": A, "add": [], "remove": [EVERYONE]}),
        "remove",
    );
    bad(
        "member.roles.update",
        json!({"member_id": A, "add": [B], "remove": [B]}),
        "remove",
    );
    bad(
        "invite.create",
        json!({"max_uses": 1, "expires_in_s": null, "default_role_ids": [EVERYONE]}),
        "default_role_ids",
    );
}

#[test]
fn channel_rules() {
    parse(
        "channel.create",
        &json!({"kind": {"t": "voice"}, "name": "v", "user_limit": 5}),
    )
    .unwrap();
    bad(
        "channel.create",
        json!({"kind": {"t": "text"}, "name": "t", "user_limit": 5}),
        "user_limit",
    );
    bad(
        "channel.create",
        json!({"kind": {"t": "voice"}, "name": "v", "user_limit": 100}),
        "user_limit",
    );
    bad(
        "channel.update",
        json!({"channel_id": A, "user_limit": 0}),
        "user_limit",
    );
    parse(
        "channel.update",
        &json!({"channel_id": A, "user_limit": null}),
    )
    .unwrap();
    unsupported(
        "channel.create",
        json!({"kind": {"t": "forum"}, "name": "f"}),
        "kind.forum",
    );
    unsupported(
        "channel.create",
        json!({"kind": {"t": "stage"}, "name": "s"}),
        "kind.stage",
    );
    parse(
        "channel.create",
        &json!({"kind": {"t": "announcement"}, "name": "news", "parent_id": A}),
    )
    .unwrap();
    bad(
        "channel.create",
        json!({"kind": {"t": "category"}, "name": "c", "parent_id": A}),
        "parent_id",
    );
    bad(
        "channel.create",
        json!({"kind": {"t": "text"}, "name": "c", "retention": {"max_age_s": 0, "max_count": null}}),
        "retention",
    );
    unsupported(
        "channel.update",
        json!({"channel_id": A, "public_distribution": true}),
        "public_distribution",
    );
    parse(
        "channel.update",
        &json!({"channel_id": A, "public_distribution": false}),
    )
    .unwrap();
    bad(
        "channel.reorder",
        json!({"positions": [{"channel_id": A, "position": 1, "parent_id": A}]}),
        "positions",
    );
    bad(
        "channel.reorder",
        json!({"positions": [{"channel_id": A, "position": 1, "parent_id": null}, {"channel_id": A, "position": 2, "parent_id": null}]}),
        "positions",
    );
}

fn too_large(name: &str, body: Value, field: &str) {
    match parse(name, &body) {
        Err(BodyError::PayloadTooLarge { field: f, .. }) if f == field => {}
        other => panic!("{name} {body}: expected PAYLOAD_TOO_LARGE({field}), got {other:?}"),
    }
}

#[test]
fn voice_rules() {
    let blob = |n: usize| zaun_community_protocol::b64::encode(&vec![7u8; n]);
    parse(
        "voice.join",
        &json!({"channel_id": A, "key_package": blob(6_144)}),
    )
    .unwrap();
    too_large(
        "voice.join",
        json!({"key_package": blob(6_145)}),
        "key_package",
    );
    bad("voice.join", json!({"key_package": ""}), "key_package");
    bad("voice.update", json!({}), "body");
    let signal = |n: usize| json!({"to": A, "voice_session": B, "data": blob(n)});
    parse("voice.signal", &signal(12_712)).unwrap();
    too_large("voice.signal", signal(12_713), "data");
    let entry = |to: &str| json!({"to": to, "wrapped": blob(1_168)});
    let keys = |sender: usize, list: Vec<Value>| json!({"epoch": 1, "sender_keys": blob(sender), "keys": list});
    parse("voice.keys", &keys(5_468, vec![entry(A), entry(B)])).unwrap();
    too_large("voice.keys", keys(6_145, vec![entry(A)]), "sender_keys");
    bad("voice.keys", keys(10, vec![entry(A), entry(A)]), "keys");
    bad("voice.keys", keys(10, vec![]), "keys");
    let many: Vec<Value> = (0..10u8)
        .map(|i| entry(&zaun_community_protocol::b64::encode(&[i; 16])))
        .collect();
    too_large("voice.keys", keys(10, many), "keys");
    let wrapped =
        json!({"epoch": 1, "sender_keys": blob(10), "keys": [{"to": A, "wrapped": blob(1_537)}]});
    too_large("voice.keys", wrapped, "keys");
    // The epoch is the media layer's u32: 2^32 and above are refused.
    let epoch = |e: u64| json!({"epoch": e, "sender_keys": blob(10), "keys": [entry(A)]});
    parse("voice.keys", &epoch(u64::from(u32::MAX))).unwrap();
    assert!(parse("voice.keys", &epoch(1 << 32)).is_err());
    bad(
        "voice.moderate",
        json!({"member_id": A, "move_to": B, "disconnect": true}),
        "move_to",
    );
    bad("voice.moderate", json!({"member_id": A}), "body");
    parse(
        "voice.moderate",
        &json!({"member_id": A, "server_deaf": false}),
    )
    .unwrap();
}

#[test]
fn voice_bitrate_is_for_voice_channels_within_opus_voice_bounds() {
    for bps in [8_000, 64_000, 128_000] {
        parse(
            "channel.create",
            &json!({"kind": {"t": "voice"}, "name": "v", "bitrate": bps}),
        )
        .unwrap();
        parse("channel.update", &json!({"channel_id": A, "bitrate": bps})).unwrap();
    }
    for bps in [0, 7_999, 128_001, 510_000] {
        bad(
            "channel.create",
            json!({"kind": {"t": "voice"}, "name": "v", "bitrate": bps}),
            "bitrate",
        );
        bad(
            "channel.update",
            json!({"channel_id": A, "bitrate": bps}),
            "bitrate",
        );
    }
    for kind in ["text", "announcement", "category"] {
        bad(
            "channel.create",
            json!({"kind": {"t": kind}, "name": "t", "bitrate": 64_000}),
            "bitrate",
        );
    }
    // `null` restores the default, and is an update on its own.
    parse("channel.update", &json!({"channel_id": A, "bitrate": null})).unwrap();
}
