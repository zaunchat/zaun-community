//! Unit tests of near-duplicate shapes and of bots' own budgets.
#![allow(clippy::unwrap_used)]

use zaun_community_protocol::command::Command as C;
use zaun_community_protocol::envelope::{RateCategory as K, Reason};

use super::abuse::AbuseConfig;
use super::dupes::{Dupes, shape};
use super::limiter::{Limiter, Who};
use super::plan::{Sender, charges, commands};
use super::standing::Standing;
use crate::prelude::*;

fn ids() -> (CommunityId, MemberId) {
    (
        CommunityId::from_bytes([9; 32]),
        MemberId::random().unwrap(),
    )
}

#[test]
fn counters_and_short_tokens_share_a_shape() {
    assert!(shape("spam 1").is_some());
    assert_eq!(shape("spam 1"), shape("SPAM 37!"));
    assert_eq!(shape("buy now 12"), shape("Buy now: 9001"));
    assert_eq!(shape("buy now 12 x"), shape("buy now 99 q"));
    assert_eq!(
        shape("join here https://a.example/1"),
        shape("join here http://b/2")
    );
    assert_ne!(shape("spam 1"), shape("eggs 1"));
}

#[test]
fn plain_numbers_short_replies_links_code_and_long_texts_have_no_shape() {
    // A counting game's posts.
    for n in ["1", "37", "1024", "37 🎉", "+1", "#42"] {
        assert_eq!(shape(n), None, "{n}");
    }
    // Too few fixed letters, nothing varying, a bare link.
    for t in [
        "ok 1",
        "lol 2",
        "hello there",
        "👍",
        "https://example.org/123",
    ] {
        assert_eq!(shape(t), None, "{t}");
    }
    assert_eq!(shape("```\nlet x = 1;\n```"), None);
    let long = format!("{} {}", "word ".repeat(70), 5);
    assert_eq!(shape(&long), None);
}

#[test]
fn the_ninth_message_of_one_shape_in_a_minute_waits() {
    let cfg = AbuseConfig::default();
    let mut d = Dupes::default();
    let who = ids();
    let s = shape("spam 1").unwrap();
    for t in 0..8 {
        assert!(d.check_shape(who, s, 1_000 + t * 100, &cfg).is_ok());
        d.record_shape(who, s, 1_000 + t * 100);
    }
    assert_eq!(d.check_shape(who, s, 2_000, &cfg), Err(59_000));
    assert!(
        d.check_shape(who, shape("other words 1").unwrap(), 2_000, &cfg)
            .is_ok()
    );
    assert!(d.check_shape(who, s, 61_001, &cfg).is_ok());
    let off = AbuseConfig {
        near_duplicates: 0,
        ..cfg
    };
    assert!(d.check_shape(who, s, 2_000, &off).is_ok());
}

#[test]
fn a_near_duplicate_is_refused_as_a_duplicate_and_counted() {
    let mut l = Limiter::default();
    let who = ids();
    for i in 0..8 {
        let prints = (i, shape("spam 1"));
        l.duplicate(who, prints, 1_000).unwrap();
        l.posted(who, prints, 1_000);
    }
    let e = l.duplicate(who, (99, shape("spam 9")), 1_000).unwrap_err();
    assert_eq!(
        e.extras.reason.and_then(|r| r.code()),
        Some(Reason::Duplicate)
    );
    assert!(
        l.stats
            .report()
            .unwrap()
            .contains("member_shape.messages 1")
    );
}

fn send(text: &str) -> C {
    C::parse(
        "message.send",
        &serde_json::json!({ "content": text }).to_string(),
    )
    .unwrap()
}

fn edit(text: &str) -> C {
    C::parse(
        "message.edit",
        &serde_json::json!({
            "message_id": zaun_community_protocol::ids::MessageId::random().unwrap(),
            "content": text,
        })
        .to_string(),
    )
    .unwrap()
}

fn bot_standing(pct: u16) -> Standing {
    Standing {
        pct: 200,
        bot: Some(pct),
        ..Standing::default()
    }
}

