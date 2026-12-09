//! Custom emoji and sticker images (specification §8.16): header checks at create, pieces
//! assembled by hash, inline fetches, and the bytes going once nothing uses them.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::expression_kit;
use crate::support;

use expression_kit::{create, emoji, hash, host, id_of, png, png_with, sticker, upload};
use serde_json::json;
use support::{code, community, ok};
use zaun_community_protocol::b64;
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::expression::{FETCH_BYTES, UPLOAD_CHUNK_MAX};

#[test]
fn an_image_that_lies_about_its_type_size_or_carries_metadata_is_refused() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Checks", 0);
    let o = &mut f.owner;
    let as_gif = png(8, 8, 1);
    upload(&mut net, o, &as_gif);
    let lying = create(
        &mut net,
        o,
        json!({"kind": {"t": "emoji"}, "name": "liar",
        "sha3_256": hash(&as_gif), "mime": "image/gif"}),
    );
    assert_eq!(
        (code(&lying), lying["error"]["field"].clone()),
        ("BAD_REQUEST".into(), json!("mime"))
    );
    let huge = emoji(&mut net, o, "huge", &png(4096, 4096, 2));
    assert_eq!(
        (code(&huge), huge["error"]["field"].clone()),
        ("BAD_REQUEST".into(), json!("image"))
    );
    let exif = png_with(8, 8, &[3; 4], &[(b"eXIf", b"MM\0*gps")]);
    assert_eq!(code(&emoji(&mut net, o, "exif", &exif)), "BAD_REQUEST");
    let mut cut = png(8, 8, 4);
    cut.truncate(cut.len() - 6);
    assert_eq!(code(&emoji(&mut net, o, "cut", &cut)), "BAD_REQUEST");
    let heavy = png_with(16, 16, &vec![5; 70_000], &[]);
    let too_big = emoji(&mut net, o, "heavy", &heavy);
    assert_eq!(
        (code(&too_big), too_big["error"]["limit"].clone()),
        ("PAYLOAD_TOO_LARGE".into(), json!(65_536))
    );
    // The same image is a fine sticker: 16×16 and under 512 KiB.
    ok(&sticker(&mut net, o, "heavy", &heavy));
}

#[test]
fn pieces_assemble_in_order_by_hash_and_must_give_that_hash() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Pieces", 0);
    let o = &mut f.owner;
    let img = png_with(200, 200, &vec![7; 120_000], &[]);
    assert!(img.len() > 2 * UPLOAD_CHUNK_MAX);
    let body = |offset: usize, data: &[u8]| json!({"sha3_256": hash(&img), "size": img.len(), "offset": offset, "data": b64::encode(data)});
    let first = ok(&o.call(
        &mut net,
        "expression.upload",
        None,
        body(0, &img[..UPLOAD_CHUNK_MAX]),
    ));
    assert_eq!(first["received"], UPLOAD_CHUNK_MAX);
    // A piece after a gap is refused; a resent piece adds nothing.
    let gap = o.call(
        &mut net,
        "expression.upload",
        None,
        body(2 * UPLOAD_CHUNK_MAX, &img[2 * UPLOAD_CHUNK_MAX..]),
    );
    assert_eq!(gap["error"]["reason"], "invalid_state");
    let again = ok(&o.call(
        &mut net,
        "expression.upload",
        None,
        body(0, &img[..UPLOAD_CHUNK_MAX]),
    ));
    assert_eq!(again["received"], UPLOAD_CHUNK_MAX);
    // Creating before the image is whole is refused.
    let early = create(
        &mut net,
        o,
        json!({"kind": {"t": "sticker"}, "name": "big",
        "sha3_256": hash(&img), "mime": "image/png", "tag": "🙂"}),
    );
    assert_eq!(early["error"]["reason"], "invalid_state");
    ok(&upload(&mut net, o, &img));
    ok(&create(
        &mut net,
        o,
        json!({"kind": {"t": "sticker"}, "name": "big",
        "sha3_256": hash(&img), "mime": "image/png", "tag": "🙂"}),
    ));
    // A whole image that is not what its hash says is refused.
    let other = png(8, 8, 9);
    let wrong = o.call(
        &mut net,
        "expression.upload",
        None,
        json!({"sha3_256": hash(&png(8, 8, 8)),
        "size": other.len(), "offset": 0, "data": b64::encode(&other)}),
    );
    assert_eq!(
        (code(&wrong), wrong["error"]["field"].clone()),
        ("BAD_REQUEST".into(), json!("sha3_256"))
    );
}

#[test]
fn a_staged_image_is_dropped_an_hour_after_its_last_piece() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Expiry", 0);
    let img = png(8, 8, 1);
    ok(&upload(&mut net, &mut f.owner, &img));
    net.advance(61 * 60_000);
    let late = create(
        &mut net,
        &mut f.owner,
        json!({"kind": {"t": "emoji"}, "name": "late",
        "sha3_256": hash(&img), "mime": "image/png"}),
    );
    assert_eq!(late["error"]["reason"], "invalid_state");
}

