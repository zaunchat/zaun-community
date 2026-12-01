//! A report as each viewer may see it (specification §8.10, permissions §4.6) and the
//! `report.created` / `report.updated` announcements (§9.2).

use rusqlite::Connection;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::object::{Evidence, Report, Resolution};
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::{CommunityId, MemberId};

use super::lock_emit::Groups;
use super::mod_evidence::{self, EvidenceRow};
use super::mod_reports::ReportRow;
use super::{Actor, Audience, ChannelView, ServiceError, resolve_audience};

/// Who is looking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Viewer {
    /// A `MANAGE_REPORTS` holder (never the reported member).
    Moderator,
    /// The reporter reading their own report.
    Reporter,
}

/// Evidence item `e` for `viewer`: the snapshot only when it can view the channel now;
/// otherwise `redacted: true` (permissions §4.6).
fn evidence(
    tx: &Connection,
    c: CommunityId,
    viewer: &Actor,
    now: u64,
    e: EvidenceRow,
) -> rusqlite::Result<Evidence> {
    let visible = ChannelView::load(tx, c, e.channel)?.is_some_and(|v| v.visible_to(viewer, now));
    Ok(Evidence {
        channel_id: e.channel,
        message_id: e.message,
        content_snapshot: if visible { e.snapshot } else { None },
        embeds_snapshot: if visible { e.embeds } else { Vec::new() },
        redacted: !visible,
    })
}

/// `row` as `viewer` sees it at `now`.
// SPEC: "without other reporters' data" (§8.10) and "the reporter sees only the status of
// their own reports" (governance §12) are read as: the reporter gets their own submission and
// its status, never the resolution (outcome, moderator note, moderator id).
///
/// # Errors
/// SQLite errors.
pub(super) fn render(
    tx: &Connection,
    c: CommunityId,
    row: &ReportRow,
    viewer: (&Actor, Viewer),
    now: u64,
) -> rusqlite::Result<Report> {
    let mut items = Vec::new();
    for e in mod_evidence::list(tx, c, row.id)? {
        items.push(evidence(tx, c, viewer.0, now, e)?);
    }
    let resolution = match (viewer.1, row.outcome, row.reviewer, row.closed_at) {
        (Viewer::Moderator, Some(outcome), Some(actor_id), Some(at)) => Some(Resolution {
            outcome,
            note: row.note.clone(),
            actor_id,
            at,
        }),
        _ => None,
    };
    Ok(Report {
        report_id: row.id,
        category: row.category,
        description: row.description.clone(),
        target: row.target,
        evidence: items,
        reporter_id: row.reporter,
        status: row.status,
        resolution,
        created_at: row.created_at,
    })
}

/// Appends `report.created` (`created`) or `report.updated` to the streams of the
/// `MANAGE_REPORTS` holders, never the reported member, each with its own redactions.
///
/// # Errors
/// SQLite or serialisation errors (`INTERNAL`).
pub(super) fn announce(
    tx: &Connection,
    c: CommunityId,
    now: u64,
    actor: MemberId,
    row: &ReportRow,
    created: bool,
) -> Result<(), ServiceError> {
    let audience = Audience::Permission(Permissions::MANAGE_REPORTS);
    let mut groups = Groups::new();
    for m in resolve_audience(tx, c, &audience, now)? {
        if m == row.target_member {
            continue;
        }
        if let Some(viewer) = Actor::load(tx, c, m, now)? {
            groups.add(m, render(tx, c, row, (&viewer, Viewer::Moderator), now)?)?;
        }
    }
    let make = |r: Report| {
        if created {
            Event::ReportCreated(Box::new(r))
        } else {
            Event::ReportUpdated(Box::new(r))
        }
    };
    groups.emit(tx, c, now, |_| Some(actor), make)
}
