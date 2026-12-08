//! Migration 0030 (AutoMod, specification §8.17): the audit log keeps its rows and takes the
//! `automod_rule` target; rules and revisions go with their community.

use rusqlite::{Connection, params};

use super::*;

fn before_0030() -> Connection {
    let mut conn = Connection::open_in_memory().unwrap();
    // Rows without their community and members: only these tables are under test.
    conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
    let before: Vec<Migration> = MIGRATIONS
        .iter()
        .copied()
        .filter(|m| m.version < 30)
        .collect();
    apply(&mut conn, &before).unwrap();
    conn
}

const AUDIT: &str = "INSERT INTO audit_log (audit_id, community_id, actor_member_id, action, \
    target_kind, created_at) VALUES (?1, x'01', x'07070707070707070707070707070707', ?2, ?3, 5)";

#[test]
fn migration_0030_keeps_the_audit_log_and_lets_it_name_a_rule() {
    let mut conn = before_0030();
    conn.execute(
        AUDIT,
        params![vec![1u8; 16], "expression.create", "expression"],
    )
    .unwrap();
    assert!(
        conn.execute(
            AUDIT,
            params![vec![2u8; 16], "automod.rule_create", "automod_rule"]
        )
        .is_err()
    );
    apply(&mut conn, MIGRATIONS).unwrap();
    let kept: String = conn
        .query_row("SELECT action FROM audit_log", [], |r| r.get(0))
        .unwrap();
    assert_eq!(kept, "expression.create");
    conn.execute(
        AUDIT,
        params![vec![2u8; 16], "automod.rule_create", "automod_rule"],
    )
    .unwrap();
}

#[test]
fn a_rule_row_takes_only_known_trigger_kinds_and_json() {
    let mut conn = before_0030();
    apply(&mut conn, MIGRATIONS).unwrap();
    let insert = |kind: &str, trigger: &str| {
        conn.execute(
            "INSERT INTO automod_rules (community_id, rule_id, name, enabled, trigger_kind, \
             trigger, actions, creator_id, created_at, updated_at) \
             VALUES (x'01', ?1, 'r', 1, ?2, ?3, '[]', ?4, 1, 1)",
            params![vec![3u8; 16], kind, trigger, vec![7u8; 16]],
        )
    };
    assert!(insert("spam", "{}").is_err());
    assert!(insert("keyword", "{").is_err());
    insert("keyword", r#"{"t":"keyword","keywords":["a"]}"#).unwrap();
}
