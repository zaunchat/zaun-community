//! What one drain batch reads for its channel events, each at most once and for every
//! recipient at once: the community-wide permission inputs, the recipients' member rows and
//! roles, each channel with its shared resolutions, each channel's head and the recipients'
//! floors there. Nothing is written between these reads and `mark_done`, and they all run in
//! the batch's read transaction.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use rusqlite::Connection;

use crate::prelude::*;
use crate::repo::{counters, floors};
use crate::service::{CommunityScope, SharedResolutions};

/// Per-drain-batch caches. Eviction: dropped with the batch; each map holds at most one entry
/// per community, channel or recipient the batch's events named.
#[derive(Default)]
pub(super) struct Cache {
    scopes: HashMap<CommunityId, CommunityScope>,
    /// `None`: no such member.
    pub(super) actors: HashMap<(CommunityId, MemberId), Option<Actor>>,
    /// `None`: no such channel.
    pub(super) channels: HashMap<(CommunityId, ChannelId), Option<SharedResolutions>>,
    heads: HashMap<(CommunityId, ChannelId), u64>,
    /// Stored `floor_seq` per member read so far; `None`: no row (the floor is the head).
    floors: HashMap<(CommunityId, ChannelId), HashMap<MemberId, Option<u64>>>,
    /// Bots without `message_content` (§8.13).
    pub(super) stripped: HashMap<(CommunityId, MemberId), bool>,
}

impl Cache {
    /// Reads channel `ch` of `c` unless already read.
    pub(super) fn load_channel(
        &mut self,
        conn: &Connection,
        c: CommunityId,
        ch: ChannelId,
        now: u64,
    ) -> Result<(), ServiceError> {
        if let Entry::Vacant(slot) = self.channels.entry((c, ch)) {
            let view = ChannelView::load(conn, c, ch)?;
            slot.insert(view.map(|v| SharedResolutions::new(v, now)));
        }
        Ok(())
    }

    /// Reads the members of `targets` not read yet, all at once, with `c`'s scope at `now`
    /// (read once).
    pub(super) fn load_actors(
        &mut self,
        conn: &Connection,
        c: CommunityId,
        targets: &[MemberId],
        now: u64,
    ) -> Result<(), ServiceError> {
        let mut missing: Vec<MemberId> = targets
            .iter()
            .copied()
            .filter(|m| !self.actors.contains_key(&(c, *m)))
            .collect();
        // Once each: a repeat would overwrite the found member with `None`.
        missing.sort_unstable();
        missing.dedup();
        if missing.is_empty() {
            return Ok(());
        }
        let scope = match self.scopes.entry(c) {
            Entry::Occupied(s) => s.into_mut(),
            Entry::Vacant(s) => s.insert(CommunityScope::load(conn, c, now)?),
        };
        let mut found = scope.actors(conn, &missing)?;
        for m in missing {
            self.actors.insert((c, m), found.remove(&m));
        }
        Ok(())
    }

    /// The §10.6 floors (`floor_seq − 1`, the head without a row) of `members` in `ch`, in
    /// their order; the rows not read yet are read at once, the head at most once.
    pub(super) fn floors(
        &mut self,
        conn: &Connection,
        c: CommunityId,
        ch: ChannelId,
        members: &[MemberId],
    ) -> Result<Vec<u64>, ServiceError> {
        let known = self.floors.entry((c, ch)).or_default();
        let missing: Vec<MemberId> = members
            .iter()
            .copied()
            .filter(|m| !known.contains_key(m))
            .collect();
        if !missing.is_empty() {
            for m in &missing {
                known.insert(*m, None);
            }
            for (m, seq) in floors::of_members(conn, c, ch, &missing)? {
                known.insert(m, Some(seq));
            }
        }
        let mut out = Vec::with_capacity(members.len());
        for m in members {
            let floor = match known.get(m).copied().flatten() {
                Some(seq) => seq.saturating_sub(1),
                None => head(conn, &mut self.heads, c, ch)?,
            };
            out.push(floor);
        }
        Ok(out)
    }
}

/// The head of channel `ch` of `c`, read once per batch.
fn head(
    conn: &Connection,
    heads: &mut HashMap<(CommunityId, ChannelId), u64>,
    c: CommunityId,
    ch: ChannelId,
) -> rusqlite::Result<u64> {
    if let Some(h) = heads.get(&(c, ch)) {
        return Ok(*h);
    }
    let h = counters::channel(conn, c, ch)?.head;
    heads.insert((c, ch), h);
    Ok(h)
}
