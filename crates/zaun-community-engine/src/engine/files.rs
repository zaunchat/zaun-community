//! The engine's side of attachment transfers (specification §8.5): file offers and results
//! from the transport, deadlines, and the trash of files to remove. The bytes never pass
//! through the engine; the adapter moves, measures and deletes them.

use zaun_community_protocol::command::attachment::parse_caption;
use zaun_community_protocol::command::object::UploadFailure;

use crate::Engine;
use crate::repo::attachments;
use crate::repo::attachments::State;
use crate::service::{ServiceError, UploadOutcome, notify_uploader};
use crate::transport::{Control, Effects, FileRef, TransportRef};

/// A download slot the transport never reported back is freed after this long.
const SEND_SLOT_MS: u64 = 30 * 60_000;
/// Rows expired per tick, and trash entries handed out per input.
const BATCH: usize = 64;

impl Engine {
    /// Accepts an offer only for a pending upload of this connection's member, with this
    /// caption and size; any other file is ignored and never received.
    pub(crate) fn on_file_offered(
        &mut self,
        from: &TransportRef,
        offer: String,
        caption: &str,
        size: u64,
        out: &mut Effects,
    ) {
        if self.host.attachments.is_none() {
            return;
        }
        let Some(id) = parse_caption(caption) else {
            return;
        };
        let Some((c, m)) = self.conns.get(from).and_then(|s| s.binding) else {
            return;
        };
        let accepted = self.db.transaction(|tx| {
            let fits = attachments::get(tx, c, id)?.is_some_and(|r| {
                r.uploader == m && r.state == State::Receiving && !r.accepted && r.size == size
            });
            Ok::<_, rusqlite::Error>(fits && attachments::accept(tx, c, id)?)
        });
        match accepted {
            Ok(true) => out.control.push(Control::ReceiveFile {
                from: from.clone(),
                offer,
                file: FileRef {
                    community: c,
                    attachment: id,
                },
            }),
            Ok(false) => {}
            Err(e) => self.note(format!("file offer: {e}")),
        }
    }

    /// Stores a received file whose size and hash match its declaration; removes it
    /// otherwise. Either way the uploader hears `attachment.updated`.
    pub(crate) fn on_file_received(
        &mut self,
        file: FileRef,
        size: u64,
        sha3_256: &[u8; 32],
        now: u64,
        out: &mut Effects,
    ) {
        let Some(limits) = self.host.attachments else {
            out.control.push(Control::RemoveFile(file));
            return;
        };
        let (c, a) = (file.community, file.attachment);
        let result = self.db.transaction(|tx| {
            let Some(rec) =
                attachments::get(tx, c, a)?.filter(|r| r.state == State::Receiving && r.accepted)
            else {
                return Ok(false);
            };
            if rec.size == size && &rec.sha3_256 == sha3_256 {
                attachments::store(tx, c, a, now.saturating_add(limits.attach_window_ms))?;
                notify_uploader(tx, &rec, UploadOutcome::Stored, now)?;
            } else {
                attachments::delete(tx, c, a)?;
                let failed = UploadOutcome::Failed(UploadFailure::Mismatch);
                notify_uploader(tx, &rec, failed, now)?;
            }
            Ok::<_, ServiceError>(true)
        });
        match result {
            Ok(true) => {}
            // No upload waits for it (expired meanwhile): the bytes must not stay.
            Ok(false) => out.control.push(Control::RemoveFile(file)),
            Err(e) => self.note(format!("file received: {e:?}")),
        }
    }

    /// The upload's transfer failed: the upload is removed and the uploader told why.
    pub(crate) fn on_file_failed(&mut self, file: FileRef, reason: UploadFailure, now: u64) {
        let (c, a) = (file.community, file.attachment);
        let result = self.db.transaction(|tx| {
            if let Some(rec) = attachments::get(tx, c, a)?.filter(|r| r.state == State::Receiving) {
                attachments::delete(tx, c, a)?;
                notify_uploader(tx, &rec, UploadOutcome::Failed(reason), now)?;
            }
            Ok::<_, ServiceError>(())
        });
        if let Err(e) = result {
            self.note(format!("file failed: {e:?}"));
        }
    }

    /// A download finished uploading (or failed): its slot is free.
    pub(crate) fn on_file_sent(&mut self, to: &TransportRef, file: FileRef) {
        let Some(conn) = self.conns.get(to).map(|s| s.conn_id.to_string()) else {
            return;
        };
        if let Err(e) =
            attachments::end_send(self.db.conn(), file.community, file.attachment, &conn)
        {
            self.note(format!("file sent: {e}"));
        }
    }

    /// Removes uploads whose file never arrived and stored files never attached, and frees
    /// download slots the transport never reported back.
    pub(crate) fn expire_attachments(&mut self, now: u64) {
        let result = self.db.transaction(|tx| {
            for rec in attachments::due(tx, now, BATCH)? {
                attachments::delete(tx, rec.community, rec.id)?;
                let outcome = match rec.state {
                    State::Receiving => UploadOutcome::Failed(UploadFailure::NotReceived),
                    State::Stored => UploadOutcome::Removed,
                };
                notify_uploader(tx, &rec, outcome, now)?;
            }
            attachments::expire_sends(tx, now.saturating_sub(SEND_SLOT_MS))?;
            Ok::<_, ServiceError>(())
        });
        if let Err(e) = result {
            self.note(format!("attachment expiry: {e:?}"));
        }
    }

    /// Hands the adapter the files whose rows are gone (expiry, deletion, cascades).
    pub(crate) fn drain_trash(&mut self, out: &mut Effects) {
        match self.db.transaction(|tx| attachments::take_trash(tx, BATCH)) {
            Ok(files) => out
                .control
                .extend(files.into_iter().map(|(community, attachment)| {
                    Control::RemoveFile(FileRef {
                        community,
                        attachment,
                    })
                })),
            Err(e) => self.note(format!("attachment trash: {e}")),
        }
    }

    /// The next attachment deadline, for [`Engine::next_deadline_ms`].
    pub(crate) fn next_attachment_deadline(&self) -> Option<u64> {
        attachments::next_deadline(self.db.conn()).ok().flatten()
    }
}
