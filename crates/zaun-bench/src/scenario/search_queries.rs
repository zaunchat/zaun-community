//! Typical searches over the loaded history, each repeated and timed in the engine: p50 and
//! p99 of `handle(message.search)`, how many matched, and how many ran out of budget.

use crate::prelude::*;

use zaun_community_engine::db::budget::Limits;
use zaun_community_protocol::command::message::{HasKind, Search, SearchPage, SearchSort};
use zaun_community_protocol::error_code::ErrorCode;

use crate::scenario::search_load::{COMMON, RARE};
use crate::simulation::setup::send;

/// Runs of each search.
const RUNS: usize = 40;
/// Simulated time between two searches, ms: under the member's `search` limit (20 a minute).
const GAP_MS: u64 = 3_100;

/// The searches: a label and the body.
fn searches(sim: &Sim, me: usize) -> Vec<(&'static str, Search)> {
    let words = |c: &str| Search {
        content: Some(c.to_owned()),
        ..Search::default()
    };
    let author = sim.nodes[me].binding.map(|b| b.member_id);
    vec![
        ("common word (10 %)", words(COMMON)),
        ("rare word (0.01 %)", words(RARE)),
        ("two vocabulary words", words("kalo mine")),
        ("phrase", words("\"kalo lo\"")),
        ("prefix ka*", words("ka*")),
        (
            "common word, relevance",
            Search {
                sort: Some(SearchSort::Relevance),
                ..words(COMMON)
            },
        ),
        (
            "common word, oldest",
            Search {
                sort: Some(SearchSort::Oldest),
                ..words(COMMON)
            },
        ),
        (
            "common word, from: one of 10",
            Search {
                author_ids: author.into_iter().collect(),
                ..words(COMMON)
            },
        ),
        (
            "from: alone",
            Search {
                author_ids: author.into_iter().collect(),
                ..Search::default()
            },
        ),
        (
            "has:link alone (2 %)",
            Search {
                has: vec![HasKind::Link],
                ..Search::default()
            },
        ),
        (
            "in:general alone",
            Search {
                channel_ids: sim.general.into_iter().collect(),
                ..Search::default()
            },
        ),
        (
            "rare word, after a recent time",
            Search {
                after: Some(sim.now() - 3_600_000),
                ..words(RARE)
            },
        ),
    ]
}

/// Runs every search [`RUNS`] times as member `me`.
///
/// # Errors
/// Any protocol or engine failure but a `QUERY_TIMEOUT`, which is counted.
pub fn run(sim: &mut Sim, me: usize, report: &mut Report) -> Result<()> {
    let c = sim.community;
    for (label, body) in searches(sim, me) {
        let (mut timeouts, mut total) = (0, String::new());
        sim.take_meter();
        for _ in 0..RUNS {
            sim.clock.advance(GAP_MS);
            let rid = send(sim, me, |s, now| s.send(&body, c, None, now))?;
            match answer(sim, me, rid)? {
                Some(page) => {
                    total = format!("{}{}", page.total, if page.total_capped { "+" } else { "" });
                }
                None => timeouts += 1,
            }
        }
        let m = sim.take_meter();
        let s = m.of("message.search");
        report.row(
            "search",
            &format!("{label}: p50 / p99"),
            format!("{} / {}", us(s.quantile(0.5)), us(s.quantile(0.99))),
        );
        report.row(
            "search",
            &format!("{label}: total, timeouts"),
            format!("{total}, {timeouts}/{RUNS}"),
        );
    }
    tight(sim, me, report)
}

/// The progress handler interrupts the heaviest searches: with a budget of 100 ticks (100 000
/// VM steps), how many runs answer `QUERY_TIMEOUT` and how long they take to. The simulated
/// clock never moves within a command, so here only ticks bound a search; on a host the
/// 250 ms deadline does too (`db::budget`'s tests).
fn tight(sim: &mut Sim, me: usize, report: &mut Report) -> Result<()> {
    let relevance = Search {
        content: Some(COMMON.to_owned()),
        sort: Some(SearchSort::Relevance),
        ..Search::default()
    };
    let prefix = Search {
        content: Some("ka*".to_owned()),
        ..Search::default()
    };
    let c = sim.community;
    sim.engine.set_search_budget(Limits {
        ticks: 100,
        ms: 250,
    });
    for (label, body) in [
        ("relevance, common word", relevance),
        ("prefix ka*", prefix),
    ] {
        let mut timeouts = 0;
        sim.take_meter();
        for _ in 0..RUNS {
            sim.clock.advance(GAP_MS);
            let rid = send(sim, me, |s, now| s.send(&body, c, None, now))?;
            timeouts += usize::from(answer(sim, me, rid)?.is_none());
        }
        let s = sim.take_meter().of("message.search");
        report.row(
            "search",
            &format!("{label} under a 100-tick budget: timeouts, p99"),
            format!("{timeouts}/{RUNS}, {}", us(s.quantile(0.99))),
        );
    }
    sim.engine.set_search_budget(Limits::default());
    Ok(())
}

/// The page, or `None` for a `QUERY_TIMEOUT`.
fn answer(
    sim: &mut Sim,
    me: usize,
    rid: zaun_community_protocol::ids::RequestId,
) -> Result<Option<SearchPage>> {
    let list = &mut sim.nodes[me].responses;
    let at = list
        .iter()
        .position(|r| r.request_id == rid)
        .ok_or("no response to message.search")?;
    let r = list.remove(at);
    match r.decode::<Search>() {
        Ok(page) => Ok(Some(page)),
        Err(Some(e)) if e.code == ErrorCode::QueryTimeout => Ok(None),
        Err(e) => Err(format!("message.search failed: {e:?}").into()),
    }
}
