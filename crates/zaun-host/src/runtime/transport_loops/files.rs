//! Attachment transfers on the transport: files received, downloads and uploads started,
//! files removed, and the reports the engine gets when one fails to start.

use crossbeam_channel::Sender;
use zaun_community_engine::transport::{Control, FileRef, Inbound, RelayFile};
use zaun_community_protocol::command::object::UploadFailure;

use super::refs::friend_id;
use crate::files::relay::relay_name;
use crate::files::{Files, Prepares, take_in_path, upload_name};
use crate::log::Logger;
use crate::transport::{Port, ReceiveError};

/// A received file: moved into the attachment folder and measured, for the engine.
pub(super) fn arrived(
    files: &Files,
    friend: i64,
    item: i64,
    path: &std::path::Path,
    log: Logger,
) -> Option<Inbound> {
    let Some(file) = files.arrived(friend, item) else {
        log.debug(format_args!(
            "connection {friend}: a file the host did not ask for"
        ));
        return None;
    };
    Some(match files.take_in(path, file) {
        Ok((size, sha3_256)) => {
            log.debug(format_args!(
                "connection {friend}: attachment received, {size} bytes"
            ));
            Inbound::FileReceived {
                file,
                size,
                sha3_256,
            }
        }
        Err(e) => {
            log.warn(format_args!(
                "connection {friend}: attachment not stored: {}",
                e.kind()
            ));
            Inbound::FileFailed {
                file,
                reason: UploadFailure::Transfer,
            }
        }
    })
}

/// Tells the engine about a transfer that failed to start; never blocks (the engine may be
/// waiting for this thread), so a full queue drops the report and the engine's own deadline
/// frees the slot instead.
pub(super) fn report(inbound: &Sender<Inbound>, input: Inbound, log: Logger) {
    if inbound.try_send(input).is_err() {
        log.warn(format_args!(
            "engine queue full: a transfer report was dropped"
        ));
    }
}

pub(super) fn file_control(
    control: Control,
    port: &impl Port,
    files: &Files,
    inbound: &Sender<Inbound>,
    log: Logger,
) {
    match control {
        Control::ReceiveFile { from, offer, file } => {
            let (Some(friend), Ok(item)) = (friend_id(&from), offer.parse::<i64>()) else {
                return;
            };
            files.expect(friend, item, file);
            if let Err(e) = port.receive_file(friend, item) {
                log.warn(format_args!("connection {friend}: receive failed: {e}"));
                files.arrived(friend, item);
                let reason = match e {
                    ReceiveError::UnknownServer => UploadFailure::FileServer,
                    ReceiveError::Failed(_) => UploadFailure::Transfer,
                };
                report(inbound, Inbound::FileFailed { file, reason }, log);
            }
        }
        Control::SendFile {
            to,
            file,
            caption,
            relay,
        } => {
            let Some(friend) = friend_id(&to) else {
                return;
            };
            log.debug(format_args!("connection {friend}: sending an attachment"));
            files.sending(friend, file);
            // A relay-only file goes from the member's upload; the host has no bytes of it.
            let sent = match &relay {
                Some(r) => port.send_relay(friend, &relay_name(file), &label(file), r, &caption),
                None => port.send_file(friend, &upload_name(file), &files.path(file), &caption),
            };
            match sent {
                Ok(handle) => {
                    if files.sent_as(friend, file, handle) {
                        report(inbound, Inbound::FileSent { to, file }, log);
                    }
                }
                Err(e) => {
                    log.warn(format_args!("connection {friend}: file send failed: {e}"));
                    files.sent(friend, file.attachment);
                    report(inbound, Inbound::FileSent { to, file }, log);
                }
            }
        }
        Control::RemoveFile(file) => {
            // Out of the prepares before the upload is deleted, under their lock: the reader
            // thread cannot start it after its `DeleteUpload`.
            prepare(port, files, log, |p, now| {
                let start = p.forget(file, now);
                port.drop_upload(&upload_name(file));
                start
            });
            remove(files, file, log);
        }
        Control::PrepareFile(file) => prepare(port, files, log, |p, now| p.add(file, now)),
        Control::DeleteRelay { file, relay } => {
            port.delete_relay(&relay_name(file), &label(file), &relay);
        }
        Control::ForgetRelay(file) => port.forget_relay(&relay_name(file)),
        Control::FetchRelay { file, relay } => fetch(port, files, file, &relay, inbound, log),
        // Routed to the local bot runtime before this point.
        Control::Close(_) | Control::Bot(_) => {}
    }
}

/// Runs `step` on the prepares ([`crate::files::Prepares`]) and starts the uploads it frees,
/// ahead of their first download, all under the prepares' lock. A refused one is only logged
/// (the first download makes it) and lets the next one start.
pub(super) fn prepare(
    port: &impl Port,
    files: &Files,
    log: Logger,
    step: impl FnOnce(&mut Prepares, u64) -> Vec<FileRef>,
) {
    files.with_prepares(|p, now| {
        let mut start = std::collections::VecDeque::from(step(p, now));
        while let Some(file) = start.pop_front() {
            let upload = upload_name(file);
            if let Err(e) = port.prepare_upload(&upload, &files.path(file)) {
                log.warn(format_args!("an attachment upload not started: {e}"));
                start.extend(p.ended(&upload, now));
            }
        }
    });
}

pub(super) fn remove(files: &Files, file: FileRef, log: Logger) {
    if let Err(e) = files.remove(file) {
        log.warn(format_args!("attachment not removed: {}", e.kind()));
    }
}

/// The name a relay-only file is offered under: its attachment id (a member's name never).
fn label(file: FileRef) -> String {
    file.attachment.to_b64()
}

/// Fetches a relay-only file the host now keeps, then moves it into the attachment folder
/// and reports it measured (or failed), from the fetch's own thread.
fn fetch(
    port: &impl Port,
    files: &Files,
    file: FileRef,
    relay: &RelayFile,
    inbound: &Sender<Inbound>,
    log: Logger,
) {
    let (dest, inbound) = (files.path(file), inbound.clone());
    let done = Box::new(move |got: Result<std::path::PathBuf, String>| {
        let measured = got.and_then(|p| take_in_path(&p, &dest).map_err(|e| e.kind().to_string()));
        let input = match measured {
            Ok((size, sha3_256)) => Inbound::FileReceived {
                file,
                size,
                sha3_256,
            },
            Err(why) => {
                log.warn(format_args!("a relay file to keep was not fetched: {why}"));
                Inbound::FileFailed {
                    file,
                    reason: UploadFailure::Transfer,
                }
            }
        };
        // Off the transport loops, so waiting for room in the engine's queue is fine.
        drop(inbound.send(input));
    });
    port.fetch_relay(relay, &files.fetch_dir(), done);
}
