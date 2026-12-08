//! `member.update`: a display-name change (specification §8.3, permissions §4.3).

use serde_json::json;
use zaun_community_protocol::command::member::Update;
use zaun_community_protocol::command::object::AutomodSource;
use zaun_community_protocol::permissions::members as checks;

use crate::prelude::*;
use crate::repo::members;
use crate::service::automod::check as automod;
use crate::service::members::view;
use crate::service::members::view::Viewer;

/// `member.update`: one's own name with `CHANGE_NICKNAME`; another's with `MANAGE_NICKNAMES`,
/// H1 and H2. One's own new name goes through AutoMod (§8.17, `BLOCKED`). Others get
/// `member.updated` (live); audited.
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `NOT_FOUND`, `CONFLICT`, `BLOCKED`, `INTERNAL`.
pub fn update(ctx: &mut Ctx<'_>, body: &Update) -> Handled {
    let actor = ctx.actor()?.clone();
    let now = ctx.now_ms;
    let other = body.member_id != actor.id();
    ctx.require(None, other, Permissions::empty())?;
    let target = view::target(ctx, body.member_id)?;
    checks::nickname(&actor.party(now), &target.party(now)).map_err(|r| ctx.refuse(&r))?;
    view::require_member(ctx, &target)?;
    // AutoMod checks one's own name (§8.17); a moderator renaming someone is not checked.
    if !other
        && let Some(blocked) =
            automod::profile(ctx, &actor, AutomodSource::DisplayName, &body.display_name)?
    {
        return crate::service::automod::refuse(ctx, blocked);
    }
    let c = actor.community;
    members::admin::set_nickname(ctx.tx, c, target.id(), &body.display_name)?;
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
