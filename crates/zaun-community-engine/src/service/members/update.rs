//! `member.update`: a display-name change (specification §8.3, permissions §4.3).

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::member::Update;
use zaun_community_protocol::event::Event;
use zaun_community_protocol::permissions::members as checks;

use crate::repo::members;
use crate::repo::members::admin as mr_members;
use crate::service::members::view::{self, Viewer};
use crate::service::{Audience, Ctx, Handled, ServiceError, ok};

/// `member.update`: one's own name with `CHANGE_NICKNAME`; another's with `MANAGE_NICKNAMES`,
/// H1 and H2. Others get `member.updated` (live); audited.
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `NOT_FOUND`, `CONFLICT`, `INTERNAL`.
pub fn update(ctx: &mut Ctx<'_>, body: &Update) -> Handled {
    let actor = ctx.actor()?.clone();
    let now = ctx.now_ms;
    let other = body.member_id != actor.id();
    ctx.require(None, other, Permissions::empty())?;
    let target = view::target(ctx, body.member_id)?;
    checks::nickname(&actor.party(now), &target.party(now)).map_err(|r| ctx.refuse(&r))?;
    view::require_member(ctx, &target)?;
    let c = actor.community;
    mr_members::set_nickname(ctx.tx, c, target.id(), &body.display_name)?;
    let rec = members::get(ctx.tx, c, target.id())?
        .ok_or_else(|| ServiceError::Internal("member vanished".into()))?;
    let public = view::object(ctx.tx, c, &rec, Viewer::PUBLIC)?;
    ctx.emit_live(
        Audience::Admitted {
            except: Some(actor.id()),
        },
        &Event::MemberUpdated(public),
    )?;
    ctx.audit(
        "member.update",
        ("member", Some(target.id().as_bytes().to_vec())),
        None,
        None,
        &json!({ "display_name": [target.member.nickname, body.display_name] }),
    )?;
    let viewer = Viewer::of(ctx)?;
    ok(&view::object(ctx.tx, c, &rec, viewer)?)
}
