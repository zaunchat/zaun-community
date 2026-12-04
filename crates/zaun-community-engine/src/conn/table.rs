//! The table of open connections.

use std::collections::HashMap;

use zaun_community_protocol::ids::{CommunityId, MemberId};

use super::ConnState;
use crate::repo::connections::ConnRow;
use crate::transport::TransportRef;

/// Every open connection, by transport reference, with an index of the bound ones by
/// `(community, member)`.
///
/// Invariant: `bound[(c, m)]` holds exactly the references of the connections whose
/// `binding` is `Some((c, m))`, closing or not, in insertion order. A binding is therefore
/// set only through [`ConnTable::bind`] (or [`ConnTable::insert`] /
/// [`ConnTable::restore`]), never by writing `ConnState::binding` through
/// [`ConnTable::get_mut`]; debug builds check this on every [`ConnTable::of_member`].
#[derive(Debug, Default)]
pub struct ConnTable {
    map: HashMap<TransportRef, ConnState>,
    bound: HashMap<(CommunityId, MemberId), Vec<TransportRef>>,
}

impl ConnTable {
    /// The connections persisted in `connections`, after a restart: bindings come back,
    /// sessions do not (every member says hello again, `schema.md`).
    #[must_use]
    pub fn restore(rows: Vec<ConnRow>, window: u32) -> Self {
        let mut table = Self::default();
        for row in rows {
            let mut state = ConnState::new(row.conn_id, TransportRef(row.transport_ref), window);
            state.binding = row.binding;
            state.closing = row.state == "closing";
            state.deadline = row.deadline_at;
            state.removed = row
                .removed
                .as_deref()
                .and_then(|r| serde_json::from_str(r).ok());
            table.insert(state);
        }
        table
    }

    /// The connection `tref`. Do not change its `binding` here; use [`ConnTable::bind`].
    pub fn get_mut(&mut self, tref: &TransportRef) -> Option<&mut ConnState> {
        self.map.get_mut(tref)
    }

    /// The connection `tref`.
    #[must_use]
    pub fn get(&self, tref: &TransportRef) -> Option<&ConnState> {
        self.map.get(tref)
    }

    /// Adds or replaces a connection.
    pub fn insert(&mut self, state: ConnState) {
        let tref = state.tref.clone();
        let binding = state.binding;
        if let Some(old) = self.map.insert(tref.clone(), state) {
            self.unindex(&tref, old.binding);
        }
        self.index(tref, binding);
    }

    /// Removes a connection.
    pub fn remove(&mut self, tref: &TransportRef) -> Option<ConnState> {
        let state = self.map.remove(tref)?;
        self.unindex(tref, state.binding);
        Some(state)
    }

    /// Binds connection `tref` to `binding`, replacing any earlier binding; returns the
    /// connection, or `None` (and changes nothing) when there is no such connection.
    pub fn bind(
        &mut self,
        tref: &TransportRef,
        binding: (CommunityId, MemberId),
    ) -> Option<&mut ConnState> {
        let old = self.map.get(tref)?.binding;
        if old != Some(binding) {
            self.unindex(tref, old);
            self.index(tref.clone(), Some(binding));
        }
        let conn = self.map.get_mut(tref)?;
        conn.binding = Some(binding);
        Some(conn)
    }

    /// Every connection.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut ConnState> {
        self.map.values_mut()
    }

    /// Every connection.
    pub fn iter(&self) -> impl Iterator<Item = &ConnState> {
        self.map.values()
    }

    /// The live (not closing) connection bound to `(c, m)`, if any. With more than one, the
    /// earliest inserted or bound.
    pub fn of_member(&mut self, c: CommunityId, m: MemberId) -> Option<&mut ConnState> {
        debug_assert!(self.index_matches(c, m), "ConnTable index out of date");
        let tref = self.bound.get(&(c, m))?.iter().find(|t| {
            self.map
                .get(*t)
                .is_some_and(|s| s.binding == Some((c, m)) && !s.closing)
        })?;
        let tref = tref.clone();
        self.map.get_mut(&tref)
    }

    /// Unbound connections, for the cap of `schema.md`.
    #[must_use]
    pub fn unbound_count(&self) -> usize {
        self.map.values().filter(|s| s.binding.is_none()).count()
    }

    fn index(&mut self, tref: TransportRef, binding: Option<(CommunityId, MemberId)>) {
        if let Some(key) = binding {
            self.bound.entry(key).or_default().push(tref);
        }
    }

    fn unindex(&mut self, tref: &TransportRef, binding: Option<(CommunityId, MemberId)>) {
        let Some(key) = binding else {
            return;
        };
        if let Some(list) = self.bound.get_mut(&key) {
            list.retain(|t| t != tref);
            if list.is_empty() {
                self.bound.remove(&key);
            }
        }
    }

    /// Whether the index entry of `(c, m)` lists exactly the connections bound to it.
    fn index_matches(&self, c: CommunityId, m: MemberId) -> bool {
        let mut indexed: Vec<&TransportRef> = self
            .bound
            .get(&(c, m))
            .map(|l| l.iter().collect())
            .unwrap_or_default();
        let mut actual: Vec<&TransportRef> = self
            .map
            .values()
            .filter(|s| s.binding == Some((c, m)))
            .map(|s| &s.tref)
            .collect();
        indexed.sort_by(|a, b| a.0.cmp(&b.0));
        actual.sort_by(|a, b| a.0.cmp(&b.0));
        indexed == actual
    }
}
