//! What a match does (§8.17 "Actions"): `block` refuses (the caller answers `BLOCKED`, or
//! at join renames), `timeout` times the member out (the longest of the matching rules'),
//! `alert` posts `automod.alert` in the rule's channel. Every matching rule is audited
//! (`automod.triggered`: the member as actor and target, the rule, its actions, the channel
//! and at most 100 scalars of what matched, never the whole message).

use serde_json::json;
use zaun_community_protocol::command::object::{AutomodAction, AutomodRule, AutomodSource};
use zaun_community_protocol::event::{AutomodAlert, MemberTimedOut};
use zaun_community_protocol::ids::MessageId;

use crate::automod::compile::Compiled;
use crate::automod::scan::Hit;
use crate::prelude::*;
use crate::repo::members;
use crate::service::automod::rules::alert_channel_ok;
use crate::service::resolve_audience;

/// What a `block` without a `message` tells the member.
pub(crate) const BLOCKED_DEFAULT: &str = "blocked by this community's AutoMod";

/// Who and what matched.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Target {
    pub community: CommunityId,
    pub member: MemberId,
    pub source: AutomodSource,
    /// The message's channel.
    pub channel: Option<ChannelId>,
    /// The message (a post's only matters when it is published).
    pub message_id: Option<MessageId>,
}

/// The text `rule` blocks with, if it blocks.
pub(crate) fn blocks(rule: &AutomodRule) -> Option<String> {
    rule.actions.iter().find_map(|a| match a {
        AutomodAction::Block { message } => Some(
            message
                .clone()
                .unwrap_or_else(|| BLOCKED_DEFAULT.to_owned()),
        ),
        _ => None,
    })
}

fn timeout_s(rule: &AutomodRule) -> Option<u64> {
    rule.actions.iter().find_map(|a| match a {
        AutomodAction::Timeout { duration_s } => Some(*duration_s),
        _ => None,
    })
}

/// Takes the actions of every rule in `hits`. Returns the first blocking rule's text.
///
/// # Errors
/// SQLite errors.
pub(crate) fn apply(
    ctx: &mut Ctx<'_>,
    compiled: &Compiled,
    hits: &[Hit],
    t: Target,
) -> Result<Option<String>, ServiceError> {
    if hits.is_empty() {
        return Ok(None);
    }
    let rules: Vec<&AutomodRule> = hits.iter().map(|h| &compiled.rules[h.rule].rule).collect();
    let blocked = rules.iter().find_map(|r| blocks(r));
    let timeout_until = match rules.iter().filter_map(|r| timeout_s(r)).max() {
        Some(s) => Some(time_out(ctx, t, s)?),
        None => None,
    };
    // A blocked post never exists: its id names nothing.
    let message_id = t
        .message_id
        .filter(|_| blocked.is_none() || t.source != AutomodSource::Message);
    for (hit, rule) in hits.iter().zip(rules) {
        let actions: Vec<String> = rule.actions.iter().map(|a| a.kind().to_owned()).collect();
        for a in &rule.actions {
            if let AutomodAction::Alert { channel_id } = a
                && alert_channel_ok(ctx, t.community, *channel_id)?
            {
                let alert = AutomodAlert {
                    rule_id: rule.rule_id,
                    rule_name: rule.name.clone(),
                    trigger: rule.trigger.kind(),
                    member_id: t.member,
                    source: t.source,
                    source_channel_id: t.channel,
                    message_id,
                    matched: hit.matched.clone(),
                    actions: actions.clone(),
                    timeout_until: timeout_until.filter(|_| timeout_s(rule).is_some()),
                };
                ctx.emit_channel_by(*channel_id, &Event::AutomodAlert(Box::new(alert)), None)?;
            }
        }
        ctx.audit(
            "automod.triggered",
            ("member", Some(t.member.as_bytes().to_vec())),
            t.channel,
            None,
            &json!({
                "rule_id": [null, rule.rule_id],
                "rule": [null, rule.name],
                "trigger": [null, rule.trigger.kind()],
                "actions": [null, actions],
                "source": [null, t.source],
                "matched": [null, hit.matched],
            }),
        )?;
    }
    Ok(blocked)
}

/// Times `t.member` out for `secs` from now, unless a longer timeout already runs; returns
/// when it ends. `member.timed_out` goes to the member and `TIMEOUT_MEMBERS` holders.
fn time_out(ctx: &mut Ctx<'_>, t: Target, secs: u64) -> Result<u64, ServiceError> {
    let (c, m) = (t.community, t.member);
    let until = ctx.now_ms.saturating_add(secs.saturating_mul(1000));
    let current = members::get(ctx.tx, c, m)?.and_then(|r| r.timeout_until);
    if let Some(longer) = current.filter(|u| *u >= until) {
        return Ok(longer);
    }
    members::admin::set_timeout(ctx.tx, c, m, Some(until))?;
    let mut to = vec![m];
    let holders = Audience::Permission(Permissions::TIMEOUT_MEMBERS);
    for h in resolve_audience(ctx.tx, c, &holders, ctx.now_ms)? {
        if !to.contains(&h) {
            to.push(h);
        }
    }
    let event = Event::MemberTimedOut(MemberTimedOut {
        member_id: m,
        until: Some(until),
    });
    ctx.emit_member(&Audience::Members(to), &event)?;
    Ok(until)
}
