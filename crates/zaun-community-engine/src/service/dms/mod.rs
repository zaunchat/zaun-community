//! Direct messages between a bot and a member (specification §8.15) and the member's settings.
//!
//! A DM is a `channels` row (stored as text) that `dm_channels` marks with its two
//! participants; the permission resolver gives only them anything in it, whatever their roles.
//! Closing hides a DM from the closer's lists; it never changes who can read it.

pub(crate) mod close;
pub(crate) mod list;
pub(crate) mod open;
pub(crate) mod rules;
pub(crate) mod settings;

use zaun_community_protocol::command::Command;

use crate::service::{Ctx, Handled, not_yet};

/// Runs a `dm.*` or `member.settings.*` command.
///
/// # Errors
/// The handler's error.
pub fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    match command {
        Command::DmOpen(b) => open::open(ctx, b),
        Command::DmClose(b) => close::close(ctx, b),
        Command::DmList(_) => list::list(ctx),
        Command::MemberSettingsGet(_) => settings::settings(ctx, None),
        Command::MemberSettingsUpdate(b) => settings::settings(ctx, Some(b)),
        _ => not_yet(),
    }
}
