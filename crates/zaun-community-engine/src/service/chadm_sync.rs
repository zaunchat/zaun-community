//! Category synchronisation and override subjects (permissions §2.4, §4.4).

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::model::{ChannelKind, MembershipState};
use zaun_community_protocol::permissions::overrides::{OverrideSubject, adopt_parent};
use zaun_community_protocol::permissions::{Override, OverrideTarget, Resolved};

use crate::repo::channels::admin as store;
use crate::repo::{overrides, roles};
use crate::service::{Actor, ChannelView, Ctx, ServiceError};

/// Whether the channel currently follows its parent's overrides.
#[must_use]
pub(super) fn synced(view: &ChannelView) -> bool {
    view.rec.sync_with_parent && view.parent.is_some() && view.rec.kind != ChannelKind::Category
}

/// The overrides in effect: the parent's while synced, else the channel's own.
#[must_use]
pub(super) fn effective(view: &ChannelView) -> Vec<Override> {
    match &view.parent {
        Some(parent) if synced(view) => parent.clone(),
        _ => view.overrides.clone(),
    }
}

/// Replaces the channel's stored overrides with `list`.
///
/// # Errors
/// SQLite errors (`INTERNAL`).
pub(super) fn store_overrides(
    ctx: &Ctx<'_>,
    view: &ChannelView,
    list: &[Override],
) -> Result<(), ServiceError> {
    let c = ctx.community()?;
    store::clear_overrides(ctx.tx, c, view.id())?;
    for o in list {
        overrides::upsert(ctx.tx, c, view.id(), o)?;
    }
    Ok(())
}

/// Detaching a synced channel (moved, unsynced, or its category deleted) keeps copies of
/// the effective overrides, so nobody gains or loses access by it (permissions §4.4).
///
/// # Errors
/// SQLite errors (`INTERNAL`).
pub(super) fn detach(ctx: &Ctx<'_>, view: &ChannelView) -> Result<(), ServiceError> {
    if synced(view) {
        store_overrides(ctx, view, &effective(view))?;
    }
    Ok(())
}

/// An override target as the hierarchy sees it; `None` when the role or member does not
/// exist (or the member is no longer bound).
///
/// # Errors
/// SQLite errors (`INTERNAL`).
pub(super) fn subject(
    ctx: &Ctx<'_>,
    target: &OverrideTarget,
) -> Result<Option<OverrideSubject>, ServiceError> {
    let c = ctx.community()?;
    Ok(match target {
        OverrideTarget::Role(r) => roles::get(ctx.tx, c, *r)?
            .map(|role| OverrideSubject::Role(u32::try_from(role.position).unwrap_or(0))),
        OverrideTarget::Member(m) => Actor::load(ctx.tx, c, *m, ctx.now_ms)?
            .filter(|a| !matches!(a.state(), MembershipState::Banned | MembershipState::Left))
            .map(|a| OverrideSubject::Member(a.party(ctx.now_ms))),
    })
}

/// Setting `sync_with_parent = true` (permissions §2.4): `MANAGE_ROLES` in the channel and an
/// override edit from the overrides in effect to the adopted `parent` ones.
///
/// # Errors
/// `FORBIDDEN`, `INTERNAL`.
pub(super) fn check_adopt(
    ctx: &Ctx<'_>,
    view: &ChannelView,
    chp: &Resolved,
    parent: &[Override],
) -> Result<(), ServiceError> {
    chp.require(Permissions::MANAGE_ROLES)
        .map_err(|d| ctx.deny(&d))?;
    let own = effective(view);
    let mut subjects = Vec::new();
    for o in own.iter().chain(parent) {
        subjects.push((o.target, subject(ctx, &o.target)?));
    }
    let lookup = |t: &OverrideTarget| {
        subjects
            .iter()
            .find(|(target, _)| target == t)
            .and_then(|(_, s)| *s)
    };
    adopt_parent(&ctx.party()?, chp.effective, &own, parent, lookup).map_err(|r| ctx.refuse(&r))
}
