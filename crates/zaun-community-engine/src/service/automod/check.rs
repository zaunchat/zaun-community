//! The hooks (§8.17 "Scope"): `message.send` and `message.edit` once every other check
//! passed and before review bots, `member.update` (one's own name), `member.status.set`, and
//! a join's display name.
//!
//! Not checked: the owner, members whose roles grant `ADMINISTRATOR` or `MANAGE_COMMUNITY`,
//! bots (their posts, replies and interaction messages alike), DMs, and a command run again
//! after its review (AutoMod already passed it). A rule's `exempt_roles` and
//! `exempt_channels` (a category exempts its channels) skip that rule.

use std::sync::Arc;

use zaun_community_protocol::command::object::{AutomodSource, Embed, Mentions};
use zaun_community_protocol::ids::MessageId;

use crate::automod::compile::{Compiled, CompiledRule};
use crate::automod::scan::{Hit, Scope, Subject, scan};
use crate::prelude::*;
use crate::repo::bots;
use crate::service::automod::act::{self, Target};
use crate::service::automod::compiled;

/// A post or edit, as AutoMod reads it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Message<'a> {
    /// `message` or `edit`.
    pub source: AutomodSource,
    /// The new content.
    pub content: &'a str,
    /// The embeds it will show.
    pub embeds: &'a [Embed],
    /// The mentions it asks for.
    pub mentions: Option<&'a Mentions>,
    /// The post's id (published only when not blocked), or the edited message's.
    pub message_id: MessageId,
}

/// Whether `actor` is never checked: the owner, `ADMINISTRATOR` or `MANAGE_COMMUNITY` by its
/// roles, or a bot.
fn exempt(ctx: &Ctx<'_>, actor: &Actor) -> Result<bool, ServiceError> {
    if actor.is_owner {
        return Ok(true);
    }
    let cp = actor.resolver(ctx.now_ms).community();
    if cp
        .grants
        .intersects(Permissions::ADMINISTRATOR | Permissions::MANAGE_COMMUNITY)
    {
        return Ok(true);
    }
    Ok(bots::of_member(ctx.tx, actor.community, actor.id())?.is_some())
}

/// Whether `rule` checks `actor` (in `channel`, with its parent category).
fn applies(
    rule: &CompiledRule,
    actor: &Actor,
    channel: Option<(ChannelId, Option<ChannelId>)>,
) -> bool {
    let rule = &rule.rule;
    let by_role = rule
        .exempt_roles
        .iter()
        .any(|r| actor.roles.iter().any(|held| held.id == *r));
    let by_channel = channel.is_some_and(|(ch, parent)| {
        rule.exempt_channels
            .iter()
            .any(|e| *e == ch || Some(*e) == parent)
    });
    !by_role && !by_channel
}

/// A message's text: its content, then each embed's text (a person's link preview's title,
/// description, url and site name included), one per line.
fn message_text(content: &str, embeds: &[Embed]) -> String {
    let mut text = content.to_owned();
    let mut line = |s: &str| {
        text.push('\n');
        text.push_str(s);
    };
    for e in embeds {
        for s in [&e.title, &e.description, &e.url, &e.site_name]
            .into_iter()
            .flatten()
        {
            line(s);
        }
        if let Some(a) = &e.author {
            line(&a.name);
        }
        if let Some(f) = &e.footer {
            line(&f.text);
        }
        for f in &e.fields {
            line(&f.name);
            line(&f.value);
        }
    }
    text
}

/// Unique members and roles a message mentions, `@everyone` as one.
fn mention_count(m: Option<&Mentions>) -> usize {
    m.map_or(0, |m| {
        m.members.len() + m.roles.len() + usize::from(m.everyone)
    })
}

