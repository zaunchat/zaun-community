//! Abuse is refused (specification §12 "Rate limits"): message spam, repeated and nearly
//! repeated text, ignored `retry_after_ms` hints escalating to cooldowns (with an alert), the
//! owner never locked out of moderation, and other members unaffected throughout.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::abuse_kit::{audited, limited, post, reason, wait_of};
use crate::support::{Net, community, ok};
use serde_json::json;

#[test]
fn the_fifth_copy_of_a_message_within_a_minute_is_refused_as_a_duplicate() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Dup", 1);
    let spammer = &mut f.members[0];
    for tail in ["!!", "", " !", "?"] {
        ok(&post(
            &mut net,
            spammer,
            f.general,
            &format!("FREE nitro{tail}"),
        ));
    }
    let r = post(&mut net, spammer, f.general, "free   NITRO");
    assert!(limited(&r), "{r}");
    assert_eq!(reason(&r).as_deref(), Some("duplicate"));
    assert_eq!(r["error"]["scope"], "member");
    assert_eq!(r["error"]["category"], "messages");
    // Other words go; the same words go again once the first copy is a minute old.
    ok(&post(&mut net, spammer, f.general, "sorry about that"));
    net.advance(wait_of(&r));
    ok(&post(&mut net, spammer, f.general, "free nitro"));
}

#[test]
fn a_spammer_who_ignores_retry_after_cools_down_and_moderators_hear_of_it() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Spam", 2);
    let (spammer, rest) = f.members.split_at_mut(1);
    let spammer = &mut spammer[0];
    let mut reasons = Vec::new();
    // A message every 100 ms for 3 minutes, whatever the host says.
    for i in 0..1_800 {
        let r = post(
            &mut net,
            spammer,
            f.general,
            &format!("spam {i} {}", "x".repeat(i % 7)),
        );
        if limited(&r) {
            reasons.push(reason(&r));
        }
        net.advance(100);
    }
    assert!(reasons.iter().any(|r| r.as_deref() == Some("cooldown")));
    // The cooldowns escalated past the first: an audit entry and a `safety.alert` on the
    // owner's member stream (the owner, flooded and not acking, reads it when it catches up).
    net.advance(1_000);
    assert!(audited(&net, "ratelimit.cooldown") >= 1);
    let journaled = crate::membership_kit::count(
        &net,
        "SELECT count(*) FROM events WHERE type = 'safety.alert' AND payload LIKE '%\"abuse\"%'",
    );
    assert!(journaled >= 1);
    // Another member chats on; the owner removes the spammer.
    ok(&post(
        &mut net,
        &mut rest[0],
        f.general,
        "can someone deal with this",
    ));
    let kick = json!({ "member_id": spammer.member.unwrap() });
    ok(&f.owner.call(&mut net, "member.kick", None, kick));
}

#[test]
fn a_client_that_waits_as_told_never_cools_down() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Polite", 1);
    net.engine.set_rate_limit("member.messages", 5, 10_000);
    let m = &mut f.members[0];
    let mut sent = 0;
    let mut i = 0;
    while sent < 60 {
        // A different word each time (letters for the digits of `i`): not one shape.
        let word: String = i
            .to_string()
            .bytes()
            .map(|d| char::from(b'a' + d - b'0'))
            .collect();
        let r = post(&mut net, m, f.general, &format!("update number zz{word}"));
        i += 1;
        if limited(&r) {
            assert_eq!(reason(&r), None, "{r}");
            net.advance(wait_of(&r));
        } else {
            sent += 1;
        }
    }
}

#[test]
fn the_owner_keeps_four_times_the_moderation_budget_of_a_moderator() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Mods", 30);
    net.engine.set_rate_limit("member.moderation", 3, 60_000);
    // Ban a raid one command at a time: the owner gets 12, never refused by an aggregate.
    for m in &f.members[..12] {
        let ban = json!({ "member_ids": [m.member.unwrap()], "delete_messages_s": 0 });
        ok(&f.owner.call(&mut net, "member.ban", None, ban));
    }
    let ban = json!({ "member_ids": [f.members[12].member.unwrap()], "delete_messages_s": 0 });
    let r = f.owner.call(&mut net, "member.ban", None, ban);
    assert!(limited(&r));
    assert_ne!(reason(&r).as_deref(), Some("cooldown"));
}

#[test]
fn new_members_get_half_the_content_budget_and_veterans_double() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Tiers", 1);
    net.engine.set_rate_limit("member.reactions", 10, 60_000);
    let id = ok(&post(&mut net, &mut f.owner, f.general, "react here"))["message_id"].clone();
    let m = &mut f.members[0];
    let emoji = [
        "😀", "😃", "😄", "😁", "😆", "😅", "🤣", "😂", "🙂", "🙃", "😉", "😊",
    ];
    let mut n = 0;
    for e in emoji {
        let r = m.call(
            &mut net,
            "reaction.add",
            Some(f.general),
            json!({ "message_id": id, "emoji": e }),
        );
        if limited(&r) {
            break;
        }
        n += 1;
    }
    assert_eq!(n, 5, "a new member: half of 10");
    net.advance(31 * 24 * 3_600_000);
    let mut n = 0;
    for e in emoji {
        let r = m.call(
            &mut net,
            "reaction.remove",
            Some(f.general),
            json!({ "message_id": id, "emoji": e }),
        );
        if limited(&r) {
            break;
        }
        n += 1;
    }
    assert_eq!(n, emoji.len(), "a member of a month: up to 20");
}
