//! A channel with the overrides resolution needs (permissions §2.4).

use rusqlite::Connection;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};
use zaun_community_protocol::model::HistoryAccess;
use zaun_community_protocol::permissions::{Channel, Override};

use crate::repo::channels::ChannelRecord;
use crate::repo::{channels, counters, delivery, dms, overrides};
use crate::service::Actor;

/// A channel row, its own overrides and its parent's.
#[derive(Debug, Clone)]
pub struct ChannelView {
    /// The row.
    pub rec: ChannelRecord,
    /// Its stored overrides.
    pub overrides: Vec<Override>,
    /// The parent category's overrides.
    pub parent: Option<Vec<Override>>,
    /// A DM's two participants, sorted (§8.15); `None` for every other channel.
    pub dm: Option<[MemberId; 2]>,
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
        let dm = dms::get(conn, c, ch)?.map(|d| d.participants());
        Ok(Some(Self {
            overrides: overrides::list(conn, c, ch)?,
            rec,
            parent,
            dm,
        }))
    }

    /// Every channel of `c` that is not a DM (the community's structure).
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

    /// [`ChannelView::all`] plus the DMs `actor` has open, by channel id: what its snapshot
    /// and resumption cover.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn all_for(conn: &Connection, actor: &Actor) -> rusqlite::Result<Vec<Self>> {
        let mut out = Self::all(conn, actor.community)?;
        for d in dms::open_of(conn, actor.community, actor.id())? {
            if let Some(view) = Self::load(conn, actor.community, d.channel_id)? {
                out.push(view);
            }
        }
        out.sort_by_key(|v| *v.id().as_bytes());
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
            participants: self.dm,
        }
    }

    /// Whether this is a DM `m` is not in: such a channel does not exist for `m` (§8.15).
    #[must_use]
    pub fn hides_from(&self, m: MemberId) -> bool {
        self.dm.is_some_and(|pair| !pair.contains(&m))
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
            delivery::set_floor(
                conn,
                actor.community,
                actor.id(),
                view.id(),
                floor,
                head,
                now,
            )?;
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
    for m in crate::service::resolve_audience(
        conn,
        c,
        &crate::service::Audience::ChannelViewers(ch),
        now,
    )? {
        delivery::set_floor(conn, c, m, ch, floor, head, now)?;
    }
    Ok(())
}
