//! The table of open connections.

use std::collections::HashMap;

use zaun_community_protocol::framing::Reassembler;
use zaun_community_protocol::ids::{CommunityId, MemberId};

use crate::conn::ConnState;
use crate::conn::fragments::{UnboundFragments, unbound_reassembler};
use crate::conn::timers::Timers;
use crate::conn::touched::Touched;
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
///
/// Every mutable access marks the connection for the engine's next pass (`touched.rs`),
/// and each connection's timers are kept in a heap (`timers.rs`).
#[derive(Debug, Default)]
pub struct ConnTable {
    pub(super) map: HashMap<TransportRef, ConnState>,
    pub(super) bound: HashMap<(CommunityId, MemberId), Vec<TransportRef>>,
    /// Members with a bound connection, per community (a message's fan-out, `ratelimit`).
    /// Kept with `bound`: an entry goes when its count reaches 0.
    pub(super) online: HashMap<CommunityId, u32>,
    /// Fragments buffered for unbound connections (`fragments.rs`).
    pub(super) unbound_fragments: UnboundFragments,
    /// Connections changed since the engine's last pass.
    pub(super) touched: Touched,
    /// When each connection's timers are next due.
    pub(super) timers: Timers,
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

    /// The connection `tref`, marked for the engine's next pass. Do not change its
    /// `binding` here; use [`ConnTable::bind`].
    pub fn get_mut(&mut self, tref: &TransportRef) -> Option<&mut ConnState> {
        self.touch(tref);
        self.map.get_mut(tref)
    }

    /// The connection `tref`.
    #[must_use]
    pub fn get(&self, tref: &TransportRef) -> Option<&ConnState> {
        self.map.get(tref)
    }

    /// Adds or replaces a connection.
    pub fn insert(&mut self, mut state: ConnState) {
        let tref = state.tref.clone();
        let binding = state.binding;
        state.touched = false;
        state.timer_at = None;
        if let Some(old) = self.map.insert(tref.clone(), state) {
            self.unindex(&tref, old.binding);
            if old.binding != binding {
                self.binding_ended(old.binding);
            }
        }
        self.index(tref.clone(), binding);
        self.touch(&tref);
    }

    /// Removes a connection.
    pub fn remove(&mut self, tref: &TransportRef) -> Option<ConnState> {
        let state = self.map.remove(tref)?;
        self.unindex(tref, state.binding);
        self.binding_ended(state.binding);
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
            self.binding_ended(old);
        }
        self.touch(tref);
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

    /// Every connection, each marked for the engine's next pass.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut ConnState> {
        let refs: Vec<TransportRef> = self.map.keys().cloned().collect();
        for tref in &refs {
            self.touch(tref);
        }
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
        self.touch(&tref);
        self.map.get_mut(&tref)
    }

    /// Whether `(c, m)` has a connection bound, closing or not.
    #[must_use]
    pub fn has_member(&self, c: CommunityId, m: MemberId) -> bool {
        self.bound.get(&(c, m)).is_some_and(|t| {
            t.iter()
                .any(|t| self.map.get(t).is_some_and(|s| s.binding == Some((c, m))))
        })
    }

    /// Members of `c` with a bound connection.
    #[must_use]
    pub fn online(&self, c: CommunityId) -> u32 {
        self.online.get(&c).copied().unwrap_or(0)
    }

    /// Unbound connections, for the cap of `schema.md`.
    #[must_use]
    pub fn unbound_count(&self) -> usize {
        self.map.values().filter(|s| s.binding.is_none()).count()
    }

    fn index(&mut self, tref: TransportRef, binding: Option<(CommunityId, MemberId)>) {
        if let Some(key) = binding {
            let list = self.bound.entry(key).or_default();
            if list.is_empty() {
                *self.online.entry(key.0).or_default() += 1;
            }
            list.push(tref);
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
                if let Some(n) = self.online.get_mut(&key.0) {
                    *n = n.saturating_sub(1);
                    if *n == 0 {
                        self.online.remove(&key.0);
                    }
                }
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
