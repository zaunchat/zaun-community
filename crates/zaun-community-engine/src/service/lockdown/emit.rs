//! Member-stream emission without a command context, so the expiry timer and the handlers
//! share one path (`schema.md` "Transaction boundaries" steps 5–6), plus grouping of
//! per-recipient bodies into one stored event per distinct body.

use std::collections::BTreeMap;

use rusqlite::Connection;
use serde::Serialize;
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::{CommunityId, MemberId};

use crate::repo::{counters, events};
use crate::service::ServiceError;
use crate::service::common::event_json::envelope;

/// Appends `event` to the member stream of each of `members` (already resolved): one
/// `events` + `outbox` row and one journal row per member with its next `member_seq`.
/// `actor` is the envelope's `actor_id` (`None` for the host timer).
///
/// # Errors
/// SQLite or serialisation errors (`INTERNAL`).
pub(crate) fn to_members(
    tx: &Connection,
    c: CommunityId,
    now: u64,
    actor: Option<MemberId>,
    event: &Event,
    members: &[MemberId],
) -> Result<(), ServiceError> {
    if members.is_empty() {
        return Ok(());
    }
    let json = envelope(event, c, None, "member", now, actor)?;
    let id = events::insert(tx, c, None, event.name(), &json, now)?;
    for m in members {
        let seq = counters::next_member(tx, c, *m)?;
        events::journal(tx, c, *m, seq, id)?;
    }
    Ok(())
}

/// Per-recipient bodies grouped by their JSON, so recipients who see the same body share
/// one stored event.
#[derive(Debug)]
pub(crate) struct Groups<T> {
    by_json: BTreeMap<String, (T, Vec<MemberId>)>,
}

impl<T: Serialize> Groups<T> {
    /// No groups yet.
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self {
            by_json: BTreeMap::new(),
        }
    }

    /// Adds `member`, who sees `body`.
    ///
    /// # Errors
    /// Serialisation errors.
    pub(crate) fn add(&mut self, member: MemberId, body: T) -> serde_json::Result<()> {
        let key = serde_json::to_string(&body)?;
        self.by_json
            .entry(key)
            .or_insert_with(|| (body, Vec::new()))
            .1
            .push(member);
        Ok(())
    }

    /// Emits one event per group, built by `make`, with the envelope `actor_id` that
    /// `actor` gives for its body.
    ///
    /// # Errors
    /// As [`to_members`].
    pub(crate) fn emit(
        self,
        tx: &Connection,
        c: CommunityId,
        now: u64,
        actor: impl Fn(&T) -> Option<MemberId>,
        make: impl Fn(T) -> Event,
    ) -> Result<(), ServiceError> {
        for (body, members) in self.by_json.into_values() {
            let by = actor(&body);
            to_members(tx, c, now, by, &make(body), &members)?;
        }
        Ok(())
    }
}
