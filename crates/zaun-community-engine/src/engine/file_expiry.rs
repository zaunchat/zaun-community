//! Attachment deadlines and relay expiries (specification §8.5), and the trash the adapter
//! empties: removed rows' bytes, and relay-only uploads to take off the file servers.

use zaun_community_protocol::command::object::UploadFailure;

use crate::Engine;
use crate::repo::attachments;
use crate::repo::attachments::State;
use crate::service::{ServiceError, UploadOutcome, notify_uploader};
use crate::transport::{Control, Effects, FileRef};

/// A download slot the transport never reported back is freed after this long.
const SEND_SLOT_MS: u64 = 30 * 60_000;
/// Rows expired per tick, and trash entries handed out per input.
const BATCH: usize = 64;

impl Engine {
    /// The file servers no longer have a relay-only file's upload: it expired early.
    /// The adapter forgets the upload too: its failed record still holds the keys.
    pub(crate) fn on_relay_gone(&mut self, file: FileRef, now: u64, out: &mut Effects) {
        let (c, a) = (file.community, file.attachment);
        match attachments::expire(self.db.conn(), c, a, now) {
            Ok(_) => out.control.push(Control::ForgetRelay(file)),
            Err(e) => self.note(format!("relay gone: {e}")),
        }
    }

    /// Removes uploads whose file never arrived and files never attached, expires relay-only
    /// files whose end passed (their description forgotten here and at the adapter), and
    /// frees download slots the transport never reported back.
    pub(crate) fn expire_attachments(&mut self, now: u64, out: &mut Effects) {
        let result = self.db.transaction(|tx| {
            for rec in attachments::due(tx, now, BATCH)? {
                attachments::delete(tx, rec.community, rec.id)?;
                let outcome = match rec.state {
                    State::Receiving => UploadOutcome::Failed(UploadFailure::NotReceived),
                    State::Stored | State::Relay | State::Expired => UploadOutcome::Removed,
                };
                notify_uploader(tx, &rec, outcome, now)?;
            }
            let mut forget = Vec::new();
            for rec in attachments::due_expiry(tx, now, BATCH)? {
                let end = rec.expires_at.unwrap_or(now);
                if attachments::expire(tx, rec.community, rec.id, end)? {
                    forget.push(FileRef {
                        community: rec.community,
                        attachment: rec.id,
                    });
                }
            }
            attachments::expire_sends(tx, now.saturating_sub(SEND_SLOT_MS))?;
            Ok::<_, ServiceError>(forget)
        });
        match result {
            Ok(forget) => out
                .control
                .extend(forget.into_iter().map(Control::ForgetRelay)),
            Err(e) => self.note(format!("attachment expiry: {e:?}")),
        }
    }

    /// Hands the adapter the files whose rows are gone (expiry, deletion, cascades): bytes to
    /// remove, and relay-only uploads to take off the file servers.
    pub(crate) fn drain_trash(&mut self, out: &mut Effects) {
        match self.db.transaction(|tx| attachments::take_trash(tx, BATCH)) {
            Ok(files) => out.control.extend(files.into_iter().map(|t| {
                let file = FileRef {
                    community: t.community,
                    attachment: t.attachment,
                };
                match t.relay {
                    Some(relay) => Control::DeleteRelay { file, relay },
                    None => Control::RemoveFile(file),
                }
            })),
            Err(e) => self.note(format!("attachment trash: {e}")),
        }
    }

    /// The next attachment deadline or relay expiry, for [`Engine::next_deadline_ms`].
    pub(crate) fn next_attachment_deadline(&self) -> Option<u64> {
        let db = self.db.conn();
        let deadline = attachments::next_deadline(db).ok().flatten();
        let expiry = attachments::next_expiry(db).ok().flatten();
        deadline.into_iter().chain(expiry).min()
    }
}