#[test]
fn a_bots_posts_and_edits_cost_its_own_budgets_and_the_bots_share() {
    let (c, m) = ids();
    let s = Sender {
        conn: 1,
        member: Some((c, m)),
        bot: true,
    };
    let ch = ChannelId::random().ok();
    let post = charges(&send("hi"), s, bot_standing(100), Some(c), ch);
    let whos: Vec<_> = post.iter().map(|x| (x.who, x.category)).collect();
    assert!(whos.contains(&(Who::Bot(c, m), K::Messages)));
    assert!(whos.contains(&(Who::Bots, K::Messages)));
    assert!(!whos.contains(&(Who::BotEdits(c, m), K::Messages)));
    let ed = charges(&edit("hi"), s, bot_standing(400), Some(c), ch);
    let own = ed.iter().find(|x| x.who == Who::BotEdits(c, m)).unwrap();
    assert_eq!(own.pct, 400);
    // A member pays none of it.
    let member = charges(
        &send("hi"),
        Sender { bot: false, ..s },
        Standing::default(),
        Some(c),
        ch,
    );
    assert!(
        member
            .iter()
            .all(|x| !matches!(x.who, Who::Bot(..) | Who::Bots))
    );
    // Commands: the bot's own and the bots' share, never for an ack.
    let cmd = commands(s, "message.send");
    assert!(cmd.iter().any(|x| x.who == Who::Bot(c, m)));
    assert!(cmd.iter().any(|x| x.who == Who::Bots));
    let ack = commands(s, "sync.ack");
    assert!(
        ack.iter()
            .all(|x| !matches!(x.who, Who::Bot(..) | Who::Bots))
    );
}

#[test]
fn a_bot_past_its_hourly_budget_is_told_bot_budget_and_members_go_on() {
    let mut l = Limiter::default();
    l.set("bot.messages", 10, 3_600_000);
    let (c, bot) = ids();
    let (_, person) = ids();
    let s = Sender {
        conn: 1,
        member: Some((c, bot)),
        bot: true,
    };
    let ch = ChannelId::random().ok();
    let mut now = 0;
    for _ in 0..10 {
        l.charge(&charges(&send("x"), s, bot_standing(100), Some(c), ch), now)
            .unwrap();
        now += 1_000;
    }
    let e = l
        .charge(&charges(&send("x"), s, bot_standing(100), Some(c), ch), now)
        .unwrap_err();
    assert_eq!(
        e.extras.reason.and_then(|r| r.code()),
        Some(Reason::BotBudget)
    );
    assert!(e.extras.retry_after_ms.unwrap() > 0);
    let p = Sender {
        conn: 2,
        member: Some((c, person)),
        bot: false,
    };
    l.charge(
        &charges(&send("x"), p, Standing::default(), Some(c), ch),
        now,
    )
    .unwrap();
    // A bot the owner lets post faster: four times the budget.
    let (_, fast) = ids();
    let f = Sender {
        conn: 3,
        member: Some((c, fast)),
        bot: true,
    };
    let mut sent = 0;
    while l
        .charge(&charges(&send("x"), f, bot_standing(400), Some(c), ch), now)
        .is_ok()
    {
        sent += 1;
    }
    assert_eq!(sent, 40);
}

#[test]
fn bots_together_get_a_quarter_of_the_host() {
    let mut l = Limiter::default();
    l.set("host.messages", 100, 1_000);
    let c = CommunityId::from_bytes([3; 32]);
    let ch = ChannelId::random().ok();
    let mut sent = 0;
    for _ in 0..100 {
        let s = Sender {
            conn: 1,
            member: Some((c, MemberId::random().unwrap())),
            bot: true,
        };
        if l.charge(&charges(&send("x"), s, bot_standing(100), Some(c), ch), 0)
            .is_ok()
        {
            sent += 1;
        }
    }
    assert_eq!(sent, 25);
    let p = Sender {
        conn: 2,
        member: Some((c, MemberId::random().unwrap())),
        bot: false,
    };
    l.charge(&charges(&send("x"), p, Standing::default(), Some(c), ch), 0)
        .unwrap();
}
