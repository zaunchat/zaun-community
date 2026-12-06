//! The bot's member and managed role (§8.13, permissions §2.1), and `bot.register`.

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::object::RolePosition;
use zaun_community_protocol::crypto::{SecretKey, content_hash};
use zaun_community_protocol::event::{Event, RolesReordered};
use zaun_community_protocol::ids::{BotId, CommunityId, MemberId, RoleId};
use zaun_community_protocol::model::MembershipState;

use crate::repo::members::{self, MemberRecord};
use crate::repo::roles::admin as mr_roles;
use crate::repo::roles::{self, RoleRecord};
use crate::repo::{counters, delivery, members::roles as member_roles};
use crate::service::channels::view::grant_floors;
use crate::service::{Actor, Audience, Ctx, ServiceError, common::views};

/// Inserts an active bot member named `name` with a fresh key. A hosted bot binds through its
/// local connection, never with this key; the caller keeps the secret only to sign the bot's
/// voice keys (ADR-0020).
pub(crate) fn insert_member(
    ctx: &mut Ctx<'_>,
    c: CommunityId,
    bot: BotId,
    name: &str,
) -> Result<(MemberId, SecretKey), ServiceError> {
    let member_id = ctx.new_id(MemberId::random)?;
    let secret = SecretKey::generate()?;
    let key = secret.public_key().as_bytes().to_vec();
    let hash = content_hash(&key);
    let mut rec = MemberRecord::pending(member_id, hash, ctx.now_ms);
    rec.state = MembershipState::Active;
    rec.joined_at = Some(ctx.now_ms);
    rec.nickname = Some(name.to_owned());
    rec.bot_id = Some(bot);
    members::insert(ctx.tx, c, &rec, &key)?;
    counters::create_member(ctx.tx, c, member_id)?;
    delivery::create(ctx.tx, c, member_id)?;
    Ok((member_id, secret))
}

/// Creates the managed role at `position` (default 1, directly above `@everyone`), assigns
/// it, announces it and the roles it moved.
pub(crate) fn managed_role(
    ctx: &mut Ctx<'_>,
    c: CommunityId,
    bot: BotId,
    member: MemberId,
    name: &str,
    bits: Permissions,
    position: Option<u32>,
) -> Result<RoleId, ServiceError> {
    let all = roles::list(ctx.tx, c)?;
    let top = all.iter().map(|r| r.position).max().unwrap_or(0);
    let at = i64::from(position.unwrap_or(1)).clamp(1, top + 1);
    let moved: Vec<RolePosition> = all
        .iter()
        .filter(|r| !r.role_id.is_everyone() && r.position >= at)
        .map(|r| RolePosition {
            role_id: r.role_id,
            position: u32::try_from(r.position + 1).unwrap_or(0),
        })
        .collect();
    mr_roles::shift_up(ctx.tx, c, u32::try_from(at).unwrap_or(1))?;
    let rec = RoleRecord {
        role_id: ctx.new_id(RoleId::random)?,
        name: name.to_owned(),
        permissions: bits,
        position: at,
        color: None,
        hoist: false,
        mentionable: false,
        created_at: ctx.now_ms,
        managed_by: Some(bot),
    };
    roles::insert(ctx.tx, c, &rec)?;
    member_roles::add(ctx.tx, c, member, rec.role_id)?;
    let everyone = Audience::Admitted { except: None };
    ctx.emit_member(&everyone, &Event::RoleCreated(views::role(&rec)))?;
    if !moved.is_empty() {
        ctx.emit_member(
            &everyone,
            &Event::RoleReordered(RolesReordered { positions: moved }),
        )?;
    }
    Ok(rec.role_id)
}

/// Gives the new member its channel floors and announces it (`member.joined`, live).
pub(crate) fn welcome(ctx: &mut Ctx<'_>, c: CommunityId, m: MemberId) -> Result<(), ServiceError> {
    let actor = Actor::load(ctx.tx, c, m, ctx.now_ms)?
        .ok_or_else(|| ServiceError::Internal("bot member vanished".into()))?;
    grant_floors(ctx.tx, &actor, ctx.now_ms)?;
    let object = views::member(ctx.tx, c, &actor.member, false)?;
    ctx.emit_live(
        Audience::Admitted { except: Some(m) },
        &Event::MemberJoined(object),
    )
}
