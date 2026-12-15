//! Visibility changes (specification §9.3, §10.6, ADR-0014).
//!
//! Usage, inside the command's transaction: [`Viewers::capture`] the channels a change may
//! affect **before** writing, write, then [`settle`]. Members who gained `VIEW_CHANNEL` get
//! their floor and `channel.created{reason: "access_gained"}`; members who lost it get
//! `channel.deleted{reason: "access_lost"}`; channel-stream delivery already re-checks
//! visibility per recipient from the commit on. Role and role-assignment changes can use the
//! same pair, capturing every channel (`ChannelView::all`). A change that cannot affect who
//! views a channel captures once, after writing, and takes [`Viewers::unchanged`].

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;
use zaun_community_protocol::event::{ChannelCreated, ChannelDeleted, VisibilityReason};
use zaun_community_protocol::model::MembershipState;

use crate::prelude::*;
use crate::repo::members::state as member_state;
use crate::repo::{counters, delivery};
use crate::service::CommunityScope;
use crate::service::channels::view::initial_floor_seq;
use crate::service::common::views;

/// Who among the admitted members can view each captured channel.
#[derive(Debug, Clone, Default)]
pub(crate) struct Viewers {
    map: BTreeMap<ChannelId, BTreeSet<MemberId>>,
}

/// One channel's difference between a capture and now.
#[derive(Debug, Clone, Default)]
pub(crate) struct Change {
    /// Could view it before and can now.
    pub(crate) kept: Vec<MemberId>,
    /// Can view it now only.
    pub(crate) gained: Vec<MemberId>,
    /// Could view it before only.
    pub(crate) lost: Vec<MemberId>,
}

impl Change {
    /// Everyone who can view the channel now.
    #[must_use]
    pub(crate) fn viewers(&self) -> BTreeSet<MemberId> {
        self.kept.iter().chain(&self.gained).copied().collect()
    }
}

impl Viewers {
    /// The viewers of `channels` (missing channels are skipped) at `now`. The community-wide
    /// permission inputs are read once, then each admitted member's own rows; nothing at all
    /// for no channels.
    ///
    /// # Errors
    /// SQLite errors.
    pub(crate) fn capture(
        conn: &Connection,
        c: CommunityId,
        channels: &[ChannelId],
        now: u64,
    ) -> rusqlite::Result<Self> {
        if channels.is_empty() {
            return Ok(Self::default());
        }
        let admitted = [MembershipState::Probation, MembershipState::Active];
        let scope = CommunityScope::load(conn, c, now)?;
        let mut actors = Vec::new();
        for m in member_state::ids_in(conn, c, &admitted)? {
            actors.extend(scope.actor(conn, m)?);
        }
        let mut map = BTreeMap::new();
        for ch in channels {
            let Some(view) = ChannelView::load(conn, c, *ch)? else {
                continue;
            };
            let seen = actors
                .iter()
                .filter(|a| view.visible_to(a, now))
                .map(Actor::id)
                .collect();
            map.insert(*ch, seen);
        }
        Ok(Self { map })
    }

    /// The difference of a change that kept every captured viewer: everyone `kept`.
    #[must_use]
    pub(crate) fn unchanged(self) -> BTreeMap<ChannelId, Change> {
        self.map
            .into_iter()
            .map(|(ch, seen)| {
                let change = Change {
                    kept: seen.into_iter().collect(),
                    ..Change::default()
                };
                (ch, change)
            })
            .collect()
    }
}

/// Compares the captured viewers with the current ones and, for every captured channel that
/// still exists, gives new viewers their floor (§10.6) and appends the §9.3 events. Returns
/// each channel's difference.
///
/// # Errors
/// SQLite or serialisation errors (`INTERNAL`).
pub(crate) fn settle(
    ctx: &mut Ctx<'_>,
    before: &Viewers,
) -> Result<BTreeMap<ChannelId, Change>, ServiceError> {
    let c = ctx.community()?;
    let ids: Vec<ChannelId> = before.map.keys().copied().collect();
    let after = Viewers::capture(ctx.tx, c, &ids, ctx.now_ms)?;
    let mut out = BTreeMap::new();
    for (ch, now_seen) in &after.map {
        let was = before.map.get(ch).cloned().unwrap_or_default();
        let change = Change {
            kept: now_seen.intersection(&was).copied().collect(),
            gained: now_seen.difference(&was).copied().collect(),
            lost: was.difference(now_seen).copied().collect(),
        };
        if !change.gained.is_empty() {
            gain(ctx, c, *ch, &change.gained)?;
        }
        if !change.lost.is_empty() {
            let event = Event::ChannelDeleted(ChannelDeleted {
                channel_id: *ch,
                reason: Some(VisibilityReason::AccessLost),
            });
            ctx.emit_member(&Audience::Members(change.lost.clone()), &event)?;
        }
        out.insert(*ch, change);
    }
    // Encrypted channels whose viewers changed: their groups must add or remove (§8.18).
    let changed: Vec<ChannelId> = out
        .iter()
        .filter(|(_, d)| !d.gained.is_empty() || !d.lost.is_empty())
        .map(|(ch, _)| *ch)
        .collect();
    crate::service::e2ee::announce_channels(ctx, c, changed)?;
    Ok(out)
}

/// Floors for the members who can now view `ch` (only them: the floors of members who kept
/// access never move) and `channel.created{access_gained}`.
fn gain(
    ctx: &mut Ctx<'_>,
    c: CommunityId,
    ch: ChannelId,
    members: &[MemberId],
) -> Result<(), ServiceError> {
    let view = ChannelView::load(ctx.tx, c, ch)?
        .ok_or_else(|| ServiceError::Internal("channel vanished".into()))?;
    let head = counters::channel(ctx.tx, c, ch)?.head;
    let floor = initial_floor_seq(view.rec.history, head);
    for m in members {
        delivery::set_floor(ctx.tx, c, *m, ch, floor, head, ctx.now_ms)?;
    }
    let event = Event::ChannelCreated(Box::new(ChannelCreated {
        channel: views::channel(&view, None),
        reason: Some(VisibilityReason::AccessGained),
    }));
    ctx.emit_member(&Audience::Members(members.to_vec()), &event)
}
