//! The `attachment.updated` events the host sends without a command (specification §8.5):
//! the uploader hears what became of its upload, the keeper of a failed keep, and every
//! member who may read its message that a relay-only file is kept now.

use rusqlite::Connection;
use zaun_community_protocol::command::object::{Attachment, Availability, UploadFailure};

use crate::prelude::*;
use crate::repo::attachments::AttachmentRecord;
use crate::repo::{counters, events, messages};
use crate::service::messages::history::readable;
use crate::service::{EnvelopeInfo, HostInfo, SessionInfo, event_envelope, resolve_audience};

/// What the uploader hears about an upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadOutcome {
    /// The host holds the bytes.
    Stored,
    /// Stored, then removed before any message carried it.
    Removed,
    /// Never stored.
    Failed(UploadFailure),
}

/// `attachment.updated` (host-initiated, `actor_id` null) on the uploader's member stream.
///
/// # Errors
/// SQLite or serialisation errors.
pub fn notify_uploader(
    tx: &Connection,
    rec: &AttachmentRecord,
    outcome: UploadOutcome,
    now: u64,
) -> Result<(), ServiceError> {
    let c = rec.community;
    let recipients = resolve_audience(tx, c, &Audience::Members(vec![rec.uploader]), now)?;
    if recipients.is_empty() {
        return Ok(());
    }
    let object = match outcome {
        UploadOutcome::Stored => rec.object_as(Availability::Stored),
        UploadOutcome::Removed => rec.object_as(Availability::Removed),
        UploadOutcome::Failed(why) => Attachment {
            failure: Some(why),
            ..rec.object_as(Availability::Failed)
        },
    };
    to_member(tx, c, &recipients, &Event::AttachmentUpdated(object), now)
}

fn to_member(
    tx: &Connection,
    c: CommunityId,
    recipients: &[MemberId],
    event: &Event,
    now: u64,
) -> Result<(), ServiceError> {
    if recipients.is_empty() {
        return Ok(());
    }
    let json = event_envelope(event, c, None, "member", now, None)?;
    let id = events::insert(tx, c, None, event.name(), &json, now)?;
    for r in recipients {
        let seq = counters::next_member(tx, c, *r)?;
        events::journal(tx, c, *r, seq, id)?;
    }
    Ok(())
}

/// Keeping a relay-only file failed: the keeper hears `attachment.updated` with
/// `availability: relay` and why (`failure`) on its member stream; the file stays relay-only.
///
/// # Errors
/// SQLite or serialisation errors.
pub fn notify_keeper(
    tx: &Connection,
    rec: &AttachmentRecord,
    keeper: MemberId,
    why: UploadFailure,
    now: u64,
) -> Result<(), ServiceError> {
    let c = rec.community;
    let recipients = resolve_audience(tx, c, &Audience::Members(vec![keeper]), now)?;
    let object = Attachment {
        failure: Some(why),
        ..rec.object()
    };
    to_member(tx, c, &recipients, &Event::AttachmentUpdated(object), now)
}

/// A relay-only file is kept now: `attachment.updated` (`stored`, no `expires_at`) on the
/// member stream of each member who may read its message under `message.history` rules now,
/// bots left out. Not on the channel stream: a member who joined after the message (or a
/// history policy that hides it) must not learn the file's name, size or preview.
///
/// # Errors
/// SQLite or serialisation errors.
pub fn announce_kept(
    tx: &Connection,
    host: &HostInfo,
    rec: &AttachmentRecord,
    now: u64,
) -> Result<(), ServiceError> {
    let (c, ch) = (rec.community, rec.channel);
    let Some(m) = rec
        .message
        .map(|id| messages::get(tx, c, id))
        .transpose()?
        .flatten()
    else {
        return Ok(());
    };
    let info = EnvelopeInfo {
        kind: "attachment.download".into(),
        request_id: None,
        community_id: Some(c),
        channel_id: Some(ch),
    };
    let mut readers = Vec::new();
    for member in resolve_audience(tx, c, &Audience::ChannelViewers(ch), now)? {
        let Some(actor) = Actor::load(tx, c, member, now)? else {
            continue;
        };
        if actor.member.bot_id.is_some() {
            continue;
        }
        let session = SessionInfo {
            conn_id: 0,
            challenge: None,
            retried_hello: None,
            binding: Some((c, member)),
            held_pair: None,
            local: false,
        };
        let ctx = Ctx::new(tx, now, host, &info, &session, Some(actor.clone()));
        let Ok(view) = ctx.visible_channel(ch) else {
            continue;
        };
        if readable(&ctx, &actor, &view, &m)? {
            readers.push(member);
        }
    }
    let event = Event::AttachmentUpdated(Attachment {
        expires_at: None,
        ..rec.object_as(Availability::Stored)
    });
    to_member(tx, c, &readers, &event, now)
}
