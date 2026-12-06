//! The distributor's per-recipient work as it runs now (`distrib/cache.rs`): every
//! recipient's member row, roles and floor read at once in one read transaction, and
//! `channel_permissions` computed once per class of equal inputs (`SharedResolutions`),
//! against resolving each member on its own.

use crate::prelude::*;

use zaun_community_engine::db::Writer;
use zaun_community_engine::repo::floors;
use zaun_community_engine::service::{Actor, ChannelView, CommunityScope, SharedResolutions};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};

/// Times the batched reads and the resolutions over `ids` and adds the rows.
///
/// # Errors
/// SQLite errors.
pub fn run(
    side: &Writer,
    (c, ch, now): (CommunityId, ChannelId, u64),
    ids: &[MemberId],
    report: &mut Report,
) -> Result<()> {
    let conn = side.conn();
    let n = (ids.len() as u64).max(1);
    let mean = |sw: Stopwatch| us(sw.ns() / n);
    // Resolution alone takes nanoseconds per member.
    let mean_ns = |sw: Stopwatch| format!("{} ns", sw.ns() / n);
    side.begin_read()?;
    let sw = Stopwatch::start();
    let scope = CommunityScope::load(conn, c, now)?;
    let actors = scope.actors(conn, ids)?;
    let found = floors::of_members(conn, c, ch, ids)?;
    let read = mean(sw);
    side.end_read()?;
    report.row(
        "profile",
        "batched reads in one read transaction (scope, actors, floors): mean per member",
        read,
    );
    let Some(view) = ChannelView::load(conn, c, ch)? else {
        return Err("no channel".into());
    };
    let actors: Vec<&Actor> = ids.iter().filter_map(|m| actors.get(m)).collect();
    let sw = Stopwatch::start();
    let mut viewers: i64 = 0;
    for a in &actors {
        viewers += i64::from(a.resolver(now).channel(&view.input()).effective.bits() != 0);
    }
    report.row(
        "profile",
        "channel_permissions, each member on its own: mean per member",
        mean_ns(sw),
    );
    let mut shared = SharedResolutions::new(view, now);
    let sw = Stopwatch::start();
    for a in &actors {
        viewers -= i64::from(shared.of(a).effective.bits() != 0);
    }
    let row = format!(
        "channel_permissions shared ({} computed for {} members): mean per member",
        shared.computed(),
        actors.len()
    );
    report.row("profile", &row, mean_ns(sw));
    if viewers != 0 || found.len() > ids.len() {
        return Err("shared resolutions differ".into());
    }
    Ok(())
}
