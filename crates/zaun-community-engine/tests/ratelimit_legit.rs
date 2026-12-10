//! Ordinary use is never limited (specification §12 "Rate limits"): chatting at a human pace,
//! pasting a long message, a link or two, reacting, opening history, uploading a few files,
//! a busy channel of many members, and a new member's first minutes.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::abuse_kit::{limited, post};
use crate::support::{Net, community, ok};
use serde_json::json;
use zaun_community_engine::{AttachmentLimits, CreationPolicy, EngineConfig};
use zaun_community_protocol::crypto::content_hash;

const EMOJI: [&str; 3] = ["👍", "🎉", "😂"];

#[test]
fn ten_minutes_of_lively_chat_from_new_members_is_never_limited() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Chat", 12);
    let ch = Some(f.general);
    let mut refused = 0;
    let mut posted = Vec::new();
    // Every member says something every ~3 s for ten minutes; some react, some re-read.
    for round in 0..200u64 {
        for (i, m) in f.members.iter_mut().enumerate() {
            if !(round + i as u64).is_multiple_of(3) {
                continue;
            }
            let text =
                format!("round {round}: member {i} thinks https://example.org/{round} is neat");
            let r = post(&mut net, m, f.general, &text);
            refused += usize::from(limited(&r));
            if let Some(id) = r["body"]["message_id"].as_str() {
                posted.push(id.to_owned());
            }
            if round.is_multiple_of(7)
                && let Some(id) = posted.first()
            {
                let r = m.call(
                    &mut net,
                    "reaction.add",
                    ch,
                    json!({ "message_id": id, "emoji": EMOJI[i % 3] }),
                );
                refused += usize::from(limited(&r));
            }
            if round.is_multiple_of(20) {
                let r = m.call(&mut net, "message.history", ch, json!({ "limit": 50 }));
                refused += usize::from(limited(&r));
            }
        }
        net.advance(3_000);
    }
    assert_eq!(refused, 0);
}

#[test]
fn pasting_a_long_message_and_repeating_a_short_answer_twice_is_fine() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Paste", 1);
    let long = "lorem ipsum dolor sit amet ".repeat(148);
    for _ in 0..3 {
        ok(&post(
            &mut net,
            &mut f.members[0],
            f.general,
            &long[..3_990],
        ));
        ok(&post(&mut net, &mut f.members[0], f.general, "ok"));
        net.advance(5_000);
    }
}

#[test]
fn a_busy_channel_of_a_hundred_members_each_posting_is_never_limited() {
    let mut net = Net::new();
    net.engine
        .set_rate_limit("community.invite_redeem", 1_000, 60_000);
    net.engine
        .set_rate_limit("invite.invite_redeem", 1_000, 60_000);
    net.engine.set_rate_limit("host.hello", 1_000, 1_000);
    let mut f = community(&mut net, "Busy", 100);
    net.advance(60_000);
    // A lively moment: everyone answers within ten seconds, twice.
    for wave in 0..2 {
        for (i, m) in f.members.iter_mut().enumerate() {
            let r = post(&mut net, m, f.general, &format!("wave {wave} from {i}"));
            assert_eq!(r["ok"], true, "member {i}: {r}");
            if i % 10 == 9 {
                net.advance(1_000);
            }
        }
    }
}

#[test]
fn uploading_a_few_files_is_never_limited() {
    let mut net = Net::with_config(EngineConfig {
        creation: CreationPolicy::Open,
        attachments: Some(AttachmentLimits::default()),
        ..EngineConfig::default()
    });
    let mut f = community(&mut net, "Files", 1);
    for i in 0..5u8 {
        let hash = zaun_community_protocol::b64::encode(&content_hash(&[i]));
        let body = json!({"name": format!("holiday-{i}.mp4"), "size": 24 * 1024 * 1024,
            "mime": "video/mp4", "sha3_256": hash, "keep": true});
        let r = f.members[0].call(&mut net, "attachment.upload", Some(f.general), body);
        assert!(!limited(&r), "upload {i}: {r}");
        net.advance(2_000);
    }
}
