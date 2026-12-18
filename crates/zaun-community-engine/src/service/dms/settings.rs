//! `member.settings.get` and `member.settings.update` (specification §8.15).

use zaun_community_protocol::command::dm::{Settings, SettingsUpdate};

use crate::prelude::*;
use crate::repo::{dm_requests, dms};

/// `member.settings.get` and `member.settings.update`.
pub(crate) fn settings(ctx: &mut Ctx<'_>, update: Option<&SettingsUpdate>) -> Handled {
    let actor = ctx.actor()?.clone();
    let c = actor.community;
    if let Some(allow) = update.and_then(|u| u.dms_from_bots) {
        dms::set_dms_from_bots(ctx.tx, c, actor.id(), allow)?;
    }
    if let Some(from) = update.and_then(|u| u.dm_requests) {
        dm_requests::set_setting(ctx.tx, c, actor.id(), from)?;
    }
    ok(&Settings {
        dms_from_bots: dms::dms_from_bots(ctx.tx, c, actor.id())?,
        dm_requests: dm_requests::setting(ctx.tx, c, actor.id())?,
    })
}
