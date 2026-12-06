//! Channels (specification §8.2, permissions §2.3, §2.4, §4.4): `channel.create`
//! ([`create`]), and the administration commands `channel.update` ([`update`]),
//! `channel.delete` ([`delete`]), `channel.reorder` ([`reorder`]) and
//! `channel.permissions.update` ([`permissions`]), routed by [`route`]. Every change that
//! may alter who can view a channel goes through [`visibility`] (§9.3).

pub(crate) mod create;
pub(crate) mod delete;
pub(crate) mod history;
pub(crate) mod permissions;
pub(crate) mod reorder;
pub(crate) mod resolutions;
pub(crate) mod shared;
pub(crate) mod sync;
pub(crate) mod update;
pub(crate) mod view;
pub(crate) mod visibility;

use zaun_community_protocol::command::Command;

use crate::prelude::*;
use crate::service::community::checks::operated;

/// Routes this group's commands, once this host is known to still operate the community.
///
/// # Errors
/// The handler's error, `HOST_NOT_AUTHORIZED`.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    operated(ctx)?;
    match command {
        Command::ChannelUpdate(b) => update::update(ctx, b),
        Command::ChannelDelete(b) => delete::delete(ctx, b),
        Command::ChannelReorder(b) => reorder::reorder(ctx, b),
        Command::ChannelPermissionsUpdate(b) => permissions::update(ctx, b),
        _ => not_yet(),
    }
}
