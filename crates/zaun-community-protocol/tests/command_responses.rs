//! Response bodies and shared objects decode from host JSON, including dual-shape bodies.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use zaun_community_protocol::command::object::{
    LockdownView, Member, PolicyView, Report, ReportStatus, Restriction,
};
use zaun_community_protocol::command::{invite, lockdown, member, membership, sync};
use zaun_community_protocol::model::MembershipState;

const A: &str = "Kc9vQ1uN2mR8sT0pW4yZ6A";

fn policy() -> Value {
    json!({"level": {"t": "custom"}, "requires_approval": true, "waiting_period_s": 0,
        "probation_period_s": 0, "probation_activity_min": 0, "newcomer_restrictions": "0",
        "join_rate": {"per_hour": 5}, "pending_expiry_s": 60, "invite_creation": {"t": "moderators"},
        "verification": []})
}

#[test]
fn member_object_visibility_variants() {
    let plain: Member = serde_json::from_value(
        json!({"member_id": A, "display_name": "Ada", "role_ids": [], "joined_at": 1}),
    )
    .unwrap();
    assert!(plain.state.is_none() && plain.admission.is_none());
    let full: Member = serde_json::from_value(
        json!({"member_id": A, "display_name": "Ada", "role_ids": [A], "joined_at": 1,
        "timeout_until": 5, "state": {"t": "pending"}, "note": "hi",
        "admission": {"via": "invite", "invite_id": A, "sponsored_by": A}}),
    )
    .unwrap();
    assert_eq!(full.state, Some(MembershipState::Pending));
    let page: member::Page = serde_json::from_value(json!({"members": [], "next": A})).unwrap();
    assert!(page.next.is_some());
    assert!(serde_json::from_value::<Member>(json!({"member_id": A, "display_name": "Ada", "role_ids": [], "joined_at": 1, "admission": {"via": {"t": "invite"}}})).is_err());
}

#[test]
fn policy_full_or_summary() {
    let full: PolicyView = serde_json::from_value(policy()).unwrap();
    assert!(matches!(full, PolicyView::Full(_)));
    let summary: PolicyView = serde_json::from_value(json!({"level": {"t": "low"}, "requires_approval": false, "invite_creation": {"t": "permission"}, "open": true})).unwrap();
    assert!(matches!(summary, PolicyView::Summary(s) if s.open));
    let response: membership::PolicyResponse =
        serde_json::from_value(json!({"policy": policy()})).unwrap();
    assert!(response.policy.is_some() && response.summary.is_none());
}

#[test]
fn lockdown_full_public_or_null() {
    let full = json!({"lockdown_id": A, "restrictions": [{"t": "pause_joins"}, {"t": "disable_links"}],
        "forced_slowmode_s": 30, "expires_at": 10, "actor_id": A});
    let got: lockdown::GetResponse = serde_json::from_value(json!({"lockdown": full})).unwrap();
    assert!(
        matches!(got.lockdown, Some(LockdownView::Full(l)) if l.restrictions[1] == Restriction::DisableLinks)
    );
    let public = json!({"active": true, "restrictions_affecting_you": [{"t": "disable_links"}], "expires_at": 10});
    let got: lockdown::GetResponse = serde_json::from_value(json!({"lockdown": public})).unwrap();
    assert!(matches!(got.lockdown, Some(LockdownView::Public(p)) if p.active));
    let got: lockdown::GetResponse =
        serde_json::from_value(json!({"lockdown": Value::Null})).unwrap();
    assert!(got.lockdown.is_none());
}

#[test]
fn report_and_paged_responses() {
    let report: Report = serde_json::from_value(json!({"report_id": A, "category": {"t": "harassment"},
        "target": {"t": "message", "c": A}, "evidence": [{"channel_id": A, "message_id": A, "content_snapshot": "x"},
        {"channel_id": A, "message_id": A, "redacted": true}], "reporter_id": A, "status": "reviewing",
        "resolution": {"outcome": {"t": "action_taken"}, "actor_id": A, "at": 3}, "created_at": 1})).unwrap();
    assert_eq!(report.status, ReportStatus::Reviewing);
    assert!(report.evidence[1].redacted && report.evidence[1].content_snapshot.is_none());
    let invites: invite::Page = serde_json::from_value(json!({"invites": [{"invite_id": A, "creator_id": A, "uses": 1,
        "max_uses": 0, "expires_at": null, "channel_id": null, "requires_approval": false, "sponsored": true}], "next": A})).unwrap();
    assert!(invites.invites[0].sponsored && invites.next.is_some());
    let uses: invite::UsePage = serde_json::from_value(json!({"members": []})).unwrap();
    assert!(uses.next.is_none());
    let admitted: invite::Admitted =
        serde_json::from_value(json!({"community_id": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", "member_id": A, "state": {"t": "active"},
        "descriptor": {"bytes": "AA", "sig": "AA"}, "delegation": {"bytes": "AA", "sig": "AA"},
        "cursors": {"member": 3, "channels": [{"channel_id": A, "seq": 9}]}}))
        .unwrap();
    assert_eq!(admitted.cursors.channels[0].seq, 9);
}

#[test]
fn snapshot_items_follow_the_part() {
    let role = json!({"role_id": A, "name": "mod", "color": null, "hoist": false, "mentionable": true, "position": 1, "permissions": "18446744073709551615"});
    let page: sync::SnapshotPage =
        serde_json::from_value(json!({"as_of_member_seq": 4, "items": [role], "next": A})).unwrap();
    assert!(
        matches!(&page.items[0], sync::SnapshotItem::Role(r) if r.permissions.bits() == u64::MAX)
    );
    let events: sync::EventsPage =
        serde_json::from_str(r#"{"events": [{"v":1,"type":"x"}], "has_more": false, "floor": 2}"#)
            .unwrap();
    assert_eq!(events.events[0].get(), r#"{"v":1,"type":"x"}"#);
}
