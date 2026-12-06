//! What writing into a DM changes (specification §8.15): the bot may write only while the
//! person allows it, and only a few unanswered messages an hour; a person writing reopens the
//! DM for itself and lifts that limit.

use zaun_community_protocol::envelope::{ErrorBody, RateCategory, RateScope, Reason};
use zaun_community_protocol::limits::DM_UNANSWERED_PER_HOUR;

use crate::repo::dms;
use crate::service::{ChannelView, Ctx, ServiceError};

const HOUR_MS: u64 = 3_600_000;

/// Checks and records a `message.send` by the actor into `view` when it is a DM.
///
/// # Errors
/// `FORBIDDEN{reason:"ceiling"}` for a bot without `dms`, `FORBIDDEN{reason:"dms_closed"}`,
/// `RATE_LIMITED{category:"dms"}`, SQLite errors.
pub(crate) fn before_send(ctx: &Ctx<'_>, view: &ChannelView) -> Result<(), ServiceError> {
    if view.dm.is_none() {
        return Ok(());
    }
    let actor = ctx.actor()?;
    let c = actor.community;
    let Some(d) = dms::get(ctx.tx, c, view.id())? else {
        return Ok(());
    };
    if actor.id() == d.member_id {
        dms::mark_spoke(ctx.tx, c, d.channel_id)?;
        if d.member_closed {
            dms::set_closed(ctx.tx, c, d.channel_id, false, false)?;
        }
        return Ok(());
    }
    // The bot writes only while it holds `dms` (as it opens DMs only with it).
    let grants = dms::bot_grants(ctx.tx, c, d.bot_member)?;
    let holds = grants.is_some_and(|(state, g)| {
        matches!(state.as_str(), "enabled" | "pending_approval")
            && crate::bot_policy::effective(ctx.host.bots.as_ref(), &g)
                .capabilities
                .dms
    });
    if !holds {
        return Err(ErrorBody::forbidden(None, Some(Reason::Ceiling)).into());
    }
    if d.member_closed || (!d.member_spoke && !dms::dms_from_bots(ctx.tx, c, d.member_id)?) {
        return Err(ErrorBody::forbidden(None, Some(Reason::DmsClosed)).into());
    }
    if !d.member_spoke {
        let since = ctx.now_ms.saturating_sub(HOUR_MS);
        let sent = dms::messages_since(ctx.tx, c, d.channel_id, d.bot_member, since)?;
        if sent >= DM_UNANSWERED_PER_HOUR {
            let e = ErrorBody::rate_limited(HOUR_MS, RateScope::Member, Some(RateCategory::Dms));
            return Err(e.into());
        }
    }
    if d.bot_closed {
        dms::set_closed(ctx.tx, c, d.channel_id, true, false)?;
    }
    Ok(())
}

/// A person invoking a command or component in a DM has spoken in it.
///
/// # Errors
/// SQLite errors.
pub(crate) fn note_interaction(ctx: &Ctx<'_>, view: &ChannelView) -> Result<(), ServiceError> {
    if view.dm.is_some() {
        let actor = ctx.actor()?;
        if let Some(d) = dms::get(ctx.tx, actor.community, view.id())?
            && d.member_id == actor.id()
        {
            dms::mark_spoke(ctx.tx, actor.community, d.channel_id)?;
        }
    }
    Ok(())
}
