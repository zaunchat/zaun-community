//! Custom emoji as reactions (§8.16). A reaction names one as `<:name:id>`; the host keeps
//! one text per emoji on a message, so a rename never splits its count: the first reaction
//! with an emoji sets the text (its name and animation then), and later ones reuse it.

use zaun_community_protocol::command::object::ExpressionKind;
use zaun_community_protocol::expression::EmojiRef;
use zaun_community_protocol::ids::MessageId;

use crate::prelude::*;
use crate::repo::expressions;

/// The text a reaction with `emoji` is stored and announced under. A Unicode emoji is
/// itself. A custom one is the text it already has on the message; else, when `adding`, its
/// current `<:name:id>` (it must be one of this community's emoji, `BAD_REQUEST{emoji}`
/// otherwise); else (removing one not there) what was asked.
///
/// # Errors
/// `BAD_REQUEST{emoji}`, `INTERNAL`.
pub(crate) fn canonical(
    ctx: &Ctx<'_>,
    message: MessageId,
    emoji: &str,
    adding: bool,
) -> Result<String, ServiceError> {
    let Some(asked) = EmojiRef::parse(emoji) else {
        return Ok(emoji.to_owned());
    };
    let c = ctx.community()?;
    let on_message = crate::repo::messages::reactions(ctx.tx, c, message, ctx.actor()?.id())?;
    if let Some((text, ..)) = on_message
        .into_iter()
        .find(|(text, ..)| EmojiRef::parse(text).is_some_and(|r| r.id == asked.id))
    {
        return Ok(text);
    }
    if !adding {
        return Ok(emoji.to_owned());
    }
    expressions::get(ctx.tx, c, asked.id)?
        .filter(|e| e.kind == ExpressionKind::Emoji)
        .map(|e| e.markup())
        .ok_or_else(|| ErrorBody::bad_request(Some("emoji")).into())
}
