//! Every command: a minimal valid body parses, round-trips and tolerates unknown fields.
//! Malformed bodies are BAD_REQUEST naming the field.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;

use serde_json::{Value, json};
use zaun_community_protocol::b64;
use zaun_community_protocol::command::Command;
use zaun_community_protocol::crypto::dm_link::{DM_KEM_PUBLIC_LEN, DM_SEALED_OVERHEAD};
use zaun_community_protocol::keys::{PUBLIC_KEY_LEN, SIGNATURE_LEN};

const A: &str = "Kc9vQ1uN2mR8sT0pW4yZ6A";

fn key() -> String {
    let mut bytes = vec![0u8; PUBLIC_KEY_LEN];
    bytes[0] = 1;
    b64::encode(&bytes)
}

fn bytes(n: usize) -> String {
    b64::encode(&vec![7u8; n])
}

/// One minimal valid body per command.
fn samples() -> Vec<(&'static str, Value)> {
    let signed = json!({"bytes": "AQI", "sig": "AwQ"});
    let profile = json!({"display_name": "Ada"});
    let id32 = "A".repeat(43);
    vec![
        (
            "session.hello",
            json!({"versions": {"min": 1, "max": 1}, "client_nonce": id32, "capabilities": ["frag"], "community_id": null}),
        ),
        (
            "community.create",
            json!({"descriptor": signed, "delegation": signed, "member_public_key": key(), "registration": signed, "profile": profile}),
        ),
        ("community.get", json!({})),
        ("community.icon.get", json!({})),
        ("community.rotations", json!({"limit": 4})),
        ("community.update", json!({"system_channel_id": null})),
        (
            "community.descriptor.publish",
            json!({"descriptor": signed}),
        ),
        ("community.leave", json!({})),
        (
            "channel.create",
            json!({"kind": {"t": "category"}, "name": "general"}),
        ),
        ("channel.update", json!({"topic": null})),
        ("channel.delete", json!({})),
        (
            "channel.reorder",
            json!({"positions": [{"channel_id": A, "position": 1, "parent_id": null}]}),
        ),
        (
            "channel.permissions.update",
            json!({"set": [], "remove": [{"t": "role", "c": "AAAAAAAAAAAAAAAAAAAAAA"}]}),
        ),
        ("member.list", json!({"limit": 1})),
        (
            "member.list",
            json!({"limit": 1, "query": "Ab", "role_id": A, "order": "joined"}),
        ),
        ("member.permissions", json!({})),
        ("member.get", json!({"member_id": A})),
        (
            "member.update",
            json!({"member_id": A, "display_name": "Bo"}),
        ),
        (
            "member.roles.update",
            json!({"member_id": A, "add": [A], "remove": []}),
        ),
        ("member.kick", json!({"member_id": A})),
        (
            "member.ban",
            json!({"member_id": A, "delete_messages_s": 0}),
        ),
        ("member.unban", json!({"ban_id": A})),
        ("member.unban", json!({"member_id": A, "reason": "appeal"})),
        ("member.bans", json!({"limit": 1})),
        ("member.timeout", json!({"member_id": A, "until": null})),
        ("role.create", json!({"name": "mod"})),
        ("role.update", json!({"role_id": A, "hoist": true})),
        ("role.delete", json!({"role_id": A})),
        (
            "role.reorder",
            json!({"positions": [{"role_id": A, "position": 1}]}),
        ),
        ("message.send", json!({"content": "hi"})),
        ("message.edit", json!({"message_id": A, "content": "hi"})),
        ("message.delete", json!({"message_id": A})),
        (
            "message.bulk_delete",
            json!({"message_ids": [A], "reason": "spam"}),
        ),
        ("message.history", json!({"limit": 1})),
        ("message.search", json!({"content": "hello"})),
        ("message.pin", json!({"message_id": A})),
        ("message.unpin", json!({"message_id": A})),
        ("channel.pins", json!({"before": 5, "limit": 50})),
        ("reaction.add", json!({"message_id": A, "emoji": "👍"})),
        ("reaction.remove", json!({"message_id": A, "emoji": "👍"})),
        (
            "reaction.list",
            json!({"message_id": A, "emoji": "👍", "after": A, "limit": 100}),
        ),
        ("reaction.clear", json!({"message_id": A, "emoji": "👍"})),
        ("message.get", json!({"message_id": A})),
        (
            "member.permissions",
            json!({"member_id": A, "channel_id": A}),
        ),
        (
            "invite.create",
            json!({"max_uses": 0, "expires_in_s": null}),
        ),
        (
            "invite.redeem",
            json!({"invite_secret": id32, "member_public_key": key(), "registration": signed, "profile": profile}),
        ),
        ("invite.revoke", json!({"invite_id": A})),
        ("invite.list", json!({"limit": 1})),
        ("invite.uses", json!({"invite_id": A, "limit": 1})),
        ("audit.list", json!({"limit": 1, "action": "member.ban"})),
        ("audit.list", json!({"limit": 1, "actor_id": A})),
        ("audit.list", json!({"limit": 1, "target_id": A})),
        ("sync.snapshot", json!({"part": "community"})),
        (
            "sync.events",
            json!({"stream": "channel", "channel_id": A, "after": 0, "limit": 1}),
        ),
        ("sync.resume", json!({"member_after": 0, "channels": []})),
        ("sync.ack", json!({"member": 0, "channels": []})),
        (
            "membership.request",
            json!({"community_id": id32, "member_public_key": key(), "registration": signed, "profile": profile}),
        ),
        ("membership.approve", json!({"member_id": A})),
        ("membership.reject", json!({"member_id": A})),
        ("membership.suspend", json!({"member_id": A})),
        ("membership.restore", json!({"member_id": A})),
        ("membership.pending", json!({"limit": 1})),
        ("admission.policy.get", json!({})),
        ("admission.policy.update", json!({"level": {"t": "high"}})),
        ("moderation.lockdown.get", json!({})),
        (
            "moderation.lockdown.enable",
            json!({"restrictions": [{"t": "disable_links"}], "expires_in_s": 3600}),
        ),
        ("moderation.lockdown.disable", json!({})),
        (
            "report.create",
            json!({"category": {"t": "other"}, "target": {"t": "member", "c": A}, "evidence_message_ids": []}),
        ),
        ("report.list", json!({"status": "open", "limit": 1})),
        ("report.get", json!({"report_id": A})),
        ("report.review", json!({"report_id": A})),
        (
            "report.resolve",
            json!({"report_id": A, "outcome": {"t": "no_action"}}),
        ),
        (
            "attachment.upload",
            json!({"name": "cat.png", "size": 1024, "mime": "image/png", "sha3_256": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", "file": {"description": "party: sender\n", "expires_at": 1_000}}),
        ),
        ("attachment.download", json!({"attachment_id": A})),
        ("attachment.keep", json!({"attachment_id": A})),
        (
            "voice.join",
            json!({"channel_id": A, "key_package": "AQID", "self_mute": true}),
        ),
        ("voice.leave", json!({})),
        ("voice.update", json!({"self_deaf": true})),
        (
            "voice.signal",
            json!({"to": A, "voice_session": A, "data": "AQID"}),
        ),
        (
            "voice.keys",
            json!({"epoch": 1, "sender_keys": "BAUG", "keys": [{"to": A, "wrapped": "AQID"}]}),
        ),
        ("voice.keys.request", json!({"to": A})),
        (
            "voice.moderate",
            json!({"member_id": A, "server_mute": true}),
        ),
        ("signal.typing", json!({"channel_id": A})),
        ("signal.presence", json!({"status": {"t": "idle"}})),
        (
            "migration.reauth",
            json!({"member_public_key": key(), "reauth": signed}),
        ),
        ("bot.install", json!({"package": A})),
        ("bot.update", json!({"bot_id": A, "package": A})),
        ("bot.grant", json!({"bot_id": A, "permissions": "65536"})),
        ("bot.enable", json!({"bot_id": A})),
        ("bot.disable", json!({"bot_id": A})),
        ("bot.remove", json!({"bot_id": A, "delete_data": false})),
        ("bot.register", json!({"member_id": A, "name": "Relay"})),
        (
            "bot.configure",
            json!({"bot_id": A, "set": {"media_server": "http://x"}, "unset": ["k"]}),
        ),
        ("bot.list", json!({})),
        ("bot.get", json!({"bot_id": A})),
        (
            "bot.logs",
            json!({"bot_id": A, "before": "42", "limit": 100, "level": "warn"}),
        ),
        (
            "command.set",
            json!({"commands": [{"name": "ping", "description": "Ping the bot", "options": [
                {"type": 3, "name": "text", "description": "What to echo", "required": true}
            ]}]}),
        ),
        ("command.list", json!({})),
        ("command.permissions.get", json!({"bot_id": A})),
        (
            "command.permissions.update",
            json!({"bot_id": A, "command_id": A, "overrides": [
                {"kind": "role", "id": "AAAAAAAAAAAAAAAAAAAAAA", "allow": false},
                {"kind": "member", "id": A, "allow": true},
                {"kind": "channel", "id": A, "allow": true}
            ]}),
        ),
        (
            "interaction.create",
            json!({"type": 2, "data": {"command_id": A, "options": [{"name": "text", "type": 3, "value": "hi"}]}}),
        ),
        (
            "interaction.respond",
            json!({"interaction_id": A, "type": 4, "data": {"content": "pong", "flags": 64}}),
        ),
        (
            "interaction.followup",
            json!({"interaction_id": A, "content": "more"}),
        ),
        (
            "interaction.original.edit",
            json!({"interaction_id": A, "content": "edited"}),
        ),
        ("interaction.original.delete", json!({"interaction_id": A})),
        ("dm.open", json!({"member_id": A})),
        ("dm.close", json!({"channel_id": A})),
        ("dm.list", json!({})),
        ("member.settings.get", json!({})),
        ("member.settings.update", json!({"dms_from_bots": false})),
        (
            "dm.request.send",
            json!({"member_id": A, "note": "Hi from the meetup", "kem_pk": bytes(DM_KEM_PUBLIC_LEN), "sig": bytes(SIGNATURE_LEN)}),
        ),
        (
            "dm.request.accept",
            json!({"request_id": A, "sealed_link": bytes(DM_SEALED_OVERHEAD + 40)}),
        ),
        (
            "dm.request.decline",
            json!({"request_id": A, "block": true}),
        ),
        ("dm.request.cancel", json!({"request_id": A})),
        ("dm.request.list", json!({})),
        ("dm.block.list", json!({})),
        ("dm.block.remove", json!({"member_id": A})),
        (
            "member.status.set",
            json!({"text": "Away for lunch", "emoji": "🍔", "expires_at": 1_000}),
        ),
        ("presence.list", json!({})),
        (
            "presence.list",
            json!({"after": A, "limit": 200, "members": true}),
        ),
        ("member.get_many", json!({"member_ids": [A]})),
        (
            "member.avatar.upload",
            json!({"sha3_256": id32, "size": 3, "offset": 0, "data": "AQID"}),
        ),
        (
            "member.avatar.set",
            json!({"image": {"mime": "image/png", "sha3_256": id32, "width": 64, "height": 64, "animated": false}}),
        ),
        ("member.avatar.reset", json!({"member_id": A})),
        (
            "member.banner.upload",
            json!({"sha3_256": id32, "size": 3, "offset": 0, "data": "AQID"}),
        ),
        (
            "member.profile.set",
            json!({"bio": "Maps and *tea*.", "banner": {"mime": "image/webp", "sha3_256": id32, "width": 1500, "height": 500, "animated": false}, "banner_focus": 30}),
        ),
        ("member.profile.set", json!({"bio": null})),
        ("member.profile.set", json!({"banner_focus": 140})),
        ("community.update", json!({"banner_focus": null})),
        ("member.profile.reset", json!({"member_id": A, "bio": true})),
        (
            "community.picture.upload",
            json!({"slot": "banner", "sha3_256": id32, "size": 3, "offset": 0, "data": "AQID"}),
        ),
        (
            "community.update",
            json!({"icon": {"mime": "image/png", "sha3_256": id32, "width": 128, "height": 128, "animated": false}, "banner": null}),
        ),
        (
            "expression.upload",
            json!({"sha3_256": id32, "size": 3, "offset": 0, "data": "AQID"}),
        ),
        (
            "expression.create",
            json!({"kind": {"t": "emoji"}, "name": "wave", "sha3_256": id32, "mime": "image/png"}),
        ),
        (
            "expression.update",
            json!({"expression_id": A, "name": "hello"}),
        ),
        ("expression.delete", json!({"expression_id": A})),
        ("expression.fetch", json!({"hashes": [id32]})),
        ("automod.rules.list", json!({})),
        (
            "automod.rules.create",
            json!({"name": "spam", "trigger": {"t": "keyword", "keywords": ["free*"]}, "actions": [{"t": "block"}]}),
        ),
        (
            "automod.rules.update",
            json!({"rule_id": A, "enabled": false}),
        ),
        ("automod.rules.delete", json!({"rule_id": A})),
        (
            "e2ee.key_packages.publish",
            json!({"key_packages": ["AQID", "BAUG"], "last_resort": "BwgJ"}),
        ),
        (
            "e2ee.group.create",
            json!({"group_info": "AQID", "tree": "BAUG"}),
        ),
        ("e2ee.group.get", json!({"tree_offset": 65536, "epoch": 3})),
        ("e2ee.roster.get", json!({})),
        (
            "e2ee.commit",
            json!({"epoch": 3, "commit": "AQID", "group_info": "BAUG", "welcome": "BwgJ"}),
        ),
    ]
}

#[test]
fn every_command_has_a_valid_sample_that_round_trips() {
    let samples = samples();
    let names: BTreeSet<&str> = samples.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, Command::NAMES.iter().copied().collect());
    for (name, body) in samples {
        let command =
            Command::parse(name, &body.to_string()).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(command.name(), name);
        let again = reserialize(&command).to_string();
        assert_eq!(
            Command::parse(name, &again).unwrap(),
            command,
            "{name}: {again}"
        );
    }
}

/// Re-serializes a command body through its own `Serialize`.
fn reserialize(command: &Command) -> Value {
    macro_rules! each {
        ($($v:ident),*) => {
            match command { $(Command::$v(b) => serde_json::to_value(b).unwrap(),)* }
        };
    }
    each!(
        SessionHello,
        CommunityCreate,
        CommunityGet,
        CommunityIconGet,
        CommunityRotations,
        CommunityUpdate,
        CommunityDescriptorPublish,
        CommunityLeave,
        ChannelCreate,
        ChannelUpdate,
        ChannelDelete,
        ChannelReorder,
        ChannelPermissionsUpdate,
        MemberList,
        MemberGet,
        MemberGetMany,
        MemberUpdate,
        MemberRolesUpdate,
        MemberKick,
        MemberBan,
        MemberUnban,
        MemberBans,
        MemberTimeout,
        RoleCreate,
        RoleUpdate,
        RoleDelete,
        RoleReorder,
        MessageSend,
        MessageEdit,
        MessageDelete,
        MessageBulkDelete,
        MessageHistory,
        MessageSearch,
        MessagePin,
        MessageUnpin,
        ChannelPins,
        ReactionAdd,
        ReactionRemove,
        ReactionList,
        ReactionClear,
        MessageGet,
        MemberPermissions,
        InviteCreate,
        InviteRedeem,
        InviteRevoke,
        InviteList,
        InviteUses,
        AuditList,
        SyncSnapshot,
        SyncEvents,
        SyncResume,
        SyncAck,
        MembershipRequest,
        MembershipApprove,
        MembershipReject,
        MembershipSuspend,
        MembershipRestore,
        MembershipPending,
        AdmissionPolicyGet,
        AdmissionPolicyUpdate,
        LockdownGet,
        LockdownEnable,
        LockdownDisable,
        ReportCreate,
        ReportList,
        ReportGet,
        ReportReview,
        ReportResolve,
        SignalTyping,
        SignalPresence,
        AttachmentUpload,
        AttachmentDownload,
        AttachmentKeep,
        VoiceJoin,
        VoiceLeave,
        VoiceUpdate,
        VoiceSignal,
        VoiceKeys,
        VoiceKeysRequest,
        VoiceModerate,
        MigrationReauth,
        BotInstall,
        BotUpdate,
        BotGrant,
        BotEnable,
        BotDisable,
        BotRemove,
        BotRegister,
        BotConfigure,
        BotList,
        BotGet,
        BotLogs,
        CommandSet,
        CommandList,
        CommandPermissionsGet,
        CommandPermissionsUpdate,
        InteractionCreate,
        InteractionRespond,
        InteractionFollowup,
        InteractionOriginalEdit,
        InteractionOriginalDelete,
        DmOpen,
        DmClose,
        DmList,
        MemberSettingsGet,
        MemberSettingsUpdate,
        DmRequestSend,
        DmRequestAccept,
        DmRequestDecline,
        DmRequestCancel,
        DmRequestList,
        DmBlockList,
        DmBlockRemove,
        MemberStatusSet,
        MemberAvatarUpload,
        MemberAvatarSet,
        MemberAvatarReset,
        MemberBannerUpload,
        MemberProfileSet,
        MemberProfileReset,
        CommunityPictureUpload,
        PresenceList,
        ExpressionUpload,
        ExpressionCreate,
        ExpressionUpdate,
        ExpressionDelete,
        ExpressionFetch,
        AutomodRulesList,
        AutomodRulesCreate,
        AutomodRulesUpdate,
        AutomodRulesDelete,
        E2eeKeyPackagesPublish,
        E2eeGroupCreate,
        E2eeGroupGet,
        E2eeRosterGet,
        E2eeCommit
    )
}

#[test]
fn unknown_fields_are_ignored_everywhere() {
    for (name, mut body) in samples() {
        body["x_future_field"] = json!({"nested": [1, 2, 3]});
        body["author_id"] = json!(A);
        body["timestamp"] = json!(1);
        body["sequence"] = json!(9);
        Command::parse(name, &body.to_string()).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    }
}

#[test]
fn profiles_refuse_bad_bios_banners_and_empty_bodies() {
    let field = |name: &str, body: Value| {
        Command::parse(name, &body.to_string())
            .unwrap_err()
            .field()
            .map(str::to_owned)
    };
    let id32 = b64::encode(&[7u8; 32]);
    let banner = |w: u32, h: u32| json!({"mime": "image/png", "sha3_256": id32, "width": w, "height": h, "animated": false});
    assert_eq!(field("member.profile.set", json!({})), Some("body".into()));
    assert_eq!(
        field("member.profile.set", json!({"bio": " padded "})),
        Some("bio".into())
    );
    assert_eq!(
        field("member.profile.set", json!({"bio": "x".repeat(191)})),
        Some("bio".into())
    );
    assert_eq!(
        field("member.profile.set", json!({"banner": banner(900, 900)})),
        Some("height".into())
    );
    assert_eq!(
        field("member.profile.set", json!({"banner": banner(1800, 600)})),
        Some("width".into())
    );
    assert_eq!(
        field("member.profile.reset", json!({"member_id": A})),
        Some("body".into())
    );
    assert_eq!(
        field("community.update", json!({"icon": banner(256, 128)})),
        Some("height".into())
    );
    assert_eq!(
        field(
            "community.picture.upload",
            json!({"slot": "icon", "sha3_256": id32, "size": 2_000_000, "offset": 0, "data": "AQID"})
        ),
        Some("size".into())
    );
}

#[test]
fn shareable_options_drop_attachments_and_focus() {
    use zaun_community_protocol::command::object::OptionValue;
    let given: Vec<OptionValue> = serde_json::from_value(json!([
        {"name": "queue", "type": 1, "options": [
            {"name": "song", "type": 3, "value": "lofi", "focused": true},
            {"name": "file", "type": 11, "value": A}
        ]},
        {"name": "cover", "type": 11, "value": A}
    ]))
    .unwrap();
    let shared = serde_json::to_value(OptionValue::shareable(&given)).unwrap();
    assert_eq!(
        shared,
        json!([{"name": "queue", "type": 1, "options": [
            {"name": "song", "type": 3, "value": "lofi"}
        ]}])
    );
}

#[test]
fn dm_requests_refuse_bad_keys_notes_and_links() {
    let send = |kem: usize, sig: usize, note: &str| {
        let body = json!({"member_id": A, "note": note, "kem_pk": bytes(kem), "sig": bytes(sig)});
        Command::parse("dm.request.send", &body.to_string())
    };
    assert!(send(DM_KEM_PUBLIC_LEN, SIGNATURE_LEN, "hi").is_ok());
    assert!(send(DM_KEM_PUBLIC_LEN - 1, SIGNATURE_LEN, "hi").is_err());
    assert!(send(DM_KEM_PUBLIC_LEN, SIGNATURE_LEN + 1, "hi").is_err());
    assert!(send(DM_KEM_PUBLIC_LEN, SIGNATURE_LEN, "").is_err());
    assert!(send(DM_KEM_PUBLIC_LEN, SIGNATURE_LEN, &"a".repeat(191)).is_err());
    let accept = |n: usize| {
        let body = json!({"request_id": A, "sealed_link": bytes(n)});
        Command::parse("dm.request.accept", &body.to_string())
    };
    assert!(accept(DM_SEALED_OVERHEAD).is_err());
    assert!(accept(DM_SEALED_OVERHEAD + 1).is_ok());
    assert!(accept(DM_SEALED_OVERHEAD + 4_097).is_err());
}
