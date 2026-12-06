use zaun_community_protocol::error_code::ErrorCode;
use zaun_community_protocol::event::VoiceLeftReason;
use zaun_community_protocol::ids::{ChannelId, MemberId};

use super::recovery::{ATTEMPTS, Recovery, STABLE_MS, changes, recoverable, transient};

const CH: ChannelId = ChannelId::from_bytes([2; 16]);

fn member(b: u8) -> MemberId {
    MemberId::from_bytes([b; 16])
}

#[test]
fn only_ends_nobody_asked_for_are_rejoined() {
    assert!(recoverable(None));
    assert!(recoverable(Some(VoiceLeftReason::Disconnected)));
    for r in [
        VoiceLeftReason::Left,
        VoiceLeftReason::Disconnect,
        VoiceLeftReason::Moved,
        VoiceLeftReason::Access,
    ] {
        assert!(!recoverable(Some(r)), "{r:?}");
        let mut rec = Recovery::default();
        assert!(!rec.ended(CH, Some(r), Vec::new(), 0));
        assert_eq!(rec.due(u64::MAX), None);
    }
}

#[test]
fn attempts_back_off_then_give_up_with_the_first_reason() {
    let mut rec = Recovery::default();
    let why = Some(VoiceLeftReason::Disconnected);
    assert!(rec.ended(CH, why, Vec::new(), 10_000));
    let mut now = 10_000;
    for wait in [1_000, 2_000, 4_000, 8_000, 16_000] {
        assert_eq!(rec.due(now + wait - 1), None, "not before {wait} ms");
        now += wait;
        assert_eq!(rec.due(now), Some(CH));
        let next = rec.failed(now, true);
        if wait == 16_000 {
            assert_eq!(next, Err(why), "gives up after {ATTEMPTS}");
        } else {
            assert_eq!(next, Ok(()));
        }
    }
    assert_eq!(rec.due(u64::MAX), None);
}

#[test]
fn a_final_refusal_gives_up_at_once() {
    let mut rec = Recovery::default();
    assert!(rec.ended(CH, None, Vec::new(), 0));
    assert_eq!(rec.due(1_000), Some(CH));
    assert_eq!(rec.failed(1_000, false), Err(None));
    assert_eq!(rec.due(u64::MAX), None);
}

#[test]
fn a_stay_that_lasted_starts_the_count_again() {
    let mut rec = Recovery::default();
    assert!(rec.ended(CH, None, vec![member(1)], 0));
    assert_eq!(rec.due(1_000), Some(CH));
    assert_eq!(rec.rejoined(1_000), vec![member(1)]);
    // Ends again long after: the first wait again.
    let later = 1_000 + STABLE_MS;
    assert!(rec.ended(CH, None, Vec::new(), later));
    assert_eq!(rec.due(later + 999), None);
    assert_eq!(rec.due(later + 1_000), Some(CH));
}

#[test]
fn a_stay_that_keeps_failing_right_after_joining_gives_up() {
    let mut rec = Recovery::default();
    let mut now = 0;
    for n in 0..ATTEMPTS {
        assert!(rec.ended(CH, None, Vec::new(), now), "attempt {n}");
        now += 60_000;
        assert_eq!(rec.due(now), Some(CH));
        rec.rejoined(now);
        now += 1_000;
    }
    assert!(!rec.ended(CH, None, Vec::new(), now));
}

#[test]
fn cancel_drops_a_pending_rejoin() {
    let mut rec = Recovery::default();
    assert!(rec.ended(CH, None, Vec::new(), 0));
    rec.cancel();
    assert_eq!(rec.due(u64::MAX), None);
}

#[test]
fn transient_failures_are_retried_and_refusals_are_not() {
    let host = |s: &str| zaun_voice::Error::Host(s.to_owned());
    assert!(transient(&zaun_voice::Error::Voice("relay".into())));
    assert!(transient(&host("no answer from the host")));
    assert!(transient(&host(r#"{"code":"BUSY"}"#)));
    assert!(transient(&host(r#"{"code":"RATE_LIMITED","message":"x"}"#)));
    assert!(transient(&host(r#"{"code":"INTERNAL"}"#)));
    assert!(!transient(&host(r#"{"code":"FORBIDDEN"}"#)));
    assert!(!transient(&host(r#"{"code":"NOT_FOUND"}"#)));
    assert!(!transient(&host(r#"{"code":"SOMETHING_NEW"}"#)));
    // The engine's own error bodies, as the bridge hands them on.
    let body = |code| {
        let b = zaun_community_protocol::envelope::ErrorBody {
            code,
            message: "m".into(),
            extras: Box::default(),
        };
        host(&serde_json::to_string(&b).unwrap())
    };
    assert!(transient(&body(ErrorCode::Busy)));
    assert!(!transient(&body(ErrorCode::Forbidden)));
}

#[test]
fn members_who_came_and_went_meanwhile() {
    let before = [member(1), member(2), member(3)];
    let after = [member(2), member(3), member(4)];
    assert_eq!(changes(&before, &after), (vec![member(4)], vec![member(1)]));
    assert_eq!(changes(&before, &before), (Vec::new(), Vec::new()));
}

#[test]
fn a_move_joins_its_destination_at_once_and_backs_off_like_a_rejoin() {
    let to = ChannelId::from_bytes([5; 16]);
    let mut rec = Recovery::default();
    rec.moved(to, vec![member(1)], 7_000);
    assert_eq!(rec.due(7_000), Some(to));
    // The destination is busy: tried again after the usual wait, then given up as moved.
    assert_eq!(rec.failed(7_000, true), Ok(()));
    assert_eq!(rec.due(8_999), None);
    assert_eq!(rec.due(9_000), Some(to));
    assert_eq!(rec.rejoined(9_000), vec![member(1)]);
    rec.moved(to, Vec::new(), 10_000);
    assert_eq!(rec.due(10_000), Some(to));
    assert_eq!(rec.failed(10_000, false), Err(Some(VoiceLeftReason::Moved)));
}
