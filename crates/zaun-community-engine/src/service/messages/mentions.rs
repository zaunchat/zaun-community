//! The mentions a message keeps (specification §8.5): what `message.send`, `message.edit` and
//! bots' interaction replies and edits ask for, filtered by the sender's permissions.

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::object::Mentions;
use zaun_community_protocol::ids::MessageId;
use zaun_community_protocol::model::MembershipState;
use zaun_community_protocol::permissions::Resolved;

use crate::repo::members::state as member_state;
use crate::repo::{messages, roles};
use crate::service::{Actor, Ctx, ServiceError};

/// Mentions the host honours (§8.5): `everyone` and non-mentionable roles only with
/// `MENTION_EVERYONE`; members not present (probation or active) and unknown roles are
/// dropped silently.
pub(crate) fn honoured_mentions(
    ctx: &Ctx<'_>,
    actor: &Actor,
    chp: &Resolved,
    m: Mentions,
) -> Result<Mentions, ServiceError> {
    let mass = chp.has(Permissions::MENTION_EVERYONE);
    let mut roles_out = Vec::new();
    for r in m.roles {
        if let Some(role) = roles::get(ctx.tx, actor.community, r)?
            && (role.mentionable || mass)
        {
            roles_out.push(r);
        }
    }
    // Only the mentioned ids are looked up (none when nobody is mentioned); the list keeps
    // its order and duplicates.
    let mut members = Vec::with_capacity(m.members.len());
    for x in m.members {
        if member_state::state_of(ctx.tx, actor.community, x)?
            .is_some_and(|s| matches!(s, MembershipState::Probation | MembershipState::Active))
        {
            members.push(x);
        }
    }
    Ok(Mentions {
        everyone: m.everyone && mass,
        members,
        roles: roles_out,
    })
}

/// An edit's new mentions (`given`), honoured by the editor's permissions now and stored in
/// place of the old ones; `None` (unchanged) when the edit names none.
///
/// # Errors
/// SQLite errors.
pub(crate) fn replace_on_edit(
    ctx: &Ctx<'_>,
    editor: &Actor,
    chp: &Resolved,
    message: MessageId,
    given: Option<&Mentions>,
) -> Result<Option<Mentions>, ServiceError> {
    let Some(given) = given else {
        return Ok(None);
    };
    let kept = honoured_mentions(ctx, editor, chp, given.clone())?;
    messages::set_mentions(ctx.tx, editor.community, message, &kept)?;
    Ok(Some(kept))
}
