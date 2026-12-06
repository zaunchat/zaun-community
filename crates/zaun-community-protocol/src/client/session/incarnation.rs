//! The host database's incarnation (§6.3): a host restored from a backup, or one that
//! imported a community, numbers its streams again, so cursors from before mean nothing.

use super::Session;
use crate::client::ClientEvent;
use crate::client::cursors::CursorTable;
use crate::command::Body;
use crate::command::object::Stream;
use crate::command::sync;
use crate::ids::{ChannelId, Incarnation};

impl Session {
    /// The incarnation of the host database the cursors belong to: persist it with them.
    #[must_use]
    pub const fn incarnation(&self) -> Option<Incarnation> {
        self.incarnation
    }

    /// Restores the persisted incarnation with the cursors, before the first hello.
    pub const fn set_incarnation(&mut self, incarnation: Option<Incarnation>) {
        self.incarnation = incarnation;
    }

    /// Adopts the welcome's incarnation. When it differs from the stored one, every cursor
    /// is dropped along with every sync request and follow-up built from them (a pipelined
    /// `sync.resume` included), and the caller is told to rebuild each stream: a snapshot
    /// for the member stream, `message.history` for each channel it tracked.
    pub(super) fn on_incarnation(&mut self, incarnation: Incarnation, out: &mut Vec<ClientEvent>) {
        let changed = self.incarnation.is_some_and(|old| old != incarnation);
        self.incarnation = Some(incarnation);
        if !changed {
            return;
        }
        let channels: Vec<ChannelId> = self
            .cursors
            .resume_bodies()
            .iter()
            .flat_map(|b| b.channels.iter().map(|c| c.channel_id))
            .collect();
        let sync_reads = [<sync::Resume as Body>::NAME, <sync::Events as Body>::NAME];
        self.pending
            .remove_matching(|p| sync_reads.contains(&p.kind));
        self.cursors = CursorTable::default();
        self.follow_ups.clear();
        self.resumes_in_flight = 0;
        self.gap_pending = false;
        self.resume_owed = false;
        out.push(ClientEvent::ResyncRequired {
            stream: Stream::Member,
            channel_id: None,
        });
        out.extend(channels.into_iter().map(|id| ClientEvent::ResyncRequired {
            stream: Stream::Channel,
            channel_id: Some(id),
        }));
    }
}
