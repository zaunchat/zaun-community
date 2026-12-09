//! What `message.search` matches and how it pages (specification §8.5): words, phrases and
//! prefixes; newest, oldest and relevance order; `next`; neighbours and highlights; the time
//! budget and the `search` rate limit.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::search_kit;
use crate::support;

use search_kit::{call, find, post, search, set_history, texts};
use serde_json::{Value, json};
use support::{Net, code, community, invite, ok};
use zaun_community_engine::db::budget::Limits;

#[test]
fn words_phrases_and_prefixes_match_as_the_syntax_says() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Words", 0);
    let g = f.general;
    for text in [
        "the quick brown fox",
        "brown, quick!",
        "quickly done",
        "Café au lait",
    ] {
        post(&mut net, &mut f.owner, g, text);
    }
    let mut count = |q: &str| find(&mut net, &mut f.owner, q).1;
    assert_eq!(count("quick"), 2, "whole words only");
    assert_eq!(count("QUICK*"), 3, "a prefix, any case");
    assert_eq!(count(r#""quick brown""#), 1, "a phrase keeps its order");
    assert_eq!(count("brown quick"), 2, "every word, any order");
    assert_eq!(count("cafe"), 1, "accents are ignored");
    assert_eq!(count("fox OR lait"), 0, "no operators: OR is a word");
    assert_eq!(
        count("NEAR(fox lait)"),
        0,
        "nor anything else of FTS5's syntax"
    );
    assert_eq!(count("qui*"), 3, "three letters make a prefix");
    // A shorter prefix would expand to most of the index: refused, not widened.
    let short = call(&mut net, &mut f.owner, json!({ "content": "brown qu*" }));
    assert_eq!(code(&short), "BAD_REQUEST", "{short}");
    assert_eq!(short["error"]["field"], "content", "{short}");
}

#[test]
fn newest_oldest_and_relevance_order_the_hits() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Order", 0);
    let g = f.general;
    post(
        &mut net,
        &mut f.owner,
        g,
        "apple once among many other words here",
    );
    post(&mut net, &mut f.owner, g, "apple apple apple");
    post(
        &mut net,
        &mut f.owner,
        g,
        "apple pie and more words around it",
    );
    let order = |net: &mut Net, f: &mut support::Fixture, sort: &str| {
        texts(&search(
            net,
            &mut f.owner,
            json!({ "content": "apple", "sort": sort }),
        ))
    };
    let newest = order(&mut net, &mut f, "newest");
    assert_eq!(newest[0], "apple pie and more words around it");
    let mut oldest = order(&mut net, &mut f, "oldest");
    oldest.reverse();
    assert_eq!(oldest, newest);
    assert_eq!(order(&mut net, &mut f, "relevance")[0], "apple apple apple");
}

/// Every text of a search, paged with `limit` through `next`; every page's total.
fn page_all(net: &mut Net, f: &mut support::Fixture, mut body: Value) -> (Vec<String>, Vec<u64>) {
    let (mut out, mut totals) = (Vec::new(), Vec::new());
    for _ in 0..10 {
        let page = search(net, &mut f.owner, body.clone());
        out.extend(texts(&page));
        totals.push(page["total"].as_u64().unwrap());
        match page.get("next") {
            Some(next) => body["cursor"] = next.clone(),
            None => return (out, totals),
        }
    }
    panic!("never ended");
}

#[test]
fn pages_continue_from_next_without_repeats_in_every_order() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Pages", 0);
    let g = f.general;
    let all: Vec<String> = (0..7).map(|i| format!("page item {i}")).collect();
    for text in &all {
        post(&mut net, &mut f.owner, g, text);
    }
    for (sort, expect) in [
        ("newest", all.iter().rev().cloned().collect::<Vec<_>>()),
        ("oldest", all.clone()),
    ] {
        let body = json!({ "content": "page", "limit": 3, "sort": sort });
        let (got, totals) = page_all(&mut net, &mut f, body);
        assert_eq!(got, expect, "{sort}");
        assert_eq!(totals, [7, 7, 7]);
    }
    let body = json!({ "content": "page", "limit": 3, "sort": "relevance" });
    let (mut got, _) = page_all(&mut net, &mut f, body);
    got.sort();
    assert_eq!(got, all, "relevance pages by count, each hit once");
    let bad = call(
        &mut net,
        &mut f.owner,
        json!({ "content": "page", "cursor": "1x" }),
    );
    assert_eq!(code(&bad), "BAD_REQUEST");
}

