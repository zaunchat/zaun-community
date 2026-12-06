//! `member.status.set` (specification §8.3, §10.5). The list is in [`super::list`], the
//! expiry of custom statuses in [`super::timers`].

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::presence::StatusSet;
use zaun_community_protocol::event::Event;

use crate::repo::members;
use crate::repo::members::status as member_status;
use crate::service::members::view;
use crate::service::members::view::Viewer;
use crate::service::{Audience, Ctx, Handled, ServiceError, ok};

/// `member.status.set`: replaces (or clears) the actor's own custom status; everyone else
/// gets `member.updated` (live).
///
/// # Errors
/// `FORBIDDEN`, `NOT_BOUND`, `INTERNAL`.
pub fn set(ctx: &mut Ctx<'_>, body: &StatusSet) -> Handled {
    let actor = ctx.actor()?.clone();
    ctx.require(None, false, Permissions::empty())?;
    let (c, m) = (actor.community, actor.id());
    let status = member_status::Status {
        text: body.text.clone(),
        emoji: body.emoji.clone(),
        expires_at: body.expires_at.filter(|_| !body.clears()),
    };
    member_status::set(ctx.tx, c, m, &status, ctx.now_ms)?;
    let rec = members::get(ctx.tx, c, m)?
        .ok_or_else(|| ServiceError::Internal("member vanished".into()))?;
    let public = view::object(ctx.tx, c, &rec, Viewer::PUBLIC)?;
    ctx.emit_live(
        Audience::Admitted { except: Some(m) },
        &Event::MemberUpdated(public),
    )?;
    let viewer = Viewer::of(ctx)?;
    ok(&view::object(ctx.tx, c, &rec, viewer)?)
}
