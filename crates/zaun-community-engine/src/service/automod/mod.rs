//! AutoMod (specification §8.17): the host checks members' messages, display names and
//! statuses against the community's rules itself, before any review bot (§8.13 "Review"),
//! and blocks, alerts or times out on a match. [`rules`] holds `automod.rules.*`, [`check`]
//! the hooks the message and profile handlers call, [`act`] what a match does.

pub(crate) mod act;
pub(crate) mod check;
pub(crate) mod rules;

use std::sync::Arc;

use zaun_community_protocol::command::Command;

use crate::automod::compile::Compiled;
use crate::prelude::*;
use crate::repo::automod as repo;

/// Routes this group's commands.
///
/// # Errors
/// The handler's error.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    match command {
        Command::AutomodRulesList(b) => rules::list(ctx, b),
        Command::AutomodRulesCreate(b) => rules::create(ctx, b),
        Command::AutomodRulesUpdate(b) => rules::update(ctx, b),
        Command::AutomodRulesDelete(b) => rules::delete(ctx, b),
        _ => not_yet(),
    }
}

/// `c`'s enabled rules, compiled: from the cache when it holds the current revision.
///
/// # Errors
/// SQLite errors.
pub(crate) fn compiled(ctx: &Ctx<'_>, c: CommunityId) -> Result<Arc<Compiled>, ServiceError> {
    let rev = repo::revision(ctx.tx, c)?;
    if let Some(hit) = ctx.host.automod.borrow().get(c, rev) {
        return Ok(hit);
    }
    let compiled = Arc::new(Compiled::of(repo::list(ctx.tx, c)?));
    ctx.host
        .automod
        .borrow_mut()
        .put(c, rev, Arc::clone(&compiled));
    Ok(compiled)
}

/// Ends the command with `error` while keeping what it wrote (§8.17: a block's alerts,
/// timeout and audit entries stay).
pub(crate) fn refuse(ctx: &mut Ctx<'_>, error: ErrorBody) -> Handled {
    ctx.changes.refusal = Some(error);
    ok(&Empty {})
}
