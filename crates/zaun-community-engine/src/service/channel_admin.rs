//! Channel administration (specification §8.2, permissions §2.4, §4.4): `channel.update`
//! (`chadm_update.rs`), `channel.delete` (`chadm_delete.rs`), `channel.reorder`
//! (`chadm_reorder.rs`), `channel.permissions.update` (`chadm_perms.rs`). Every change that
//! may alter who can view a channel goes through [`visibility`] (§9.3).

#[path = "chadm_delete.rs"]
mod delete;
#[path = "chadm_perms.rs"]
mod perms;
#[path = "chadm_reorder.rs"]
mod reorder;
#[path = "../repo/chadm_store.rs"]
mod store;
#[path = "chadm_sync.rs"]
mod sync;
#[path = "chadm_update.rs"]
mod update;
#[path = "chadm_visibility.rs"]
pub(super) mod visibility;

use serde_json::{Map, Value, json};
use zaun_community_protocol::command::Command;
use zaun_community_protocol::command::object::Channel;
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::{ChannelId, MemberId};

use crate::service::{Audience, ChannelView, Ctx, Handled, ServiceError, views};

/// Routes this group's commands, once this host is known to still operate the community.
///
/// # Errors
/// The handler's error, `HOST_NOT_AUTHORIZED`.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    crate::service::community_admin::operated(ctx)?;
    match command {
        Command::ChannelUpdate(b) => update::update(ctx, b),
        Command::ChannelDelete(b) => delete::delete(ctx, b),
        Command::ChannelReorder(b) => reorder::reorder(ctx, b),
        Command::ChannelPermissionsUpdate(b) => perms::update(ctx, b),
        _ => crate::service::not_yet(),
    }
}

/// The channel the command names (body, else envelope), if the actor can view it.
///
/// # Errors
/// `BAD_REQUEST{channel_id}`, `NOT_FOUND` (missing or invisible), `INTERNAL`.
fn target(ctx: &Ctx<'_>, body: Option<ChannelId>) -> Result<ChannelView, ServiceError> {
    let ch = body
        .or(ctx.envelope.channel_id)
        .ok_or_else(|| ErrorBody::bad_request(Some("channel_id")))?;
    not_dm(ctx.visible_channel(ch)?)
}

/// A DM has no name, structure or overrides to manage (§8.15).
///
/// # Errors
/// `CONFLICT{invalid_state}` for a DM.
fn not_dm(view: ChannelView) -> Result<ChannelView, ServiceError> {
    if view.dm.is_some() {
        return Err(
            ErrorBody::conflict(zaun_community_protocol::envelope::Reason::InvalidState).into(),
        );
    }
    Ok(view)
}

/// Channel `ch` as stored now.
///
/// # Errors
/// `INTERNAL` when it vanished.
fn reload(ctx: &Ctx<'_>, ch: ChannelId) -> Result<ChannelView, ServiceError> {
    ChannelView::load(ctx.tx, ctx.community()?, ch)?
        .ok_or_else(|| ServiceError::Internal("channel vanished".into()))
}

/// Sends `channel.updated` with `object` to `to` (the members who could and can view it).
///
/// # Errors
/// SQLite or serialisation errors (`INTERNAL`).
fn announce(ctx: &mut Ctx<'_>, object: &Channel, to: Vec<MemberId>) -> Result<(), ServiceError> {
    let event = Event::ChannelUpdated(Box::new(object.clone()));
    ctx.emit_member(&Audience::Members(to), &event)
}

/// The audit `changes` between two channel objects: `{"field": [old, new]}` for each wire
/// field that differs.
///
/// # Errors
/// Serialisation errors (`INTERNAL`).
fn changes(old: &Channel, new: &Channel) -> Result<Value, ServiceError> {
    let (old, new) = (serde_json::to_value(old)?, serde_json::to_value(new)?);
    let mut out = Map::new();
    if let Value::Object(fields) = &new {
        for (key, value) in fields {
            if old.get(key) != Some(value) {
                out.insert(key.clone(), json!([old.get(key), value]));
            }
        }
    }
    Ok(Value::Object(out))
}

/// Writes a `channel.*` audit entry about `ch`.
///
/// # Errors
/// SQLite errors (`INTERNAL`).
fn audit(
    ctx: &mut Ctx<'_>,
    action: &'static str,
    ch: ChannelId,
    changes: &Value,
) -> Result<(), ServiceError> {
    let target = ("channel", Some(ch.as_bytes().to_vec()));
    ctx.audit(action, target, Some(ch), None, changes)?;
    Ok(())
}

/// The channel object as stored now.
fn object(view: &ChannelView) -> Channel {
    views::channel(view, None)
}
