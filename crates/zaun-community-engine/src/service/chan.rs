//! A channel with the overrides resolution needs (permissions §2.4).

use rusqlite::Connection;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::ids::{ChannelId, CommunityId};
use zaun_community_protocol::model::HistoryAccess;
use zaun_community_protocol::permissions::{Channel, Override};

use super::Actor;
use crate::repo::channels::{self, ChannelRecord};
use crate::repo::{counters, delivery, overrides};

/// A channel row, its own overrides and its parent's.
#[derive(Debug, Clone)]
pub struct ChannelView {
    /// The row.
    pub rec: ChannelRecord,
    /// Its stored overrides.
    pub overrides: Vec<Override>,
    /// The parent category's overrides.
    pub parent: Option<Vec<Override>>,
}

impl ChannelView {
    /// Loads channel `ch` of `c`.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn load(
        conn: &Connection,
        c: CommunityId,
        ch: ChannelId,
    ) -> rusqlite::Result<Option<Self>> {
        let Some(rec) = channels::get(conn, c, ch)? else {
            return Ok(None);
        };
        let parent = match rec.parent_id {
            Some(p) => Some(overrides::list(conn, c, p)?),
            None => None,
        };
        Ok(Some(Self {
            overrides: overrides::list(conn, c, ch)?,
            rec,
            parent,
        }))
    }

    /// Every channel of `c`.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn all(conn: &Connection, c: CommunityId) -> rusqlite::Result<Vec<Self>> {
        let mut out = Vec::new();
        for rec in channels::list(conn, c)? {
            if let Some(view) = Self::load(conn, c, rec.channel_id)? {
                out.push(view);
            }
        }
        Ok(out)
    }

    /// The channel id.
    #[must_use]
    pub const fn id(&self) -> ChannelId {
        self.rec.channel_id
    }

    /// The resolver's input.
    #[must_use]
    pub fn input(&self) -> Channel<'_> {
        Channel {
            kind: self.rec.kind,
            overrides: &self.overrides,
            parent_overrides: self.parent.as_deref(),
            sync_with_parent: self.rec.sync_with_parent,
            locked: self.rec.locked,
        }
    }

    /// Whether `actor` can view the channel at `now`.
    #[must_use]
    pub fn visible_to(&self, actor: &Actor, now: u64) -> bool {
        actor
            .resolver(now)
            .channel(&self.input())
            .has(Permissions::VIEW_CHANNEL)
    }
}

/// The first readable `floor_seq` a member gets when gaining access to a channel whose head
/// is `head` (§10.6): `full` → 1; `since_joined` and `none` → head + 1; `last_n(n)` →
/// `max(0, head − n) + 1`.
#[must_use]
pub fn initial_floor_seq(history: HistoryAccess, head: u64) -> u64 {
    match history {
        HistoryAccess::Full => 1,
        HistoryAccess::SinceJoined | HistoryAccess::None => head + 1,
        HistoryAccess::LastN(n) => head.saturating_sub(u64::from(n)) + 1,
    }
}

/// Gives `actor` floors in every channel of `c` it can view (admission, §10.6).
///
/// # Errors
/// SQLite errors.
pub fn grant_floors(conn: &Connection, actor: &Actor, now: u64) -> rusqlite::Result<()> {
    for view in ChannelView::all(conn, actor.community)? {
        if view.visible_to(actor, now) {
            let head = counters::channel(conn, actor.community, view.id())?.head;
            let floor = initial_floor_seq(view.rec.history, head);
            delivery::set_floor(conn, actor.community, actor.id(), view.id(), floor, now)?;
        }
    }
    Ok(())
}

/// The member's §10.6 floor in a channel (`floor_seq − 1`); a missing row reads as the head.
///
/// # Errors
/// SQLite errors.
pub fn floor_of(conn: &Connection, actor: &Actor, ch: ChannelId) -> rusqlite::Result<u64> {
    floor_or_head(conn, actor, ch, || {
        Ok(counters::channel(conn, actor.community, ch)?.head)
    })
}

/// [`floor_of`] with the channel's head supplied by `head`, called only when the member has
/// no floor row (the distributor reads the head once per channel and drain batch).
///
/// # Errors
/// SQLite errors, or `head`'s.
pub fn floor_or_head(
    conn: &Connection,
    actor: &Actor,
    ch: ChannelId,
    head: impl FnOnce() -> rusqlite::Result<u64>,
) -> rusqlite::Result<u64> {
    match delivery::floor(conn, actor.community, actor.id(), ch)? {
        Some(seq) => Ok(seq.saturating_sub(1)),
        None => head(),
    }
}

/// Gives every member who can view the new or newly visible channel `ch` its floor (§10.6).
///
/// # Errors
/// SQLite errors.
pub fn grant_floors_for_channel(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
    now: u64,
) -> rusqlite::Result<()> {
    let Some(view) = ChannelView::load(conn, c, ch)? else {
        return Ok(());
    };
    let head = counters::channel(conn, c, ch)?.head;
    let floor = initial_floor_seq(view.rec.history, head);
    for m in super::resolve_audience(conn, c, &super::Audience::ChannelViewers(ch), now)? {
        delivery::set_floor(conn, c, m, ch, floor, now)?;
    }
    Ok(())
}
