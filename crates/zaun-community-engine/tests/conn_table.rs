//! `ConnTable`'s `(community, member)` index: `of_member` must agree with a scan of every
//! connection after any sequence of inserts, binds, closes and removals.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use proptest::prelude::*;
use zaun_community_engine::conn::{ConnState, ConnTable};
use zaun_community_engine::repo::connections::ConnRow;
use zaun_community_engine::transport::TransportRef;
use zaun_community_protocol::event::RemovalReason;
use zaun_community_protocol::ids::{CommunityId, MemberId};

type Key = (CommunityId, MemberId);

/// Two communities with the same two member ids: the same member bytes in another community
/// are another member.
fn keys() -> [Key; 4] {
    let (a, b) = (
        CommunityId::from_bytes([1; 32]),
        CommunityId::from_bytes([2; 32]),
    );
    let (x, y) = (MemberId::from_bytes([7; 16]), MemberId::from_bytes([8; 16]));
    [(a, x), (a, y), (b, x), (b, y)]
}

fn tref(i: u8) -> TransportRef {
    TransportRef(format!("t{i}"))
}

#[derive(Debug, Clone)]
enum Op {
    /// Insert (or replace) connection `t` with an optional binding.
    Insert(u8, Option<u8>),
    Bind(u8, u8),
    Close(u8),
    Remove(u8),
}

fn op() -> impl Strategy<Value = Op> {
    let t = 0u8..6;
    let k = 0u8..4;
    prop_oneof![
        (t.clone(), proptest::option::of(k.clone())).prop_map(|(t, k)| Op::Insert(t, k)),
        (t.clone(), k).prop_map(|(t, k)| Op::Bind(t, k)),
        t.clone().prop_map(Op::Close),
        t.prop_map(Op::Remove),
    ]
}

/// What the old linear `of_member` could return: every live connection bound to `key`.
fn live(table: &ConnTable, key: Key) -> Vec<TransportRef> {
    table
        .iter()
        .filter(|s| s.binding == Some(key) && !s.closing)
        .map(|s| s.tref.clone())
        .collect()
}

fn check(table: &mut ConnTable) {
    for key in keys() {
        let expected = live(table, key);
        let got = table.of_member(key.0, key.1).map(|s| s.tref.clone());
        match got {
            None => assert!(expected.is_empty(), "missed {expected:?} for {key:?}"),
            Some(t) => assert!(expected.contains(&t), "{t:?} is not live for {key:?}"),
        }
    }
}

fn apply(table: &mut ConnTable, op: &Op) {
    let k = keys();
    match *op {
        Op::Insert(t, b) => {
            let mut state = ConnState::new(i64::from(t), tref(t), 48);
            state.binding = b.map(|b| k[usize::from(b)]);
            table.insert(state);
        }
        Op::Bind(t, b) => {
            let bound = table.bind(&tref(t), k[usize::from(b)]).map(|s| s.binding);
            if let Some(binding) = bound {
                assert_eq!(binding, Some(k[usize::from(b)]));
            }
        }
        Op::Close(t) => {
            if let Some(s) = table.get_mut(&tref(t)) {
                s.closing = true;
            }
        }
        Op::Remove(t) => {
            table.remove(&tref(t));
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]
    #[test]
    fn of_member_agrees_with_a_full_scan(ops in proptest::collection::vec(op(), 0..40)) {
        let mut table = ConnTable::default();
        for op in &ops {
            apply(&mut table, op);
            check(&mut table);
        }
    }
}

#[test]
fn rebinding_moves_the_connection_and_closing_hides_it() {
    let [k0, k1, ..] = keys();
    let mut table = ConnTable::default();
    table.insert(ConnState::new(1, tref(1), 48));
    assert!(table.of_member(k0.0, k0.1).is_none());
    assert!(table.bind(&tref(9), k0).is_none(), "no such connection");
    table.bind(&tref(1), k0);
    assert_eq!(table.of_member(k0.0, k0.1).unwrap().tref, tref(1));
    table.bind(&tref(1), k1);
    assert!(table.of_member(k0.0, k0.1).is_none());
    assert_eq!(table.of_member(k1.0, k1.1).unwrap().tref, tref(1));
    table.get_mut(&tref(1)).unwrap().closing = true;
    assert!(table.of_member(k1.0, k1.1).is_none());
    assert_eq!(table.remove(&tref(1)).unwrap().binding, Some(k1));
    assert!(table.of_member(k1.0, k1.1).is_none());
    assert_eq!(table.iter().count(), 0);
}

#[test]
fn a_closing_connection_and_a_live_one_with_the_same_binding() {
    let [k0, ..] = keys();
    let mut table = ConnTable::default();
    let mut old = ConnState::new(1, tref(1), 48);
    old.binding = Some(k0);
    old.closing = true;
    table.insert(old);
    let mut new = ConnState::new(2, tref(2), 48);
    new.binding = Some(k0);
    table.insert(new);
    assert_eq!(table.of_member(k0.0, k0.1).unwrap().tref, tref(2));
    table.remove(&tref(2));
    assert!(table.of_member(k0.0, k0.1).is_none());
}

#[test]
fn restored_bindings_are_indexed() {
    let [k0, k1, ..] = keys();
    let rows = vec![
        ConnRow {
            conn_id: 1,
            transport_ref: "t1".to_owned(),
            state: "bound".to_owned(),
            binding: Some(k0),
            deadline_at: None,
            removed: None,
        },
        ConnRow {
            conn_id: 2,
            transport_ref: "t2".to_owned(),
            state: "closing".to_owned(),
            binding: Some(k1),
            deadline_at: Some(5),
            removed: Some(r#"{"t":"kicked"}"#.to_owned()),
        },
        ConnRow {
            conn_id: 3,
            transport_ref: "t3".to_owned(),
            state: "unbound".to_owned(),
            binding: None,
            deadline_at: Some(5),
            removed: None,
        },
    ];
    let mut table = ConnTable::restore(rows, 48);
    assert_eq!(table.of_member(k0.0, k0.1).unwrap().conn_id, 1);
    assert!(table.of_member(k1.0, k1.1).is_none(), "closing");
    assert_eq!(table.unbound_count(), 1);
    // A removed member's connection still knows why, for the client's next hello.
    let closing = table.get(&TransportRef("t2".to_owned())).unwrap();
    assert_eq!(closing.removed, Some(RemovalReason::Kicked));
}
