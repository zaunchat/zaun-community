#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Instant;

use zaun_community_protocol::command::object::{AutomodAction, AutomodRule, AutomodTrigger};
use zaun_community_protocol::ids::{AutomodRuleId, CommunityId, MemberId};

use super::cache::AutomodCache;
use super::compile::{Compiled, compile};
use super::normalize::{Folded, fold};
use super::scan::{Scope, Subject, links, scan};

fn rule(trigger: AutomodTrigger) -> AutomodRule {
    AutomodRule {
        rule_id: AutomodRuleId::random().unwrap(),
        name: "r".into(),
        enabled: true,
        trigger,
        actions: vec![AutomodAction::Block { message: None }],
        exempt_roles: Vec::new(),
        exempt_channels: Vec::new(),
        creator_id: MemberId::random().unwrap(),
        created_at: 1,
        updated_at: 1,
    }
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn keywords(keys: &[&str], regex: &[&str], allow: &[&str]) -> AutomodTrigger {
    AutomodTrigger::Keyword {
        keywords: strings(keys),
        regex: strings(regex),
        allow: strings(allow),
    }
}

/// The matched text of `text` against one rule, if it matches.
fn first(trigger: AutomodTrigger, text: &str) -> Option<String> {
    let scope = if matches!(trigger, AutomodTrigger::MemberProfile { .. }) {
        Scope::Profile
    } else {
        Scope::Message
    };
    let compiled = Compiled::of(vec![rule(trigger)]);
    let subject = Subject {
        scope,
        text,
        mentions: 0,
    };
    scan(&compiled, &subject, |_| true)
        .into_iter()
        .next()
        .map(|h| h.matched)
}

#[test]
fn a_plain_keyword_is_a_whole_word() {
    let t = || keywords(&["cat"], &[], &[]);
    assert_eq!(first(t(), "my cat sleeps").as_deref(), Some("cat"));
    assert_eq!(first(t(), "CAT!").as_deref(), Some("CAT"));
    assert_eq!(first(t(), "catalog"), None);
    assert_eq!(first(t(), "bobcat"), None);
    assert_eq!(first(t(), "cat_food"), None);
}

#[test]
fn keyword_wildcards_match_prefix_suffix_or_anywhere() {
    let prefix = || keywords(&["cat*"], &[], &[]);
    assert_eq!(first(prefix(), "a catalog").as_deref(), Some("catalog"));
    assert_eq!(first(prefix(), "bobcat"), None);
    let suffix = || keywords(&["*cat"], &[], &[]);
    assert_eq!(first(suffix(), "a bobcat").as_deref(), Some("bobcat"));
    assert_eq!(first(suffix(), "catalog"), None);
    let anywhere = || keywords(&["*cat*"], &[], &[]);
    assert_eq!(first(anywhere(), "locations").as_deref(), Some("locations"));
    assert_eq!(first(anywhere(), "dog"), None);
    // A phrase is matched as a whole.
    let phrase = || keywords(&["ice cream"], &[], &[]);
    assert_eq!(first(phrase(), "I like Ice  cream"), None);
    assert_eq!(
        first(phrase(), "I like ice cream!").as_deref(),
        Some("ice cream")
    );
}

#[test]
fn overlapping_keywords_are_each_tried() {
    // "ab" (whole word) fails inside "abc"; "*abc*" at the same place still matches.
    let t = keywords(&["ab", "*abc*"], &[], &[]);
    assert_eq!(first(t, "xabcx").as_deref(), Some("xabcx"));
}

#[test]
fn the_allow_list_excuses_a_word() {
    let t = || keywords(&["*cat*"], &[], &["catalog", "*cat"]);
    assert_eq!(first(t(), "see the catalog"), None);
    assert_eq!(first(t(), "a bobcat"), None);
    assert_eq!(first(t(), "a catalog of cats").as_deref(), Some("cats"));
    // Regex matches are excused the same way.
    let r = keywords(&[], &[r"c\w+t"], &["catalog"]);
    assert_eq!(first(r, "catalog"), None);
}

#[test]
fn regexes_match_the_folded_text_case_insensitively() {
    let t = || keywords(&[], &[r"free\s+nitro", r"d[i1]sc[o0]rd\.gift"], &[]);
    assert_eq!(
        first(t(), "FREE   Nitro here").as_deref(),
        Some("FREE   Nitro")
    );
    assert_eq!(
        first(t(), "visit d1sc0rd.gift/x").as_deref(),
        Some("d1sc0rd.gift")
    );
    assert_eq!(first(t(), "nitro is free"), None);
}

#[test]
fn folding_catches_lookalikes_widths_accents_and_invisibles() {
    let t = || keywords(&["paypal"], &[], &[]);
    // Cyrillic р, а, у.
    assert_eq!(
        first(t(), "log in to раураl now").as_deref(),
        Some("раураl")
    );
    // Fullwidth and mathematical bold letters.
    assert_eq!(first(t(), "ｐａｙｐａｌ").as_deref(), Some("ｐａｙｐａｌ"));
    assert_eq!(first(t(), "𝐩𝐚𝐲𝐩𝐚𝐥").as_deref(), Some("𝐩𝐚𝐲𝐩𝐚𝐥"));
    // Accents and a zero-width space inside the word.
    assert_eq!(
        first(t(), "pàyp\u{200B}al").as_deref(),
        Some("pàyp\u{200B}al")
    );
    // A keyword written with accents matches the plain word too.
    assert_eq!(
        first(keywords(&["café"], &[], &[]), "CAFE").as_deref(),
        Some("CAFE")
    );
    // Limits: spacing and leet speak are not folded.
    assert_eq!(first(t(), "p a y p a l"), None);
    assert_eq!(first(t(), "p4yp4l"), None);
}

#[test]
fn folded_text_points_back_to_the_original() {
    let f = Folded::of("Ａb\u{200B}ç");
    assert_eq!(f.text, "abc");
    assert_eq!(f.original_range(0..3), 0..("Ａb\u{200B}ç".len()));
    assert_eq!(fold("ＴＥＳＴ"), "test");
}

#[test]
fn mention_spam_counts_unique_mentions() {
    let compiled = Compiled::of(vec![rule(AutomodTrigger::MentionSpam { max_mentions: 3 })]);
    let at = |n| {
        let s = Subject {
            scope: Scope::Message,
            text: "hi",
            mentions: n,
        };
        scan(&compiled, &s, |_| true).len()
    };
    assert_eq!(at(3), 0);
    assert_eq!(at(4), 1);
}

#[test]
fn links_all_or_listed_domains() {
    let any = || AutomodTrigger::Links {
        domains: Vec::new(),
        allow: strings(&["zaun.chat"]),
    };
    assert_eq!(
        first(any(), "see https://evil.example/x?y").as_deref(),
        Some("https://evil.example/x?y")
    );
    assert_eq!(
        first(any(), "see www.Evil.example").as_deref(),
        Some("www.Evil.example")
    );
    assert_eq!(first(any(), "docs at https://docs.zaun.chat/a"), None);
    assert_eq!(first(any(), "no link at all"), None);
    let listed = || AutomodTrigger::Links {
        domains: strings(&["bad.example"]),
        allow: Vec::new(),
    };
    assert!(first(listed(), "http://user@cdn.bad.example:8080/").is_some());
    assert_eq!(first(listed(), "http://notbad.example/"), None);
    assert_eq!(first(listed(), "http://good.example/"), None);
    let found = links("x HTTPS://A.Example./p and www.b.example");
    let hosts: Vec<&str> = found.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(hosts, ["a.example", "www.b.example"]);
}

#[test]
fn profile_rules_check_names_and_message_rules_do_not() {
    let profile = AutomodTrigger::MemberProfile {
        keywords: strings(&["admin"]),
        regex: Vec::new(),
        allow: Vec::new(),
    };
    assert_eq!(
        first(profile.clone(), "Real Admin").as_deref(),
        Some("Admin")
    );
    let compiled = Compiled::of(vec![rule(profile)]);
    let message = Subject {
        scope: Scope::Message,
        text: "admin",
        mentions: 0,
    };
    assert!(scan(&compiled, &message, |_| true).is_empty());
    let compiled = Compiled::of(vec![rule(keywords(&["admin"], &[], &[]))]);
    let name = Subject {
        scope: Scope::Profile,
        text: "admin",
        mentions: 0,
    };
    assert!(scan(&compiled, &name, |_| true).is_empty());
}

#[test]
fn a_disabled_rule_is_left_out() {
    let mut r = rule(keywords(&["cat"], &[], &[]));
    r.enabled = false;
    assert!(Compiled::of(vec![r]).rules.is_empty());
}

#[test]
fn bad_regexes_are_refused_at_save() {
    let refused = |p: &str| {
        compile(rule(keywords(&[], &[p], &[])))
            .err()
            .map(|e| e.field)
    };
    // Look-around and backreferences do not exist in this linear-time dialect.
    assert_eq!(refused(r"(?=a)b"), Some("trigger.regex"));
    assert_eq!(refused(r"(a)\1"), Some("trigger.regex"));
    assert_eq!(refused(r"(unclosed"), Some("trigger.regex"));
    // Blow-ups once compiled.
    assert_eq!(refused(r"\w{200}\w{200}\w{200}"), Some("trigger.regex"));
    assert_eq!(refused(r"((((a{50}){50}){50}){50})"), Some("trigger.regex"));
    // The classic catastrophic-backtracking pattern is fine here: it runs in linear time.
    assert_eq!(refused(r"(a+)+$"), None);
    let slow = format!("{}!", "a".repeat(4_000));
    assert!(first(keywords(&[], &[r"(a+)+$"], &[]), &slow).is_none());
    // A keyword with nothing left once folded.
    let invisible = compile(rule(keywords(&["\u{200B}"], &[], &[]))).err();
    assert_eq!(invisible.map(|e| e.field), Some("trigger.keywords"));
}

#[test]
fn the_cache_is_keyed_on_the_revision() {
    let c = CommunityId::from_bytes([1; 32]);
    let mut cache = AutomodCache::default();
    assert!(cache.get(c, 0).is_none());
    cache.put(c, 1, Compiled::default().into());
    assert!(cache.get(c, 1).is_some());
    assert!(cache.get(c, 2).is_none());
    cache.forget(c);
    assert!(cache.get(c, 1).is_none());
    assert_eq!(cache.compiles(), 1);
}

/// The worst a manager can write against the allow list: many overlapping keywords, every
/// match excused, on one long word. Each word's verdict is decided once and a rule examines
/// a bounded number of matches, so it stays cheap.
#[test]
#[allow(clippy::disallowed_methods, reason = "a test measures real time")]
fn excused_overlapping_matches_stay_cheap() {
    let keys: Vec<String> = (1..=60).map(|n| format!("*{}*", "a".repeat(n))).collect();
    let krefs: Vec<&str> = keys.iter().map(String::as_str).collect();
    let mut repeated = krefs.clone();
    repeated.extend(std::iter::repeat_n("*a*", 900));
    let compiled = Compiled::of(vec![rule(keywords(&repeated, &["a+"], &["*aab*", "*a*"]))]);
    let text = "a".repeat(4_000);
    let subject = Subject {
        scope: Scope::Message,
        text: &text,
        mentions: 0,
    };
    let start = Instant::now();
    assert!(scan(&compiled, &subject, |_| true).is_empty());
    let took = start.elapsed();
    eprintln!("automod: 960 overlapping excused keywords on 4 000 scalars: {took:?}");
    assert!(took.as_millis() < 500, "{took:?}");
}

/// Ten rules of ten regexes each (and ten keyword-heavy rules) against a 4 000-scalar
/// message: well under a millisecond per message in a release build. The ceiling here is
/// generous for an unoptimised build on a busy machine.
#[test]
#[allow(clippy::disallowed_methods, reason = "a test measures real time")]
fn ten_rules_of_ten_regexes_are_cheap() {
    let patterns: Vec<String> = (0..10)
        .map(|i| format!(r"(?:spam|scam){i}\s+\w+\d{{2,4}}|f[r4]ee\s*n[i1]tro{i}|\b\w+@\w+\.ru\b"))
        .collect();
    let refs: Vec<&str> = patterns.iter().map(String::as_str).collect();
    let words: Vec<String> = (0..1_000).map(|i| format!("*word{i}*")).collect();
    let wrefs: Vec<&str> = words.iter().map(String::as_str).collect();
    let mut rules: Vec<AutomodRule> = (0..10).map(|_| rule(keywords(&[], &refs, &[]))).collect();
    rules.push(rule(keywords(&wrefs, &[], &[])));
    let compiled = Compiled::of(rules);
    let text: String = "lorem ipsum dolor sit amet, consectetur adipiscing élit; "
        .chars()
        .cycle()
        .take(4_000)
        .collect();
    let subject = Subject {
        scope: Scope::Message,
        text: &text,
        mentions: 0,
    };
    assert!(scan(&compiled, &subject, |_| true).is_empty());
    let runs = 50;
    let start = Instant::now();
    for _ in 0..runs {
        assert!(scan(&compiled, &subject, |_| true).is_empty());
    }
    let per = start.elapsed() / runs;
    eprintln!(
        "automod: 10 rules x 10 regexes + 1 000 keywords, 4 000 scalars: {per:?} per message"
    );
    assert!(per.as_millis() < 100, "{per:?} per message");
}
