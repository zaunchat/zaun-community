//! `sync.ack` and `sync.resume` bodies from the cursors (§10.3, §10.5).

use super::CursorTable;
use crate::command::object::{ChannelAfter, ChannelCursor};
use crate::command::sync::{Ack, Resume};
use crate::ids::ChannelId;
use crate::limits::{ACK_CHANNELS, RESUME_CHANNELS};

impl CursorTable {
    /// `sync.ack` bodies: the member cursor plus channels advanced since the last ack, at
    /// most 500 per body (§10.5).
    pub(in crate::client) fn ack_bodies(&mut self) -> Vec<Ack> {
        let dirty: Vec<ChannelCursor> = std::mem::take(&mut self.dirty)
            .into_iter()
            .filter_map(|id| {
                self.channel(&id).map(|seq| ChannelCursor {
                    channel_id: id,
                    seq,
                })
            })
            .collect();
        let member = self.member.applied;
        let mut bodies: Vec<Ack> = dirty
            .chunks(ACK_CHANNELS)
            .map(|c| Ack {
                member,
                channels: c.to_vec(),
            })
            .collect();
        if bodies.is_empty() {
            bodies.push(Ack {
                member,
                channels: Vec::new(),
            });
        }
        bodies
    }

    /// Marks `ids` (the channels of a refused ack) for the next ack again, if still tracked.
    pub(in crate::client) fn mark_unacked(&mut self, ids: &[ChannelId]) {
        let tracked = ids.iter().filter(|id| self.channels.contains_key(*id));
        self.dirty.extend(tracked);
    }

    /// `sync.resume` bodies for every tracked stream, at most 500 channels each (§10.3).
    #[must_use]
    pub fn resume_bodies(&self) -> Vec<Resume> {
        let all: Vec<ChannelAfter> = self
            .channels
            .iter()
            .map(|(id, c)| ChannelAfter {
                channel_id: *id,
                after: c.applied,
            })
            .collect();
        let member_after = self.member.applied;
        let mut bodies: Vec<Resume> = all
            .chunks(RESUME_CHANNELS)
            .map(|c| Resume {
                member_after,
                channels: c.to_vec(),
            })
            .collect();
        if bodies.is_empty() {
            bodies.push(Resume {
                member_after,
                channels: Vec::new(),
            });
        }
        bodies
    }
}