#[test]
fn images_are_fetched_inline_small_ones_together_large_ones_in_pieces() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Fetch", 1);
    let (a, b) = (png(8, 8, 1), png(8, 8, 2));
    // Over one answer of 64 KiB, under the 80 KiB inline limit: two pieces.
    let big = png_with(300, 300, &vec![3; 75_000], &[]);
    ok(&emoji(&mut net, &mut f.owner, "aa", &a));
    ok(&emoji(&mut net, &mut f.owner, "bb", &b));
    ok(&sticker(&mut net, &mut f.owner, "big", &big));
    let m = &mut f.members[0];
    let unknown = hash(b"not an image of this community");
    let got = ok(&m.call(
        &mut net,
        "expression.fetch",
        None,
        json!({"hashes": [hash(&a), unknown, hash(&b)]}),
    ));
    let parts = got["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 2);
    assert_eq!(b64::decode(parts[0]["data"].as_str().unwrap()).unwrap(), a);
    assert_eq!(b64::decode(parts[1]["data"].as_str().unwrap()).unwrap(), b);
    assert_eq!(got["missing"], json!([unknown]));
    // The sticker comes in pieces of at most FETCH_BYTES, continued by offset.
    let mut whole = Vec::new();
    while whole.len() < big.len() {
        let mut body = json!({"hashes": [hash(&big)]});
        if !whole.is_empty() {
            body["offset"] = json!(whole.len());
        }
        let page = ok(&m.call(&mut net, "expression.fetch", None, body));
        let part = &page["parts"][0];
        assert_eq!(part["offset"], whole.len());
        assert_eq!(part["size"], big.len());
        let data = b64::decode(part["data"].as_str().unwrap()).unwrap();
        assert!(data.len() <= FETCH_BYTES);
        whole.extend(data);
    }
    assert_eq!(content_hash(&whole), content_hash(&big));
}

#[test]
fn another_community_s_image_is_missing_here() {
    let (mut net, _) = host();
    let mut one = community(&mut net, "One", 0);
    let mut two = community(&mut net, "Two", 0);
    let img = png(8, 8, 1);
    ok(&emoji(&mut net, &mut one.owner, "mine", &img));
    let got = ok(&two.owner.call(
        &mut net,
        "expression.fetch",
        None,
        json!({"hashes": [hash(&img)]}),
    ));
    assert_eq!(
        (got["parts"].clone(), got["missing"].clone()),
        (json!([]), json!([hash(&img)]))
    );
}

#[test]
fn deleting_removes_the_bytes_once_no_expression_uses_them() {
    let (mut net, store) = host();
    let mut f = community(&mut net, "Bytes", 0);
    let c = f.genesis.community_id;
    let img = png(8, 8, 1);
    let first = id_of(&emoji(&mut net, &mut f.owner, "first", &img));
    // The same image again needs no upload: the community has it.
    let second = id_of(&create(
        &mut net,
        &mut f.owner,
        json!({"kind": {"t": "emoji"},
        "name": "second", "sha3_256": hash(&img), "mime": "image/png"}),
    ));
    let h = content_hash(&img);
    assert!(store.has(c, &h));
    ok(&f.owner.call(
        &mut net,
        "expression.delete",
        None,
        json!({"expression_id": first}),
    ));
    net.advance(61_000);
    assert!(store.has(c, &h), "still used by the second emoji");
    ok(&f.owner.call(
        &mut net,
        "expression.delete",
        None,
        json!({"expression_id": second}),
    ));
    net.advance(61_000);
    assert!(!store.has(c, &h));
    let gone = ok(&f.owner.call(
        &mut net,
        "expression.fetch",
        None,
        json!({"hashes": [hash(&img)]}),
    ));
    assert_eq!(gone["missing"], json!([hash(&img)]));
}

#[test]
fn an_image_written_but_named_by_no_expression_is_removed_when_the_store_is_set() {
    let (mut net, store) = host();
    let f = community(&mut net, "Orphan", 0);
    use zaun_community_engine::expression_store::ExpressionStore;
    let c = f.genesis.community_id;
    store.put(c, &[1; 32], b"left behind by a crash").unwrap();
    net.engine.set_expression_store(Box::new(store.clone()));
    assert!(!store.has(c, &[1; 32]));
}

#[test]
fn a_sticker_over_the_inline_limit_goes_as_a_file_from_its_upload_and_the_upload_goes_with_it() {
    use zaun_community_engine::transport::Control;
    use zaun_community_protocol::expression::{INLINE_MAX, image_caption};
    let (mut net, _) = host();
    let mut f = community(&mut net, "Files", 1);
    let c = f.genesis.community_id;
    let limit = usize::try_from(INLINE_MAX).unwrap();
    // A PNG of exactly the limit is inline; one byte more is a file.
    let header = png_with(320, 320, &[], &[]).len();
    let at = png_with(320, 320, &vec![1; limit - header], &[]);
    let over = png_with(320, 320, &vec![2; limit - header + 1], &[]);
    assert_eq!((at.len(), over.len()), (limit, limit + 1));
    ok(&sticker(&mut net, &mut f.owner, "at", &at));
    let big = id_of(&sticker(&mut net, &mut f.owner, "over", &over));
    let m = &mut f.members[0];
    net.transport.controls.clear();
    let got = ok(&m.call(
        &mut net,
        "expression.fetch",
        None,
        json!({"hashes": [hash(&at), hash(&over)]}),
    ));
    assert_eq!(got["parts"][0]["sha3_256"], json!(hash(&at)));
    assert_eq!(got["parts"].as_array().unwrap().len(), 1);
    assert_eq!(got["files"], json!([hash(&over)]));
    let h = content_hash(&over);
    let sends = std::mem::take(&mut net.transport.controls);
    assert_eq!(
        sends,
        [Control::SendImage {
            to: m.tref.clone(),
            community: c,
            sha3: h,
            caption: image_caption(&h)
        }]
    );
    // Deleted, and no other expression uses the image: its upload goes with the file.
    ok(&f.owner.call(
        &mut net,
        "expression.delete",
        None,
        json!({"expression_id": big}),
    ));
    net.advance(61_000);
    assert!(net.transport.controls.contains(&Control::DropImage {
        community: c,
        sha3: h
    }));
}
