//! §5.1 sender rules and §5.3 classification.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use zaun_community_protocol::framing::{
    EncodeError, FragId, Fragment, Inbound, MIN_BUDGET, classify, encode,
};
use zaun_community_protocol::limits::{MAX_FRAGMENTS, MAX_FRAME};

const ID: FragId = FragId::from_bytes([0, 1, 2, 3, 4, 5, 6, 7]);

#[test]
fn small_envelope_is_one_whole_message() {
    let json = r#"{"v":1,"type":"session.hello"}"#;
    let frame = encode(json, 13_000, ID).unwrap();
    assert_eq!(frame.messages(), [format!("zaun:1:{json}")]);
    assert_eq!(frame.smp_messages(), 1);
    assert!(frame.is_whole());
    assert_eq!(classify(&frame.messages()[0]), Inbound::Whole(json));
}

#[test]
fn whole_boundary_is_inclusive() {
    let json = "x".repeat(100);
    assert!(encode(&json, 107, ID).unwrap().is_whole());
    let frame = encode(&json, 106, ID).unwrap();
    assert!(!frame.is_whole());
    assert!(frame.messages().iter().all(|m| m.len() <= 106));
}

#[test]
fn fragments_follow_the_exact_syntax() {
    let json = "a".repeat(40);
    let frame = encode(&json, MIN_BUDGET + 10, ID).unwrap();
    assert_eq!(frame.smp_messages(), 3);
    let id = ID.to_b64();
    assert_eq!(id.len(), 11);
    assert_eq!(
        frame.messages()[0],
        format!("zaun:1f:{id}:0:3:{}", "a".repeat(14))
    );
    assert_eq!(
        frame.messages()[2],
        format!("zaun:1f:{id}:2:3:{}", "a".repeat(12))
    );
    let Inbound::Fragment(f) = classify(&frame.messages()[1]) else {
        panic!("not a fragment")
    };
    assert_eq!((f.frag_id, f.index, f.count), (ID, 1, 3));
}

#[test]
fn chunks_split_only_at_char_boundaries() {
    let json = "é😀".repeat(50);
    let frame = encode(&json, MIN_BUDGET + 5, ID).unwrap_err();
    assert_eq!(frame, EncodeError::TooManyFragments { max: MAX_FRAGMENTS });
    let frame = encode(&json, MIN_BUDGET + 50, ID).unwrap();
    let mut joined = String::new();
    for m in frame.messages() {
        assert!(m.len() <= MIN_BUDGET + 50);
        let Inbound::Fragment(f) = classify(m) else {
            panic!()
        };
        joined.push_str(f.chunk);
    }
    assert_eq!(joined, json);
}

#[test]
fn rejects_oversized_envelopes_and_fragment_counts() {
    let big = "x".repeat(MAX_FRAME + 1);
    assert_eq!(
        encode(&big, 20_000, ID),
        Err(EncodeError::TooLarge {
            len: MAX_FRAME + 1,
            max: MAX_FRAME
        })
    );
    let exact = "x".repeat(MAX_FRAME);
    let frame = encode(&exact, 13_000, ID).unwrap();
    assert!(frame.smp_messages() <= MAX_FRAGMENTS);
    assert_eq!(
        encode(&exact, 4_000, ID),
        Err(EncodeError::TooManyFragments { max: MAX_FRAGMENTS })
    );
    assert_eq!(
        encode("{}", MIN_BUDGET - 1, ID),
        Err(EncodeError::BudgetTooSmall {
            budget: MIN_BUDGET - 1,
            min: MIN_BUDGET
        })
    );
}

#[test]
fn classifies_non_envelope_text() {
    assert_eq!(classify("hello there"), Inbound::NotProtocol);
    assert_eq!(classify(""), Inbound::NotProtocol);
    assert_eq!(classify("Zaun:1:{}"), Inbound::NotProtocol);
    assert_eq!(classify("zaun:2:{}"), Inbound::UnknownPrefix);
    assert_eq!(classify("zaun:"), Inbound::UnknownPrefix);
    assert_eq!(classify("zaun:1"), Inbound::UnknownPrefix);
    assert_eq!(classify("zaun:1:"), Inbound::Whole(""));
    assert_eq!(classify("zaun:1:not json"), Inbound::Whole("not json"));
}

#[test]
fn rejects_malformed_fragment_headers() {
    let id = ID.to_b64();
    for bad in [
        format!("zaun:1f:{id}:0:1:x"),  // count < 2
        format!("zaun:1f:{id}:2:2:x"),  // index ≥ count
        format!("zaun:1f:{id}:00:2:x"), // leading zero
        format!("zaun:1f:{id}:0:02:x"), // leading zero
        format!("zaun:1f:{id}:0:65:x"), // count above the syntax maximum
        format!("zaun:1f:{id}:0:100:x"),
        format!("zaun:1f:{id}:-1:2:x"),
        format!("zaun:1f:{id}:+1:2:x"),
        format!("zaun:1f:{id}:0:2"), // no chunk separator
        format!("zaun:1f:{id}=:0:2:x"),
        "zaun:1f:AAAAAAAAAAA=:0:2:x".to_owned(), // padding
        "zaun:1f:AAAAAAAAAAB:0:2:x".to_owned(),  // non-zero trailing bits
        "zaun:1f:AAAAAAAAAA:0:2:x".to_owned(),   // 10 chars
        "zaun:1f:AAAAAAAAA+A:0:2:x".to_owned(),  // not URL-safe
    ] {
        assert_eq!(classify(&bad), Inbound::MalformedFragment, "{bad}");
    }
}

#[test]
fn fragment_chunks_may_contain_colons_and_be_empty() {
    let id = ID.to_b64();
    let text = format!("zaun:1f:{id}:1:40:a:b:c");
    let expected = Fragment {
        frag_id: ID,
        index: 1,
        count: 40,
        chunk: "a:b:c",
    };
    assert_eq!(classify(&text), Inbound::Fragment(expected));
    let empty = format!("zaun:1f:{id}:0:2:");
    assert!(matches!(classify(&empty), Inbound::Fragment(f) if f.chunk.is_empty()));
}
