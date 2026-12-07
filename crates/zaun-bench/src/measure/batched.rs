//! The distributor's per-recipient work as it runs now (`distrib/cache.rs`): every
//! recipient's member row, roles and floor read at once in one read transaction, then
//! `channel_permissions` resolved for each member.

use crate::prelude::*;

use zaun_community_engine::db::Writer;
use zaun_community_engine::repo::floors;
use zaun_community_engine::service::{Actor, ChannelView, CommunityScope};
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
    let input = view.input();
    let sw = Stopwatch::start();
    let viewers = actors
        .iter()
        .filter(|a| a.resolver(now).channel(&input).effective.bits() != 0)
        .count();
    report.row(
        "profile",
        "channel_permissions, each member on its own: mean per member",
        mean_ns(sw),
    );
    if viewers > actors.len() || found.len() > ids.len() {
        return Err("more results than members".into());
    }
    Ok(())
}
