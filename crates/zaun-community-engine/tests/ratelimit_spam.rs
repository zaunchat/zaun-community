//! Near-duplicate spam (specification §12 "Rate limits"): messages of one shape ("spam 1",
//! "spam 2", "buy now 37") are refused past eight a minute as duplicates, while counting
//! games, long messages, code and moderators' announcements never are.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::abuse_kit::{limited, post, reason, wait_of};
use crate::support::{Net, community, ok};

#[test]
fn the_ninth_message_of_one_shape_in_a_minute_is_refused_as_a_duplicate() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Near", 1);
    let spammer = &mut f.members[0];
    for i in 1..=8 {
        ok(&post(&mut net, spammer, f.general, &format!("buy now {i}")));
        net.advance(500);
    }
    let r = post(&mut net, spammer, f.general, "BUY NOW 9!!!");
    assert!(limited(&r), "{r}");
    assert_eq!(reason(&r).as_deref(), Some("duplicate"));
    assert_eq!(r["error"]["scope"], "member");
    assert_eq!(r["error"]["category"], "messages");
    // Other words go at once; the shape goes again once the first is a minute old.
    ok(&post(&mut net, spammer, f.general, "sorry, wrong window"));
    net.advance(wait_of(&r));
    ok(&post(&mut net, spammer, f.general, "buy now 10"));
}

#[test]
fn a_counter_spammer_is_slowed_and_others_chat_on() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Counter", 2);
    let (spammer, rest) = f.members.split_at_mut(1);
    let mut accepted = 0;
    // "spam 1", "spam 2", … every 250 ms for a minute.
    for i in 0..240 {
        let r = post(&mut net, &mut spammer[0], f.general, &format!("spam {i}"));
        accepted += usize::from(!limited(&r));
        if i % 20 == 0 {
            let word = ["tea", "maps", "boats", "rain", "jazz", "kites"][i / 20 % 6];
            let text = format!("anyone around for {word}?");
            ok(&post(&mut net, &mut rest[0], f.general, &text));
        }
        net.advance(250);
    }
    assert!(accepted <= 8, "{accepted}");
}

#[test]
fn a_fast_counting_game_is_never_limited() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Count", 3);
    // Three members count to 900 in turns, a number every 700 ms, for over ten minutes.
    for n in 1..=900usize {
        let m = &mut f.members[n % 3];
        let r = post(&mut net, m, f.general, &n.to_string());
        assert!(!limited(&r), "{n}: {r}");
        net.advance(700);
    }
}

#[test]
fn long_messages_code_and_short_replies_with_numbers_are_never_near_duplicates() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Legit", 1);
    let m = &mut f.members[0];
    let body = "the build finished and every check passed on the runners we have, the slow \
                ones included; the artifacts are uploaded and signed and the mirrors will \
                have them within the hour, so please try them out and tell us what breaks \
                before we tag the release on friday, and thanks again to everyone who \
                helped with the testing this week";
    assert!(body.len() > 300);
    for i in 0..20 {
        // A long status, a code block and a short answer, each with a changing number.
        let long = format!("status {i}: {body} (run {i})");
        assert!(!limited(&post(&mut net, m, f.general, &long)));
        let code = format!(
            "```\nlet retries = {i};\nlet timeout_ms = {};\n```",
            i * 100
        );
        assert!(!limited(&post(&mut net, m, f.general, &code)));
        assert!(!limited(&post(&mut net, m, f.general, &format!("ok {i}"))));
        net.advance(4_000);
    }
}

#[test]
fn the_owner_announces_numbered_reminders_freely() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Mods", 0);
    for i in 0..20 {
        ok(&post(
            &mut net,
            &mut f.owner,
            f.general,
            &format!("reminder {i}: vote closes soon"),
        ));
        net.advance(1_000);
    }
}

#[test]
fn near_duplicates_can_be_turned_off() {
    let mut net = Net::new();
    let cfg = net.engine.abuse_config();
    net.engine
        .set_abuse_config(zaun_community_engine::AbuseConfig {
            near_duplicates: 0,
            ..cfg
        });
    let mut f = community(&mut net, "Off", 1);
    for i in 0..20 {
        ok(&post(
            &mut net,
            &mut f.members[0],
            f.general,
            &format!("spam {i}"),
        ));
        net.advance(500);
    }
}
