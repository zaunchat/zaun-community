//! Which events a bot gets (specification §8.13 "Events"): a manifest's `events` names wire
//! event types, groups of them, or `*`; some groups also need a capability.

use super::Capabilities;

/// The groups a manifest may name, with their event types.
pub const GROUPS: &[(&str, &[&str])] = &[
    (
        "messages",
        &[
            "message.created",
            "message.updated",
            "message.deleted",
            "messages.bulk_deleted",
        ],
    ),
    ("reactions", &["reaction.added", "reaction.removed"]),
    (
        "members",
        &[
            "member.joined",
            "member.updated",
            "member.left",
            "member.removed",
            "member.roles_updated",
            "member.timed_out",
            "member.banned",
            "member.unbanned",
        ],
    ),
    (
        "channels",
        &[
            "channel.created",
            "channel.updated",
            "channel.deleted",
            "channel.reordered",
            "channel.pins_updated",
        ],
    ),
    (
        "roles",
        &[
            "role.created",
            "role.updated",
            "role.deleted",
            "role.reordered",
        ],
    ),
    ("typing", &["signal.typing"]),
    ("presence", &["signal.presence"]),
    ("community", &["community.updated"]),
    ("commands", &["command.updated"]),
    ("dms", &["dm.created", "dm.closed"]),
    ("voice", &["voice.joined", "voice.updated", "voice.left"]),
    ("invites", &["invite.created", "invite.used"]),
    // In the channel a rule alerts in (or the community's, for rule changes); a bot without
    // `message_content` gets an alert's `matched` emptied.
    ("automod", &["automod.alert", "automod.rules_updated"]),
];

/// The group an event type belongs to, if any.
#[must_use]
pub fn group_of(kind: &str) -> Option<&'static str> {
    GROUPS
        .iter()
        .find(|(_, kinds)| kinds.contains(&kind))
        .map(|(g, _)| *g)
}

/// Whether the capabilities allow events of `kind`: member and invitation events need
/// `members`, presence needs `presence`, DM events need `dms`; everything else is visible to
/// any member anyway.
#[must_use]
pub fn allowed(caps: &Capabilities, kind: &str) -> bool {
    match group_of(kind) {
        Some("members" | "invites") => caps.members,
        Some("presence") => caps.presence,
        Some("dms") => caps.dms,
        _ => true,
    }
}

/// Message deletions, which a bot that reads message content always gets.
pub const DELETIONS: &[&str] = &["message.deleted", "messages.bulk_deleted"];

/// Whether a bot subscribed to `events` (and holding `caps`) gets events of `kind`. A bot
/// holding `message_content` may keep what it read (in its storage, say), so it gets every
/// deletion whatever it subscribed to, the retention sweep's included, and can drop it too.
#[must_use]
pub fn wants(events: &[String], caps: &Capabilities, kind: &str) -> bool {
    if caps.message_content && DELETIONS.contains(&kind) {
        return true;
    }
    let named = events
        .iter()
        .any(|e| e == "*" || e == kind || group_of(kind).is_some_and(|g| g == e));
    named && allowed(caps, kind)
}

/// Whether `name` is something a manifest's `events` may list.
#[must_use]
pub fn known(name: &str) -> bool {
    name == "*"
        || GROUPS
            .iter()
            .any(|(g, kinds)| *g == name || kinds.contains(&name))
        || crate::event::Event::NAMES.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_and_capabilities() {
        let caps = Capabilities::default();
        let ev = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(wants(&ev(&["messages"]), &caps, "message.deleted"));
        assert!(wants(&ev(&["channels"]), &caps, "channel.pins_updated"));
        assert!(wants(&ev(&["message.created"]), &caps, "message.created"));
        assert!(!wants(&ev(&["message.created"]), &caps, "message.updated"));
        assert!(!wants(&ev(&["*"]), &caps, "member.joined"));
        let members = Capabilities {
            members: true,
            ..Capabilities::default()
        };
        assert!(wants(&ev(&["*"]), &members, "member.joined"));
        assert!(!wants(&ev(&["typing"]), &caps, "signal.presence"));
        assert!(known("typing") && known("signal.typing") && !known("nope"));
        // Voice states need nothing beyond the subscription; bans and invitations `members`.
        assert!(wants(&ev(&["voice"]), &caps, "voice.joined"));
        assert!(wants(&ev(&["*"]), &caps, "voice.left"));
        for kind in [
            "member.banned",
            "member.unbanned",
            "invite.created",
            "invite.used",
        ] {
            assert!(!wants(&ev(&["*"]), &caps, kind));
            assert!(wants(&ev(&["*"]), &members, kind));
        }
        assert!(wants(&ev(&["invites"]), &members, "invite.used"));
        assert!(known("invites") && known("voice") && known("member.banned"));
        // AutoMod needs no capability.
        for kind in ["automod.alert", "automod.rules_updated"] {
            assert_eq!(group_of(kind), Some("automod"));
            assert!(wants(&ev(&["automod"]), &caps, kind));
            assert!(wants(&ev(&["*"]), &caps, kind));
        }
        assert!(!wants(&ev(&["messages"]), &caps, "automod.alert"));
        assert!(known("automod"));
    }

    #[test]
    fn a_bot_that_reads_content_always_hears_of_deletions() {
        let ev = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let reader = Capabilities {
            message_content: true,
            ..Capabilities::default()
        };
        for kind in DELETIONS {
            assert!(wants(&ev(&["message.created"]), &reader, kind));
            assert!(wants(&[], &reader, kind));
            assert!(!wants(&[], &Capabilities::default(), kind));
        }
        assert!(!wants(&[], &reader, "message.created"));
    }
}
