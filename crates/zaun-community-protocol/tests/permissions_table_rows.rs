//! The bits of every command-table row, restated from permissions.md §6 and specification §8.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;

use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::permissions::{Scope, TABLE, required};

const V: P = P::VIEW_CHANNEL;
const VR: P = P::VIEW_CHANNEL.union(P::READ_MESSAGE_HISTORY);
const VM: P = P::VIEW_CHANNEL.union(P::MANAGE_MESSAGES);

/// `(command, scope, all, others)` for every row that names a bit.
fn rows() -> Vec<(&'static str, Scope, P, Option<P>)> {
    use Scope::{Channel as Ch, ChannelIfGiven as Cg, Community as Co};
    let mut out = vec![
        ("community.update", Co, P::MANAGE_COMMUNITY, None),
        ("channel.create", Co, P::MANAGE_CHANNELS, None),
        ("channel.update", Ch, V | P::MANAGE_CHANNELS, None),
        ("channel.delete", Ch, V | P::MANAGE_CHANNELS, None),
        ("channel.reorder", Ch, V | P::MANAGE_CHANNELS, None),
        ("channel.permissions.update", Ch, V | P::MANAGE_ROLES, None),
        (
            "member.update",
            Co,
            P::CHANGE_NICKNAME,
            Some(P::MANAGE_NICKNAMES),
        ),
        ("member.roles.update", Co, P::MANAGE_ROLES, None),
        ("member.kick", Co, P::KICK_MEMBERS, None),
        ("member.ban", Co, P::BAN_MEMBERS, None),
        ("member.unban", Co, P::BAN_MEMBERS, None),
        ("member.bans", Co, P::BAN_MEMBERS, None),
        ("member.timeout", Co, P::TIMEOUT_MEMBERS, None),
        ("message.send", Ch, V | P::SEND_MESSAGES, None),
        ("message.edit", Ch, V, None),
        ("message.delete", Ch, V, Some(VM)),
        ("message.bulk_delete", Ch, VM, None),
        ("message.history", Ch, VR, None),
        ("message.pin", Ch, V | P::PIN_MESSAGES, None),
        ("message.unpin", Ch, V | P::PIN_MESSAGES, None),
        ("channel.pins", Ch, VR, None),
        ("reaction.add", Ch, VR, None),
        ("reaction.remove", Ch, V, Some(VM)),
        ("reaction.list", Ch, VR, None),
        ("reaction.clear", Ch, VM, None),
        ("message.get", Ch, VR, None),
        ("invite.create", Cg, P::CREATE_INVITE, None),
        ("invite.revoke", Co, P::empty(), Some(P::MANAGE_INVITES)),
        ("invite.uses", Co, P::MANAGE_INVITES, None),
        ("audit.list", Co, P::VIEW_AUDIT_LOG, None),
        ("membership.approve", Co, P::APPROVE_MEMBERS, None),
        ("membership.reject", Co, P::APPROVE_MEMBERS, None),
        ("membership.pending", Co, P::APPROVE_MEMBERS, None),
        ("membership.suspend", Co, P::KICK_MEMBERS, None),
        ("membership.restore", Co, P::KICK_MEMBERS, None),
        ("admission.policy.update", Co, P::MANAGE_SAFETY, None),
        ("moderation.lockdown.enable", Co, P::MANAGE_SAFETY, None),
        ("moderation.lockdown.disable", Co, P::MANAGE_SAFETY, None),
        ("report.list", Co, P::MANAGE_REPORTS, None),
        ("report.get", Co, P::empty(), Some(P::MANAGE_REPORTS)),
        ("report.review", Co, P::MANAGE_REPORTS, None),
        ("report.resolve", Co, P::MANAGE_REPORTS, None),
        ("signal.typing", Ch, V | P::SEND_MESSAGES, None),
        (
            "attachment.upload",
            Ch,
            V | P::SEND_MESSAGES | P::ATTACH_FILES,
            None,
        ),
        ("attachment.download", Ch, VR, None),
        ("attachment.keep", Ch, VR | P::KEEP_FILES, None),
        ("voice.join", Ch, V | P::CONNECT, None),
        ("voice.moderate", Cg, V, None),
        (
            "interaction.create",
            Ch,
            V | P::USE_APPLICATION_COMMANDS,
            None,
        ),
        // MANAGE_COMMUNITY; MANAGE_ROLES besides for role overrides (conditional).
        ("command.permissions.get", Co, P::MANAGE_COMMUNITY, None),
        ("command.permissions.update", Co, P::MANAGE_COMMUNITY, None),
    ];
    for verb in ["create", "update", "delete", "reorder"] {
        let name: &'static str = Box::leak(format!("role.{verb}").into_boxed_str());
        out.push((name, Co, P::MANAGE_ROLES, None));
    }
    // Custom emoji and stickers (§8.16): managing them, never fetching their images.
    for verb in ["upload", "create", "update", "delete"] {
        let name: &'static str = Box::leak(format!("expression.{verb}").into_boxed_str());
        out.push((name, Co, P::MANAGE_EMOJIS, None));
    }
    // Avatars (§8.3): one's own with the nickname bit, another's with the moderator's.
    out.push(("member.avatar.upload", Co, P::CHANGE_NICKNAME, None));
    out.push(("member.avatar.set", Co, P::CHANGE_NICKNAME, None));
    out.push(("member.avatar.reset", Co, P::MANAGE_NICKNAMES, None));
    // Bios and banners (§8.3 "Profiles") as avatars; community pictures as `community.update`.
    out.push(("member.banner.upload", Co, P::CHANGE_NICKNAME, None));
    out.push(("member.profile.set", Co, P::CHANGE_NICKNAME, None));
    out.push(("member.profile.reset", Co, P::MANAGE_NICKNAMES, None));
    out.push(("community.picture.upload", Co, P::MANAGE_COMMUNITY, None));
    // Bots (§8.13): MANAGE_BOTS, which only the owner grants; `bot.logs` stays the owner's.
    for verb in [
        "install",
        "update",
        "grant",
        "enable",
        "disable",
        "remove",
        "register",
        "configure",
    ] {
        let name: &'static str = Box::leak(format!("bot.{verb}").into_boxed_str());
        out.push((name, Co, P::MANAGE_BOTS, None));
    }
    // AutoMod (§8.17): MANAGE_COMMUNITY.
    for verb in ["create", "update", "delete", "list"] {
        let name: &'static str = Box::leak(format!("automod.rules.{verb}").into_boxed_str());
        out.push((name, Co, P::MANAGE_COMMUNITY, None));
    }
    // Encrypted channels (§8.18): VIEW_CHANNEL.
    for name in [
        "e2ee.group.create",
        "e2ee.group.get",
        "e2ee.roster.get",
        "e2ee.commit",
    ] {
        out.push((name, Ch, P::VIEW_CHANNEL, None));
    }
    out
}

