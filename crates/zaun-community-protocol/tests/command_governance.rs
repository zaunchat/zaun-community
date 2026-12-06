//! Wire forms of the governance changes: bulk `member.ban`, `member.list` order,
//! `membership.reject` cooldown, nullable `reporter_id`, the `moderation` rate category.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use zaun_community_protocol::command::Command;
use zaun_community_protocol::command::member::{BanDone, BanRefusal, BanRefused, Banned};
use zaun_community_protocol::command::object::Report;
use zaun_community_protocol::envelope::{ErrorBody, RateCategory, RateScope};
use zaun_community_protocol::ids::{BanId, MemberId};

const A: &str = "AAAAAAAAAAAAAAAAAAAAAA";
const B: &str = "AQEBAQEBAQEBAQEBAQEBAQ";

fn parse(kind: &str, body: &Value) -> Result<Command, Option<String>> {
    Command::parse(kind, &body.to_string()).map_err(|e| e.field().map(str::to_owned))
}

#[test]
fn member_ban_takes_one_member_or_up_to_a_hundred() {
    let one = json!({ "member_id": A, "delete_messages_s": 0 });
    assert!(parse("member.ban", &one).is_ok());
    let many = json!({ "member_ids": [A, B], "delete_messages_s": 0 });
    let Ok(Command::MemberBan(b)) = parse("member.ban", &many) else {
        panic!("bulk ban did not parse");
    };
    assert!(b.is_bulk());
    assert_eq!(b.targets().len(), 2);
    let both = json!({ "member_id": A, "member_ids": [B], "delete_messages_s": 0 });
    assert_eq!(
        parse("member.ban", &both).err(),
        Some(Some("member_id".into()))
    );
    let none = json!({ "delete_messages_s": 0 });
    assert_eq!(
        parse("member.ban", &none).err(),
        Some(Some("member_id".into()))
    );
    let empty = json!({ "member_ids": [], "delete_messages_s": 0 });
    assert_eq!(
        parse("member.ban", &empty).err(),
        Some(Some("member_ids".into()))
    );
    let twice = json!({ "member_ids": [A, A], "delete_messages_s": 0 });
    assert_eq!(
        parse("member.ban", &twice).err(),
        Some(Some("member_ids".into()))
    );
    let ids: Vec<String> = (0..101u8)
        .map(|i| serde_json::to_value(MemberId::from_bytes([i; 16])).unwrap())
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    let too_many = json!({ "member_ids": ids, "delete_messages_s": 0 });
    assert_eq!(
        parse("member.ban", &too_many).err(),
        Some(Some("member_ids".into()))
    );
}

#[test]
fn member_ban_response_lists_banned_and_refused() {
    let r = Banned {
        banned: vec![BanDone {
            member_id: MemberId::from_bytes([0; 16]),
            ban_id: BanId::from_slice(&[1; 16]).unwrap(),
        }],
        refused: vec![BanRefused {
            member_id: MemberId::from_bytes([1; 16]),
            reason: BanRefusal::Myself,
        }],
    };
    let wire = serde_json::to_value(&r).unwrap();
    assert_eq!(
        wire,
        json!({ "banned": [{ "member_id": A, "ban_id": B }],
                "refused": [{ "member_id": B, "reason": "self" }] })
    );
    let reasons = [
        BanRefusal::Hierarchy,
        BanRefusal::NotFound,
        BanRefusal::AlreadyBanned,
    ]
    .map(|r| serde_json::to_value(r).unwrap());
    assert_eq!(
        reasons,
        [
            json!("hierarchy"),
            json!("not_found"),
            json!("already_banned")
        ]
    );
}

#[test]
fn member_list_order_and_joined_after() {
    let body = json!({ "limit": 10, "order": "joined", "joined_after": 5 });
    assert!(parse("member.list", &body).is_ok());
    let bad = json!({ "limit": 10, "order": "name" });
    assert!(parse("member.list", &bad).is_err());
}

#[test]
fn membership_reject_cooldown_is_bounded() {
    let ok = json!({ "member_id": A, "cooldown_s": 2_592_000 });
    assert!(parse("membership.reject", &ok).is_ok());
    assert!(
        parse(
            "membership.reject",
            &json!({ "member_id": A, "cooldown_s": 0 })
        )
        .is_ok()
    );
    let long = json!({ "member_id": A, "cooldown_s": 2_592_001 });
    assert_eq!(
        parse("membership.reject", &long).err(),
        Some(Some("cooldown_s".into()))
    );
}

#[test]
fn a_hidden_reporter_is_an_explicit_null() {
    let wire = json!({ "report_id": A, "category": {"t": "spam"},
        "target": {"t": "member", "c": A}, "evidence": [], "reporter_id": null,
        "status": "open", "created_at": 1 });
    let r: Report = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(r.reporter_id, None);
    assert_eq!(serde_json::to_value(&r).unwrap(), wire);
}

#[test]
fn moderation_is_a_rate_category() {
    let e = ErrorBody::rate_limited(5, RateScope::Member, Some(RateCategory::Moderation));
    let wire = serde_json::to_value(&e).unwrap();
    assert_eq!(wire["category"], json!("moderation"));
}
