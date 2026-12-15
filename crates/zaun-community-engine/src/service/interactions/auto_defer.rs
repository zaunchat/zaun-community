//! Auto-defer for external bots (specification §8.14): an interaction an external bot has not
//! answered 2.5 s after the engine created it is answered for it, as the hosted-bot runtime
//! does for hosted bots: an ephemeral `DEFERRED_CHANNEL_MESSAGE_WITH_SOURCE` (5, `EPHEMERAL`)
//! for a command or a modal submission, `DEFERRED_UPDATE_MESSAGE` (6, nothing visible) for a
//! component. Nothing shows in the channel on the bot's behalf. The bot's own
//! `interaction.respond` is then `CONFLICT{invalid_state}`, and it answers with
//! `interaction.original.edit` or `interaction.followup` instead.
//!
//! It runs on the engine's one-second timer pass, before the timeout check, so it lands
//! between 2.5 s and 3.5 s and an external bot's interaction is deferred rather than failed.

use rusqlite::Connection;
use zaun_community_protocol::command::bot::{LogKind, LogLevel};
use zaun_community_protocol::command::object::{Mentions, Message, MessageKind, flags};
use zaun_community_protocol::event::{EphemeralOp, InteractionMessage};
use zaun_community_protocol::ids::MessageId;
use zaun_community_protocol::limits::INTERACTION_ANSWER_MS;

use crate::prelude::*;
use crate::repo::interactions::InteractionRow;
use crate::repo::{bot_logs, interactions};
use crate::service::LiveEvent;
use crate::service::common::event_json::envelope;
use crate::service::interactions::reply::metadata;

/// How long after its creation an interaction is deferred for its bot.
pub(crate) const AUTO_DEFER_MS: u64 = 2_500;

/// Defers the external bots' interactions created at least [`AUTO_DEFER_MS`] before `now`
/// and still unanswered; returns the live events to push.
///
/// # Errors
/// SQLite, randomness and serialisation errors.
pub(crate) fn auto_defer(tx: &Connection, now: u64) -> Result<Vec<LiveEvent>, ServiceError> {
    let answer_by = now.saturating_add(INTERACTION_ANSWER_MS - AUTO_DEFER_MS);
    let mut out = Vec::new();
    for (c, mut row) in interactions::external_waiting(tx, answer_by)? {
        row.state = "deferred".to_owned();
        if row.kind == 3 {
            // Type 6: the component's message is the original; nothing is shown.
            row.original_id = row.message_id;
        } else {
            let Some(bot) = interactions::bot(tx, c, row.bot_id)? else {
                continue;
            };
            let message = loading(&row, bot.member_id, now)?;
            row.original_id = Some(message.message_id);
            row.ephemeral = true;
            row.ephemeral_message = Some(
                serde_json::to_string(&message)
                    .map_err(|e| ServiceError::Internal(e.to_string()))?,
            );
            let event = Event::InteractionMessage(InteractionMessage {
                interaction_id: row.id,
                op: EphemeralOp::Created,
                message: Some(Box::new(message)),
            });
            let json = envelope(&event, c, Some(row.channel_id), "live", now, None)
                .map_err(|e| ServiceError::Internal(e.to_string()))?;
            out.push(LiveEvent {
                community: c,
                audience: Audience::Members(vec![row.invoker]),
                json,
            });
        }
        interactions::save(tx, c, &row)?;
        let note = bot_logs::NewEntry {
            at: now,
            level: LogLevel::Warn,
            kind: Some(LogKind::Slow),
            text: format!(
                "interaction {} not answered within {AUTO_DEFER_MS} ms: deferred for the bot",
                row.id.to_b64()
            ),
        };
        bot_logs::insert(tx, c, row.bot_id, &note, now)?;
    }
    Ok(out)
}

/// The bot's ephemeral loading message, to the invoker only, as a type 5 with `EPHEMERAL`
/// makes it.
fn loading(row: &InteractionRow, bot: MemberId, now: u64) -> Result<Message, ServiceError> {
    Ok(Message {
        message_id: MessageId::random()?,
        channel_id: row.channel_id,
        sequence: 0,
        author_id: bot,
        created_at: now,
        edited_at: None,
        content: String::new(),
        embeds: Vec::new(),
        components: Vec::new(),
        flags: flags::EPHEMERAL | flags::LOADING,
        interaction_metadata: Some(Box::new(metadata(row)?)),
        reply_to: None,
        mentions: Mentions::default(),
        attachments: Vec::new(),
        sticker_ids: Vec::new(),
        reactions: Vec::new(),
        kind: MessageKind::Default,
        reference: None,
        pinned: false,
        sealed: None,
    })
}
