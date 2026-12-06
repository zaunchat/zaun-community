//! The table of open connections.

use std::collections::HashMap;

use zaun_community_protocol::framing::{Fragment, Pushed, Reassembler};
use zaun_community_protocol::ids::{CommunityId, MemberId};

use crate::conn::ConnState;
use crate::conn::fragments::{UNBOUND_BUFFERED, UnboundFragments, unbound_reassembler};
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
    /// Fragments buffered for unbound connections (`fragments.rs`).
    unbound_fragments: UnboundFragments,
}

impl ConnTable {
    /// The connections persisted in `connections`, after a restart: bindings come back,
    /// sessions do not (every member says hello again, `schema.md`). An unbound one gets the
    /// strict unbound reassembler until the transport announces it again.
    #[must_use]
    pub fn restore(rows: Vec<ConnRow>, window: u32) -> Self {
        let mut table = Self::default();
        for row in rows {
            let mut state = ConnState::new(row.conn_id, TransportRef(row.transport_ref), window);
            if row.binding.is_none() {
                state.reassembler = unbound_reassembler(false);
            }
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
        if state.binding.is_none() {
            self.release(state.reassembler.buffered_bytes());
        }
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
        if old.is_none() {
            // Bound now: the §5.2 limits, and its unbound bytes leave the shared budget.
            let held = self
                .map
                .get(tref)
                .map_or(0, |c| c.reassembler.buffered_bytes());
            self.release(held);
        }
        let conn = self.map.get_mut(tref)?;
        if old.is_none() {
            conn.reassembler = Reassembler::new();
        }
        conn.binding = Some(binding);
        Some(conn)
    }

    /// Gives connection `tref` a fresh reassembler: the §5.2 one when bound, the unbound one
    /// (`open_creation`: whether others may create communities here) otherwise.
    pub fn reset_reassembler(&mut self, tref: &TransportRef, open_creation: bool) {
        let Some(conn) = self.map.get_mut(tref) else {
            return;
        };
        let fresh = if conn.binding.is_some() {
            Reassembler::new()
        } else {
            unbound_reassembler(open_creation)
        };
        let old = std::mem::replace(&mut conn.reassembler, fresh);
        if conn.binding.is_none() {
            self.release(old.buffered_bytes());
        }
    }

    /// Pushes a fragment received on `tref` (§5.2). An unbound connection's bytes count
    /// against the shared budget, and past it the oldest unbound reassembly is discarded
    /// (possibly this one).
    pub fn push_fragment(
        &mut self,
        tref: &TransportRef,
        fragment: Fragment<'_>,
        now: u64,
    ) -> Option<Pushed> {
        let conn = self.map.get_mut(tref)?;
        if conn.binding.is_some() {
            return Some(conn.reassembler.push(fragment, now));
        }
        let (before, first) = (
            conn.reassembler.buffered_bytes(),
            conn.reassembler.oldest_started(),
        );
        let pushed = conn.reassembler.push(fragment, now);
        let (after, started) = (
            conn.reassembler.buffered_bytes(),
            conn.reassembler.oldest_started(),
        );
        let budget = &mut self.unbound_fragments;
        budget.bytes = budget.bytes.saturating_sub(before).saturating_add(after);
        if let Some(at) = started.filter(|s| Some(*s) != first) {
            let map = &self.map;
            budget.started(at, tref.clone(), |(at, t)| {
                map.get(t).is_some_and(|c| {
                    c.binding.is_none() && c.reassembler.oldest_started() == Some(*at)
                })
            });
        }
        while self.unbound_fragments.bytes > UNBOUND_BUFFERED && self.evict_oldest() {}
        Some(pushed)
    }

    /// Discards the oldest unbound reassembly still open; `false` when there is none.
    fn evict_oldest(&mut self) -> bool {
        while let Some((at, tref)) = self.unbound_fragments.starts.pop_front() {
            let Some(conn) = self.map.get_mut(&tref) else {
                continue;
            };
            if conn.binding.is_none() && conn.reassembler.oldest_started() == Some(at) {
                let freed = conn.reassembler.drop_oldest();
                self.release(freed);
                return true;
            }
        }
        false
    }

    /// Expires every connection's reassemblies at `now` (§5.2) and recounts the unbound
    /// bytes.
    pub fn expire_fragments(&mut self, now: u64) {
        let mut bytes = 0;
        for conn in self.map.values_mut() {
            conn.reassembler.expire(now);
            if conn.binding.is_none() {
                bytes += conn.reassembler.buffered_bytes();
            }
        }
        self.unbound_fragments.bytes = bytes;
    }

    /// Fragment bytes buffered for unbound connections.
    #[must_use]
    pub const fn unbound_fragment_bytes(&self) -> usize {
        self.unbound_fragments.bytes()
    }

    fn release(&mut self, bytes: usize) {
        self.unbound_fragments.bytes = self.unbound_fragments.bytes.saturating_sub(bytes);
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
