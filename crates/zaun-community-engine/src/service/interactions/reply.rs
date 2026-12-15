//! A bot's message in answer to an interaction: in the channel (stored, with
//! `interaction_metadata`), or ephemeral (to the invoker only, never stored) (§8.14).

use zaun_community_protocol::command::object::{
    InteractionMetadata, InteractionType, Message, MessageBody, MessageKind, assign_ids, flags,
};
use zaun_community_protocol::event::{EphemeralOp, InteractionMessage};
use zaun_community_protocol::ids::MessageId;

use crate::prelude::*;
use crate::repo::interactions::InteractionRow;
use crate::service::interactions::post::{Post, component_files, post};
use crate::service::messages::mentions::honoured_mentions;
use crate::service::messages::send::{embed_pictures, has_link, own_uploads, within_json_max};

/// Where a reply went.
pub(crate) struct Replied {
    /// The channel message, or the ephemeral message's synthetic id.
    pub id: MessageId,
    /// The ephemeral message as JSON (kept for later edits), when ephemeral.
    pub ephemeral: Option<String>,
}

/// The interaction's channel, which the bot must be able to view.
pub(crate) fn channel(
    ctx: &Ctx<'_>,
    bot: &Actor,
    row: &InteractionRow,
) -> Result<ChannelView, ServiceError> {
    ChannelView::load(ctx.tx, bot.community, row.channel_id)?
        .filter(|v| v.visible_to(bot, ctx.now_ms))
        .ok_or_else(|| ErrorBody::not_found().into())
}

pub(crate) fn metadata(row: &InteractionRow) -> Result<InteractionMetadata, ServiceError> {
    let kind = InteractionType::try_from(row.kind).map_err(ServiceError::Internal)?;
    Ok(InteractionMetadata {
        interaction_id: row.id,
        kind,
        name: row.name.clone(),
        member_id: row.invoker,
        options: row
            .options
            .as_deref()
            .and_then(|json| serde_json::from_str(json).ok())
            .unwrap_or_default(),
    })
}

/// Sends `body` (plus `extra` flags, e.g. `LOADING`) as the bot's answer to `row`.
pub(crate) fn send(
    ctx: &mut Ctx<'_>,
    bot: &Actor,
    row: &InteractionRow,
    body: &MessageBody,
    extra: u32,
) -> Result<Replied, ServiceError> {
    let view = channel(ctx, bot, row)?;
    let wire_flags = body.flag_bits() | extra;
    let content = body.content.clone().unwrap_or_default();
    let embeds = body.embeds.clone().unwrap_or_default();
    let mut components = body.components.clone().unwrap_or_default();
    assign_ids(&mut components);
    within_json_max(&content, &embeds, &components)?;
    let meta = metadata(row)?;
    let mut needed = Permissions::VIEW_CHANNEL;
    if !embeds.is_empty() || has_link(&content) {
        needed |= Permissions::EMBED_LINKS;
    }
    if wire_flags & flags::EPHEMERAL != 0 {
        if !body.attachments.is_empty() {
            return Err(ErrorBody::bad_request(Some("attachments")).into());
        }
        // The same checks as a channel reply: an ephemeral message only reaches the invoker,
        // but it shows the same things (and holds no attachments for pictures to name).
        let chp = bot.resolver(ctx.now_ms).channel(&view.input());
        chp.require(needed).map_err(|d| ctx.deny(&d))?;
        embed_pictures(&embeds, &[])?;
        component_files(&components, &[])?;
        let mentions =
            honoured_mentions(ctx, bot, &chp, body.mentions.clone().unwrap_or_default())?;
        let message = Message {
            message_id: ctx.new_id(MessageId::random)?,
            channel_id: view.id(),
            sequence: 0,
            author_id: bot.id(),
            created_at: ctx.now_ms,
            edited_at: None,
            content,
            embeds,
            components,
            flags: wire_flags,
            interaction_metadata: Some(Box::new(meta)),
            reply_to: None,
            mentions,
            attachments: Vec::new(),
            sticker_ids: Vec::new(),
            reactions: Vec::new(),
            kind: MessageKind::Default,
            reference: None,
            pinned: false,
            sealed: None,
        };
        let id = message.message_id;
        let json = ephemeral(ctx, row, EphemeralOp::Created, Some(message))?;
        return Ok(Replied {
            id,
            ephemeral: json,
        });
    }
    if !body.attachments.is_empty() {
        needed |= Permissions::ATTACH_FILES;
    }
    let chp = bot.resolver(ctx.now_ms).channel(&view.input());
    chp.require(needed).map_err(|d| ctx.deny(&d))?;
    let files = own_uploads(ctx, bot, view.id(), &body.attachments)?;
    embed_pictures(&embeds, &files)?;
    component_files(&components, &files)?;
    let mentions = honoured_mentions(ctx, bot, &chp, body.mentions.clone().unwrap_or_default())?;
    let p = Post {
        id: None,
        content,
        embeds,
        components,
        wire_flags,
        metadata: Some(Box::new(meta)),
        reply_to: None,
        mentions,
        files,
        stickers: Vec::new(),
        kind: MessageKind::Default,
        reference: None,
        sealed: None,
    };
    let (id, _) = post(ctx, bot, &view, p)?;
    Ok(Replied {
        id,
        ephemeral: None,
    })
}

/// Sends `interaction.message` to the invoker; returns the message JSON to keep.
pub(crate) fn ephemeral(
    ctx: &mut Ctx<'_>,
    row: &InteractionRow,
    op: EphemeralOp,
    message: Option<Message>,
) -> Result<Option<String>, ServiceError> {
    let json = message
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|e| ServiceError::Internal(e.to_string()))?;
    let event = Event::InteractionMessage(InteractionMessage {
        interaction_id: row.id,
        op,
        message: message.map(Box::new),
    });
    ctx.emit_live_at(
        Audience::Members(vec![row.invoker]),
        Some(row.channel_id),
        &event,
    )?;
    Ok(json)
}
