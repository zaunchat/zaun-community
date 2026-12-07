//! The `attachment.updated` events the host sends without a command (specification §8.5):
//! the uploader hears what became of its upload, the keeper of a failed keep, and the channel
//! that a relay-only file is kept now.

use rusqlite::Connection;
use zaun_community_protocol::command::object::{Attachment, Availability, UploadFailure};

use crate::prelude::*;
use crate::repo::attachments::AttachmentRecord;
use crate::repo::{counters, events};
use crate::service::{event_envelope, resolve_audience};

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

/// A relay-only file is kept now: `attachment.updated` (`stored`, no `expires_at`) on its
/// channel's stream, about its message, so it goes with the message's other events.
///
/// # Errors
/// SQLite or serialisation errors.
pub fn announce_kept(
    tx: &Connection,
    rec: &AttachmentRecord,
    now: u64,
) -> Result<(), ServiceError> {
    let (c, ch) = (rec.community, rec.channel);
    let Some(message) = rec.message else {
        return Ok(());
    };
    let event = Event::AttachmentUpdated(Attachment {
        expires_at: None,
        ..rec.object_as(Availability::Stored)
    });
    let seq = counters::next_channel(tx, c, ch)?;
    let json = event_envelope(&event, c, Some(ch), "channel", now, None)?;
    events::insert_about(
        tx,
        c,
        Some((ch, seq)),
        event.name(),
        &json,
        now,
        Some(message),
    )?;
    Ok(())
}
