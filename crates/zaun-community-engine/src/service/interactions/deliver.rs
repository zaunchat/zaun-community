//! Storing an interaction and handing it to its bot (`interaction.created`, live), or
//! failing it at once when the bot cannot answer (§8.14).

use zaun_community_protocol::command::object::{
    CommandType, Interaction, InteractionData, InteractionType, OptionValue,
};
use zaun_community_protocol::event::{FailReason, InteractionFailed};
use zaun_community_protocol::ids::InteractionId;
use zaun_community_protocol::limits::{
    INTERACTION_ANSWER_MS, INTERACTION_LIFETIME_MS, INTERACTION_OPTIONS_MAX,
};

use crate::prelude::*;
use crate::repo::interactions;
use crate::repo::interactions::InteractionRow;
use crate::service::common::views;
use crate::service::interactions::create::Prepared;

/// Saves the interaction and sends it to the bot, or fails it with `bot_unavailable` when the
/// bot is not enabled or not connected.
pub(crate) fn deliver(
    ctx: &mut Ctx<'_>,
    invoker: &Actor,
    view: &ChannelView,
    id: InteractionId,
    kind: InteractionType,
    p: Prepared,
) -> Result<(), ServiceError> {
    let c = invoker.community;
    let now = ctx.now_ms;
    let available = p.bot.enabled() && interactions::connected(ctx.tx, c, p.bot.member_id)?;
    let options = shared_options(kind, &p.data);
    let row = InteractionRow {
        id,
        bot_id: p.bot.bot_id,
        invoker: invoker.id(),
        channel_id: view.id(),
        kind: u8::from(kind),
        name: p.name,
        message_id: p.message_id,
        state: if available { "waiting" } else { "failed" }.to_owned(),
        answer_by: now.saturating_add(INTERACTION_ANSWER_MS),
        expires_at: now.saturating_add(INTERACTION_LIFETIME_MS),
        original_id: None,
        ephemeral: false,
        followups: 0,
        modal: None,
        ephemeral_message: None,
        options,
    };
    interactions::save(ctx.tx, c, &row)?;
    if !available {
        return fail(ctx, &row, FailReason::BotUnavailable);
    }
    let bot = Actor::load(ctx.tx, c, p.bot.member_id, now)?
        .ok_or_else(|| ServiceError::Internal("bot member missing".into()))?;
    let message = match &p.message {
        Some(m) => Some(Box::new(views::message(ctx.tx, c, m, p.bot.member_id)?)),
        None => None,
    };
    let mut member = views::member(ctx.tx, c, &invoker.member, false)?;
    views::with_voice(ctx.tx, c, &bot, &mut member, now)?;
    let mut data = p.data;
    let resolved = match &mut data {
        InteractionData::Command { resolved, .. }
        | InteractionData::Component { resolved, .. }
        | InteractionData::Modal { resolved, .. } => resolved,
    };
    for m in resolved.members.values_mut() {
        views::with_voice(ctx.tx, c, &bot, m, now)?;
    }
    let interaction = Interaction {
        interaction_id: id,
        kind,
        bot_id: p.bot.bot_id,
        channel_id: view.id(),
        member,
        app_permissions: bot.resolver(now).channel(&view.input()).effective,
        locale: None,
        message,
        data,
        created_at: now,
    };
    let event = Event::InteractionCreated(Box::new(interaction));
    ctx.emit_live_at(
        Audience::Members(vec![p.bot.member_id]),
        Some(view.id()),
        &event,
    )
}

/// `interaction.failed` to the invoker, in the interaction's channel.
pub(crate) fn fail(
    ctx: &mut Ctx<'_>,
    row: &InteractionRow,
    reason: FailReason,
) -> Result<(), ServiceError> {
    let event = Event::InteractionFailed(InteractionFailed {
        interaction_id: row.id,
        reason,
    });
    ctx.emit_live_at(
        Audience::Members(vec![row.invoker]),
        Some(row.channel_id),
        &event,
    )
}

/// The options of a slash command as every reader of its answers sees them
/// (`interaction_metadata.options`, §8.14): [`OptionValue::shareable`] as JSON, or `None` when
/// there are none or they take more than `INTERACTION_OPTIONS_MAX` bytes.
fn shared_options(kind: InteractionType, data: &InteractionData) -> Option<String> {
    let InteractionData::Command {
        options,
        kind: CommandType::ChatInput,
        ..
    } = data
    else {
        return None;
    };
    if kind != InteractionType::ApplicationCommand {
        return None;
    }
    let shared = OptionValue::shareable(options);
    if shared.is_empty() {
        return None;
    }
    serde_json::to_string(&shared)
        .ok()
        .filter(|json| json.len() <= INTERACTION_OPTIONS_MAX)
}
