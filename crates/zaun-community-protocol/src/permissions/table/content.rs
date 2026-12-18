//! Rows for channel, message, pin, reaction, invitation, audit, sync and signal commands.

use crate::bits::Permissions as P;

use crate::permissions::requirement::{Access, Requirement as R, Scope};

const VIEW: P = P::VIEW_CHANNEL;
const READ: P = P::VIEW_CHANNEL.union(P::READ_MESSAGE_HISTORY);
const MEMBER: R = R::access(Access::Member);

const fn co(p: P) -> R {
    R::bits(Scope::Community, p)
}

const fn ch(p: P) -> R {
    R::bits(Scope::Channel, p)
}

/// Specification §8.2, §8.5, §8.6, §8.8 and §10.5.
pub(super) const ROWS: &[(&str, R)] = &[
    // permissions §4.4: with a parent, also MANAGE_CHANNELS in the parent.
    ("channel.create", co(P::MANAGE_CHANNELS)),
    // The specification adds VIEW_CHANNEL explicitly; step 6 implies it anyway.
    ("channel.update", ch(VIEW.union(P::MANAGE_CHANNELS))),
    ("channel.delete", ch(VIEW.union(P::MANAGE_CHANNELS))),
    // Checked in every channel whose position or parent changes; the engine also requires
    // VIEW_CHANNEL in every listed channel (specification §8.2).
    ("channel.reorder", ch(VIEW.union(P::MANAGE_CHANNELS))),
    (
        "channel.permissions.update",
        ch(VIEW.union(P::MANAGE_ROLES)),
    ),
    (
        "message.send",
        R {
            conditional: P::ATTACH_FILES.union(P::EMBED_LINKS),
            not_timed_out: true,
            not_waiting: true,
            ..ch(VIEW.union(P::SEND_MESSAGES))
        },
    ),
    // EMBED_LINKS (which needs SEND_MESSAGES, permissions §3 step 6) when the edit sets
    // embeds; removing them needs no bit.
    (
        "message.edit",
        R {
            conditional: P::SEND_MESSAGES.union(P::EMBED_LINKS),
            not_timed_out: true,
            ..ch(VIEW)
        },
    ),
    // SPEC: permissions.md §4.5 also forbids deleting one's own message while timed out;
    // the specification is silent, so the check stays.
    (
        "message.delete",
        R {
            others: Some(VIEW.union(P::MANAGE_MESSAGES)),
            not_timed_out: true,
            ..ch(VIEW)
        },
    ),
    // Others' messages or one's own alike; H1 against each author is the engine's.
    (
        "message.bulk_delete",
        R {
            not_timed_out: true,
            ..ch(VIEW.union(P::MANAGE_MESSAGES))
        },
    ),
    ("message.history", ch(READ)),
    // Only a message `message.history` would show now (§10.6).
    ("message.get", ch(READ)),
    // The engine also requires that the member may read the message under the history
    // rules (§10.6); a timeout removes the bit (permissions §3.3 7a).
    ("message.pin", ch(VIEW.union(P::PIN_MESSAGES))),
    ("message.unpin", ch(VIEW.union(P::PIN_MESSAGES))),
    // Each pinned message is shown only if `message.history` would show it.
    ("channel.pins", ch(READ)),
    // Each channel searched needs READ in it; the handler leaves out the others (§8.5).
    ("message.search", MEMBER),
    (
        "reaction.add",
        R {
            conditional: P::ADD_REACTIONS,
            not_timed_out: true,
            not_waiting: true,
            ..ch(READ)
        },
    ),
    (
        "reaction.remove",
        R {
            others: Some(VIEW.union(P::MANAGE_MESSAGES)),
            ..ch(VIEW)
        },
    ),
    // The message must be readable under the history rules (§10.6).
    ("reaction.list", ch(READ)),
    // Every member's reactions at once: as removing others' (no H1: the message's, not a
    // member's), and the message must be readable under the history rules. A timeout removes
    // the bit (permissions §3.3 7a).
    ("reaction.clear", ch(VIEW.union(P::MANAGE_MESSAGES))),
    (
        "attachment.upload",
        R {
            // `KEEP_FILES` for `keep: true`, except a hosted bot's upload (§8.5).
            conditional: P::KEEP_FILES,
            not_timed_out: true,
            not_waiting: true,
            ..ch(VIEW.union(P::SEND_MESSAGES).union(P::ATTACH_FILES))
        },
    ),
    // The engine also requires that the member may read the attachment's message (§10.6).
    ("attachment.download", ch(READ)),
    // As a download, plus `KEEP_FILES` in the channel (§8.5).
    ("attachment.keep", ch(READ.union(P::KEEP_FILES))),
    (
        "invite.create",
        R {
            scope: Scope::ChannelIfGiven,
            conditional: P::APPROVE_MEMBERS,
            not_waiting: true,
            ..co(P::CREATE_INVITE)
        },
    ),
    ("invite.redeem", R::access(Access::Unbound)),
    // A member of the imported community proving its key at the new host (migration.md).
    ("migration.reauth", R::access(Access::Unbound)),
    // One's own invitation: its creator, no bit (specification §8.6).
    (
        "invite.revoke",
        R {
            others: Some(P::MANAGE_INVITES),
            ..MEMBER
        },
    ),
    ("invite.list", MEMBER),
    ("invite.uses", co(P::MANAGE_INVITES)),
    ("audit.list", co(P::VIEW_AUDIT_LOG)),
    ("sync.snapshot", MEMBER),
    // A channel stream needs the conditional bits in that channel; the member stream none.
    (
        "sync.events",
        R {
            scope: Scope::ChannelIfGiven,
            conditional: READ,
            ..MEMBER
        },
    ),
    ("sync.resume", MEMBER),
    ("sync.ack", R::access(Access::Bound)),
    // Voice (specification §8.12). The engine also enforces `user_limit`, `mesh_max` and the
    // one-channel-per-member rule.
    (
        "voice.join",
        R {
            not_timed_out: true,
            not_waiting: true,
            ..ch(VIEW.union(P::CONNECT))
        },
    ),
    // Leaving and one's own mute never need a bit.
    ("voice.leave", MEMBER),
    ("voice.update", MEMBER),
    // Relayed only between participants of the same channel (checked by the engine).
    ("voice.signal", MEMBER),
    ("voice.keys", MEMBER),
    ("voice.keys.request", MEMBER),
    // Encrypted channels (specification §8.18). Group maintenance needs only VIEW_CHANNEL: a
    // timed-out or newly admitted member still adds and removes key holders. The engine
    // also requires the sender to be in the group for `e2ee.commit`.
    ("e2ee.key_packages.publish", MEMBER),
    ("e2ee.group.create", ch(VIEW)),
    ("e2ee.group.get", ch(VIEW)),
    ("e2ee.roster.get", ch(VIEW)),
    ("e2ee.commit", ch(VIEW)),
    // Evaluated in the target's voice channel (and `move_to`); the engine passes the bits the
    // body needs: MUTE_MEMBERS, DEAFEN_MEMBERS, MOVE_MEMBERS (move and disconnect). H1, H2.
    (
        "voice.moderate",
        R {
            scope: Scope::ChannelIfGiven,
            conditional: P::MUTE_MEMBERS
                .union(P::DEAFEN_MEMBERS)
                .union(P::MOVE_MEMBERS),
            ..ch(VIEW)
        },
    ),
    ("signal.typing", ch(VIEW.union(P::SEND_MESSAGES))),
    ("signal.presence", MEMBER),
    // §10.5: one's own custom status, and the current presences.
    ("member.status.set", MEMBER),
    ("presence.list", MEMBER),
    // Bots (specification §8.13): `MANAGE_BOTS`, which only the owner hands out (H6). The
    // engine adds the hierarchy over the bot's member, H3 on granted bits, and keeps the
    // owner-granted capabilities (`Capabilities::owner_granted`) the owner's.
    ("bot.install", co(P::MANAGE_BOTS)),
    ("bot.update", co(P::MANAGE_BOTS)),
    ("bot.grant", co(P::MANAGE_BOTS)),
    ("bot.enable", co(P::MANAGE_BOTS)),
    ("bot.disable", co(P::MANAGE_BOTS)),
    ("bot.remove", co(P::MANAGE_BOTS)),
    ("bot.register", co(P::MANAGE_BOTS)),
    ("bot.configure", co(P::MANAGE_BOTS)),
    // A bot may log message content it saw: its logs are the owner's alone too.
    ("bot.logs", R::access(Access::Owner)),
    ("bot.list", MEMBER),
    ("bot.get", MEMBER),
    // §8.14. The bot side is checked by the engine (the actor must be a bot, and the
    // interaction its own); a response needs no SEND_MESSAGES.
    ("command.set", MEMBER),
    ("command.list", MEMBER),
    // MANAGE_COMMUNITY, plus MANAGE_ROLES for role overrides (the engine passes it).
    ("command.permissions.get", co(P::MANAGE_COMMUNITY)),
    (
        "command.permissions.update",
        R {
            conditional: P::MANAGE_ROLES,
            ..co(P::MANAGE_COMMUNITY)
        },
    ),
    (
        "interaction.create",
        ch(VIEW.union(P::USE_APPLICATION_COMMANDS)),
    ),
    ("interaction.respond", MEMBER),
    ("interaction.followup", MEMBER),
    ("interaction.original.edit", MEMBER),
    ("interaction.original.delete", MEMBER),
    // Direct messages (§8.15): the engine checks the pair, the bot's `dms` capability and the
    // member's setting; inside a DM the resolver gives both participants a fixed set.
    ("dm.open", MEMBER),
    ("dm.close", MEMBER),
    ("dm.list", MEMBER),
    ("member.settings.get", MEMBER),
    ("member.settings.update", MEMBER),
    // Direct-message requests between members (§8.15.1): the engine checks the pair, the
    // recipient's setting and blocks, and the limits.
    ("dm.request.send", MEMBER),
    ("dm.request.accept", MEMBER),
    ("dm.request.decline", MEMBER),
    ("dm.request.cancel", MEMBER),
    ("dm.request.list", MEMBER),
    ("dm.block.list", MEMBER),
    ("dm.block.remove", MEMBER),
];
