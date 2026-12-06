//! A cheap profile of the distributor's per-recipient work: the reads it makes for every
//! recipient of every channel event, timed one by one on a second connection to the same
//! `host.db` (only reads, after the engine has gone idle), and the database's size by table
//! (`dbstat`). `Actor::load` is what a command reads; the distributor reads the
//! community-wide part once per drain batch (`CommunityScope::load`); `CommunityScope::actor`
//! and `delivery::floor` are the per-recipient reads it made before reading every recipient
//! at once (`measure/batched.rs`).

use crate::prelude::*;

use zaun_community_engine::db::Writer;
use zaun_community_engine::repo::{communities, delivery, members};
use zaun_community_engine::service::{Actor, CommunityScope, floor_of};
use zaun_community_protocol::ids::MemberId;

/// Members sampled.
const SAMPLE: usize = 1_000;

/// Times each read over up to [`SAMPLE`] members and adds the rows.
///
/// # Errors
/// SQLite errors.
pub fn run(sim: &Sim, report: &mut Report) -> Result<()> {
    // The engine's own opener, so that this crate needs no SQLite dependency of its own. The
    // database is already migrated, so opening it writes nothing; this connection only reads.
    let side = Writer::open(&sim.db_path)?;
    let conn = side.conn();
    let (Some(c), Some(ch)) = (sim.community, sim.general) else {
        return Err("no community".into());
    };
    let now = sim.now();
    let ids: Vec<MemberId> = sim
        .nodes
        .iter()
        .filter_map(|n| n.binding.map(|b| b.member_id))
        .take(SAMPLE)
        .collect();
    let n = ids.len() as u64;
    let mut actors = Vec::with_capacity(ids.len());
    let sw = Stopwatch::start();
    let scope = CommunityScope::load(conn, c, now)?;
    report.row(
        "profile",
        "CommunityScope::load (once per drain batch)",
        us(sw.ns()),
    );
    let mut time = |what: &str, f: &mut dyn FnMut(MemberId) -> Result<()>| -> Result<()> {
        let sw = Stopwatch::start();
        for &m in &ids {
            f(m)?;
        }
        let row = format!("{what}: mean per member");
        report.row("profile", &row, us(sw.ns() / n.max(1)));
        Ok(())
    };
    time("Actor::load (8 queries)", &mut |m| {
        actors.extend(Actor::load(conn, c, m, now)?);
        Ok(())
    })?;
    time(
        "CommunityScope::actor (distributor, per recipient)",
        &mut |m| {
            scope.actor(conn, m)?;
            Ok(())
        },
    )?;
    time("members::get", &mut |m| {
        members::get(conn, c, m)?;
        Ok(())
    })?;
    time("communities::get (descriptor blobs)", &mut |_| {
        communities::get(conn, c)?;
        Ok(())
    })?;
    time("delivery::floor", &mut |m| {
        delivery::floor(conn, c, m, ch)?;
        Ok(())
    })?;
    side.begin_read()?;
    time("delivery::floor, all in one read transaction", &mut |m| {
        delivery::floor(conn, c, m, ch)?;
        Ok(())
    })?;
    time(
        "CommunityScope::actor, all in one read transaction",
        &mut |m| {
            scope.actor(conn, m)?;
            Ok(())
        },
    )?;
    side.end_read()?;
    time("uncached `SELECT 1` (prepare + step)", &mut |_| {
        conn.query_row("SELECT 1", [], |r| r.get::<_, i64>(0))?;
        Ok(())
    })?;
    time("cached `SELECT 1` (step only)", &mut |_| {
        conn.prepare_cached("SELECT 1")?
            .query_row([], |r| r.get::<_, i64>(0))?;
        Ok(())
    })?;
    let sw = Stopwatch::start();
    for a in &actors {
        floor_of(conn, a, ch)?;
    }
    let mean = sw.ns() / (actors.len() as u64).max(1);
    report.row("profile", "floor_of: mean per member", us(mean));
    crate::measure::batched::run(&side, (c, ch, now), &ids, report)?;
    tables(&side, report)
}

/// The largest tables and indexes by bytes on disk.
fn tables(side: &Writer, report: &mut Report) -> Result<()> {
    let mut stmt = side.conn().prepare(
        "SELECT name, sum(pgsize) AS bytes FROM dbstat GROUP BY name ORDER BY bytes DESC LIMIT 6",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    for row in rows {
        let (name, bytes) = row?;
        let bytes = u64::try_from(bytes).unwrap_or(0);
        report.row("db", &format!("table/index `{name}`"), mib(bytes));
    }
    Ok(())
}