#[test]
fn a_hit_carries_its_readable_neighbours_and_where_it_matched() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Context", 0);
    let (g, c) = (f.general, f.genesis.community_id);
    set_history(&mut net, &mut f.owner, g, "since_joined");
    post(&mut net, &mut f.owner, g, "an older secret");
    let link = invite(&mut net, &mut f.owner);
    let mut late = net.connect("late");
    ok(&late.redeem(&mut net, c, &link, "late"));
    post(&mut net, &mut f.owner, g, "🎉 the needle is here");
    post(&mut net, &mut f.owner, g, "and after it");
    let hit = |net: &mut Net, who: &mut support::Client| {
        search(net, who, json!({ "content": "needle" }))["hits"][0].clone()
    };
    let owner = hit(&mut net, &mut f.owner);
    assert_eq!(owner["before"]["content"], "an older secret");
    assert_eq!(owner["after"]["content"], "and after it");
    // Offsets count Unicode scalars: "🎉" is one.
    assert_eq!(owner["highlights"], json!([[6, 12]]));
    // The late member's neighbour would be below its floor: it gets none.
    let late = hit(&mut net, &mut late);
    assert!(late.get("before").is_none(), "{late}");
    assert_eq!(late["after"]["content"], "and after it");
}

#[test]
fn a_search_out_of_budget_answers_query_timeout_and_nothing_else() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Budget", 0);
    let g = f.general;
    for i in 0..30 {
        post(&mut net, &mut f.owner, g, &format!("budget word {i}"));
    }
    net.engine.set_search_budget(Limits { ticks: 0, ms: 250 });
    let refused = call(&mut net, &mut f.owner, json!({ "content": "budget" }));
    assert_eq!(code(&refused), "QUERY_TIMEOUT", "{refused}");
    assert!(
        refused.get("body").is_none(),
        "no partial answer: {refused}"
    );
    // The connection and the engine carry on.
    post(&mut net, &mut f.owner, g, "still writing");
    ok(&f
        .owner
        .call(&mut net, "message.history", Some(g), json!({ "limit": 5 })));
    net.engine.set_search_budget(Limits::default());
    assert_eq!(find(&mut net, &mut f.owner, "budget").1, 30);
}

#[test]
fn searches_are_limited_per_member() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Rate", 1);
    post(&mut net, &mut f.owner, f.general, "rate");
    for _ in 0..20 {
        search(&mut net, &mut f.members[0], json!({ "content": "rate" }));
    }
    let refused = call(&mut net, &mut f.members[0], json!({ "content": "rate" }));
    assert_eq!(code(&refused), "RATE_LIMITED");
    assert_eq!(refused["error"]["category"], "search");
    assert_eq!(refused["error"]["scope"], "member");
}

#[test]
fn the_total_is_exact_up_to_the_cap_and_then_says_more() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Cap", 0);
    let g = f.general;
    for i in 0..1_000 {
        post(&mut net, &mut f.owner, g, &format!("capped {i}"));
    }
    let page = search(&mut net, &mut f.owner, json!({ "content": "capped" }));
    assert_eq!(
        (page["total"].as_u64(), page["total_capped"].as_bool()),
        (Some(1_000), Some(false))
    );
    post(&mut net, &mut f.owner, g, "capped once more");
    let page = search(&mut net, &mut f.owner, json!({ "content": "capped" }));
    assert_eq!(
        (page["total"].as_u64(), page["total_capped"].as_bool()),
        (Some(1_000), Some(true))
    );
}

#[test]
fn wherever_the_budget_runs_out_the_answer_is_a_whole_page_or_query_timeout() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Sweep", 0);
    let g = f.general;
    for i in 0..60 {
        post(&mut net, &mut f.owner, g, &format!("sweep word {i}"));
    }
    for ticks in 0..80 {
        net.engine.set_search_budget(Limits { ticks, ms: 250 });
        net.clock.advance(3_100);
        let body = json!({ "content": "sweep", "sort": "relevance" });
        let resp = call(&mut net, &mut f.owner, body);
        if resp["ok"] == true {
            assert_eq!(resp["body"]["total"], 60, "ticks {ticks}: {resp}");
        } else {
            assert_eq!(code(&resp), "QUERY_TIMEOUT", "ticks {ticks}");
        }
    }
}
