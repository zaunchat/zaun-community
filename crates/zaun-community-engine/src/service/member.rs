//! Member commands (specification §8.3): `member.list`, `member.get`, `member.update`,
//! `member.roles.update`, `member.kick`, `member.ban`, `member.unban`, `member.bans`,
//! `member.timeout`. Routed by [`route`]. Checks: `permissions::members`.
//!
//! The group's helpers (`member_view`, `member_visibility`) and repositories (`repo/mr_*.rs`)
//! are declared here, because `service/mod.rs` and `repo/mod.rs` are shared; the role group
//! (`role.rs`) reuses them.

#[path = "member_ban.rs"]
mod ban;
#[path = "member_bans.rs"]
mod bans;
#[path = "member_edit.rs"]
mod edit;
#[path = "member_end.rs"]
mod end;
#[path = "../repo/mr_bans.rs"]
mod mr_bans;
#[path = "../repo/mr_list.rs"]
mod mr_list;
#[path = "../repo/mr_members.rs"]
pub(super) mod mr_members;
#[path = "../repo/mr_roles.rs"]
pub(super) mod mr_roles;
#[path = "../repo/mr_sql.rs"]
mod mr_sql;
#[path = "member_read.rs"]
mod read;
#[path = "member_roles.rs"]
mod roles;
#[path = "member_timeout.rs"]
mod timeout;
#[path = "member_view.rs"]
pub(super) mod view;
#[path = "member_visibility.rs"]
pub(super) mod visibility;

use zaun_community_protocol::command::Command;

use crate::service::{Ctx, Handled};

/// Routes this group's commands.
///
/// # Errors
/// The handler's error.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    match command {
        Command::MemberList(b) => read::list(ctx, b),
        Command::MemberGet(b) => read::get(ctx, b),
        Command::MemberUpdate(b) => edit::update(ctx, b),
        Command::MemberRolesUpdate(b) => {
            let ids: Vec<_> = b.add.iter().chain(&b.remove).copied().collect();
            crate::service::bot::unmanaged(ctx, &ids)?;
            roles::update(ctx, b)
        }
        // A kicked or banned hosted bot is disabled and stopped (§8.13).
        Command::MemberKick(b) => end::kick(ctx, b).and_then(|r| bot_gone(ctx, b.member_id, r)),
        Command::MemberBan(b) => ban::ban(ctx, b),
        Command::MemberUnban(b) => bans::unban(ctx, b),
        Command::MemberBans(b) => bans::list(ctx, b),
        Command::MemberTimeout(b) => timeout::timeout(ctx, b),
        _ => crate::service::not_yet(),
    }
}

fn bot_gone(
    ctx: &mut Ctx<'_>,
    m: zaun_community_protocol::ids::MemberId,
    reply: serde_json::Value,
) -> Handled {
    let c = ctx.community()?;
    crate::service::bot::member_removed(ctx, c, m)?;
    Ok(reply)
}
