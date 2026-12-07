//! The engine's side of attachment transfers (specification §8.5): file offers and results
//! from the transport (kept uploads and keeps of relay-only files), deadlines and relay
//! expiries, and the trash of files to remove. The bytes never pass through the engine; the
//! adapter moves, measures and deletes them, and takes relay uploads off the file servers.

use zaun_community_protocol::command::attachment::parse_caption;
use zaun_community_protocol::command::object::UploadFailure;

use crate::Engine;
use crate::repo::attachments;
use crate::repo::attachments::{AttachmentRecord, State};
use crate::service::{ServiceError, UploadOutcome, announce_kept, notify_keeper, notify_uploader};
use crate::transport::{Control, Effects, FileRef, TransportRef};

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
    /// otherwise. A kept upload's uploader hears `attachment.updated`; a relay-only file
    /// fetched to keep it is kept, and its channel told, or it stays relay-only and the keeper
    /// hears why.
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
        let host = &self.host;
        let result = self.db.transaction(|tx| {
            let Some(rec) = attachments::get(tx, c, a)?.filter(|r| r.accepted) else {
                return Ok::<_, ServiceError>(Received::Unwanted);
            };
            let matches = rec.size == size && &rec.sha3_256 == sha3_256;
            match (rec.state, matches) {
                (State::Receiving, true) => {
                    attachments::store(tx, c, a, now.saturating_add(limits.attach_window_ms))?;
                    notify_uploader(tx, &rec, UploadOutcome::Stored, now)?;
                    Ok(Received::Stored)
                }
                (State::Receiving, false) => {
                    attachments::delete(tx, c, a)?;
                    let failed = UploadOutcome::Failed(UploadFailure::Mismatch);
                    notify_uploader(tx, &rec, failed, now)?;
                    Ok(Received::Stored)
                }
                (State::Relay, true) => {
                    attachments::kept(tx, c, a)?;
                    announce_kept(tx, host, &rec, now)?;
                    Ok(Received::Kept)
                }
                (State::Relay, false) => {
                    keep_ended(tx, &rec, UploadFailure::Mismatch, now)?;
                    Ok(Received::Unwanted)
                }
                (State::Stored | State::Expired, _) => Ok(Received::Unwanted),
            }
        });
        match result {
            Ok(Received::Stored) => {}
            // The host has the bytes now: the member's upload is no longer sent from.
            Ok(Received::Kept) => out.control.push(Control::ForgetRelay(file)),
            // No upload or keep waits for it (expired meanwhile): the bytes must not stay.
            Ok(Received::Unwanted) => out.control.push(Control::RemoveFile(file)),
            Err(e) => self.note(format!("file received: {e:?}")),
        }
    }

    /// The upload's transfer failed: the upload is removed and the uploader told why. A
    /// relay-only file the host failed to fetch stays relay-only, and the keeper is told.
    pub(crate) fn on_file_failed(&mut self, file: FileRef, reason: UploadFailure, now: u64) {
        let (c, a) = (file.community, file.attachment);
        let result = self.db.transaction(|tx| {
            match attachments::get(tx, c, a)? {
                Some(rec) if rec.state == State::Receiving => {
                    attachments::delete(tx, c, a)?;
                    notify_uploader(tx, &rec, UploadOutcome::Failed(reason), now)?;
                }
                Some(rec) if rec.state == State::Relay && rec.accepted => {
                    keep_ended(tx, &rec, reason, now)?;
                }
                Some(_) | None => {}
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
}

/// What a received file became.
enum Received {
    /// A kept upload's file, stored or refused (the uploader is told).
    Stored,
    /// A relay-only file the host fetched to keep, kept now.
    Kept,
    /// Nothing wants the bytes.
    Unwanted,
}

/// A keep of `rec` failed: it stays relay-only, and its keeper hears why.
fn keep_ended(
    tx: &rusqlite::Connection,
    rec: &AttachmentRecord,
    why: UploadFailure,
    now: u64,
) -> Result<(), ServiceError> {
    let keeper = attachments::keeper(tx, rec.community, rec.id)?;
    attachments::keep_failed(tx, rec.community, rec.id)?;
    match keeper {
        Some(k) => notify_keeper(tx, rec, k, why, now),
        None => Ok(()),
    }
}
