//! Interactions of type 3: a button or select on a bot's message (§8.14).

use zaun_community_protocol::command::object::{
    Component, InteractionData, Message, find_interactive,
};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::ids::MessageId;

use crate::repo::interactions;
use crate::repo::messages::MessageRecord;
use crate::service::interactions::create::Prepared;
use crate::service::interactions::entities::Lookup;
use crate::service::{Actor, ChannelView, Ctx, ServiceError};

fn bad(field: &str) -> ServiceError {
    ErrorBody::bad_request(Some(field)).into()
}

/// `min ≤ n ≤ max` with Discord's defaults of 1.
fn count(n: usize, min: Option<u32>, max: Option<u32>) -> Result<(), ServiceError> {
    let (lo, hi) = (min.unwrap_or(1) as usize, max.unwrap_or(1) as usize);
    if (lo..=hi).contains(&n) {
        Ok(())
    } else {
        Err(bad("data.values"))
    }
}

/// Checks the chosen values against the component and resolves entity selections.
pub(crate) fn values(
    lookup: &mut Lookup<'_, '_>,
    component: &Component,
    values: &[String],
) -> Result<(), ServiceError> {
    const F: &str = "data.values";
    match component {
        Component::Button(_) if values.is_empty() => Ok(()),
        Component::StringSelect(s) => {
            count(values.len(), s.min_values, s.max_values)?;
            if values
                .iter()
                .all(|v| s.options.iter().any(|o| &o.value == v))
            {
                Ok(())
            } else {
                Err(bad(F))
            }
        }
        Component::UserSelect(s) => {
            count(values.len(), s.min_values, s.max_values)?;
            values
                .iter()
                .try_for_each(|v| lookup.member(v, F).map(|_| ()))
        }
        Component::RoleSelect(s) => {
            count(values.len(), s.min_values, s.max_values)?;
            values
                .iter()
                .try_for_each(|v| lookup.role(v, F).map(|_| ()))
        }
        Component::MentionableSelect(s) => {
            count(values.len(), s.min_values, s.max_values)?;
            values.iter().try_for_each(|v| lookup.mentionable(v, F))
        }
        Component::ChannelSelect(s) => {
            count(values.len(), s.min_values, s.max_values)?;
            values
                .iter()
                .try_for_each(|v| lookup.channel(v, &s.channel_types, F).map(|_| ()))
        }
        _ => Err(bad(F)),
    }
}

/// The ephemeral original response `message_id` shown to `invoker`, as a message record.
fn ephemeral_message(
    ctx: &Ctx<'_>,
    invoker: &Actor,
    view: &ChannelView,
    message_id: MessageId,
) -> Result<MessageRecord, ServiceError> {
    let row = interactions::ephemeral_source(
        ctx.tx,
        invoker.community,
        view.id(),
        invoker.id(),
        message_id,
        ctx.now_ms,
    )?
    .ok_or_else(ErrorBody::not_found)?;
    let text = row.ephemeral_message.ok_or_else(ErrorBody::not_found)?;
    let m: Message =
        serde_json::from_str(&text).map_err(|e| ServiceError::Internal(e.to_string()))?;
    Ok(MessageRecord {
        message_id: m.message_id,
        channel_id: view.id(),
        created_seq: 0,
        author: m.author_id,
        content: Some(m.content),
        reply_to: None,
        flags: 0,
        policy_rev: view.rec.history_rev,
        created_at: m.created_at,
        edited_at: m.edited_at,
        embeds: m.embeds,
        wire_flags: m.flags,
        components: m.components,
        interaction_metadata: m.interaction_metadata,
        mentions: m.mentions,
    })
}

/// A component interaction: the message is readable by the invoker and was sent by an
/// enabled bot, and holds an enabled interactive component with `custom_id`.
pub(crate) fn component(
    ctx: &Ctx<'_>,
    invoker: &Actor,
    view: &ChannelView,
    message_id: MessageId,
    custom_id: &str,
    chosen: &[String],
) -> Result<Prepared, ServiceError> {
    let mut lookup = Lookup::new(ctx, invoker);
    let msg = match lookup.readable_message(message_id, view)? {
        Some(m) => m,
        // An ephemeral reply to this invoker: never stored as a channel message, but kept
        // with its interaction while that lives.
        None => ephemeral_message(ctx, invoker, view, message_id)?,
    };
    let bot = interactions::bot_of_member(ctx.tx, invoker.community, msg.author)?
        .ok_or_else(|| bad("data.message_id"))?;
    let found =
        find_interactive(&msg.components, custom_id).ok_or_else(|| bad("data.custom_id"))?;
    values(&mut lookup, found, chosen)?;
    Ok(Prepared {
        data: InteractionData::Component {
            custom_id: custom_id.to_owned(),
            component_type: found.kind(),
            values: chosen.to_vec(),
            resolved: lookup.resolved,
        },
        bot,
        name: None,
        message_id: Some(msg.message_id),
        message: Some(msg),
    })
}
