//! Member commands (specification §8.3): `member.list`, `member.get`, `member.update`,
//! `member.roles.update`, `member.kick`, `member.ban`, `member.unban`, `member.bans`,
//! `member.timeout`. Routed by [`route`]. Checks: `permissions::members`.
//!
//! The group's helpers (`member_view`, `member_visibility`) and repositories (`repo/mr_*.rs`)
//! are declared here, because `service/mod.rs` and `repo/mod.rs` are shared; the role group
//! (`role.rs`) reuses them.

pub(crate) mod ban;
pub(crate) mod kick;
pub(crate) mod list;
pub(crate) mod roles;
pub(crate) mod timeout;
pub(crate) mod unban;
pub(crate) mod update;
pub(crate) mod view;
pub(crate) mod visibility;

use zaun_community_protocol::command::Command;

use crate::service::{Ctx, Handled};

/// Routes this group's commands.
///
/// # Errors
/// The handler's error.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    match command {
        Command::MemberList(b) => list::list(ctx, b),
        Command::MemberGet(b) => list::get(ctx, b),
        Command::MemberUpdate(b) => update::update(ctx, b),
        Command::MemberRolesUpdate(b) => {
            let ids: Vec<_> = b.add.iter().chain(&b.remove).copied().collect();
            crate::service::bots::unmanaged(ctx, &ids)?;
            roles::update(ctx, b)
        }
        // A kicked or banned hosted bot is disabled and stopped (§8.13).
        Command::MemberKick(b) => kick::kick(ctx, b).and_then(|r| bot_gone(ctx, b.member_id, r)),
        Command::MemberBan(b) => ban::ban(ctx, b),
        Command::MemberUnban(b) => unban::unban(ctx, b),
        Command::MemberBans(b) => unban::list(ctx, b),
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
    crate::service::bots::member_removed(ctx, c, m)?;
    Ok(reply)
}
