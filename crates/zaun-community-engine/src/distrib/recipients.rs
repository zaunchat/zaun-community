//! Who gets one pending outbox row now (§10.5 tiers): a member-stream event its recorded
//! recipients; a channel event every pushable connection of the community whose member is
//! admitted, can view the channel and whose floor is below the event.

use std::collections::hash_map::Entry;
use std::sync::Arc;

use zaun_community_protocol::permissions::Resolved;

use crate::Engine;
use crate::conn::Queued;
use crate::distrib::cache::Cache;
use crate::distrib::tier::{Push, facts_of, push_for};
use crate::distrib::{named, strip};
use crate::prelude::*;
use crate::repo::events::{self, Pending};
use crate::service::render_event;

/// One delivery: the member of a community, the queued item, how it is pushed, and the
/// author of a new message (a post, for the digests' counts).
pub(super) type Delivery = (CommunityId, MemberId, Queued, Push, Option<MemberId>);

impl Engine {
    /// Who gets `p` now, with the rendered envelope and how (§10.5 tiers).
    ///
    /// For a channel event the recipients' rows are read for all of them at once, in the
    /// batch's read transaction; each recipient's permissions are then resolved from them.
    pub(super) fn recipients(
        &self,
        p: &Pending,
        now: u64,
        cache: &mut Cache,
        before: Option<&str>,
    ) -> Result<Vec<Delivery>, ServiceError> {
        let conn = self.db.conn();
        let c = p.community;
        let mut out = Vec::new();
        let Some((ch, seq)) = p.channel else {
            // Only a pushable connection takes the event (`deliver`), so the others are not
            // rendered: in a large community most recipients are offline, and each copy
            // carries the recipient's own `member_seq`.
            let online: std::collections::HashSet<MemberId> = self
                .conns
                .iter()
                .filter(|s| s.pushable(now))
                .filter_map(|s| s.binding.filter(|(bc, _)| *bc == c).map(|(_, m)| m))
                .collect();
            for (m, mseq) in events::recipients(conn, p.event_id)? {
                if !online.contains(&m) {
                    continue;
                }
                let item = Queued {
                    json: render_event(&p.payload, Some(mseq))?.into(),
                    member_seq: Some(mseq),
                    channel: None,
                    urgent: false,
                };
                out.push((c, m, item, Push::Full, None));
            }
            return Ok(out);
        };
        let targets: Vec<MemberId> = self
            .conns
            .iter()
            .filter(|s| s.pushable(now))
            .filter_map(|s| s.binding.filter(|(bc, _)| *bc == c).map(|(_, m)| m))
            .collect();
        if targets.is_empty() {
            return Ok(out);
        }

        cache.load_channel(conn, c, ch)?;
        cache.load_actors(conn, c, &targets, now)?;
        let Some(Some(view)) = cache.channels.get(&(c, ch)) else {
            return Ok(out);
        };
        let input = view.input();
        // One resolution answers both visibility and the push tier.
        let mut viewers: Vec<(MemberId, Resolved)> = Vec::new();
        for m in targets {
            let actor = cache.actors.get(&(c, m)).and_then(Option::as_ref);
            let Some(actor) = actor.filter(|a| a.state().is_admitted()) else {
                continue;
            };
            let perms = actor.resolver(now).channel(&input);
            if perms.has(Permissions::VIEW_CHANNEL) {
                viewers.push((m, perms));
            }
        }
        let ids: Vec<MemberId> = viewers.iter().map(|(m, _)| *m).collect();
        let floors = cache.floors(conn, c, ch, &ids)?;

        // Rendered once; every recipient but a bot shares it: one without
        // `message_content` gets it stripped, and an edit's text before it goes to bots only.
        let json: Arc<str> = render_event(&p.payload, Some(seq))?.into();
        let facts = facts_of(&p.payload);
        // Bots' copies name the member the event is about (zaun:bot 1.2), read once.
        let bot_viewer = viewers.iter().any(|(m, _)| {
            cache
                .actors
                .get(&(c, *m))
                .and_then(Option::as_ref)
                .is_some_and(|a| a.member.bot_id.is_some())
        });
        let about = if bot_viewer {
            self.named(&json, c, now, cache)?
        } else {
            None
        };
        for ((m, perms), floor) in viewers.into_iter().zip(floors) {
            let (Some(Some(actor)), Some(Some(view))) =
                (cache.actors.get(&(c, m)), cache.channels.get(&(c, ch)))
            else {
                continue;
            };
            if seq <= floor {
                continue;
            }
            let strip = match actor.member.bot_id {
                None => false,
                Some(_) => match cache.stripped.entry((c, m)) {
                    Entry::Occupied(e) => *e.get(),
                    Entry::Vacant(e) => *e.insert(strip::needs_stripping(conn, c, m)?),
                },
            };
            let json = match (strip, before.filter(|_| actor.member.bot_id.is_some())) {
                (true, before) => strip::for_bot_with(conn, c, m, &json, before)?.into(),
                (false, Some(before)) => strip::with_before(&json, before).into(),
                (false, None) => Arc::clone(&json),
            };
            let json = match about.as_ref().filter(|_| actor.member.bot_id.is_some()) {
                Some(s) => named::with_member(&json, s).into(),
                None => json,
            };
            let push = push_for(actor, view, &perms, facts.mentions.as_ref());
            let item = Queued {
                json,
                member_seq: None,
                channel: Some((ch, seq)),
                urgent: false,
            };
            out.push((c, m, item, push, facts.author));
        }
        Ok(out)
    }

    /// The summary of the member the rendered envelope `json` names, if any, from the batch's
    /// member rows.
    fn named(
        &self,
        json: &str,
        c: CommunityId,
        now: u64,
        cache: &mut Cache,
    ) -> Result<Option<serde_json::Value>, ServiceError> {
        let env: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
        let Some(m) = named::subject(&env) else {
            return Ok(None);
        };
        cache.load_actors(self.db.conn(), c, &[m], now)?;
        Ok(cache
            .actors
            .get(&(c, m))
            .and_then(Option::as_ref)
            .and_then(named::summary))
    }
}
