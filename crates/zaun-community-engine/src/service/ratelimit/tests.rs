//! Unit tests of the abuse defences: escalation, duplicates, raids, presets, the report line.
#![allow(clippy::unwrap_used)]

use zaun_community_protocol::envelope::{RateCategory as K, Reason};

use super::abuse::{AbuseConfig, Preset};
use super::dupes::{Dupes, fingerprint};
use super::limiter::{Limiter, Who};
use super::offenders::{DECAY_MS, Offenders};
use super::raid::Raids;
use super::rules::Rules;
use crate::prelude::*;

fn ids() -> (CommunityId, MemberId) {
    (
        CommunityId::from_bytes([7; 32]),
        MemberId::random().unwrap(),
    )
}

#[test]
fn a_sender_that_waits_as_told_never_cools_down() {
    let cfg = AbuseConfig::default();
    let mut o = Offenders::default();
    let who = Who::Connection(1);
    let mut now = 1_000;
    for _ in 0..500 {
        // Refused, told to wait 700 ms; comes back exactly then.
        assert_eq!(o.refused(who, K::Messages, 700, now, &cfg), None);
        now += 700;
    }
    assert_eq!(o.cooling(who, now), None);
}

#[test]
fn requests_in_flight_when_refused_are_not_strikes() {
    let cfg = AbuseConfig::default();
    let mut o = Offenders::default();
    let who = Who::Connection(1);
    // Twenty pipelined sends refused within the same 900 ms.
    for i in 0..20 {
        assert_eq!(
            o.refused(who, K::Reactions, 30_000, 1_000 + i * 45, &cfg),
            None
        );
    }
    assert_eq!(o.cooling(who, 2_000), None);
}

#[test]
fn ignoring_hints_escalates_fifteen_seconds_then_four_times_longer_and_is_forgiven() {
    let cfg = AbuseConfig::default();
    let mut o = Offenders::default();
    let who = Who::Connection(7);
    o.refused(who, K::Messages, 10_000, 0, &cfg);
    let mut first = None;
    for i in 1..=10 {
        first = o
            .refused(who, K::Messages, 10_000, 1_000 + i * 100, &cfg)
            .or(first);
    }
    let first = first.unwrap();
    assert_eq!((first.level, first.until), (1, 2_000 + 15_000));
    assert_eq!(o.cooling(who, 2_000), Some(15_000));
    let mut second = None;
    for i in 0..10 {
        second = o.strike(who, 3_000 + i, &cfg).or(second);
    }
    assert_eq!(second.unwrap().level, 2);
    assert_eq!(o.cooling(who, 3_009), Some(60_000));
    // Long quiet: the levels are forgiven; the next cooldown is the first again.
    let later = 3_009 + 3 * DECAY_MS;
    let mut third = None;
    for i in 0..10 {
        third = o.strike(who, later + i, &cfg).or(third);
    }
    assert_eq!(third.unwrap().level, 1);
}

#[test]
fn a_hint_for_one_category_does_not_make_another_early() {
    let cfg = AbuseConfig::default();
    let mut o = Offenders::default();
    let who = Who::Connection(3);
    o.refused(who, K::Reactions, 60_000, 0, &cfg);
    for i in 0..30 {
        assert_eq!(
            o.refused(who, K::Messages, 100, 5_000 + i * 200, &cfg),
            None
        );
    }
}

#[test]
fn spacing_case_and_punctuation_do_not_hide_a_repeat_and_the_fifth_copy_waits() {
    assert_eq!(fingerprint("Buy NOW!!"), fingerprint("buy  now"));
    assert_ne!(fingerprint("level 4"), fingerprint("level 5"));
    assert_ne!(fingerprint("buy now"), fingerprint("sell now"));
    assert_eq!(fingerprint("   "), None);
    assert!(fingerprint("👍").is_some());
    let cfg = AbuseConfig::default();
    let mut d = Dupes::default();
    let who = ids();
    let fp = fingerprint("hello there").unwrap();
    for t in 0..4 {
        assert!(d.check(who, fp, 1_000 + t, &cfg).is_ok());
        d.record(who, fp, 1_000 + t);
    }
    assert_eq!(d.check(who, fp, 2_000, &cfg), Err(59_000));
    assert!(
        d.check(who, fingerprint("something else").unwrap(), 2_000, &cfg)
            .is_ok()
    );
    assert!(d.check(who, fp, 61_001, &cfg).is_ok());
    d.sweep(200_000, &cfg);
    assert!(d.check(who, fp, 200_000, &cfg).is_ok());
}

#[test]
fn a_join_flood_starts_one_raid_but_a_steady_stream_does_not() {
    let cfg = AbuseConfig::default();
    let mut r = Raids::default();
    let (c, _) = ids();
    // Steady: 20 joins every 10 minutes for two hours.
    let mut now = 0;
    for _ in 0..12 {
        for _ in 0..20 {
            assert_eq!(r.joined(c, now, &cfg), None);
            now += 30_000;
        }
    }
    assert!(!r.active(c, now));
    // A flood: 120 joins in two minutes.
    let mut starts = 0;
    for _ in 0..120 {
        starts += usize::from(r.joined(c, now, &cfg).is_some());
        now += 1_000;
    }
    assert_eq!(starts, 1);
    assert!(r.active(c, now));
    assert!(!r.active(c, now + cfg.raid_ms));
}

#[test]
fn presets_scale_the_aggregates_and_the_abuse_settings() {
    let large = Rules::preset(Preset::Large);
    let default = Rules::default();
    let msgs = |r: &Rules, s| r.get(s, K::Messages).unwrap().burst;
    assert_eq!(msgs(&large, "community"), 4 * msgs(&default, "community"));
    assert_eq!(msgs(&large, "member"), msgs(&default, "member"));
    let strict = Rules::preset(Preset::Strict);
    assert_eq!(msgs(&strict, "member"), msgs(&default, "member") / 2);
    assert_eq!(Preset::Strict.abuse().strikes, 5);
    assert!(Preset::named("nonsense").is_none());
    assert_eq!(
        default.hints()["messages"],
        serde_json::json!([120, 60_000])
    );
}

#[test]
fn the_report_names_rules_and_senders_but_no_content() {
    let mut l = Limiter::default();
    let (c, m) = ids();
    let who = Who::Member(c, m);
    for _ in 0..3 {
        let e = ErrorBody::rate_limited_because(
            1_000,
            zaun_community_protocol::envelope::RateScope::Member,
            Some(K::Messages),
            Reason::Duplicate,
        );
        l.refuse(Some(who), ("member", K::Messages), e, 0);
    }
    let line = l.stats.report().unwrap();
    assert!(line.contains("3 refused"), "{line}");
    assert!(line.contains("member.messages 3"), "{line}");
    assert!(line.contains("duplicate 3"), "{line}");
    assert!(line.contains(&who.short()), "{line}");
    assert_eq!(l.stats.report(), None);
}
