//! `expression.update` (§8.16): renames an expression, or changes a sticker's description
//! or tag; the image never changes.

use serde_json::{Map, Value, json};
use zaun_community_protocol::command::expression::Update;
use zaun_community_protocol::command::object::ExpressionKind;
use zaun_community_protocol::event::ExpressionChanged;
use zaun_community_protocol::expression::emoji_name_ok;
use zaun_community_protocol::json::Patch;

use crate::prelude::*;
use crate::repo::expressions;
use crate::service::expressions::catalogue::announce;
use crate::service::expressions::{limits, load};

/// `expression.update`: `MANAGE_EMOJIS`; an emoji's name is `[a-z0-9_]` and it has no
/// description or tag; names stay unique per kind. Every admitted member hears
/// `expression.updated` when something changed. Audited.
///
/// # Errors
/// `UNSUPPORTED_FEATURE`, `FORBIDDEN`, `TIMED_OUT`, `NOT_FOUND`, `BAD_REQUEST{name |
/// description | tag}`, `CONFLICT{name_taken}`, `INTERNAL`.
pub(crate) fn update(ctx: &mut Ctx<'_>, body: &Update) -> Handled {
    limits(ctx)?;
    ctx.require(None, false, Permissions::empty())?;
    let c = ctx.community()?;
    let old = load(ctx, body.expression_id)?;
    let mut e = old.clone();
    if old.kind == ExpressionKind::Emoji {
        if !body.description.is_keep() {
            return Err(ErrorBody::bad_request(Some("description")).into());
        }
        if !body.tag.is_keep() {
            return Err(ErrorBody::bad_request(Some("tag")).into());
        }
    }
    if let Patch::Set(name) = &body.name {
        if old.kind == ExpressionKind::Emoji && !emoji_name_ok(name) {
            return Err(ErrorBody::bad_request(Some("name")).into());
        }
        if expressions::name_taken(ctx.tx, c, old.kind, name, Some(old.expression_id))? {
            return Err(ErrorBody::conflict(Reason::NameTaken).into());
        }
        e.name.clone_from(name);
    }
    match &body.description {
        Patch::Keep => {}
        Patch::Clear => e.description = None,
        Patch::Set(d) => e.description = Some(d.clone()),
    }
    match &body.tag {
        Patch::Keep => {}
        Patch::Clear => e.tag = None,
        Patch::Set(t) => e.tag = Some(t.clone()),
    }
    if e == old {
        return ok(&e);
    }
    expressions::update(ctx.tx, c, &e)?;
    let expression = e.clone();
    announce(ctx, |rev| {
        Event::ExpressionUpdated(Box::new(ExpressionChanged { expression, rev }))
    })?;
    ctx.audit(
        "expression.update",
        ("expression", Some(e.expression_id.as_bytes().to_vec())),
        None,
        None,
        &Value::Object(changes(&old, &e)),
    )?;
    ok(&e)
}

/// `{"field": [old, new]}` for each changed field.
fn changes(
    old: &zaun_community_protocol::command::object::Expression,
    new: &zaun_community_protocol::command::object::Expression,
) -> Map<String, Value> {
    let mut out = Map::new();
    if old.name != new.name {
        out.insert("name".into(), json!([old.name, new.name]));
    }
    if old.description != new.description {
        out.insert(
            "description".into(),
            json!([old.description, new.description]),
        );
    }
    if old.tag != new.tag {
        out.insert("tag".into(), json!([old.tag, new.tag]));
    }
    out
}
