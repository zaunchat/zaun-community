//! `automod.rules.list`, `.create`, `.update` and `.delete` (§8.17): `MANAGE_COMMUNITY`, at
//! most 10 rules, each compiled before it is kept. Changes are audited and told to the owner
//! and `MANAGE_COMMUNITY` holders (`automod.rules_updated`).

use serde_json::{Value, json};
use zaun_community_protocol::command::automod::{Create, Delete, List, Rules, Update};
use zaun_community_protocol::command::object::{AutomodAction, AutomodRule};
use zaun_community_protocol::event::AutomodRulesUpdated;
use zaun_community_protocol::ids::AutomodRuleId;
use zaun_community_protocol::json::Patch;
use zaun_community_protocol::limits::{AUTOMOD_RULE_JSON_MAX, AUTOMOD_RULES_MAX};
use zaun_community_protocol::model::ChannelKind;

use crate::automod::compile::compile;
use crate::prelude::*;
use crate::repo::{automod as repo, roles};

/// `automod.rules.list`.
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `INTERNAL`.
pub(crate) fn list(ctx: &mut Ctx<'_>, _body: &List) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let c = ctx.community()?;
    ok(&Rules {
        rules: repo::list(ctx.tx, c)?,
    })
}

/// `automod.rules.create`.
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `BAD_REQUEST` (a regex or keyword that does not compile, an
/// unknown role or channel), `PAYLOAD_TOO_LARGE`, `CONFLICT{limit_reached}`, `INTERNAL`.
pub(crate) fn create(ctx: &mut Ctx<'_>, body: &Create) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    let c = actor.community;
    if repo::count(ctx.tx, c)? >= AUTOMOD_RULES_MAX {
        return Err(ErrorBody::conflict(Reason::LimitReached).into());
    }
    let rule = AutomodRule {
        rule_id: ctx.new_id(AutomodRuleId::random)?,
        name: body.name.clone(),
        enabled: body.enabled,
        trigger: body.trigger.clone(),
        actions: body.actions.clone(),
        exempt_roles: body.exempt_roles.clone(),
        exempt_channels: body.exempt_channels.clone(),
        creator_id: actor.id(),
        created_at: ctx.now_ms,
        updated_at: ctx.now_ms,
    };
    keep(ctx, &rule, Given::ALL)?;
    ctx.audit(
        "automod.rule_create",
        ("automod_rule", Some(rule.rule_id.as_bytes().to_vec())),
        None,
        None,
        &json!({
            "name": [null, rule.name],
            "enabled": [null, rule.enabled],
            "trigger": [null, rule.trigger],
            "actions": [null, rule.actions],
            "exempt_roles": [null, rule.exempt_roles],
            "exempt_channels": [null, rule.exempt_channels],
        }),
    )?;
    ok(&rule)
}

/// `automod.rules.update`: a trigger keeps its kind.
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `NOT_FOUND`, `BAD_REQUEST`, `PAYLOAD_TOO_LARGE`, `INTERNAL`.
pub(crate) fn update(ctx: &mut Ctx<'_>, body: &Update) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let c = ctx.community()?;
    let old = repo::get(ctx.tx, c, body.rule_id)?.ok_or_else(ErrorBody::not_found)?;
    let mut rule = old.clone();
    if let Some(v) = set(&body.name) {
        rule.name.clone_from(v);
    }
    if let Some(v) = set(&body.enabled) {
        rule.enabled = *v;
    }
    if let Some(v) = set(&body.trigger) {
        if v.kind() != old.trigger.kind() {
            return Err(ErrorBody::bad_request(Some("trigger")).into());
        }
        rule.trigger = v.clone();
    }
    if let Some(v) = set(&body.actions) {
        rule.actions.clone_from(v);
    }
    if let Some(v) = set(&body.exempt_roles) {
        rule.exempt_roles.clone_from(v);
    }
    if let Some(v) = set(&body.exempt_channels) {
        rule.exempt_channels.clone_from(v);
    }
    rule.updated_at = ctx.now_ms;
    let given = Given {
        roles: !body.exempt_roles.is_keep(),
        channels: !body.exempt_channels.is_keep(),
        actions: !body.actions.is_keep(),
    };
    keep(ctx, &rule, given)?;
    let mut changes = serde_json::Map::new();
    let mut note = |field: &str, before: Value, after: Value| {
        if before != after {
            changes.insert(field.to_owned(), json!([before, after]));
        }
    };
    note("name", json!(old.name), json!(rule.name));
    note("enabled", json!(old.enabled), json!(rule.enabled));
    note("trigger", json!(old.trigger), json!(rule.trigger));
    note("actions", json!(old.actions), json!(rule.actions));
    note(
        "exempt_roles",
        json!(old.exempt_roles),
        json!(rule.exempt_roles),
    );
    note(
        "exempt_channels",
        json!(old.exempt_channels),
        json!(rule.exempt_channels),
    );
    ctx.audit(
        "automod.rule_update",
        ("automod_rule", Some(rule.rule_id.as_bytes().to_vec())),
        None,
        None,
        &Value::Object(changes),
    )?;
    ok(&rule)
}

/// `automod.rules.delete`.
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `NOT_FOUND`, `INTERNAL`.
pub(crate) fn delete(ctx: &mut Ctx<'_>, body: &Delete) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let c = ctx.community()?;
    let old = repo::get(ctx.tx, c, body.rule_id)?.ok_or_else(ErrorBody::not_found)?;
    repo::delete(ctx.tx, c, old.rule_id)?;
    ctx.host.automod.borrow_mut().forget(c);
    announce(ctx, old.rule_id, None)?;
    ctx.audit(
        "automod.rule_delete",
        ("automod_rule", Some(old.rule_id.as_bytes().to_vec())),
        None,
        None,
        &json!({ "name": [old.name, null], "trigger": [old.trigger.kind(), null] }),
    )?;
    ok(&Empty {})
}

/// The value an update field sets, if any (`null` is refused before the handler).
const fn set<T>(patch: &Patch<T>) -> Option<&T> {
    match patch {
        Patch::Set(v) => Some(v),
        Patch::Keep | Patch::Clear => None,
    }
}

/// The fields a command gives, whose ids are checked against the community: an update
/// that leaves them alone is not refused over a role or channel deleted since.
#[derive(Debug, Clone, Copy)]
struct Given {
    roles: bool,
    channels: bool,
    actions: bool,
}

impl Given {
    const ALL: Self = Self {
        roles: true,
        channels: true,
        actions: true,
    };
}

/// Checks what needs the community's state, compiles `rule` and keeps it; tells managers.
fn keep(ctx: &mut Ctx<'_>, rule: &AutomodRule, given: Given) -> Result<(), ServiceError> {
    let c = ctx.community()?;
    let roles = if given.roles {
        &rule.exempt_roles[..]
    } else {
        &[]
    };
    let channels = if given.channels {
        &rule.exempt_channels[..]
    } else {
        &[]
    };
    let actions = if given.actions {
        &rule.actions[..]
    } else {
        &[]
    };
    for r in roles {
        if roles::get(ctx.tx, c, *r)?.is_none() {
            return Err(ErrorBody::bad_request(Some("exempt_roles")).into());
        }
    }
    for ch in channels {
        if !ChannelView::load(ctx.tx, c, *ch)?.is_some_and(|v| v.dm.is_none()) {
            return Err(ErrorBody::bad_request(Some("exempt_channels")).into());
        }
    }
    for action in actions {
        if let AutomodAction::Alert { channel_id } = action
            && !alert_channel_ok(ctx, c, *channel_id)?
        {
            return Err(ErrorBody::bad_request(Some("actions.channel_id")).into());
        }
    }
    let size = serde_json::to_vec(rule)
        .map_err(|e| ServiceError::Internal(e.to_string()))?
        .len();
    if size > AUTOMOD_RULE_JSON_MAX {
        let limit = u64::try_from(AUTOMOD_RULE_JSON_MAX).unwrap_or(u64::MAX);
        return Err(ErrorBody::payload_too_large(limit).into());
    }
    if let Err(e) = compile(rule.clone()) {
        return Err(ErrorBody::bad_request(Some(e.field)).into());
    }
    repo::put(ctx.tx, c, rule)?;
    ctx.host.automod.borrow_mut().forget(c);
    announce(ctx, rule.rule_id, Some(rule.clone()))
}

/// Whether `ch` can take alerts: a channel of the community, not a category or a DM.
pub(crate) fn alert_channel_ok(
    ctx: &Ctx<'_>,
    c: CommunityId,
    ch: ChannelId,
) -> Result<bool, ServiceError> {
    Ok(ChannelView::load(ctx.tx, c, ch)?
        .is_some_and(|v| v.dm.is_none() && v.rec.kind != ChannelKind::Category))
}

/// `automod.rules_updated` to the owner and `MANAGE_COMMUNITY` holders.
fn announce(
    ctx: &mut Ctx<'_>,
    rule_id: AutomodRuleId,
    rule: Option<AutomodRule>,
) -> Result<(), ServiceError> {
    ctx.emit_member(
        &Audience::Permission(Permissions::MANAGE_COMMUNITY),
        &Event::AutomodRulesUpdated(Box::new(AutomodRulesUpdated { rule_id, rule })),
    )
}
