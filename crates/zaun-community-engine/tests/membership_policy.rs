//! `admission.policy.get` and `admission.policy.update` (specification §8.9).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod membership_kit;
mod support;

use serde_json::json;
use support::{Net, code, community, ok};

#[test]
fn full_policy_for_safety_managers_and_summary_for_others() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Pol", 1);
    let full = ok(&f
        .owner
        .call(&mut net, "admission.policy.get", None, json!({})));
    assert_eq!(full["policy"]["level"]["t"], "none");
    assert_eq!(full["policy"]["verification"], json!([]));
    assert!(full.get("summary").is_none());
    let summary = ok(&f.members[0].call(&mut net, "admission.policy.get", None, json!({})));
    assert_eq!(summary["summary"]["open"], false);
    assert!(summary.get("policy").is_none());
}

#[test]
fn update_fills_presets_marks_custom_and_notifies() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Upd", 1);
    let medium = ok(&f.owner.call(
        &mut net,
        "admission.policy.update",
        None,
        json!({ "level": { "t": "medium" } }),
    ));
    assert_eq!(medium["policy"]["level"]["t"], "medium");
    assert_eq!(medium["policy"]["waiting_period_s"], 600);
    assert_eq!(medium["policy"]["probation_activity_min"], 3);
    let custom = ok(&f.owner.call(
        &mut net,
        "admission.policy.update",
        None,
        json!({ "probation_activity_min": 7, "join_rate": { "per_hour": 9 } }),
    ));
    assert_eq!(custom["policy"]["level"]["t"], "custom");
    assert_eq!(custom["policy"]["probation_activity_min"], 7);
    let got = ok(&f
        .owner
        .call(&mut net, "admission.policy.get", None, json!({})));
    assert_eq!(got["policy"], custom["policy"]);
    f.owner.pull(&mut net);
    f.members[0].pull(&mut net);
    let full = f.owner.events_of("admission.policy.updated");
    assert_eq!(full.last().unwrap()["body"]["probation_activity_min"], 7);
    let public = f.members[0].events_of("admission.policy.updated");
    assert!(
        public.last().unwrap()["body"]
            .get("probation_activity_min")
            .is_none()
    );
    assert_eq!(public.last().unwrap()["body"]["open"], false);
    let audit = ok(&f.owner.call(
        &mut net,
        "audit.list",
        None,
        json!({ "limit": 10, "action": "admission.policy_update" }),
    ));
    assert_eq!(audit["entries"].as_array().unwrap().len(), 2);
}

#[test]
fn update_is_refused_without_permission_or_with_bad_values() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Bad", 1);
    let denied = f.members[0].call(
        &mut net,
        "admission.policy.update",
        None,
        json!({ "requires_approval": true }),
    );
    assert_eq!(code(&denied), "FORBIDDEN");
    for body in [
        json!({}),
        json!({ "requires_approval": null }),
        json!({ "pending_expiry_s": 0 }),
        json!({ "join_rate": { "per_hour": 0 } }),
        json!({ "newcomer_restrictions": "1" }),
    ] {
        let r = f
            .owner
            .call(&mut net, "admission.policy.update", None, body.clone());
        assert_eq!(code(&r), "BAD_REQUEST", "{body}");
    }
    let r = f.owner.call(
        &mut net,
        "admission.policy.update",
        None,
        json!({ "verification": [{}] }),
    );
    assert_eq!(code(&r), "UNSUPPORTED_FEATURE");
}
