//! `member.ban` (specification §8.3, governance.md §8; `schema.md` "A ban is one
//! transaction").

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::member::{BanMember, Banned};
use zaun_community_protocol::event::{Event, MessagesBulkDeleted};
use zaun_community_protocol::ids::{BanId, ChannelId, MessageId};
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::permissions::members as checks;
use zaun_community_protocol::permissions::{ConflictReason, Refusal};

use super::mr_bans::{self, NewBan};
use super::{end, view};
use crate::repo::messages;
use crate::service::{Ctx, Handled, ServiceError, ok};

/// Most message ids in one `messages.bulk_deleted` event (§9.2).
const BULK_MAX: usize = 1_000;

/// `member.ban`: `BAN_MEMBERS`, not self, H1, H2; any state but `banned` (a member that left
/// can be banned so it cannot return). Records the ban under the member-key hash, ends the
/// membership like a kick (state `banned`, `BANNED` to the live session), deletes the
/// member's recent messages and revokes its invitations when asked; audited.
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `NOT_FOUND`, `CONFLICT`, `INTERNAL`.
pub fn ban(ctx: &mut Ctx<'_>, body: &BanMember) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    let now = ctx.now_ms;
    let target = view::load(ctx, body.member_id)?;
    checks::kick_or_ban(&actor.party(now), &target.party(now)).map_err(|r| ctx.refuse(&r))?;
    if target.state() == S::Banned {
        return Err(ctx.refuse(&Refusal::Conflict(ConflictReason::WrongState)));
    }
    let (c, m) = (actor.community, target.id());
    let ban_id = ctx.new_id(BanId::random)?;
    let record = NewBan {
        ban_id,
        key_hash: target.member.member_key_hash,
        member: m,
        actor: actor.id(),
        reason: body.reason.clone(),
    };
    mr_bans::insert(ctx.tx, c, &record, now)?;
    if body.delete_messages_s > 0 {
        let since = now.saturating_sub(body.delete_messages_s.saturating_mul(1000));
        delete_messages(ctx, mr_bans::messages_since(ctx.tx, c, m, since)?)?;
    }
    // SPEC: the body's `revoke_invites` (default true) decides; `admission_policy`'s
    // `revoke_invites_on_ban` column has no command that sets it.
    if body.revoke_invites {
        mr_bans::revoke_invites(ctx.tx, c, m, now)?;
    }
    end::end(ctx, &target, true)?;
    ctx.audit(
        "member.ban",
        ("member", Some(m.as_bytes().to_vec())),
        None,
        body.reason.clone(),
        &json!({ "state": [target.state(), S::Banned] }),
    )?;
    ok(&Banned { ban_id })
}

/// Tombstones `found` (sorted by channel) and appends one `messages.bulk_deleted` per channel
/// and per [`BULK_MAX`] ids.
fn delete_messages(
    ctx: &mut Ctx<'_>,
    found: Vec<(ChannelId, MessageId)>,
) -> Result<(), ServiceError> {
    let c = ctx.community()?;
    let mut groups: Vec<(ChannelId, Vec<MessageId>)> = Vec::new();
    for (ch, id) in found {
        messages::tombstone(ctx.tx, c, id, ctx.now_ms)?;
        match groups.last_mut() {
            Some((last, ids)) if *last == ch && ids.len() < BULK_MAX => ids.push(id),
            _ => groups.push((ch, vec![id])),
        }
    }
    for (ch, message_ids) in groups {
        ctx.emit_channel(
            ch,
            &Event::MessagesBulkDeleted(MessagesBulkDeleted { message_ids }),
        )?;
    }
    Ok(())
}
