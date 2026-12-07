//! `message.search` at scale: what the index costs `message.send` (with and without its
//! triggers, on a small and on a large store), how large it is beside the messages, and how
//! long typical searches take at p50 and p99 over a history of `messages` messages.

use crate::prelude::*;

use zaun_community_engine::conn::ACTIVE_MS;
use zaun_community_engine::db::{DbError, Writer};
use zaun_community_protocol::ids::MemberId;

use crate::scenario::{search_load, search_queries};
use crate::simulation::online::{View, bring_online, poll, post_after};

/// Members posting and searching.
const ONLINE_MAX: usize = 10;
/// Posts per `message.send` cost sample.
const SENDS: usize = 2_000;
/// Simulated time between posts, ms: under the member's message limit.
const SEND_GAP_MS: u64 = 600;

/// Runs every phase; rows go under `send`, `load`, `index` and `search`.
///
/// # Errors
/// Any protocol, engine or SQLite failure.
pub fn run(sim: &mut Sim, members: &[usize], messages: usize, report: &mut Report) -> Result<()> {
    let online = &members[..members.len().min(ONLINE_MAX)];
    sim.clock.advance(ACTIVE_MS + 60_000);
    sim.tick();
    bring_online(sim, online, online[0], View::All)?;
    sim.take_meter();
    sends(sim, online, "send, small store, indexed", report)?;
    let triggers = drop_triggers(sim)?;
    sends(sim, online, "send, small store, no index", report)?;
    restore_triggers(sim, &triggers)?;
    let authors: Vec<MemberId> = online
        .iter()
        .filter_map(|&i| sim.nodes[i].binding.map(|b| b.member_id))
        .collect();
    let ns = search_load::load(sim, &authors, messages)?;
    report.row("load", "messages loaded", messages.to_string());
    report.row(
        "load",
        "insert + index, per message",
        us(ns / messages.max(1) as u64),
    );
    sizes(sim, report)?;
    sends(sim, online, "send, large store, indexed", report)?;
    search_queries::run(sim, online[0], report)
}

/// [`SENDS`] posts from `online` in turn; their `message.send` engine time.
fn sends(sim: &mut Sim, online: &[usize], phase: &str, report: &mut Report) -> Result<()> {
    for p in 0..SENDS {
        post_after(sim, online[p % online.len()], p, SEND_GAP_MS)?;
        if p % 10 == 9 {
            poll(sim, online);
        }
    }
    let m = sim.take_meter();
    report.latency(phase, "handle(message.send)", &m.of("message.send"));
    Ok(())
}

/// Drops the index's triggers, returning their SQL to restore them.
fn drop_triggers(sim: &Sim) -> Result<Vec<(String, String)>> {
    let mut side = Writer::open(&sim.db_path)?;
    Ok(side.transaction(|tx| -> std::result::Result<_, DbError> {
        let mut stmt = tx.prepare(
            "SELECT name, sql FROM sqlite_master WHERE type = 'trigger' \
             AND name LIKE 'messages_search_%'",
        )?;
        let all: Vec<(String, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<_, _>>()?;
        for (name, _) in &all {
            tx.execute_batch(&format!("DROP TRIGGER {name}"))?;
        }
        Ok(all)
    })?)
}

/// Recreates the triggers [`drop_triggers`] dropped. The messages posted meanwhile stay out
/// of the index; the searches below never look for them.
fn restore_triggers(sim: &Sim, triggers: &[(String, String)]) -> Result<()> {
    let mut side = Writer::open(&sim.db_path)?;
    side.transaction(|tx| -> std::result::Result<_, DbError> {
        for (_, sql) in triggers {
            tx.execute_batch(sql)?;
        }
        Ok(())
    })?;
    Ok(())
}

/// The index's size beside the messages', from `dbstat`.
fn sizes(sim: &Sim, report: &mut Report) -> Result<()> {
    let side = Writer::open(&sim.db_path)?;
    let size = |like: &str| -> Result<u64> {
        let sql = format!("SELECT coalesce(sum(pgsize), 0) FROM dbstat WHERE name LIKE '{like}'");
        Ok(side.conn().query_row(&sql, [], |r| r.get::<_, i64>(0))? as u64)
    };
    let messages =
        size("messages")? + size("messages_by_%")? + size("sqlite_autoindex_messages_%")?;
    let fts = size("message_fts%")?;
    let map = size("message_search")?
        + size("message_search_by_doc")?
        + size("sqlite_autoindex_message_search_%")?;
    report.row("index", "messages table + its indexes", mib(messages));
    report.row("index", "message_fts (all shadow tables)", mib(fts));
    report.row("index", "message_search map + indexes", mib(map));
    report.row(
        "index",
        "index / messages",
        format!("{:.2}", (fts + map) as f64 / messages.max(1) as f64),
    );
    report.resources("index", sim);
    Ok(())
}
