//! Review bots' flags (§8.13 "Review"): once the flagged post or edit is published, one report
//! per flag to the `MANAGE_REPORTS` holders, the bot as its reporter and the message as its
//! evidence, in the publishing transaction (so the snapshot is the published text). A bot
//! cannot file reports itself (`report.create`); the host files these for it, within the
//! community's cap on unresolved reports (past it a flag files nothing).

use zaun_community_protocol::command::object::{ReportCategory, ReportStatus, ReportTarget};
use zaun_community_protocol::ids::{MessageId, ReportId};

use crate::prelude::*;
use crate::repo::messages;
use crate::repo::moderation::evidence::{self, EvidenceRow};
use crate::repo::moderation::report_status;
use crate::repo::moderation::reports::{self, ReportRow};
use crate::service::reports::create::OPEN_PER_COMMUNITY;
use crate::service::reports::view::announce;

/// Files the reports of the flags this run carries, about message `id` of `author`.
///
/// # Errors
/// SQLite or serialisation errors (`INTERNAL`).
pub(crate) fn file(ctx: &mut Ctx<'_>, author: &Actor, id: MessageId) -> Result<(), ServiceError> {
    let Some(pass) = &ctx.review else {
        return Ok(());
    };
    if pass.flags.is_empty() {
        return Ok(());
    }
    let flags = pass.flags.clone();
    let (c, now) = (author.community, ctx.now_ms);
    let Some(msg) = messages::get(ctx.tx, c, id)? else {
        return Ok(());
    };
    for (bot, reason) in flags {
        if report_status::unresolved(ctx.tx, c, None)? >= OPEN_PER_COMMUNITY {
            break;
        }
        let row = ReportRow {
            id: ctx.new_id(ReportId::random)?,
            reporter: bot,
            target: ReportTarget::Message(id),
            target_member: author.id(),
            category: ReportCategory::Other,
            description: Some(reason),
            status: ReportStatus::Open,
            reviewer: None,
            outcome: None,
            note: None,
            created_at: now,
            closed_at: None,
        };
        reports::insert(ctx.tx, c, &row)?;
        let e = EvidenceRow {
            channel: msg.channel_id,
            message: id,
            author: author.id(),
            snapshot: msg.content.clone(),
            embeds: msg.embeds.clone(),
            message_at: msg.created_at,
        };
        evidence::insert(ctx.tx, c, row.id, 0, &e)?;
        announce(ctx.tx, c, now, bot, &row, true)?;
    }
    Ok(())
}
