//! Member commands (specification §8.3): `member.list`, `member.get`, `member.get_many`, `member.permissions`, `member.update`,
//! `member.roles.update`, `member.kick`, `member.ban`, `member.unban`, `member.bans`,
//! `member.timeout`, `member.avatar.upload`, `.set` and `.reset`. Routed by [`route`]. Checks: `permissions::members`.
//!
//! The group's helpers ([`view`], [`visibility`]) are shared with the role group.

pub(crate) mod avatar;
pub(crate) mod ban;
pub(crate) mod bans;
pub(crate) mod end;
pub(crate) mod get;
mod get_many;
pub(crate) mod kick;
pub(crate) mod list;
pub(crate) mod permissions;
pub(crate) mod profile;
pub(crate) mod roles;
pub(crate) mod timeout;
pub(crate) mod unban;
pub(crate) mod update;
pub(crate) mod view;
pub(crate) mod visibility;

use zaun_community_protocol::command::Command;

use crate::prelude::*;
use crate::service::bots;

/// Routes this group's commands.
///
/// # Errors
/// The handler's error.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    match command {
        Command::MemberList(b) => list::list(ctx, b),
        Command::MemberGet(b) => get::get(ctx, b),
        Command::MemberGetMany(b) => get_many::get_many(ctx, b),
        Command::MemberPermissions(b) => permissions::permissions(ctx, b),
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
        Command::MemberAvatarUpload(b) => avatar::upload(ctx, b),
        Command::MemberAvatarSet(b) => avatar::set(ctx, b),
        Command::MemberAvatarReset(b) => avatar::reset(ctx, b),
        Command::MemberBannerUpload(b) => profile::upload(ctx, b),
        Command::MemberProfileSet(b) => profile::set(ctx, b),
        Command::MemberProfileReset(b) => profile::reset(ctx, b),
        _ => not_yet(),
    }
}
