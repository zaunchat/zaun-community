//! Community administration (specification §8.1): `community.icon.get`, `community.rotations`,
//! `community.update` (`cadm_update.rs`) and `community.descriptor.publish`
//! (`cadm_publish.rs`, `cadm_checks.rs`).

#[path = "cadm_adopt.rs"]
mod adopt;
#[path = "cadm_chain.rs"]
mod chain;
#[path = "cadm_checks.rs"]
mod checks;
#[path = "cadm_publish.rs"]
mod publish;
#[path = "../repo/cadm_store.rs"]
mod store;
#[path = "cadm_update.rs"]
mod update;

pub(crate) use adopt::adopt;
pub use adopt::{AdoptError, Adopted};
pub(super) use update::clear_system_channel;

use zaun_community_protocol::command::Command;
use zaun_community_protocol::command::community::{Icon, RotationPage, Rotations};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::ids::CommunityId;

use crate::repo::communities::{self, CommunityRecord, CommunityState};
use crate::service::{Ctx, Handled, ServiceError, ok};

/// Routes this group's commands. Every command first checks that this host still operates
/// the community ([`operated`]).
///
/// # Errors
/// The handler's error.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    match command {
        Command::CommunityIconGet(_) => icon_get(ctx),
        Command::CommunityRotations(b) => rotations(ctx, b),
        Command::CommunityUpdate(b) => update::update(ctx, b),
        Command::CommunityDescriptorPublish(b) => publish::publish(ctx, b),
        _ => crate::service::not_yet(),
    }
}

/// The community the command is about (the binding, or for an unbound `community.rotations`
/// the envelope's `community_id`) and its row, when this host operates it.
// SPEC: §4.3 says a host that learned of a descriptor replacing its delegation answers
// `HOST_NOT_AUTHORIZED`; the pipeline does not look at `communities.state`, so the
// administration handlers do. An unbound connection naming a community this host does not
// operate (unknown, or no longer delegated) gets `NOT_FOUND`, never an actor-dependent check.
///
/// # Errors
/// `BAD_REQUEST{community_id}` (unbound, none named), `NOT_FOUND` (unbound),
/// `HOST_NOT_AUTHORIZED` (bound), `INTERNAL`.
pub(super) fn operated(ctx: &Ctx<'_>) -> Result<(CommunityId, CommunityRecord), ServiceError> {
    let (c, refused) = match ctx.session.binding {
        Some((c, _)) => (c, ErrorBody::host_not_authorized()),
        None => (
            ctx.envelope
                .community_id
                .ok_or_else(|| ErrorBody::bad_request(Some("community_id")))?,
            ErrorBody::not_found(),
        ),
    };
    match communities::get(ctx.tx, c)? {
        Some(rec) if rec.state == CommunityState::Active => Ok((c, rec)),
        _ => Err(refused.into()),
    }
}

/// `community.icon.get`: the stored icon whose hash the current descriptor names.
///
/// # Errors
/// `NOT_FOUND` (the descriptor has no icon), `HOST_NOT_AUTHORIZED`, `INTERNAL`.
fn icon_get(ctx: &Ctx<'_>) -> Handled {
    let (c, rec) = operated(ctx)?;
    let wanted = chain::decode(&rec.descriptor)?
        .icon
        .ok_or_else(ErrorBody::not_found)?;
    match store::icon(ctx.tx, c)? {
        Some((hash, icon)) if hash == wanted => ok(&Icon { icon }),
        _ => Err(ErrorBody::not_found().into()),
    }
}

/// `community.rotations`: a page of the rotation chain from the genesis key (§4.6). Public
/// signed data, so it needs no permission and works for an unbound connection too.
///
/// # Errors
/// `BAD_REQUEST{community_id}`, `HOST_NOT_AUTHORIZED`, `INTERNAL`.
fn rotations(ctx: &Ctx<'_>, body: &Rotations) -> Handled {
    let (c, _) = operated(ctx)?;
    let links = chain::stored(ctx.tx, c)?;
    let skip = usize::try_from(body.after.unwrap_or(0))
        .unwrap_or(usize::MAX)
        .min(links.len());
    let limit = usize::try_from(body.limit).unwrap_or(usize::MAX);
    let page: Vec<_> = links
        .iter()
        .skip(skip)
        .take(limit)
        .map(chain::wire)
        .collect();
    let end = skip + page.len();
    let next = (end < links.len()).then(|| u64::try_from(end).unwrap_or(u64::MAX));
    ok(&RotationPage {
        rotations: page,
        next,
    })
}
