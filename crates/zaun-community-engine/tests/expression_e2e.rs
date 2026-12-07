//! Custom emoji and stickers end to end over the in-memory transport (specification §8.16):
//! a client sends an image's pieces and its create together, without waiting, and the host
//! runs them in order; and what fetching images costs in transport messages (each frame
//! message is one SimpleX message, a fragment filling it).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod expression_kit;
mod support;

use expression_kit::{hash, host, png_with, sticker};
use serde_json::{Value, json};
use support::{Client, Net, community, ok};
use zaun_community_engine::transport::Inbound;
use zaun_community_protocol::b64;
use zaun_community_protocol::expression::UPLOAD_CHUNK_MAX;
use zaun_community_protocol::framing::{FragId, encode};
use zaun_community_protocol::ids::RequestId;

/// Hands the host every command's frames back to back, reading nothing in between; returns
/// the responses in order.
fn all_at_once(net: &mut Net, who: &mut Client, commands: &[(&str, Value)]) -> Vec<Value> {
    let mut rids = Vec::new();
    for (kind, body) in commands {
        let rid = RequestId::random().unwrap();
        let text = who.envelope(kind, rid, who.community, None, body);
        for m in encode(&text, net.config.text_budget, FragId::random().unwrap())
            .unwrap()
            .into_messages()
        {
            net.feed(Inbound::Text(who.tref.clone(), m));
        }
        rids.push(rid);
    }
    who.pull(net);
    rids.into_iter()
        .map(|r| who.take_response(r).unwrap())
        .collect()
}

#[test]
fn an_image_s_pieces_and_its_create_go_together_and_run_in_order() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Together", 0);
    let img = png_with(300, 300, &vec![4; 140_000], &[]);
    let mut commands: Vec<(&str, Value)> = img
        .chunks(UPLOAD_CHUNK_MAX)
        .enumerate()
        .map(|(i, piece)| {
            let body = json!({"sha3_256": hash(&img), "size": img.len(),
                "offset": i * UPLOAD_CHUNK_MAX, "data": b64::encode(piece)});
            ("expression.upload", body)
        })
        .collect();
    commands.push((
        "expression.create",
        json!({"kind": {"t": "sticker"}, "name": "big cat",
        "sha3_256": hash(&img), "mime": "image/png", "tag": "🐈"}),
    ));
    let answers = all_at_once(&mut net, &mut f.owner, &commands);
    for a in &answers {
        ok(a);
    }
    assert_eq!(answers.last().unwrap()["body"]["size"], img.len());
}

/// Transport messages the host sends `who` to answer `body`.
fn fetch_cost(net: &mut Net, who: &mut Client, body: Value) -> (usize, Value) {
    who.pull(net);
    let before = who.messages;
    let answer = ok(&who.call(net, "expression.fetch", None, body));
    (who.messages - before, answer)
}

#[test]
fn small_images_share_an_answer_and_a_large_sticker_costs_a_message_per_ten_kib() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Costs", 1);
    let small: Vec<Vec<u8>> = (0..8u8)
        .map(|i| png_with(64, 64, &[i; 4_000], &[]))
        .collect();
    for (i, img) in small.iter().enumerate() {
        ok(&expression_kit::emoji(
            &mut net,
            &mut f.owner,
            &format!("e{i}"),
            img,
        ));
    }
    let big = png_with(320, 320, &vec![5; 500_000], &[]);
    ok(&sticker(&mut net, &mut f.owner, "big", &big));
    let m = &mut f.members[0];
    let hashes: Vec<String> = small.iter().map(|i| hash(i)).collect();
    let (eight, answer) = fetch_cost(&mut net, m, json!({"hashes": hashes}));
    assert_eq!(answer["parts"].as_array().unwrap().len(), 8);
    let (one, _) = fetch_cost(&mut net, m, json!({"hashes": [hash(&small[0])]}));
    let mut pieces = 0;
    let mut sticker_messages = 0;
    let mut offset = 0usize;
    while offset < big.len() {
        let mut body = json!({"hashes": [hash(&big)]});
        if offset > 0 {
            body["offset"] = json!(offset);
        }
        let (n, answer) = fetch_cost(&mut net, m, body);
        offset += b64::decode(answer["parts"][0]["data"].as_str().unwrap())
            .unwrap()
            .len();
        sticker_messages += n;
        pieces += 1;
    }
    eprintln!(
        "fetch costs (transport messages): 8 emoji of 4 KiB in one answer: {eight}; one: {one}; \
         a {} KiB sticker: {sticker_messages} in {pieces} answers",
        big.len() / 1024
    );
    assert_eq!(one, 1, "a 4 KiB emoji is one message");
    assert!(eight <= 5, "eight emoji in {eight} messages");
    assert_eq!(pieces, big.len().div_ceil(64 * 1024));
    // base64 at 4/3 in messages of 13 124 characters: about 10 KiB of image per message.
    assert!(
        sticker_messages <= big.len() / (9 * 1024) + pieces,
        "{sticker_messages}"
    );
}
