//! End to end: a member's post held for a real 0.4.0 review guest
//! (`zaun-bot-runtime/tests/guests/review`, a word filter) through the engine, the bridge and
//! the runtime. The owner's send is answered once the bot allowed it, or fails with
//! `BLOCKED{reason}`; the time an allowing bot adds is measured. Building the guest needs
//! `wasm32-wasip2`, so this runs only with `ZAUN_BOT_GUEST_TESTS=1`.
#![allow(clippy::unwrap_used, clippy::expect_used)]
#![allow(clippy::disallowed_methods, reason = "a test measures real time")]

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use zaun_community_engine::OperatorBotOp;

use super::bot_e2e_tests::{Host, enabled, guest, package_of};
use super::test_owner::{POLLS, STEP};

/// Posts `content` as the owner; its response and how long it took.
fn post(h: &mut Host, content: &str) -> (Value, Duration) {
    let general = h.general.clone();
    let start = Instant::now();
    let rid = json!(h.owner.send(
        "message.send",
        Some(&general),
        &json!({"content": content, "attachments": []}),
    ));
    for _ in 0..POLLS * 10 {
        if let Some(i) = h
            .owner
            .responses
            .iter()
            .position(|r| r["request_id"] == rid)
        {
            return (h.owner.responses.remove(i), start.elapsed());
        }
        h.owner.pump(STEP / 10);
    }
    panic!("no response to message.send");
}

/// Posts `content` until the member's `messages` rate limit lets it through; the time of the
/// send that went through.
fn post_paced(h: &mut Host, content: &str) -> Duration {
    loop {
        let (resp, t) = post(h, content);
        if resp["error"]["code"] == "RATE_LIMITED" {
            let wait = resp["error"]["retry_after_ms"].as_u64().unwrap_or(100);
            std::thread::sleep(Duration::from_millis(wait));
            continue;
        }
        assert_eq!(resp["ok"], true, "{resp}");
        return t;
    }
}

/// p50 and p99 of `n` allowed posts.
fn percentiles(h: &mut Host, n: usize) -> (Duration, Duration) {
    let mut took: Vec<Duration> = (0..n)
        .map(|i| post_paced(h, &format!("hello {i}")))
        .collect();
    took.sort();
    (took[n / 2], took[n * 99 / 100])
}

#[test]
fn a_review_bot_holds_a_post_until_it_allows_or_blocks_it() {
    if !enabled() {
        return;
    }
    let component = guest("review");
    let mut h = Host::start(false);
    let (base50, base99) = percentiles(&mut h, 100);

    let caps = json!({"review": true});
    let card = h.operator(OperatorBotOp::Install {
        package: package_of(&component, "0.4.0", "1.0.0", &caps),
        source: None,
        grants: None,
        role_position: None,
    });
    assert_eq!(card["capabilities"]["review"], true);
    // Under `closed` a post the bot cannot judge yet (still compiling) is refused: once one
    // goes through, the bot is up and reviews every later post.
    h.owner.call(
        "community.update",
        None,
        json!({"review_failure": "closed"}),
    );
    let mut up = false;
    for _ in 0..40 {
        let (resp, _) = post(&mut h, "warm up");
        if resp["ok"] == true {
            up = true;
            break;
        }
        assert_eq!(resp["error"]["reason"], "review unavailable", "{resp}");
        std::thread::sleep(Duration::from_millis(500));
    }
    assert!(up, "the review bot never started");

    let (blocked, _) = post(&mut h, "a forbidden word");
    assert_eq!(blocked["error"]["code"], "BLOCKED", "{blocked}");
    assert_eq!(blocked["error"]["reason"], "that word is forbidden");

    let (p50, p99) = percentiles(&mut h, 100);
    eprintln!(
        "message.send round trip, no review bot: p50 {base50:?} p99 {base99:?}; \
         one allowing review bot: p50 {p50:?} p99 {p99:?}"
    );
    // The posts above went as fast as the owner's budgets allow (`commands` is the tighter
    // one for an owner), so give the read a moment.
    std::thread::sleep(Duration::from_secs(1));
    let history = h.owner.call(
        "message.history",
        Some(&h.general.clone()),
        json!({"limit": 100}),
    );
    let texts: Vec<&str> = history["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["content"].as_str())
        .collect();
    assert!(!texts.iter().any(|t| t.contains("forbidden")), "{texts:?}");
    h.stop();
}
