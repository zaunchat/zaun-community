//! Member commands (specification §8.3): `member.list`, `member.get`, `member.update`,
//! `member.roles.update`, `member.kick`, `member.ban`, `member.unban`, `member.bans`,
//! `member.timeout`. Routed by [`route`]. Checks: `permissions::members`.
//!
//! The group's helpers ([`view`], [`visibility`]) are shared with the role group.

pub(crate) mod ban;
pub(crate) mod bans;
pub(crate) mod end;
pub(crate) mod get;
pub(crate) mod kick;
pub(crate) mod list;
pub(crate) mod roles;
pub(crate) mod timeout;
pub(crate) mod unban;
pub(crate) mod update;
pub(crate) mod view;
pub(crate) mod visibility;

use zaun_community_protocol::command::Command;

use crate::service::{Ctx, Handled, bots, not_yet};

/// Routes this group's commands.
///
/// # Errors
/// The handler's error.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    match command {
        Command::MemberList(b) => list::list(ctx, b),
        Command::MemberGet(b) => get::get(ctx, b),
        Command::MemberUpdate(b) => update::update(ctx, b),
        Command::MemberRolesUpdate(b) => {
            let ids: Vec<_> = b.add.iter().chain(&b.remove).copied().collect();
            bots::unmanaged(ctx, &ids)?;
            roles::update(ctx, b)
        }
        // A kicked or banned hosted bot is disabled and stopped (§8.13).
        Command::MemberKick(b) => {
            kick::kick(ctx, b).and_then(|r| end::bot_gone(ctx, b.member_id, r))
        }
        Command::MemberBan(b) => ban::ban(ctx, b),
        Command::MemberUnban(b) => unban::unban(ctx, b),
        Command::MemberBans(b) => bans::list(ctx, b),
        Command::MemberTimeout(b) => timeout::timeout(ctx, b),
        _ => not_yet(),
    }
}
