//! §5.2 receiver rules: every rejection, timeout, eviction and memory bound.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use zaun_community_protocol::framing::{
    DiscardReason, FragId, Fragment, Inbound, Pushed, Reassembler, classify, encode,
};
use zaun_community_protocol::limits::{FRAGMENT_TIMEOUT_MS, MAX_FRAME, MAX_OPEN_REASSEMBLIES};

fn id(n: u8) -> FragId {
    FragId::from_bytes([n; 8])
}

fn frag(n: u8, index: usize, count: usize, chunk: &str) -> Fragment<'_> {
    Fragment {
        frag_id: id(n),
        index,
        count,
        chunk,
    }
}

#[test]
fn reassembles_encoded_frames_in_any_order() {
    let json = format!(r#"{{"v":1,"body":"{}"}}"#, "z".repeat(500));
    let frame = encode(&json, 100, id(9)).unwrap();
    let mut r = Reassembler::new();
    let mut messages = frame.messages().to_vec();
    messages.reverse();
    let last = messages.pop().unwrap();
    for m in &messages {
        let Inbound::Fragment(f) = classify(m) else {
            panic!()
        };
        assert_eq!(r.push(f, 0), Pushed::Pending);
    }
    let Inbound::Fragment(f) = classify(&last) else {
        panic!()
    };
    assert_eq!(r.push(f, 0), Pushed::Complete(json));
    assert_eq!((r.open_count(), r.buffered_bytes()), (0, 0));
}

#[test]
fn hand_built_invalid_fragments_are_dropped_without_panicking() {
    let mut r = Reassembler::new();
    r.push(frag(1, 0, 2, "ab"), 0);
    for (index, count) in [(0, 0), (0, 1), (2, 2), (5, 3), (usize::MAX, 2)] {
        let got = r.push(frag(1, index, count, "x"), 0);
        assert_eq!(got, Pushed::Discarded(DiscardReason::InvalidFragment));
    }
    assert_eq!(
        (r.open_count(), r.buffered_bytes()),
        (1, 2),
        "state untouched"
    );
    assert_eq!(
        r.push(frag(1, 1, 2, "cd"), 0),
        Pushed::Complete("abcd".into())
    );
}

#[test]
fn identical_duplicate_is_ignored() {
    let mut r = Reassembler::new();
    assert_eq!(r.push(frag(1, 0, 2, "ab"), 0), Pushed::Pending);
    assert_eq!(r.push(frag(1, 0, 2, "ab"), 1), Pushed::Duplicate);
    assert_eq!(r.buffered_bytes(), 2);
    assert_eq!(
        r.push(frag(1, 1, 2, "cd"), 2),
        Pushed::Complete("abcd".into())
    );
}

#[test]
fn conflicting_duplicate_discards_the_whole_reassembly() {
    let mut r = Reassembler::new();
    r.push(frag(1, 0, 3, "ab"), 0);
    r.push(frag(1, 1, 3, "cd"), 0);
    let got = r.push(frag(1, 0, 3, "XX"), 0);
    assert_eq!(got, Pushed::Discarded(DiscardReason::ConflictingChunk));
    assert_eq!(r.open_count(), 0);
    // A late fragment starts afresh and cannot complete the discarded frame.
    assert_eq!(r.push(frag(1, 2, 3, "ef"), 0), Pushed::Pending);
}

#[test]
fn conflicting_count_discards_the_whole_reassembly() {
    let mut r = Reassembler::new();
    r.push(frag(1, 0, 3, "ab"), 0);
    let got = r.push(frag(1, 1, 2, "cd"), 0);
    assert_eq!(got, Pushed::Discarded(DiscardReason::ConflictingCount));
    assert_eq!(r.open_count(), 0);
}

#[test]
fn count_above_32_is_rejected_and_discards_its_reassembly() {
    let mut r = Reassembler::new();
    let got = r.push(frag(1, 0, 33, "ab"), 0);
    assert_eq!(got, Pushed::Discarded(DiscardReason::TooManyFragments));
    assert_eq!(r.open_count(), 0);
    r.push(frag(2, 0, 32, "ab"), 0);
    let got = r.push(frag(2, 1, 64, "cd"), 0);
    assert_eq!(got, Pushed::Discarded(DiscardReason::TooManyFragments));
    assert_eq!(r.open_count(), 0);
}

#[test]
fn reassembled_size_above_max_frame_is_discarded_early() {
    let half = "x".repeat(MAX_FRAME / 2);
    let mut r = Reassembler::new();
    assert_eq!(r.push(frag(1, 0, 3, &half), 0), Pushed::Pending);
    assert_eq!(r.push(frag(1, 1, 3, &half), 0), Pushed::Pending);
    let got = r.push(frag(1, 2, 3, "y"), 0);
    assert_eq!(got, Pushed::Discarded(DiscardReason::TooLarge));
    assert_eq!(r.buffered_bytes(), 0);

    let mut strict = Reassembler::with_max_frame(10);
    strict.push(frag(1, 0, 2, "12345"), 0);
    assert_eq!(
        strict.push(frag(1, 1, 2, "12345"), 0),
        Pushed::Complete("1234512345".into())
    );
    let got = strict.push(frag(2, 0, 2, "12345678901"), 0);
    assert_eq!(got, Pushed::Discarded(DiscardReason::TooLarge));
    assert_eq!(Reassembler::with_max_frame(usize::MAX).buffered_bytes(), 0);
}

#[test]
fn times_out_sixty_seconds_after_the_first_fragment() {
    let mut r = Reassembler::new();
    r.push(frag(1, 0, 2, "ab"), 1_000);
    let at_limit = 1_000 + FRAGMENT_TIMEOUT_MS;
    assert_eq!(
        r.push(frag(1, 1, 2, "cd"), at_limit),
        Pushed::Complete("abcd".into())
    );

    r.push(frag(2, 0, 2, "ab"), 1_000);
    assert_eq!(r.push(frag(2, 1, 2, "cd"), at_limit + 1), Pushed::Pending);
    assert_eq!(
        r.open_count(),
        1,
        "the late fragment opened a fresh reassembly"
    );

    let mut r = Reassembler::new();
    r.push(frag(3, 0, 2, "ab"), 5);
    assert_eq!(r.expire(5 + FRAGMENT_TIMEOUT_MS), 0);
    assert_eq!(r.expire(6 + FRAGMENT_TIMEOUT_MS), 1);
    // A clock that goes backwards never expires anything early.
    r.push(frag(4, 0, 2, "ab"), 10_000);
    assert_eq!(r.expire(0), 0);
}

#[test]
fn fifth_reassembly_evicts_the_oldest() {
    let mut r = Reassembler::new();
    for n in 0..MAX_OPEN_REASSEMBLIES as u8 {
        r.push(frag(n, 0, 2, "ab"), u64::from(n));
    }
    assert_eq!(r.open_count(), MAX_OPEN_REASSEMBLIES);
    r.push(frag(99, 0, 2, "ab"), 0);
    assert_eq!(r.open_count(), MAX_OPEN_REASSEMBLIES);
    // Frame 0 was evicted: its second fragment opens a new reassembly instead of completing.
    assert_eq!(r.push(frag(0, 1, 2, "cd"), 10), Pushed::Pending);
    // Frame 2 survived the two evictions (0, then 1).
    assert_eq!(
        r.push(frag(2, 1, 2, "cd"), 10),
        Pushed::Complete("abcd".into())
    );
}

#[test]
fn memory_is_bounded_under_flooding() {
    let chunk = "x".repeat(MAX_FRAME / 31);
    let mut r = Reassembler::new();
    for n in 0..=255u8 {
        for index in 0..31 {
            r.push(frag(n, index, 32, &chunk), 0);
            assert!(r.open_count() <= MAX_OPEN_REASSEMBLIES);
            assert!(r.buffered_bytes() <= MAX_OPEN_REASSEMBLIES * MAX_FRAME);
        }
    }
    assert_eq!(r.buffered_bytes(), MAX_OPEN_REASSEMBLIES * 31 * chunk.len());
}
