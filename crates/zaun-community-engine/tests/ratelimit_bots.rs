//! Bots' own budgets (specification §12 "Rate limits"): beyond its member buckets a bot has
//! hourly budgets for posts, edits and reactions, refused with `reason: "bot_budget"` and a
//! wait, noted in its log; all bots together get a quarter of the host, so a looping bot
//! never starves members; a bot the owner lets post faster (`BYPASS_SLOWMODE`) gets more.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::abuse_kit::{limited, reason, wait_of};
use crate::ix_support::World;
use crate::membership_kit::count;
use crate::support::ok;
use serde_json::json;
use zaun_community_protocol::bits::Permissions as P;

const BOT: usize = 0;
const PERSON: usize = 1;
const OWNER: usize = 2;

/// Twenty different words, so a person's messages are never of one shape.
const WORDS: [&str; 20] = [
    "apples",
    "boats",
    "clouds",
    "dancing",
    "engines",
    "forests",
    "guitars",
    "harbours",
    "islands",
    "jazz",
    "kites",
    "lanterns",
    "mountains",
    "novels",
    "oceans",
    "pianos",
    "quilts",
    "rivers",
    "sailing",
    "trains",
];

fn post(w: &mut World, who: usize, text: &str) -> serde_json::Value {
    w.call(who, "message.send", json!({ "content": text }))
}

#[test]
fn a_bot_past_its_hourly_post_budget_waits_says_why_and_people_go_on() {
    let mut w = World::new();
    w.net.engine.set_rate_limit("bot.messages", 20, 3_600_000);
    let mut first = None;
    for i in 0..20 {
        let r = ok(&post(&mut w, BOT, &format!("tick {i} of the clock")));
        first.get_or_insert(r["message_id"].clone());
        w.net.advance(100);
    }
    let r = post(&mut w, BOT, "one more");
    assert!(limited(&r), "{r}");
    assert_eq!(reason(&r).as_deref(), Some("bot_budget"));
    assert_eq!(r["error"]["scope"], "member");
    assert_eq!(r["error"]["category"], "messages");
    assert!(wait_of(&r) > 60_000, "{r}");
    // Its log says so, once.
    let noted = count(
        &w.net,
        "SELECT count(*) FROM bot_logs WHERE kind = 'rate_limited' AND text LIKE '%bot_budget%'",
    );
    assert_eq!(noted, 1);
    // Its edits have a budget of their own; people are untouched.
    let edit = json!({ "message_id": first.unwrap(), "content": "tick 0, edited" });
    ok(&w.call(BOT, "message.edit", edit));
    for word in WORDS.iter().take(10) {
        ok(&post(
            &mut w,
            PERSON,
            &format!("chatting along about {word}"),
        ));
    }
    // After the wait it posts again.
    w.net.advance(wait_of(&r));
    ok(&post(&mut w, BOT, "back"));
}

#[test]
fn a_looping_bot_gets_only_the_bots_share_of_the_host() {
    let mut w = World::new();
    w.net.engine.set_rate_limit("host.messages", 40, 1_000);
    let mut sent = 0;
    for i in 0..50 {
        let r = post(&mut w, BOT, &format!("loop {i} again and again"));
        if limited(&r) {
            assert_eq!(r["error"]["scope"], "host");
            assert_eq!(reason(&r).as_deref(), Some("bot_budget"));
        } else {
            sent += 1;
        }
    }
    assert_eq!(sent, 10, "a quarter of the host's 40");
    // The host's other three quarters are the members'.
    for word in WORDS {
        ok(&post(
            &mut w,
            PERSON,
            &format!("still here, talking about {word}"),
        ));
    }
}

#[test]
fn a_bot_the_owner_lets_post_faster_gets_four_times_the_budget() {
    let mut w = World::new();
    w.net.engine.set_rate_limit("bot.reactions", 5, 3_600_000);
    // Six messages to react to, five reactions each at most (a message's own cap is 20).
    let ids: Vec<_> = WORDS[..6]
        .iter()
        .map(|word| ok(&post(&mut w, PERSON, &format!("react to my {word}")))["message_id"].clone())
        .collect();
    let emoji = ["😀", "😃", "😄", "😁", "😆"];
    let react = |w: &mut World, at: usize| {
        let mut n = 0;
        for id in &ids[at..] {
            for e in emoji {
                let r = w.call(BOT, "reaction.add", json!({ "message_id": id, "emoji": e }));
                if limited(&r) {
                    assert_eq!(reason(&r).as_deref(), Some("bot_budget"));
                    return n;
                }
                ok(&r);
                n += 1;
            }
        }
        n
    };
    assert_eq!(react(&mut w, 0), 5);
    // The owner gives the bot's role Bypass slowmode.
    let body = json!({ "name": "fast bot", "permissions": P::BYPASS_SLOWMODE.bits().to_string() });
    let role = ok(&w.call(OWNER, "role.create", body))["role_id"].clone();
    let bot = w.bot().member;
    let body = json!({ "member_id": bot, "add": [role], "remove": [] });
    ok(&w.call(OWNER, "member.roles.update", body));
    w.net.advance(3_600_000);
    assert_eq!(react(&mut w, 1), 20);
}
