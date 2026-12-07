//! Review bots in tests (§8.13 "Review"): hosted bots granted `review`, the items the engine
//! hands them as [`BotEffect::Review`], and verdicts fed back as [`Inbound::ReviewVerdict`].
//! No bot runtime runs: the test answers for the bots.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use zaun_community_engine::bot_policy::{BotEffect, BotPolicy};
use zaun_community_engine::review::{ReviewItem, Verdict};
use zaun_community_engine::transport::{Control, Inbound};
use zaun_community_protocol::ids::{BotId, ChannelId, RequestId};

use crate::bot_kit::{self, Files, bot_id, dev_policy, install, manifest, package};
use crate::support::{Client, Fixture, Net, community, ok};

/// `VIEW_CHANNEL | SEND_MESSAGES | READ_MESSAGE_HISTORY`.
pub const READS: u64 = 1 | 1 << 16 | 1 << 17;

/// A host with bots on, a community with `n` members, and `bots` review bots installed in
/// that order (named `org.example.review<i>`).
pub fn setup(n: usize, bots: usize) -> (Net, Files, Fixture, Vec<Value>) {
    setup_with(dev_policy(), n, bots)
}

/// [`setup`] under `policy`.
pub fn setup_with(policy: BotPolicy, n: usize, bots: usize) -> (Net, Files, Fixture, Vec<Value>) {
    let (mut net, files) = bot_kit::net(policy);
    let mut f = community(&mut net, "review", n);
    let cards = (0..bots)
        .map(|i| reviewer(&mut net, &files, &mut f, &format!("org.example.review{i}")))
        .collect();
    net.transport.controls.clear();
    (net, files, f, cards)
}

/// Installs a review bot `app` (world 0.4.0); returns its card.
pub fn reviewer(net: &mut Net, files: &Files, f: &mut Fixture, app: &str) -> Value {
    bot_kit::WORLD.with(|w| *w.borrow_mut() = "zaun:bot/bot@0.4.0".to_owned());
    let bytes = package(
        app,
        "1.0.0",
        None,
        &manifest(app, "1.0.0", READS, json!({"review": true})),
    );
    let card = ok(&install(
        net,
        files,
        &mut f.owner,
        f.general,
        &bytes,
        json!({}),
    ));
    assert_eq!(card["capabilities"]["review"], true, "{card}");
    // Installs advance the clock not at all; later bots sort after by id only if equal, so
    // one millisecond keeps install order explicit.
    net.clock.advance(1);
    card
}

/// Sends `kind` with `body` in `ch` as `who` under `rid` without expecting an answer yet;
/// returns the answer if one came.
pub fn send(
    net: &mut Net,
    who: &mut Client,
    kind: &str,
    rid: RequestId,
    ch: ChannelId,
    body: &Value,
) -> Option<Value> {
    let text = who.envelope(kind, rid, who.community, Some(ch), body);
    who.send_text(net, &text);
    who.take_response(rid)
}

/// Posts `content` as `who`; returns the request id and the answer if one came now.
pub fn post(
    net: &mut Net,
    who: &mut Client,
    ch: ChannelId,
    content: &str,
) -> (RequestId, Option<Value>) {
    let rid = RequestId::random().unwrap();
    let body = json!({"content": content, "attachments": []});
    (rid, send(net, who, "message.send", rid, ch, &body))
}

/// The reviews handed to bots since the last call: `(bot, review id, item)`, in order.
pub fn reviews(net: &mut Net) -> Vec<(BotId, u64, ReviewItem)> {
    let mut out = Vec::new();
    net.transport.controls.retain(|c| match c {
        Control::Bot(BotEffect::Review {
            bot_id,
            review_id,
            item,
        }) => {
            out.push((*bot_id, *review_id, (**item).clone()));
            false
        }
        _ => true,
    });
    out
}

/// The one review handed out since the last call.
pub fn one_review(net: &mut Net) -> (BotId, u64, ReviewItem) {
    let mut all = reviews(net);
    assert_eq!(all.len(), 1, "expected one review, got {all:?}");
    all.remove(0)
}

/// `bot`'s verdict on review `id`.
pub fn verdict(net: &mut Net, id: u64, bot: BotId, v: Verdict) {
    net.feed(Inbound::ReviewVerdict {
        review_id: id,
        bot_id: bot,
        verdict: v,
    });
}

/// The bot id of card `i`.
pub fn bot(cards: &[Value], i: usize) -> BotId {
    bot_id(&cards[i])
}

/// The contents of `ch`'s history as `who` reads it, oldest first.
pub fn history(net: &mut Net, who: &mut Client, ch: ChannelId) -> Vec<String> {
    let page = ok(&who.call(net, "message.history", Some(ch), json!({"limit": 100})));
    let mut msgs: Vec<&Value> = page["messages"].as_array().unwrap().iter().collect();
    msgs.sort_by_key(|m| m["sequence"].as_u64());
    msgs.iter()
        .map(|m| m["content"].as_str().unwrap().to_owned())
        .collect()
}

/// Sets the community's `review_failure` as the owner.
pub fn failure(net: &mut Net, f: &mut Fixture, value: &str) {
    ok(&f.owner.call(
        net,
        "community.update",
        None,
        json!({"review_failure": value}),
    ));
}
