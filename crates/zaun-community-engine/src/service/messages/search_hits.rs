//! One `message.search` hit as the member sees it (specification §8.5): the message, its
//! nearest readable neighbours in its channel and where the words matched. Every message
//! shown passes the same reach and `message.history` checks as a hit, and a bot without
//! `message_content` gets each stripped as `message.history` strips it (§8.13).

use zaun_community_protocol::command::message::SearchHit;
use zaun_community_protocol::command::message::search_terms::{Term, highlights};
use zaun_community_protocol::command::object::Message;
use zaun_community_protocol::limits::SEARCH_HIGHLIGHTS_MAX;

use crate::prelude::*;
use crate::repo::messages::{self, MessageRecord};
use crate::service::common::views;
use crate::service::messages::history::readable;
use crate::service::messages::search_reach::Reach;

/// Neighbours read on each side to find a readable one; the hit goes without one beyond.
const NEIGHBOURS: u32 = 4;

/// What rendering a page of hits needs.
pub(super) struct Hits<'a> {
    pub reach: &'a Reach,
    pub terms: &'a [Term],
    pub actor: &'a Actor,
}

impl Hits<'_> {
    /// `m` as a hit with its neighbours; `None` when the member may not read it after all
    /// (the reach already left such messages out; this is the second lock).
    ///
    /// # Errors
    /// SQLite errors.
    pub fn hit(&self, ctx: &Ctx<'_>, m: &MessageRecord) -> Result<Option<SearchHit>, ServiceError> {
        if !self.shows(ctx, m)? {
            return Ok(None);
        }
        let message = self.render(ctx, m)?;
        let highlights = highlights(&message.content, self.terms, SEARCH_HIGHLIGHTS_MAX);
        Ok(Some(SearchHit {
            message,
            before: self.neighbour(ctx, m, false)?,
            after: self.neighbour(ctx, m, true)?,
            highlights,
        }))
    }

    /// Whether `m` is within the reach's bounds and `message.history` would serve it.
    fn shows(&self, ctx: &Ctx<'_>, m: &MessageRecord) -> Result<bool, ServiceError> {
        let Some(view) = self.reach.views.get(&m.channel_id) else {
            return Ok(false);
        };
        let bounded = self.reach.bounds.iter().any(|b| {
            b.channel == m.channel_id
                && b.rev == m.policy_rev
                && m.created_seq > b.low
                && m.created_at >= b.since
        });
        Ok(bounded && readable(ctx, self.actor, view, m)?)
    }

    /// The nearest message on one side of `m` that [`Self::shows`] allows.
    fn neighbour(
        &self,
        ctx: &Ctx<'_>,
        m: &MessageRecord,
        after: bool,
    ) -> Result<Option<Message>, ServiceError> {
        let range = if after {
            (m.created_seq, u64::MAX)
        } else {
            (0, m.created_seq)
        };
        let c = self.actor.community;
        for n in messages::page(ctx.tx, c, m.channel_id, range, after, NEIGHBOURS)? {
            if self.shows(ctx, &n)? {
                return Ok(Some(self.render(ctx, &n)?));
            }
        }
        Ok(None)
    }

    /// `m` as `message.history` gives it to this member.
    fn render(&self, ctx: &Ctx<'_>, m: &MessageRecord) -> Result<Message, ServiceError> {
        let (c, me) = (self.actor.community, self.actor.id());
        let mut message = views::message(ctx.tx, c, m, me)?;
        let in_dm = self
            .reach
            .views
            .get(&m.channel_id)
            .is_some_and(|v| v.dm.is_some());
        if self.reach.strip && !in_dm {
            let replied = match message.reply_to {
                Some(r) => crate::distrib::strip::message_author(ctx.tx, c, r)?,
                None => None,
            };
            crate::distrib::strip::strip_message(&mut message, me, replied);
        }
        Ok(message)
    }
}
