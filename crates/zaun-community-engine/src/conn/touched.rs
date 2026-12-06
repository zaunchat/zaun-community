//! The connections changed since the engine's last pass, so that the pass (flushing queues,
//! rescheduling timers, presence liveness) costs what changed, not the number of
//! connections.
//!
//! Every mutable access through the table marks the connection (`get_mut`, `of_member`,
//! `bind`, `insert`, `iter_mut`); [`ConnTable::iter_mut_unmarked`] is for flags that need
//! no pass. Eviction: the list is emptied by each pass ([`ConnTable::take_touched`]).

use zaun_community_protocol::ids::{CommunityId, MemberId};

use crate::conn::{ConnState, ConnTable};
use crate::transport::TransportRef;

/// What changed since the last pass.
#[derive(Debug, Default)]
pub struct Touched {
    /// The connections touched, each once.
    refs: Vec<TransportRef>,
    /// Bindings that ended (a connection removed or bound to another member): their member
    /// may have no connection left.
    ended: Vec<(CommunityId, MemberId)>,
}

impl ConnTable {
    /// Marks connection `tref` for the next pass.
    pub(crate) fn touch(&mut self, tref: &TransportRef) {
        if let Some(conn) = self.map.get_mut(tref)
            && !conn.touched
        {
            conn.touched = true;
            self.touched.refs.push(tref.clone());
        }
    }

    /// Notes that `binding` ended on some connection.
    pub(super) fn binding_ended(&mut self, binding: Option<(CommunityId, MemberId)>) {
        if let Some(b) = binding {
            self.touched.ended.push(b);
        }
    }

    /// Takes the connections touched since the last pass, unmarked, and the bindings that
    /// ended meanwhile.
    pub(crate) fn take_touched(&mut self) -> (Vec<TransportRef>, Vec<(CommunityId, MemberId)>) {
        let refs = std::mem::take(&mut self.touched.refs);
        for tref in &refs {
            if let Some(conn) = self.map.get_mut(tref) {
                conn.touched = false;
            }
        }
        (refs, std::mem::take(&mut self.touched.ended))
    }

    /// The connection `tref`, without marking it: for the pass itself.
    pub(crate) fn get_mut_unmarked(&mut self, tref: &TransportRef) -> Option<&mut ConnState> {
        self.map.get_mut(tref)
    }

    /// Every connection, without marking any: only for changes that need no pass, such as
    /// [`Flow::missed`](crate::conn::Flow::missed), read when the member next speaks.
    pub(crate) fn iter_mut_unmarked(&mut self) -> impl Iterator<Item = &mut ConnState> {
        self.map.values_mut()
    }

    /// The connections bound to `(c, m)`, closing or not.
    pub(crate) fn all_of_member(
        &self,
        c: CommunityId,
        m: MemberId,
    ) -> impl Iterator<Item = &ConnState> {
        self.bound
            .get(&(c, m))
            .into_iter()
            .flatten()
            .filter_map(|t| self.map.get(t))
    }
}
