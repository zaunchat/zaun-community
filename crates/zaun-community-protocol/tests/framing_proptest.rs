//! Property tests: encode → classify → reassemble round-trips over sizes, budgets, scripts and
//! delivery orders; arbitrary fragment streams never exceed the memory bound.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use proptest::prelude::*;
use zaun_community_protocol::framing::{
    EncodeError, FragId, Fragment, Inbound, MIN_BUDGET, Pushed, Reassembler, classify, encode,
    escaped_len,
};
use zaun_community_protocol::limits::{MAX_FRAGMENTS, MAX_FRAME, MAX_OPEN_REASSEMBLIES};

/// Text mixing 1-, 2-, 3- and 4-byte characters plus JSON-ish punctuation and colons.
fn text(max_chars: usize) -> impl Strategy<Value = String> {
    let ch = prop_oneof![
        any::<char>(),
        proptest::char::range('a', 'z'),
        Just(':'),
        Just('"'),
        Just('é'),
        Just('€'),
        Just('😀'),
    ];
    proptest::collection::vec(ch, 0..max_chars).prop_map(|v| v.into_iter().collect())
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn round_trips(json in text(3_000), budget in MIN_BUDGET..2_000usize, seed in any::<u64>(),
                   id in any::<[u8; 8]>()) {
        match encode(&json, budget, FragId::from_bytes(id)) {
            Err(EncodeError::TooManyFragments { .. }) => {
                // Every chunk but the last costs at least `cap − 5` escaped bytes (one
                // character, at most six, short of cap).
                let cap = budget - (MIN_BUDGET - 6);
                prop_assert!(escaped_len(&json) > MAX_FRAGMENTS * (cap - 5));
            }
            Err(e) => prop_assert!(false, "unexpected {e:?}"),
            Ok(frame) => {
                prop_assert!(frame.smp_messages() >= 1);
                prop_assert!(frame.smp_messages() <= MAX_FRAGMENTS);
                prop_assert!(frame.messages().iter().all(|m| escaped_len(m) <= budget));
                if let [whole] = frame.messages() {
                    prop_assert_eq!(classify(whole), Inbound::Whole(json.as_str()));
                    return Ok(());
                }
                // Deliver in a seeded shuffled order, with every fragment duplicated once.
                let mut order: Vec<usize> = (0..frame.smp_messages()).collect();
                order.extend(0..frame.smp_messages());
                let mut state = seed | 1;
                for i in (1..order.len()).rev() {
                    state ^= state << 13; state ^= state >> 7; state ^= state << 17;
                    order.swap(i, (state % (i as u64 + 1)) as usize);
                }
                let mut r = Reassembler::new();
                // A duplicate arriving after completion opens a fresh reassembly (ids are unique
                // only among open ones) and may complete it again with the same text.
                let mut done = Vec::new();
                for i in order {
                    let Inbound::Fragment(f) = classify(&frame.messages()[i]) else {
                        return Err(TestCaseError::fail("not a fragment"));
                    };
                    match r.push(f, 0) {
                        Pushed::Complete(text) => done.push(text),
                        Pushed::Pending | Pushed::Duplicate => {}
                        Pushed::Discarded(reason) => prop_assert!(false, "discarded: {reason:?}"),
                    }
                }
                prop_assert!(!done.is_empty());
                prop_assert!(done.iter().all(|t| *t == json));
            }
        }
    }

    #[test]
    fn arbitrary_fragment_streams_stay_bounded(
        ops in proptest::collection::vec(
            (0u8..8, 0usize..40, 0usize..40, 0usize..20_000, 0u64..200_000), 1..300),
    ) {
        let filler = "x".repeat(20_000);
        let mut r = Reassembler::new();
        for (n, index, count, len, now) in ops {
            let f = Fragment { frag_id: FragId::from_bytes([n; 8]), index, count,
                               chunk: &filler[..len] };
            if let Pushed::Complete(text) = r.push(f, now) {
                prop_assert!(text.len() <= MAX_FRAME);
            }
            prop_assert!(r.open_count() <= MAX_OPEN_REASSEMBLIES);
            prop_assert!(r.buffered_bytes() <= MAX_OPEN_REASSEMBLIES * MAX_FRAME);
        }
    }
}
