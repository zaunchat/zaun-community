//! Per-command permission overrides (specification §8.14 "Command permissions"), in Discord's
//! model: `{kind: "role" | "member" | "channel", id, allow}`.

use crate::prelude::*;

use std::collections::BTreeSet;

use crate::ids::CommandId;
use crate::limits::COMMAND_OVERRIDES_MAX;

/// What an override names: a role ([`RoleId::EVERYONE`] for everyone), a member, or a channel
/// ([`ChannelId::ALL`] for every channel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CommandTarget {
    /// A role.
    Role(RoleId),
    /// A member.
    Member(MemberId),
    /// A channel.
    Channel(ChannelId),
}

/// One override: whether `target` may (or, for a channel, whether members may in it) use the
/// command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawOverride", into = "RawOverride")]
pub struct CommandOverride {
    /// Whom or where it applies to.
    pub target: CommandTarget,
    /// Allow (`true`) or deny (`false`).
    pub allow: bool,
}

/// `kind` on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Role,
    Member,
    Channel,
}

#[derive(Serialize, Deserialize)]
struct RawOverride {
    kind: Kind,
    id: String,
    allow: bool,
}

impl TryFrom<RawOverride> for CommandOverride {
    type Error = String;
    fn try_from(r: RawOverride) -> Result<Self, String> {
        let bad = |e| format!("id: {e}");
        let target = match r.kind {
            Kind::Role => CommandTarget::Role(RoleId::from_b64(&r.id).map_err(bad)?),
            Kind::Member => CommandTarget::Member(MemberId::from_b64(&r.id).map_err(bad)?),
            Kind::Channel => CommandTarget::Channel(ChannelId::from_b64(&r.id).map_err(bad)?),
        };
        Ok(Self {
            target,
            allow: r.allow,
        })
    }
}

impl From<CommandOverride> for RawOverride {
    fn from(o: CommandOverride) -> Self {
        let (kind, id) = match o.target {
            CommandTarget::Role(id) => (Kind::Role, id.to_b64()),
            CommandTarget::Member(id) => (Kind::Member, id.to_b64()),
            CommandTarget::Channel(id) => (Kind::Channel, id.to_b64()),
        };
        Self {
            kind,
            id,
            allow: o.allow,
        }
    }
}

/// The overrides of one command, or (`command_id: null`) the bot-wide defaults that apply to
/// every command of the bot without overrides of its own. The body of
/// `command.permissions.update`, its response, an entry of `command.permissions.get` and the
/// `command.permissions_updated` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandPermissions {
    /// The bot.
    pub bot_id: BotId,
    /// The command, or `null` for the bot-wide defaults.
    #[serde(default)]
    pub command_id: Option<CommandId>,
    /// ≤ 100, at most one per target; `[]` removes them all.
    pub overrides: Vec<CommandOverride>,
}

/// At most [`COMMAND_OVERRIDES_MAX`], each target once; a member override cannot name the
/// all-zero id (no member has it).
///
/// # Errors
/// `BAD_REQUEST{field:"overrides"}` or `{field:"overrides.id"}`.
pub fn check_overrides(overrides: &[CommandOverride]) -> Result<(), BodyError> {
    if overrides.len() > COMMAND_OVERRIDES_MAX {
        return Err(BodyError::too_large("overrides", COMMAND_OVERRIDES_MAX));
    }
    let mut seen = BTreeSet::new();
    for o in overrides {
        if !seen.insert(o.target) {
            return Err(BodyError::bad("overrides", "a target is named twice"));
        }
        if let CommandTarget::Member(m) = o.target
            && m.as_bytes() == &[0u8; 16]
        {
            return Err(BodyError::bad("overrides.id", "no such member"));
        }
    }
    Ok(())
}

/// Whether the member may use a command under `overrides` (the command's own when it has
/// any, otherwise the bot's defaults: [`applicable`]). Two checks, both of which must pass:
///
/// - **Channel**: the override for the channel, else the one for [`ChannelId::ALL`], else
///   allowed. With `channel: None` (a list not tied to a channel) the command passes when some
///   channel would allow it: the all-channels override does not deny, or some channel's allows.
/// - **Member**: the override for the member, else those for roles the member holds (a deny
///   among them wins over an allow), else the one for `@everyone`, else allowed.
///
/// Who bypasses overrides (the owner, `MANAGE_COMMUNITY`) and the command's
/// `default_member_permissions` are the caller's: this is only the overrides' verdict.
#[must_use]
pub fn overrides_allow(
    overrides: &[CommandOverride],
    member: MemberId,
    roles: &[RoleId],
    channel: Option<ChannelId>,
) -> bool {
    let find = |t: CommandTarget| overrides.iter().find(|o| o.target == t).map(|o| o.allow);
    let channel_ok = match channel {
        Some(ch) => find(CommandTarget::Channel(ch))
            .or_else(|| find(CommandTarget::Channel(ChannelId::ALL)))
            .unwrap_or(true),
        None => {
            find(CommandTarget::Channel(ChannelId::ALL)) != Some(false)
                || overrides.iter().any(|o| {
                    o.allow && matches!(o.target, CommandTarget::Channel(c) if !c.is_all())
                })
        }
    };
    if !channel_ok {
        return false;
    }
    if let Some(allow) = find(CommandTarget::Member(member)) {
        return allow;
    }
    let mut role_verdict = None;
    for r in roles.iter().filter(|r| !r.is_everyone()) {
        match find(CommandTarget::Role(*r)) {
            Some(false) => return false,
            Some(true) => role_verdict = Some(true),
            None => {}
        }
    }
    role_verdict
        .or_else(|| find(CommandTarget::Role(RoleId::EVERYONE)))
        .unwrap_or(true)
}

/// The overrides that govern a command: its own when it has any, otherwise the bot-wide
/// defaults (Discord: app-level permissions apply to every command without overrides of its
/// own).
#[must_use]
pub fn applicable<'a>(
    own: &'a [CommandOverride],
    bot_wide: &'a [CommandOverride],
) -> &'a [CommandOverride] {
    if own.is_empty() { bot_wide } else { own }
}
