//! `message.search` (specification §8.5): the messages of the community the member may read
//! now, by words and filters, a page at a time, with the count of all of them.
//!
//! Every access rule is a condition of the one statement that pages and of the one that
//! counts ([`search_reach`](super::search_reach)), so neither the page, the total nor the
//! ranking ever reflects a message the member may not read. Everything runs under the host's
//! search budget ([`crate::db::budget`]); a search that runs out answers `QUERY_TIMEOUT` and
//! nothing else.

use zaun_community_protocol::command::message::search_terms::{Term, terms};
use zaun_community_protocol::command::message::{Search, SearchHit, SearchPage, SearchSort};
use zaun_community_protocol::limits::{PAGE_BYTES, SEARCH_TOTAL_CAP};

use crate::prelude::*;
use crate::repo::messages::MessageRecord;
use crate::repo::search::filter::Filter;
use crate::repo::search::query::{self, Start, doc_range};
use crate::service::common::budget::{Budget, json_len};
use crate::service::lockdown::query::{lockdown_denial, restricts_expensive};
use crate::service::messages::search_hits::Hits;
use crate::service::messages::search_rank::{POOL, rank};
use crate::service::messages::search_reach::reach;

/// `message.search`.
///
/// # Errors
/// `NOT_FOUND` / `FORBIDDEN` for a listed channel the member cannot view / read;
/// `FORBIDDEN{reason:"lockdown"}` under a lockdown's `restrict_expensive` (§8.10);
/// `BAD_REQUEST{field:"cursor"}`; `QUERY_TIMEOUT`; `INTERNAL`.
pub fn search(ctx: &mut Ctx<'_>, body: &Search) -> Handled {
    let actor = ctx.actor()?.clone();
    ctx.require(None, false, Permissions::empty())?;
    // As `message.history` beyond its newest sequences (§8.10): a search reads them all.
    if restricts_expensive(&actor, ctx.now_ms) {
        return Err(lockdown_denial().into());
    }
    let words = terms(body.content.as_deref().unwrap_or(""));
    // Relevance needs words; without them it is newest first.
    let sort = match body.order() {
        SearchSort::Relevance if words.is_empty() => SearchSort::Newest,
        sort => sort,
    };
    let start = start(body.cursor.as_deref(), sort)?;
    let armed = ctx.host.search.arm(ctx.host.search_limits);
    let page = run(ctx, &actor, body, &words, (sort, start));
    if page.is_err() && armed.tripped() {
        return Err(ErrorBody::query_timeout().into());
    }
    ok(&page?)
}

/// Where the page starts, from `cursor`: a doc for newest or oldest first, a number of hits
/// for relevance.
fn start(cursor: Option<&str>, sort: SearchSort) -> Result<Start, ServiceError> {
    let Some(cursor) = cursor else {
        return Ok(Start::First);
    };
    let bad = |_| ServiceError::from(ErrorBody::bad_request(Some("cursor")));
    Ok(match sort {
        SearchSort::Relevance => Start::Skip(cursor.parse().map_err(bad)?),
        SearchSort::Newest | SearchSort::Oldest => Start::After(cursor.parse().map_err(bad)?),
    })
}

/// The search itself, under the budget.
fn run(
    ctx: &Ctx<'_>,
    actor: &Actor,
    body: &Search,
    words: &[Term],
    (sort, start): (SearchSort, Start),
) -> Result<SearchPage, ServiceError> {
    let reach = reach(ctx, actor, &body.channel_ids)?;
    let filter = Filter {
        community: actor.community,
        me: actor.id(),
        bounds: &reach.bounds,
        terms: words,
        authors: &body.author_ids,
        mentions: &body.mentions,
        has: &body.has,
        author_type: body.author_type,
        docs: doc_range(body.after, body.before),
    };
    let limit = body.page_size();
    let rows = match (sort, start) {
        (SearchSort::Relevance, start) => {
            let pool = query::page(ctx.tx, &filter, SearchSort::Newest, Start::First, POOL)?;
            let skip = match start {
                Start::Skip(n) => usize::try_from(n).unwrap_or(usize::MAX),
                Start::First | Start::After(_) => 0,
            };
            let ranked = rank(pool, words).into_iter().skip(skip);
            ranked.take(limit as usize + 1).collect()
        }
        (SearchSort::Newest | SearchSort::Oldest, start) => {
            query::page(ctx.tx, &filter, sort, start, limit + 1)?
        }
    };
    let counted = query::count(ctx.tx, &filter, SEARCH_TOTAL_CAP)?;
    let hits = Hits {
        reach: &reach,
        terms: words,
        actor,
    };
    let (out, resume) = assemble(ctx, &hits, &rows, limit as usize)?;
    let next = resume.map(|(doc, sent)| match (sort, start) {
        (SearchSort::Relevance, Start::Skip(skip)) => skip.saturating_add(sent).to_string(),
        (SearchSort::Relevance, _) => sent.to_string(),
        (SearchSort::Newest | SearchSort::Oldest, _) => doc.to_string(),
    });
    Ok(SearchPage {
        hits: out,
        total: counted.min(SEARCH_TOTAL_CAP),
        total_capped: counted > SEARCH_TOTAL_CAP,
        next,
    })
}

/// The hits of `rows` that fit one frame, at most `limit` of them, and where the next page
/// resumes when more follow: after the last row passed (its doc) and how many rows passed.
type Resume = Option<(i64, u64)>;

fn assemble(
    ctx: &Ctx<'_>,
    hits: &Hits<'_>,
    rows: &[(i64, MessageRecord)],
    limit: usize,
) -> Result<(Vec<SearchHit>, Resume), ServiceError> {
    // Strict: a first hit too large with its neighbours drops them like any other.
    let mut budget = Budget::strict(PAGE_BYTES);
    let mut out = Vec::new();
    let mut passed: Option<(i64, u64)> = None;
    let mut more = rows.len() > limit;
    for (doc, m) in rows.iter().take(limit) {
        if let Some(mut hit) = hits.hit(ctx, m)? {
            // Neighbours are a courtesy: they go only when the page has room for them.
            if !budget.take(json_len(&hit)) {
                hit.before = None;
                hit.after = None;
                // A hit alone always fits a frame (`MESSAGE_JSON_MAX`); the first always goes.
                if !budget.take(json_len(&hit)) && !out.is_empty() {
                    more = true;
                    break;
                }
            }
            out.push(hit);
        }
        let n = passed.map_or(1, |(_, n)| n + 1);
        passed = Some((*doc, n));
    }
    Ok((out, passed.filter(|_| more)))
}