#[test]
fn every_bit_bearing_row_matches_the_documents() {
    let rows = rows();
    for (name, scope, all, others) in &rows {
        let r = required(name).unwrap_or_else(|| panic!("{name} missing"));
        assert_eq!(
            (r.scope, r.all, r.others),
            (*scope, *all, *others),
            "{name}"
        );
    }
    let listed: BTreeSet<_> = rows.iter().map(|(n, ..)| *n).collect();
    for (name, r) in TABLE.iter().filter(|(n, _)| !listed.contains(n)) {
        assert!(r.all.is_empty() && r.others.is_none(), "{name} names bits");
    }
}

#[test]
fn flags_and_conditional_bits() {
    let flagged = |f: fn(&zaun_community_protocol::permissions::Requirement) -> bool| {
        TABLE
            .iter()
            .filter(|(_, r)| f(r))
            .map(|(n, _)| *n)
            .collect::<BTreeSet<_>>()
    };
    let timed = BTreeSet::from([
        "message.send",
        "message.edit",
        "message.delete",
        "message.bulk_delete",
        "reaction.add",
        "attachment.upload",
        "voice.join",
    ]);
    assert_eq!(flagged(|r| r.not_timed_out), timed);
    let waiting = BTreeSet::from([
        "message.send",
        "reaction.add",
        "invite.create",
        "attachment.upload",
        "voice.join",
    ]);
    assert_eq!(flagged(|r| r.not_waiting), waiting);
    let cond = |n: &str| required(n).unwrap().conditional;
    assert_eq!(cond("message.send"), P::ATTACH_FILES | P::EMBED_LINKS);
    assert_eq!(cond("message.edit"), P::SEND_MESSAGES | P::EMBED_LINKS);
    assert_eq!(cond("reaction.add"), P::ADD_REACTIONS);
    assert_eq!(cond("attachment.upload"), P::KEEP_FILES);
    assert_eq!(cond("invite.create"), P::APPROVE_MEMBERS);
    assert_eq!(cond("sync.events"), VR);
    assert_eq!(cond("admission.policy.get"), P::MANAGE_SAFETY);
    assert_eq!(cond("moderation.lockdown.get"), P::MANAGE_SAFETY);
    assert_eq!(cond("command.permissions.update"), P::MANAGE_ROLES);
    assert_eq!(
        cond("voice.moderate"),
        P::MUTE_MEMBERS | P::DEAFEN_MEMBERS | P::MOVE_MEMBERS
    );
}
