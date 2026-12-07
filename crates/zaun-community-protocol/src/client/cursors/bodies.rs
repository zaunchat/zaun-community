//! `sync.ack` and `sync.resume` bodies from the cursors (§10.3, §10.5).

use super::{CursorTable, Viewing};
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
        let all = self.channels.keys().copied();
        resume(self.member.applied, self.afters(all))
    }

    /// `sync.resume` bodies to catch up behind a hello (§6.3): the viewed channel first, so
    /// it fills the host's byte budget before the others. Once the client said what it views,
    /// only that channel is named (tiered push, §10.5): the host lists every other channel
    /// under `new` with its head, and each is read when viewed.
    pub(in crate::client) fn catch_up_bodies(&self) -> Vec<Resume> {
        let viewed = match self.viewing {
            Viewing::Channel(id) => Some(id),
            Viewing::Unknown | Viewing::None => None,
        };
        let rest = self
            .channels
            .keys()
            .copied()
            .filter(|id| Some(*id) != viewed && self.viewing == Viewing::Unknown);
        let ids = viewed.into_iter().chain(rest);
        resume(self.member.applied, self.afters(ids))
    }

    /// Each tracked channel of `ids` with its cursor.
    fn afters(&self, ids: impl Iterator<Item = ChannelId>) -> Vec<ChannelAfter> {
        ids.filter_map(|id| {
            self.channel(&id).map(|after| ChannelAfter {
                channel_id: id,
                after,
            })
        })
        .collect()
    }
}

/// `sync.resume` bodies naming `channels`, at most 500 each; one body when there are none.
fn resume(member_after: u64, channels: Vec<ChannelAfter>) -> Vec<Resume> {
    let mut bodies: Vec<Resume> = channels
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
