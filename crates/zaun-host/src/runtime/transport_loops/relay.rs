//! Relay-only attachments on the transport loops: the name they are offered under, and a
//! fetch of one the host now keeps.

use crossbeam_channel::Sender;
use zaun_community_engine::transport::{FileRef, Inbound, RelayFile};
use zaun_community_protocol::command::object::UploadFailure;

use crate::files::{Files, take_in_path};
use crate::log::Logger;
use crate::transport::Port;

/// The name a relay-only file is offered under: its attachment id (a member's name never).
pub(super) fn label(file: FileRef) -> String {
    file.attachment.to_b64()
}

/// Fetches a relay-only file the host now keeps, then moves it into the attachment folder
/// and reports it measured (or failed), from the fetch's own thread.
pub(super) fn fetch(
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
