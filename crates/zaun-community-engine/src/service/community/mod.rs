//! Community commands (specification §8.1): `community.create` ([`create`]), `community.get`
//! ([`get`]), `community.leave` ([`leave`]), and the administration commands
//! `community.icon.get` ([`icon`]), `community.rotations` ([`rotations`]),
//! `community.update` and `community.picture.upload` ([`update`]) and `community.descriptor.publish` ([`publish`],
//! [`checks`]), routed by [`route`]. [`adopt`] takes over an imported community.

pub(crate) mod adopt;
pub(crate) mod chain;
pub(crate) mod checks;
pub(crate) mod create;
pub(crate) mod get;
pub(crate) mod icon;
pub(crate) mod leave;
pub(crate) mod publish;
pub(crate) mod rotations;
pub(crate) mod setup;
pub(crate) mod update;

pub use adopt::{AdoptError, Adopted};

use zaun_community_protocol::command::Command;

use crate::prelude::*;

/// Routes this group's commands. Every command first checks that this host still operates
/// the community ([`checks::operated`]).
///
/// # Errors
/// The handler's error.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    match command {
        Command::CommunityIconGet(_) => icon::icon_get(ctx),
        Command::CommunityRotations(b) => rotations::rotations(ctx, b),
        Command::CommunityUpdate(b) => update::update(ctx, b),
        Command::CommunityPictureUpload(b) => update::picture_upload(ctx, b),
        Command::CommunityDescriptorPublish(b) => publish::publish(ctx, b),
        _ => not_yet(),
    }
}
