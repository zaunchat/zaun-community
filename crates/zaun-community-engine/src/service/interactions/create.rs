//! `interaction.create` (§8.14): a member uses a command, a component or a modal.

use zaun_community_protocol::command::interaction::{Create, CreateData, Created};
use zaun_community_protocol::command::object::{InteractionData, InteractionType};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::ids::{InteractionId, MessageId};
use zaun_community_protocol::model::ChannelKind;

use crate::repo::interactions::BotRow;
use crate::repo::messages::MessageRecord;
use crate::service::interactions::{deliver, options, select, submit};
use crate::service::messages::send::channel_of;
use crate::service::{Ctx, Handled, ok};

/// A checked interaction, ready to deliver.
pub(crate) struct Prepared {
    /// The bot that answers it.
    pub bot: BotRow,
    /// What the bot receives as `data`.
    pub data: InteractionData,
    /// The command's name, for `interaction_metadata`.
    pub name: Option<String>,
    /// Type 3: the component's message, sent to the bot as `message`.
    pub message: Option<MessageRecord>,
    /// The message a component (or a modal opened from one) belongs to.
    pub message_id: Option<MessageId>,
}

/// `interaction.create`.
///
/// # Errors
/// `NOT_FOUND`, `FORBIDDEN`, `BAD_REQUEST`, `CONFLICT{invalid_state}` (a used or expired
/// modal), `INTERNAL`.
pub fn create(ctx: &mut Ctx<'_>, body: &Create) -> Handled {
    let view = ctx.visible_channel(channel_of(ctx)?)?;
    if view.rec.kind == ChannelKind::Category {
        return Err(ErrorBody::bad_request(Some("channel_id")).into());
    }
    let chp = ctx.require(
        Some(&view),
        false,
        zaun_community_protocol::bits::Permissions::empty(),
    )?;
    let invoker = ctx.actor()?.clone();
    let prepared = match &body.data {
        CreateData::Command {
            command_id,
            options: given,
            target_id,
        } => {
            let autocomplete = body.kind == InteractionType::Autocomplete;
            let req = options::Request {
                command_id: *command_id,
                given,
                target_id: target_id.as_deref(),
                autocomplete,
            };
            options::command(ctx, &invoker, &view, &chp, &req)?
        }
        CreateData::Component {
            message_id,
            custom_id,
            values,
        } => select::component(ctx, &invoker, &view, *message_id, custom_id, values)?,
        CreateData::Modal {
            modal_id,
            custom_id,
            components,
        } => submit::modal(ctx, &invoker, &view, *modal_id, custom_id, components)?,
    };
    // In a DM only its own bot answers, and the person invoking it has spoken there (§8.15).
    if let Some(pair) = view.dm {
        if !pair.contains(&prepared.bot.member_id) {
            return Err(ErrorBody::not_found().into());
        }
        crate::service::dms::rules::note_interaction(ctx, &view)?;
    }
    let id = ctx.new_id(InteractionId::random)?;
    deliver::deliver(ctx, &invoker, &view, id, body.kind, prepared)?;
    ok(&Created { interaction_id: id })
}
