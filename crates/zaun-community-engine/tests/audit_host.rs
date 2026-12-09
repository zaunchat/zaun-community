//! Audit entries the host makes itself (specification §8.8, `schema.md` `audit_log`): a
//! timer's `lockdown.expire`, `membership.probation_end` and `membership.restore` carry
//! `actor_id: null` and a NULL `actor_member_id`; the same action by a moderator names them.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::membership_kit;
use crate::support;

use membership_kit::{count, open_community, request, state_of};
use serde_json::{Value, json};
use support::{Client, Net, community, ok};
use zaun_community_protocol::signed::{AdmissionMode as Mode, VerificationLevel as Level};

const HOUR: u64 = 3_600_000;

/// `audit.list` entries of one `action`, newest first, as the owner sees them.
fn entries(net: &mut Net, owner: &mut Client, action: &str) -> Vec<Value> {
    let body = json!({ "limit": 10, "action": action });
    let page = ok(&owner.call(net, "audit.list", None, body));
    page["entries"].as_array().unwrap().clone()
}

/// The entry's `actor_id`, which must be present on the wire even when null (§7.4).
fn actor_of(entry: &Value) -> &Value {
    entry
        .as_object()
        .unwrap()
        .get("actor_id")
        .expect("actor_id is always written")
}

#[test]
fn a_timer_ended_probation_and_suspension_name_no_actor() {
    let mut net = Net::new();
    let (mut owner, general) = open_community(&mut net, Mode::Open, Level::Low);
    let mut a = net.connect("a");
    ok(&request(&mut net, &mut a, owner.community.unwrap(), None));
    let ch = Some(serde_json::from_value(general).unwrap());
    ok(&a.call(&mut net, "message.send", ch, json!({ "content": "hello" })));
    net.advance(HOUR + 11 * 60_000);
    assert_eq!(state_of(&mut net, &mut a), "active");
    let ended = entries(&mut net, &mut owner, "membership.probation_end");
    assert_eq!(ended.len(), 1);
    assert_eq!(actor_of(&ended[0]), &Value::Null);
    assert_eq!(ended[0]["target"]["c"], json!(a.member));

    // A suspension the timer ends, then one the owner ends.
    let until = net.clock_now() + HOUR;
    let body = json!({ "member_id": a.member, "until": until });
    ok(&owner.call(&mut net, "membership.suspend", None, body));
    net.advance(HOUR + 1_000);
    assert_eq!(state_of(&mut net, &mut a), "active");
    let body = json!({ "member_id": a.member });
    ok(&owner.call(&mut net, "membership.suspend", None, body.clone()));
    ok(&owner.call(&mut net, "membership.restore", None, body));
    let restored = entries(&mut net, &mut owner, "membership.restore");
    assert_eq!(restored.len(), 2);
    assert_eq!(actor_of(&restored[0]), &json!(owner.member), "by the owner");
    assert_eq!(actor_of(&restored[1]), &Value::Null, "by the timer");
    let suspended = entries(&mut net, &mut owner, "membership.suspend");
    assert!(
        suspended
            .iter()
            .all(|e| actor_of(e) == &json!(owner.member))
    );
    let host_rows = "SELECT count(*) FROM audit_log WHERE actor_member_id IS NULL";
    assert_eq!(count(&net, host_rows), 2);
    assert!(net.engine.take_diagnostics().is_empty());
}

#[test]
fn an_expired_lockdown_names_no_actor_but_its_enabling_does() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Exp", 1);
    let body = json!({ "restrictions": [{ "t": "pause_joins" }], "expires_in_s": 60 });
    ok(&f
        .owner
        .call(&mut net, "moderation.lockdown.enable", None, body));
    net.advance(61_000);
    let expired = entries(&mut net, &mut f.owner, "lockdown.expire");
    assert_eq!(expired.len(), 1);
    assert_eq!(actor_of(&expired[0]), &Value::Null);
    let enabled = entries(&mut net, &mut f.owner, "lockdown.enable");
    assert_eq!(actor_of(&enabled[0]), &json!(f.owner.member));
}

#[test]
fn the_schema_allows_a_null_actor_only_for_host_actions() {
    let mut net = Net::new();
    let f = community(&mut net, "Chk", 0);
    let conn = rusqlite::Connection::open(&net.path).unwrap();
    let insert = |action: &str, actor: Option<[u8; 16]>| {
        conn.execute(
            "INSERT INTO audit_log (audit_id, community_id, actor_member_id, action, \
             target_kind, created_at) VALUES (randomblob(16), ?1, ?2, ?3, 'community', 0)",
            rusqlite::params![f.genesis.community_id.as_bytes(), actor, action],
        )
    };
    let owner = *f.owner.member.unwrap().as_bytes();
    assert!(
        insert("role.update", None).is_err(),
        "a command always has an actor"
    );
    assert!(insert("membership.probation_end", None).is_ok());
    assert!(insert("membership.restore", Some(owner)).is_ok());
    assert!(insert("lockdown.expire", None).is_ok());
    assert!(
        insert("lockdown.expire", Some(owner)).is_err(),
        "only the host expires a lockdown"
    );
}
