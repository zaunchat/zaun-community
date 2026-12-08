//! `bot.logs` (§8.13): an installed bot's recent log entries, newest first. The owner's alone
//! (a bot may log message content it saw); every read is audited. Works while the host has
//! bots turned off, as `bot.list` does.

use serde_json::json;
use zaun_community_protocol::command::bot::{LogKind, LogLevel, LogPage, Logs};
use zaun_community_protocol::ids::BotId;
use zaun_community_protocol::limits::BOT_LOGS_PAGE;

use crate::prelude::*;
use crate::repo::bot_logs;
use crate::service::bots::shared::{found, owner_community};

/// `bot.logs`.
///
/// # Errors
/// `FORBIDDEN` (not the owner), `NOT_FOUND`, `BAD_REQUEST{field:"before"}`, `INTERNAL`.
pub(crate) fn logs(ctx: &mut Ctx<'_>, body: &Logs) -> Handled {
    let c = owner_community(ctx)?;
    let row = found(ctx, c, body.bot_id)?;
    let before = body
        .before_seq()
        .map_err(|_| ErrorBody::bad_request(Some("before")))?;
    let limit = body.limit.map_or(BOT_LOGS_PAGE, |n| n as usize);
    let min = body.level.unwrap_or(LogLevel::Trace);
    let (entries, more) = bot_logs::page(ctx.tx, c, body.bot_id, before, limit, min, ctx.now_ms)?;
    let next = if more {
        entries.last().map(|e| e.cursor.clone())
    } else {
        None
    };
    ctx.audit(
        "bot.logs",
        ("member", Some(row.member_id.as_bytes().to_vec())),
        None,
        None,
        &json!({}),
    )?;
    ok(&LogPage { entries, next })
}

/// Adds the host's note about bot `bot` to its log (`bot.logs`), in the command's
/// transaction.
///
/// # Errors
/// SQLite errors.
pub(crate) fn note(
    ctx: &Ctx<'_>,
    c: CommunityId,
    bot: BotId,
    kind: LogKind,
    level: LogLevel,
    text: &str,
) -> Result<(), ServiceError> {
    let entry = bot_logs::NewEntry {
        at: ctx.now_ms,
        level,
        kind: Some(kind),
        text: text.to_owned(),
    };
    bot_logs::insert(ctx.tx, c, bot, &entry, ctx.now_ms)?;
    Ok(())
}
