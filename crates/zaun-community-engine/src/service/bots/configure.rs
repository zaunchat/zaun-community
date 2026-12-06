//! `bot.configure` (§8.13): the owner (or the operator) sets the values of the settings a
//! bot's manifest declares. The bot gets them at once (`on-config-change`, or a restart for a
//! 0.1.0 bot); values never reach the bot card, the log or the audit log.

use serde_json::json;
use zaun_community_protocol::command::Validate;
use zaun_community_protocol::command::bot::{Configure, Configured, MASKED};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::ids::CommunityId;

use crate::bot_policy::{BotEffect, ConfigValues};
use crate::repo::bots;
use crate::repo::bots::BotRow;
use crate::service::bots::card::{config_values, manifest};
use crate::service::bots::shared::{found, owner_community};
use crate::service::{Ctx, Handled, ServiceError, body_error, ok};
use crate::transport::Control;

/// `bot.configure`.
///
/// # Errors
/// `FORBIDDEN` (not the owner), `NOT_FOUND`, `BAD_REQUEST{field: "config.<key>"}` for a key
/// the running manifest does not declare, `INTERNAL`.
pub(crate) fn configure(ctx: &mut Ctx<'_>, body: &Configure) -> Handled {
    let c = owner_community(ctx)?;
    let row = found(ctx, c, body.bot_id)?;
    ok(&apply_config(ctx, c, &row, body)?)
}

/// Applies `body` to `row` (shared with the operator path) and answers the owner's values.
///
/// # Errors
/// As [`configure`].
pub(crate) fn apply_config(
    ctx: &mut Ctx<'_>,
    c: CommunityId,
    row: &BotRow,
    body: &Configure,
) -> Result<Configured, ServiceError> {
    // The operator's path skips the pipeline's body check: run it here for both.
    body.validate().map_err(|e| body_error(&e))?;
    let declared = manifest(row).map(|m| m.config).unwrap_or_default();
    for key in body.set.keys().chain(&body.unset) {
        if !declared.contains_key(key) {
            return Err(ErrorBody::bad_request(Some(&format!("config.{key}"))).into());
        }
    }
    for (key, value) in &body.set {
        bots::set_config(ctx.tx, c, row.bot_id, key, value, ctx.now_ms)?;
    }
    for key in &body.unset {
        bots::unset_config(ctx.tx, c, row.bot_id, key)?;
    }
    let changed = !body.set.is_empty() || !body.unset.is_empty();
    if changed {
        // Keys only: a value may be secret.
        let set: Vec<&String> = body.set.keys().collect();
        ctx.audit(
            "bot.configure",
            ("member", Some(row.member_id.as_bytes().to_vec())),
            None,
            None,
            &json!({"bot_id": row.bot_id, "set": set, "unset": body.unset}),
        )?;
        if bots::runs(row) {
            let config = config_values(ctx.tx, c, row)?;
            ctx.changes.controls.push(Control::Bot(BotEffect::Config {
                bot_id: row.bot_id,
                config: ConfigValues(config),
            }));
        }
    }
    let values = bots::config(ctx.tx, c, row.bot_id)?
        .into_iter()
        .map(|(k, v)| {
            let secret = declared.get(&k).is_some_and(|d| d.secret);
            (k, if secret { MASKED.to_owned() } else { v })
        })
        .collect();
    Ok(Configured { values })
}
