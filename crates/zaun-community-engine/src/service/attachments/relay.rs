//! A relay-only upload (specification §8.5): the host checks the sender description it is
//! handed, without any network, and keeps only that, sealed, until the file servers drop the
//! file. The bytes never reach the host.

use zaun_community_protocol::command::attachment::{SenderFile, Uploading};

use crate::AttachmentLimits;
use crate::prelude::*;
use crate::repo::attachments;
use crate::repo::attachments::{AttachmentRecord, State};
use crate::{RelayQuery, RelayRefusal};

/// What the host leaves before the file servers' own expiry, ms: a reader handed the file
/// just before needs that long to fetch it.
pub(crate) const READ_MARGIN_MS: u64 = 2 * 3_600_000;

/// Takes a relay-only upload: its description checked, its end set, the row stored with the
/// description sealed. The answer carries the attachment, ready to post.
pub(super) fn upload(
    ctx: &mut Ctx<'_>,
    mut rec: AttachmentRecord,
    file: &SenderFile,
    limits: &AttachmentLimits,
) -> Handled {
    let check = ctx
        .host
        .relay_check
        .ok_or_else(|| ServiceError::from(ErrorBody::unsupported_feature("attachments")))?;
    let query = RelayQuery {
        description: &file.description,
        size: rec.size,
        max_bytes: limits.max_bytes,
        file_servers: &ctx.host.file_servers,
    };
    match check(&query) {
        Ok(()) => {}
        Err(RelayRefusal::TooLarge) => {
            return Err(ErrorBody::payload_too_large(limits.max_bytes).into());
        }
        Err(RelayRefusal::Malformed | RelayRefusal::Server) => {
            return Err(ErrorBody::bad_request(Some("file")).into());
        }
    }
    let expires_at = relay_end(ctx.now_ms, file.expires_at, limits.relay_ttl_ms);
    if expires_at <= ctx.now_ms {
        return Err(ErrorBody::bad_request(Some("file.expires_at")).into());
    }
    let deadline = ctx
        .now_ms
        .saturating_add(limits.attach_window_ms)
        .min(expires_at);
    rec.state = State::Relay;
    rec.deadline = Some(deadline);
    rec.expires_at = Some(expires_at);
    attachments::insert_relay(ctx.tx, &rec, &file.description, ctx.now_ms)?;
    ok(&Uploading {
        attachment_id: rec.id,
        expires_at: deadline,
        attachment: Some(rec.object()),
    })
}

/// When the host stops serving a relay-only file taken at `now`: the host's lifetime, or
/// earlier when the servers said they drop it sooner (less the readers' margin).
#[must_use]
pub(crate) fn relay_end(now: u64, servers_say: Option<u64>, ttl_ms: u64) -> u64 {
    let ours = now.saturating_add(ttl_ms);
    servers_say.map_or(ours, |at| at.saturating_sub(READ_MARGIN_MS).min(ours))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relay_file_ends_at_the_hosts_lifetime_or_before_the_servers_drop_it() {
        let ttl = 46 * 3_600_000;
        assert_eq!(relay_end(1_000, None, ttl), 1_000 + ttl);
        let soon = 1_000 + 10 * 3_600_000;
        assert_eq!(relay_end(1_000, Some(soon), ttl), soon - READ_MARGIN_MS);
        assert_eq!(relay_end(1_000, Some(u64::MAX), ttl), 1_000 + ttl);
    }
}
