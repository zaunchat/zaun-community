//! A bot's source (`integration.md` section 5) and `[bots] install_policy`.

use zaun_community_protocol::command::bot::InstallSource;
use zaun_community_protocol::command::object::BotSource;
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::error_code::ErrorCode;
use zaun_community_protocol::ids::{CommunityId, PublisherId};
use zaun_community_protocol::limits::{BOT_SOURCE_CATALOG_MAX, BOT_SOURCE_HISTORY_MAX};

use super::pkg::{Package, read_attachment};
use crate::bot_policy::{BotPolicy, InstallPolicy};
use crate::bot_source::SourceFiles;
use crate::repo::attachments;
use crate::service::{Ctx, ServiceError};

/// The source of an app-sent package: `direct` without `source`; otherwise the host's
/// verifier decides from the catalog (and history) attachments, which are consumed whether or
/// not they verify. A source that does not verify never fails the command.
///
/// # Errors
/// The attachments' refusals, as for the package: `NOT_FOUND`, `CONFLICT{invalid_state}`,
/// `PAYLOAD_TOO_LARGE{field:"source.catalog" | "source.history"}`, `INTERNAL`.
pub(crate) fn app_source(
    ctx: &Ctx<'_>,
    c: CommunityId,
    source: Option<&InstallSource>,
    package: &Package,
) -> Result<BotSource, ServiceError> {
    let Some(s) = source else {
        return Ok(BotSource::direct());
    };
    let catalog = read_attachment(
        ctx,
        c,
        s.catalog,
        Some((BOT_SOURCE_CATALOG_MAX, "source.catalog")),
    )?;
    let history = s
        .history
        .map(|h| read_attachment(ctx, c, h, Some((BOT_SOURCE_HISTORY_MAX, "source.history"))))
        .transpose()?;
    attachments::delete(ctx.tx, c, s.catalog)?;
    if let Some(h) = s.history {
        attachments::delete(ctx.tx, c, h)?;
    }
    let Some(verifier) = ctx.host.sources.0.as_ref() else {
        return Ok(BotSource::direct());
    };
    let files = SourceFiles {
        catalog: &catalog,
        signature: &s.signature,
        history: history.as_deref(),
    };
    Ok(verifier.verify(files, &package.facts, ctx.now_ms))
}

/// `FORBIDDEN` (no reason, so older apps read it) when `[bots] install_policy` does not let
/// `package` with `source` in.
///
/// # Errors
/// That refusal.
pub(crate) fn check_install_policy(
    policy: &BotPolicy,
    package: &Package,
    source: &BotSource,
) -> Result<(), ServiceError> {
    check_policy(policy, package.publisher, source)
}

/// [`check_install_policy`] for a package known by its publisher: also checked when a waiting
/// update is approved, since the policy may have changed while it waited.
///
/// # Errors
/// That refusal.
pub(crate) fn check_policy(
    policy: &BotPolicy,
    publisher: Option<PublisherId>,
    source: &BotSource,
) -> Result<(), ServiceError> {
    let refused = match &policy.install {
        InstallPolicy::Any => None,
        InstallPolicy::Registries if source.from_registry() => None,
        InstallPolicy::Registries => Some(
            "install_policy = \"registries\": only a package listed in a verified catalog of a \
             configured registry may be installed",
        ),
        InstallPolicy::Publishers(keys) if publisher.is_some_and(|p| keys.contains(&p)) => None,
        InstallPolicy::Publishers(_) => Some(
            "install_policy = \"publishers\": only a package signed by a trusted publisher key \
             may be installed",
        ),
    };
    match refused {
        None => Ok(()),
        Some(why) => Err(ErrorBody::new(ErrorCode::Forbidden, why).into()),
    }
}
