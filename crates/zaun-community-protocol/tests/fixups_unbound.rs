//! Unbound `community.rotations` (specification §8.1, permissions.md §6): the gate, the
//! table row, and both documents (parsed at test time).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::path::Path;

use zaun_community_protocol::error_code::ErrorCode;
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::permissions::{
    Access, GateDenial, TABLE, UNBOUND_ALLOWED, UNBOUND_ONLY, gate, gate_unbound, required,
};

/// The design documents are kept out of the published repository; without them the
/// document checks are skipped.
fn doc(name: &str) -> Option<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/community-protocol")
        .join(name);
    let text = std::fs::read_to_string(&path).ok();
    if text.is_none() {
        eprintln!("{} not present; skipped", path.display());
    }
    text
}

/// The commands of table rows in `text[start..end]` that mention an unbound connection.
fn unbound_rows(text: &str, start: &str, end: &str) -> BTreeSet<String> {
    let from = text.find(start).unwrap();
    let to = from + text[from..].find(end).unwrap();
    text[from..to]
        .lines()
        .filter(|l| l.starts_with("| `") && l.contains("unbound"))
        .map(|l| l.split('`').nth(1).unwrap().to_owned())
        .collect()
}

fn allowed_except_hello() -> BTreeSet<String> {
    UNBOUND_ALLOWED
        .iter()
        .filter(|c| **c != "session.hello")
        .map(|c| (*c).to_owned())
        .collect()
}

#[test]
fn unbound_connections_may_fetch_rotations() {
    assert_eq!(gate_unbound("community.rotations"), Ok(()));
    assert_eq!(
        gate_unbound("community.get").unwrap_err().error_code(),
        ErrorCode::NotBound
    );
    assert!(!UNBOUND_ONLY.contains(&"community.rotations"));
}

#[test]
fn bound_members_still_may_fetch_rotations() {
    for state in [S::Pending, S::Suspended, S::Probation, S::Active] {
        assert_eq!(gate(state, "community.rotations"), Ok(()), "{state:?}");
    }
    assert_eq!(
        gate(S::Banned, "community.rotations"),
        Err(GateDenial::Banned)
    );
}

#[test]
fn rotations_row_is_open_to_any_connection_without_bits() {
    let r = required("community.rotations").unwrap();
    assert_eq!(r.access, Access::Any);
    assert!(r.all.is_empty() && r.any.is_empty() && r.others.is_none());
}

#[test]
fn unbound_allowed_is_exactly_the_any_and_unbound_rows() {
    let rows: BTreeSet<&str> = TABLE
        .iter()
        .filter(|(_, r)| matches!(r.access, Access::Any | Access::Unbound))
        .map(|(n, _)| *n)
        .collect();
    let allowed: BTreeSet<&str> = UNBOUND_ALLOWED.iter().copied().collect();
    assert_eq!(rows, allowed);
}

#[test]
fn specification_section_8_unbound_rows_match() {
    let Some(spec) = doc("specification.md") else {
        return;
    };
    let rows = unbound_rows(&spec, "## 8. Commands", "## 9. Events");
    assert!(rows.contains("community.rotations"), "{rows:?}");
    assert_eq!(rows, allowed_except_hello());
}

#[test]
fn permissions_md_unbound_rows_match() {
    let Some(text) = doc("permissions.md") else {
        return;
    };
    let rows = unbound_rows(&text, "| `community.create` |", "| `signal.typing` |");
    assert!(rows.contains("community.rotations"), "{rows:?}");
    assert_eq!(rows, allowed_except_hello());
}
