//! Per-command permission overrides (specification §8.14 "Command permissions"): the
//! override verdict, Discord's precedence, and the body checks.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::json;
use zaun_community_protocol::command::Command;
use zaun_community_protocol::command::object::{
    CommandOverride, CommandTarget as T, applicable, overrides_allow,
};
use zaun_community_protocol::ids::{ChannelId, MemberId, RoleId};

fn member(n: u8) -> MemberId {
    MemberId::from_bytes([n; 16])
}
fn role(n: u8) -> RoleId {
    RoleId::from_bytes([n; 16])
}
fn channel(n: u8) -> ChannelId {
    ChannelId::from_bytes([n; 16])
}
fn o(target: T, allow: bool) -> CommandOverride {
    CommandOverride { target, allow }
}

const ME: u8 = 1;
const MODS: u8 = 2;
const MUTED: u8 = 3;
const HERE: u8 = 4;
const ELSEWHERE: u8 = 5;

fn can(list: &[CommandOverride], roles: &[RoleId], ch: Option<ChannelId>) -> bool {
    overrides_allow(list, member(ME), roles, ch)
}

#[test]
fn nothing_set_allows() {
    assert!(can(&[], &[], Some(channel(HERE))));
    assert!(can(&[], &[], None));
}

#[test]
fn everyone_is_the_default_for_members_and_roles() {
    let deny_all = [o(T::Role(RoleId::EVERYONE), false)];
    assert!(!can(&deny_all, &[role(MODS)], Some(channel(HERE))));
    // A role allow beats @everyone's deny.
    let list = [
        o(T::Role(RoleId::EVERYONE), false),
        o(T::Role(role(MODS)), true),
    ];
    assert!(can(&list, &[role(MODS)], Some(channel(HERE))));
    assert!(!can(&list, &[], Some(channel(HERE))));
    // Holding @everyone in the list of roles changes nothing.
    assert!(!can(&list, &[RoleId::EVERYONE], Some(channel(HERE))));
}

#[test]
fn a_member_override_beats_roles_and_everyone() {
    let list = [
        o(T::Role(RoleId::EVERYONE), false),
        o(T::Role(role(MUTED)), false),
        o(T::Member(member(ME)), true),
    ];
    assert!(can(&list, &[role(MUTED)], Some(channel(HERE))));
    let list = [
        o(T::Role(role(MODS)), true),
        o(T::Member(member(ME)), false),
    ];
    assert!(!can(&list, &[role(MODS)], Some(channel(HERE))));
}

#[test]
fn deny_wins_over_allow_among_roles() {
    let list = [o(T::Role(role(MODS)), true), o(T::Role(role(MUTED)), false)];
    assert!(!can(&list, &[role(MODS), role(MUTED)], Some(channel(HERE))));
    assert!(!can(&list, &[role(MUTED), role(MODS)], Some(channel(HERE))));
    assert!(can(&list, &[role(MODS)], Some(channel(HERE))));
}

#[test]
fn channels_are_checked_apart_from_members() {
    // The channel's own entry, then "all channels".
    let list = [
        o(T::Channel(ChannelId::ALL), false),
        o(T::Channel(channel(HERE)), true),
    ];
    assert!(can(&list, &[], Some(channel(HERE))));
    assert!(!can(&list, &[], Some(channel(ELSEWHERE))));
    // A channel deny is not lifted by a member allow, and the reverse.
    let list = [
        o(T::Channel(channel(HERE)), false),
        o(T::Member(member(ME)), true),
    ];
    assert!(!can(&list, &[], Some(channel(HERE))));
    let list = [
        o(T::Channel(channel(HERE)), true),
        o(T::Member(member(ME)), false),
    ];
    assert!(!can(&list, &[], Some(channel(HERE))));
}

#[test]
fn without_a_channel_a_command_counts_if_some_channel_allows_it() {
    let only_here = [
        o(T::Channel(ChannelId::ALL), false),
        o(T::Channel(channel(HERE)), true),
    ];
    assert!(can(&only_here, &[], None));
    let nowhere = [o(T::Channel(ChannelId::ALL), false)];
    assert!(!can(&nowhere, &[], None));
    let not_here = [o(T::Channel(channel(HERE)), false)];
    assert!(can(&not_here, &[], None));
}

#[test]
fn a_commands_own_list_replaces_the_bot_wide_one() {
    let bot_wide = [o(T::Role(RoleId::EVERYONE), false)];
    let own = [o(T::Channel(channel(HERE)), false)];
    assert_eq!(applicable(&[], &bot_wide), &bot_wide);
    assert_eq!(applicable(&own, &bot_wide), &own);
    assert!(can(
        applicable(&own, &bot_wide),
        &[],
        Some(channel(ELSEWHERE))
    ));
    assert!(!can(
        applicable(&[], &bot_wide),
        &[],
        Some(channel(ELSEWHERE))
    ));
}

#[test]
fn the_body_is_checked() {
    let a = "Kc9vQ1uN2mR8sT0pW4yZ6A";
    let parse = |overrides: serde_json::Value| {
        Command::parse(
            "command.permissions.update",
            &json!({"bot_id": a, "command_id": null, "overrides": overrides}).to_string(),
        )
    };
    assert!(parse(json!([])).is_ok());
    let twice = parse(json!([
        {"kind": "role", "id": a, "allow": true},
        {"kind": "role", "id": a, "allow": false}
    ]))
    .unwrap_err();
    assert_eq!(twice.field(), Some("overrides"));
    // The same id as a role and as a member names two targets.
    assert!(
        parse(json!([
            {"kind": "role", "id": a, "allow": true},
            {"kind": "member", "id": a, "allow": false}
        ]))
        .is_ok()
    );
    let many: Vec<_> = (0..101u8)
        .map(|i| json!({"kind": "role", "id": RoleId::from_bytes([i; 16]).to_b64(), "allow": true}))
        .collect();
    assert_eq!(parse(json!(many)).unwrap_err().field(), Some("overrides"));
    assert!(parse(json!([{"kind": "webhook", "id": a, "allow": true}])).is_err());
    assert!(parse(json!([{"kind": "role", "id": "short", "allow": true}])).is_err());
    let zero_member = parse(json!([
        {"kind": "member", "id": "AAAAAAAAAAAAAAAAAAAAAA", "allow": true}
    ]))
    .unwrap_err();
    assert_eq!(zero_member.field(), Some("overrides.id"));
    // command_id may be left out: the bot-wide list.
    let c = Command::parse(
        "command.permissions.update",
        &json!({"bot_id": a, "overrides": []}).to_string(),
    )
    .unwrap();
    assert!(matches!(c, Command::CommandPermissionsUpdate(b) if b.command_id.is_none()));
}

#[test]
fn bot_logs_checks_its_cursor_and_limit() {
    let a = "Kc9vQ1uN2mR8sT0pW4yZ6A";
    let parse = |b: serde_json::Value| Command::parse("bot.logs", &b.to_string());
    assert!(parse(json!({"bot_id": a})).is_ok());
    assert_eq!(
        parse(json!({"bot_id": a, "limit": 201}))
            .unwrap_err()
            .field(),
        Some("limit")
    );
    assert_eq!(
        parse(json!({"bot_id": a, "limit": 0})).unwrap_err().field(),
        Some("limit")
    );
    for bad in ["x", "0", "-3", "007", ""] {
        assert_eq!(
            parse(json!({"bot_id": a, "before": bad}))
                .unwrap_err()
                .field(),
            Some("before"),
            "{bad}"
        );
    }
    assert!(parse(json!({"bot_id": a, "level": "loud"})).is_err());
}
