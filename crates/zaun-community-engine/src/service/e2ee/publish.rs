//! `e2ee.key_packages.publish` (specification §8.18).

use zaun_community_protocol::command::e2ee::{KeyPackagesHeld, KeyPackagesPublish};
use zaun_community_protocol::crypto::mls::ds::check_key_package;
use zaun_community_protocol::limits::E2EE_KEY_PACKAGES_HELD;

use crate::prelude::*;
use crate::repo::{channels, e2ee, members};
use crate::service::e2ee::announce;

/// `e2ee.key_packages.publish`: stores the member's key packages after checking each is of
/// the Zaun suite, names the member and is signed by its member key. Encrypted channels the
/// member may view but whose group it is not in are told it can be added now.
///
/// # Errors
/// `BAD_REQUEST{key_packages|last_resort}`, `NOT_BOUND`, `INTERNAL`.
pub fn publish(ctx: &mut Ctx<'_>, body: &KeyPackagesPublish) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let c = ctx.community()?;
    let me = ctx.actor()?.id();
    let key = members::key(ctx.tx, c, me)?
        .ok_or_else(|| ServiceError::Internal("bound member without a key".into()))?;
    let given = body
        .key_packages
        .iter()
        .map(|k| (k, false, "key_packages"))
        .chain(body.last_resort.iter().map(|k| (k, true, "last_resort")));
    let mut held = e2ee::unreserved(ctx.tx, c, me)?;
    for (kp, last_resort, field) in given {
        check_key_package(&kp.0, me, &key)
            .map_err(|_| ServiceError::from(ErrorBody::bad_request(Some(field))))?;
        held = e2ee::put_key_package(
            ctx.tx,
            c,
            me,
            &kp.0,
            last_resort,
            E2EE_KEY_PACKAGES_HELD,
            ctx.now_ms,
        )?;
    }
    let last_resort = e2ee::has_last_resort(ctx.tx, c, me)?;
    // Encrypted channels this member may view and is not a key holder of yet.
    let mut pending = Vec::new();
    for rec in channels::list(ctx.tx, c)?
        .into_iter()
        .filter(|r| r.encrypted)
    {
        if !e2ee::members(ctx.tx, c, rec.channel_id)?.contains(&me)
            && ctx.visible_channel(rec.channel_id).is_ok()
        {
            pending.push(rec.channel_id);
        }
    }
    for ch in pending {
        announce(ctx, c, ch)?;
    }
    ok(&KeyPackagesHeld { held, last_resort })
}
