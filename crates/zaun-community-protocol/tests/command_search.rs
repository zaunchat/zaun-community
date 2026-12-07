//! `message.search` (§8.5): the body's state-free rules and the response's shape.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use zaun_community_protocol::command::message::{HasKind, SearchSort};
use zaun_community_protocol::command::{BodyError, Command};

const A: &str = "Kc9vQ1uN2mR8sT0pW4yZ6A";

fn ids(n: usize) -> Vec<String> {
    (0..n)
        .map(|i| {
            let mut b = [0u8; 16];
            b[0] = u8::try_from(i).unwrap();
            zaun_community_protocol::b64::encode(&b)
        })
        .collect()
}

fn parse(body: &Value) -> Result<Command, BodyError> {
    Command::parse("message.search", &body.to_string())
}

fn field_of(body: &Value) -> String {
    match parse(body) {
        Err(BodyError::BadRequest { field: Some(f), .. })
        | Err(BodyError::PayloadTooLarge { field: f, .. }) => f,
        other => panic!("{body}: expected an error, got {other:?}"),
    }
}

#[test]
fn a_search_names_something_to_look_for() {
    assert_eq!(field_of(&json!({})), "content");
    // Punctuation is no word, so it names nothing either.
    assert_eq!(field_of(&json!({"content": "!!! ..."})), "content");
    for ok in [
        json!({"content": "hello"}),
        json!({"author_ids": [A]}),
        json!({"has": ["image"]}),
        json!({"channel_ids": [A]}),
        json!({"author_type": "bot"}),
        json!({"after": 5}),
    ] {
        parse(&ok).unwrap_or_else(|e| panic!("{ok}: {e:?}"));
    }
}

#[test]
fn a_prefix_needs_three_letters_or_digits_before_its_star() {
    for short in ["a*", "ab*", "hello zz*", "don't*", "\"phrase\" é*"] {
        assert_eq!(field_of(&json!({"content": short})), "content", "{short}");
    }
    // Even beside a filter that alone would be a search.
    let with_filter = json!({"content": "ab*", "has": ["image"]});
    assert_eq!(field_of(&with_filter), "content");
    for fine in ["abc*", "été*", "ab", "\"ab*\"", "ab !*"] {
        parse(&json!({"content": fine})).unwrap_or_else(|e| panic!("{fine}: {e:?}"));
    }
}

#[test]
fn every_list_and_the_filters_together_are_bounded() {
    assert_eq!(field_of(&json!({"author_ids": ids(11)})), "author_ids");
    assert_eq!(field_of(&json!({"mentions": ids(11)})), "mentions");
    assert_eq!(field_of(&json!({"channel_ids": ids(26)})), "channel_ids");
    assert_eq!(field_of(&json!({"author_ids": [A, A]})), "author_ids");
    assert_eq!(field_of(&json!({"has": ["file", "file"]})), "has");
    let many = json!({"author_ids": ids(10), "mentions": ids(10), "channel_ids": ids(13)});
    assert_eq!(field_of(&many), "filters");
    let words = (0..11)
        .map(|i| format!("w{i}"))
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(field_of(&json!({"content": words})), "content");
    assert_eq!(field_of(&json!({"content": "x".repeat(257)})), "content");
}

#[test]
fn times_pages_and_cursors_are_checked() {
    assert_eq!(field_of(&json!({"after": 5, "before": 5})), "after");
    assert_eq!(field_of(&json!({"content": "a", "limit": 0})), "limit");
    assert_eq!(field_of(&json!({"content": "a", "limit": 26})), "limit");
    for bad in ["", "12a", "1 2", &"9".repeat(33)] {
        assert_eq!(field_of(&json!({"content": "a", "cursor": bad})), "cursor");
    }
    assert!(parse(&json!({"content": "a", "has": ["poll"]})).is_err());
    parse(&json!({"content": "a", "cursor": "123", "limit": 25, "after": 4, "before": 5})).unwrap();
}

#[test]
fn kinds_and_orders_are_plain_strings() {
    let Command::MessageSearch(s) = parse(&json!({
        "content": "x",
        "has": ["link", "embed", "file", "image", "video", "sound", "sticker"],
        "sort": "relevance",
        "author_type": "member",
    }))
    .unwrap() else {
        panic!("not a search");
    };
    assert_eq!(s.has.len(), 7);
    assert_eq!(s.has[5], HasKind::Sound);
    assert_eq!(s.order(), SearchSort::Relevance);
    assert_eq!(s.page_size(), 25);
    assert!(!Command::MessageSearch(s.clone()).is_mutating());
    assert!(!Command::MessageSearch(s).is_channel_scoped());
}

#[test]
fn a_query_timeout_is_final_and_never_retried_by_the_client() {
    // A client retries exactly the errors that are not recorded (`BUSY`, `RATE_LIMITED`, …).
    let e = zaun_community_protocol::envelope::ErrorBody::query_timeout();
    assert!(e.is_recorded());
}