/// Checks a post or edit by `actor` in `view`. `Some` is the `BLOCKED` to answer (through
/// [`super::refuse`], which keeps the alerts, timeout and audit entries written here).
///
/// # Errors
/// SQLite errors.
pub(crate) fn message(
    ctx: &mut Ctx<'_>,
    actor: &Actor,
    view: &ChannelView,
    m: Message<'_>,
) -> Result<Option<ErrorBody>, ServiceError> {
    if ctx.review.is_some() || view.dm.is_some() || exempt(ctx, actor)? {
        return Ok(None);
    }
    let compiled = compiled(ctx, actor.community)?;
    if compiled.rules.is_empty() {
        return Ok(None);
    }
    let text = message_text(m.content, m.embeds);
    let subject = Subject {
        scope: Scope::Message,
        text: &text,
        mentions: mention_count(m.mentions),
    };
    let place = Some((view.id(), view.rec.parent_id));
    let hits = scan(&compiled, &subject, |r| applies(r, actor, place));
    let target = Target {
        community: actor.community,
        member: actor.id(),
        source: m.source,
        channel: Some(view.id()),
        message_id: Some(m.message_id),
    };
    act::apply(ctx, &compiled, &hits, target).map(|b| b.map(|reason| ErrorBody::blocked(&reason)))
}

/// Checks `actor`'s own new display name (`member.update`) or status text
/// (`member.status.set`); `Some` is the `BLOCKED` to answer through [`super::refuse`].
///
/// # Errors
/// SQLite errors.
pub(crate) fn profile(
    ctx: &mut Ctx<'_>,
    actor: &Actor,
    source: AutomodSource,
    text: &str,
) -> Result<Option<ErrorBody>, ServiceError> {
    if ctx.review.is_some() || exempt(ctx, actor)? {
        return Ok(None);
    }
    let compiled = compiled(ctx, actor.community)?;
    if compiled.rules.is_empty() {
        return Ok(None);
    }
    let subject = Subject {
        scope: Scope::Profile,
        text,
        mentions: 0,
    };
    let hits = scan(&compiled, &subject, |r| applies(r, actor, None));
    let target = Target {
        community: actor.community,
        member: actor.id(),
        source,
        channel: None,
        message_id: None,
    };
    act::apply(ctx, &compiled, &hits, target).map(|b| b.map(|reason| ErrorBody::blocked(&reason)))
}

/// The `member_profile` rules a joining member's display name matches (nobody is exempt at
/// join: the member holds no role yet).
#[derive(Debug)]
pub(crate) struct AtJoin {
    compiled: Arc<Compiled>,
    hits: Vec<Hit>,
}

impl AtJoin {
    /// Whether a matching rule blocks: the name is then replaced by [`fallback_name`].
    pub(crate) fn renames(&self) -> bool {
        self.hits
            .iter()
            .any(|h| act::blocks(&self.compiled.rules[h.rule].rule).is_some())
    }

    /// Alerts, times out and audits, once the member exists and the connection is bound.
    ///
    /// # Errors
    /// SQLite errors.
    pub(crate) fn act(
        self,
        ctx: &mut Ctx<'_>,
        c: CommunityId,
        m: MemberId,
    ) -> Result<(), ServiceError> {
        let target = Target {
            community: c,
            member: m,
            source: AutomodSource::Join,
            channel: None,
            message_id: None,
        };
        act::apply(ctx, &self.compiled, &self.hits, target).map(|_| ())
    }
}

/// Checks the display name `name` a member joins `c` with: `None` when no rule matches.
///
/// # Errors
/// SQLite errors.
pub(crate) fn join(
    ctx: &Ctx<'_>,
    c: CommunityId,
    name: &str,
) -> Result<Option<AtJoin>, ServiceError> {
    let compiled = compiled(ctx, c)?;
    if compiled.rules.is_empty() {
        return Ok(None);
    }
    let subject = Subject {
        scope: Scope::Profile,
        text: name,
        mentions: 0,
    };
    let hits = scan(&compiled, &subject, |_| true);
    Ok((!hits.is_empty()).then_some(AtJoin { compiled, hits }))
}

/// The neutral name a joining member whose name a blocking rule matched gets instead:
/// `member-` and the first 4 bytes of its id in hex.
#[must_use]
pub(crate) fn fallback_name(m: MemberId) -> String {
    let hex: String = m.as_bytes()[..4]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("member-{hex}")
}
