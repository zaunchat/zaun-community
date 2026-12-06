//! A report as each viewer may see it (specification §8.10, permissions §4.6) and the
//! `report.created` / `report.updated` announcements (§9.2).

use rusqlite::Connection;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::object::{Evidence, Report, Resolution, message_json_len};
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::{CommunityId, MemberId};
use zaun_community_protocol::limits::REPORT_SNAPSHOT_BYTES;

use crate::repo::moderation::evidence;
use crate::repo::moderation::evidence::EvidenceRow;
use crate::repo::moderation::reports::ReportRow;
use crate::service::common::budget::Budget;
use crate::service::lockdown::emit::Groups;
use crate::service::reports::reporter::reporter_for;
use crate::service::{Actor, Audience, ChannelView, ServiceError, resolve_audience};

/// Who is looking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Viewer {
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
        omitted: false,
        redacted: !visible,
    })
}

/// Leaves out the snapshots before item `from`, and those after it beyond
/// `REPORT_SNAPSHOT_BYTES` (the first from `from` on always stays), marking them `omitted`;
/// returns the index of the first one left out after `from`, the next `evidence_from`.
fn fit_snapshots(items: &mut [Evidence], from: usize) -> Option<u32> {
    let mut budget = Budget::new(REPORT_SNAPSHOT_BYTES);
    let mut next = None;
    for (i, item) in items.iter_mut().enumerate() {
        let Some(content) = item.content_snapshot.as_deref() else {
            continue;
        };
        let size = message_json_len(content, &item.embeds_snapshot);
        if i >= from && next.is_none() && budget.take(size) {
            continue;
        }
        if i >= from && next.is_none() {
            next = u32::try_from(i).ok();
        }
        item.content_snapshot = None;
        item.embeds_snapshot.clear();
        item.omitted = true;
    }
    next
}

/// `row` as `viewer` sees it at `now`, with the evidence snapshots from item `from` on that
/// fit (`fit_snapshots`).
// SPEC: "without other reporters' data" (§8.10) and "the reporter sees only the status of
// their own reports" (governance §12) are read as: the reporter gets their own submission and
// its status, never the resolution (outcome, moderator note, moderator id).
///
/// # Errors
/// SQLite errors.
pub(crate) fn render(
    tx: &Connection,
    c: CommunityId,
    row: &ReportRow,
    viewer: (&Actor, Viewer),
    now: u64,
    from: usize,
) -> rusqlite::Result<Report> {
    let mut items = Vec::new();
    for e in evidence::list(tx, c, row.id)? {
        items.push(evidence(tx, c, viewer.0, now, e)?);
    }
    let evidence_next = fit_snapshots(&mut items, from);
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
        evidence_next,
        reporter_id: reporter_for(tx, c, row, viewer.0, now)?,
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
pub(crate) fn announce(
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
            groups.add(m, render(tx, c, row, (&viewer, Viewer::Moderator), now, 0)?)?;
        }
    }
    // The envelope's `actor_id` of `report.created` is the reporter: shown only where
    // `reporter_id` is (S12).
    let by = |r: &Report| if created { r.reporter_id } else { Some(actor) };
    let make = |r: Report| {
        if created {
            Event::ReportCreated(Box::new(r))
        } else {
            Event::ReportUpdated(Box::new(r))
        }
    };
    groups.emit(tx, c, now, by, make)
}
