//! `interaction.respond` (§8.14): the bot's one answer, within 3 s.

use zaun_community_protocol::command::interaction::{Replied, Respond, ResponseData, ResponseType};
use zaun_community_protocol::command::object::{MessageBody, assign_ids, flags};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::event::{Event, InteractionAutocomplete, InteractionModal};

use crate::repo::interactions;
use crate::repo::interactions::InteractionRow;
use crate::service::interactions::shared::{invalid_state, own_interaction};
use crate::service::interactions::submit::StoredModal;
use crate::service::interactions::{original, reply};
use crate::service::{Audience, Ctx, Handled, ok};

/// Whether response `r` answers an interaction of type `kind`.
fn allowed(row: &InteractionRow, r: ResponseType) -> bool {
    use ResponseType as R;
    let on_message = row.message_id.is_some();
    match row.kind {
        2 => matches!(r, R::ChannelMessage | R::DeferredChannelMessage | R::Modal),
        3 => r != R::AutocompleteResult,
        4 => r == R::AutocompleteResult,
        5 => match r {
            R::ChannelMessage | R::DeferredChannelMessage => true,
            R::DeferredUpdateMessage | R::UpdateMessage => on_message,
            _ => false,
        },
        _ => false,
    }
}

/// `interaction.respond`.
///
/// # Errors
/// `NOT_FOUND` (not the bot's interaction), `CONFLICT{invalid_state}` (answered, failed or
/// late), `BAD_REQUEST`, `FORBIDDEN`, `INTERNAL`.
pub fn respond(ctx: &mut Ctx<'_>, body: &Respond) -> Handled {
    let (bot, mut row) = own_interaction(ctx, body.interaction_id)?;
    if row.state != "waiting" || ctx.now_ms > row.answer_by {
        return Err(invalid_state());
    }
    if !allowed(&row, body.kind) {
        return Err(ErrorBody::bad_request(Some("type")).into());
    }
    row.state = "answered".to_owned();
    let mut message_id = None;
    match (&body.data, body.kind) {
        (ResponseData::Message(b), ResponseType::UpdateMessage) => {
            let target = row.message_id.ok_or_else(invalid_state)?;
            original::edit_message(ctx, &bot, &row, target, b)?;
            row.original_id = Some(target);
            message_id = Some(target);
        }
        (ResponseData::Message(b), _) => message_id = answer(ctx, &bot, &mut row, b, 0)?,
        (ResponseData::Deferred { flags: f }, _) => {
            let b = MessageBody {
                flags: *f,
                ..MessageBody::default()
            };
            message_id = answer(ctx, &bot, &mut row, &b, flags::LOADING)?;
            row.state = "deferred".to_owned();
        }
        (ResponseData::None, _) => {
            row.original_id = row.message_id;
            row.state = "deferred".to_owned();
        }
        (ResponseData::Autocomplete { choices }, _) => {
            let event = Event::InteractionAutocomplete(InteractionAutocomplete {
                interaction_id: row.id,
                choices: choices.clone(),
            });
            ctx.emit_live_at(
                Audience::Members(vec![row.invoker]),
                Some(row.channel_id),
                &event,
            )?;
        }
        (
            ResponseData::Modal {
                custom_id,
                title,
                components,
            },
            _,
        ) => {
            let mut stored = StoredModal {
                custom_id: custom_id.clone(),
                title: title.clone(),
                components: components.clone(),
            };
            assign_ids(&mut stored.components);
            row.modal = Some(
                serde_json::to_string(&stored)
                    .map_err(|e| crate::service::ServiceError::Internal(e.to_string()))?,
            );
            let event = Event::InteractionModal(InteractionModal {
                interaction_id: row.id,
                custom_id: stored.custom_id,
                title: stored.title,
                components: stored.components,
            });
            ctx.emit_live_at(
                Audience::Members(vec![row.invoker]),
                Some(row.channel_id),
                &event,
            )?;
        }
    }
    interactions::save(ctx.tx, bot.community, &row)?;
    ok(&Replied { message_id })
}

/// Sends the original response; returns the channel message id (none when ephemeral).
fn answer(
    ctx: &mut Ctx<'_>,
    bot: &crate::service::Actor,
    row: &mut InteractionRow,
    body: &MessageBody,
    extra: u32,
) -> Result<Option<zaun_community_protocol::ids::MessageId>, crate::service::ServiceError> {
    let sent = reply::send(ctx, bot, row, body, extra)?;
    row.original_id = Some(sent.id);
    row.ephemeral = sent.ephemeral.is_some();
    let channel = (!row.ephemeral).then_some(sent.id);
    row.ephemeral_message = sent.ephemeral;
    Ok(channel)
}
