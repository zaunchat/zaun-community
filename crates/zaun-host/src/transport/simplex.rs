//! `SimplexTransport`: the engine seam over `simplex_client::Client` (ADR-0003, ADR-0012).

use std::path::Path;

use simplex_client::{
    ChatMessage, ChatRef, Client, ClientBuilder, Event, FileState, MessageBody, Request,
    SendStatus, types,
};
use zeroize::Zeroizing;

use super::{Port, ReceiveError, TransportError, TransportEvent, UploadEnd, wire};
use crate::keys::passphrase::Passphrase;
use crate::log::{Logger, SimplexLogSink};

/// The host's SimpleX client: its own store, its own address.
#[derive(Debug, Clone)]
pub struct SimplexTransport {
    client: Client,
}

/// Describes a `simplex_client::Error` without its free-text detail.
fn describe(e: &simplex_client::Error) -> TransportError {
    TransportError(match e {
        simplex_client::Error::Failed { request, code, .. } => format!("{request:?}: {code}"),
        simplex_client::Error::Closed => "the SimpleX client is closed".to_owned(),
        simplex_client::Error::Timeout => "the SimpleX client did not answer in time".to_owned(),
        simplex_client::Error::Store(s) => format!("the SimpleX store did not open: {s}"),
        simplex_client::Error::Io(io) => format!("SimpleX client I/O: {}", io.kind()),
        simplex_client::Error::Locked(_) => "another SimpleX client has this store open".to_owned(),
    })
}

/// `simplex-client`'s words when a file description names a server its list does not hold
/// (`engine/files/receive.rs`, `begin_download`); the request has no code of its own for it.
const SERVER_NOT_APPROVED: &str = "file server not approved";

/// A refused `ReceiveFile`: an unknown server is told apart, the rest described.
fn receive_error(e: &simplex_client::Error) -> ReceiveError {
    match e {
        simplex_client::Error::Failed { detail, .. } if detail == SERVER_NOT_APPROVED => {
            ReceiveError::UnknownServer
        }
        _ => ReceiveError::Failed(describe(e)),
    }
}

impl SimplexTransport {
    /// The client the host needs on `store_dir`: Zaun frames taken as application data,
    /// roster changes as deltas, received plain texts not kept, the passphrase handed over in
    /// a buffer the client wipes once the store is open, and the client's log lines in the
    /// host's log. Relays are the caller's to add.
    pub fn builder(
        store_dir: &Path,
        name: &str,
        passphrase: &Passphrase,
        logger: Logger,
    ) -> ClientBuilder {
        Client::builder(store_dir)
            .name(name)
            .key_zeroizing(Zeroizing::new(passphrase.expose().to_owned()))
            .data_tag(wire::DATA_TAG)
            .roster_deltas(true)
            // The host ignores plain texts sent to its address (`classify`), so it keeps none
            // of them either; those an older host kept are deleted at start (threat model I1).
            .keep_received_texts(false)
            .log(SimplexLogSink::new(logger))
    }

    /// The transport over a client started from [`SimplexTransport::builder`] (for a test,
    /// one on `simplex-client`'s in-memory server).
    ///
    /// # Errors
    /// [`TransportError`] when the client did not start.
    pub fn started(client: simplex_client::Result<Client>) -> Result<Self, TransportError> {
        client
            .map(|client| Self { client })
            .map_err(|e| describe(&e))
    }

    /// The host's long-lived SimpleX address, made on first use. Members and owners connect
    /// to it. It is not a secret, but the host never logs it.
    ///
    /// # Errors
    /// [`TransportError`] when no relay answers in time.
    pub fn address(&self) -> Result<String, TransportError> {
        self.client.create_address().map_err(|e| describe(&e))
    }

    /// The client's events as [`TransportEvent`]s; ends when the client closes.
    pub fn events(&self) -> impl Iterator<Item = TransportEvent> + Send + 'static {
        self.client.events().map(classify)
    }

    /// Stops the client: the network closes and the store is saved; `events()` ends.
    pub fn close(&self) {
        self.client.close();
    }
}

/// Maps one client event onto the seam: Zaun frames from a friend only, never texts.
#[must_use]
pub fn classify(event: Event) -> TransportEvent {
    match event {
        Event::Request(r) => TransportEvent::Request(r.id()),
        Event::FriendAdd(f) => TransportEvent::Opened(f.id(), f.info().pq),
        Event::FriendUpdate(f) => TransportEvent::Changed(f.id(), f.info().pq),
        Event::FriendRemove(f) => TransportEvent::Closed(f.id()),
        Event::Data {
            chat: ChatRef::Direct(id),
            member: None,
            tag,
            json,
        } => wire::frame(&tag, &json).map_or(TransportEvent::Ignored, |frame| {
            TransportEvent::Frame(id, frame.to_owned())
        }),
        Event::SendStatus { handle, status, .. } => match status {
            SendStatus::Refused { code, .. } => TransportEvent::Refused {
                handle: handle.0,
                code: code.to_string(),
            },
            SendStatus::Failed { .. } => {
                TransportEvent::Failed(format!("send {}: not delivered", handle.0))
            }
            SendStatus::Queued { .. } | SendStatus::Sent => TransportEvent::Ignored,
        },
        Event::Message(m) => offered(m.info()),
        Event::MessageUpdate(m) => file_update(m.info()),
        Event::Offline(offline) => TransportEvent::Offline(offline),
        Event::Raw(types::Event::Failed { request, code, .. }) => {
            TransportEvent::Failed(format!("{request:?}: {code}"))
        }
        Event::Raw(types::Event::Exited { .. }) => TransportEvent::Exited,
        // The downloads waiting for a failed upload fail on their own, which ends their sends.
        Event::Raw(types::Event::Upload { name, state }) => TransportEvent::UploadEnded {
            name,
            end: match state {
                types::model::UploadState::Ready { .. } => UploadEnd::Up,
                types::model::UploadState::Failed { detail } => UploadEnd::Failed(detail),
                types::model::UploadState::Deleted => UploadEnd::Deleted,
            },
        },
        _ => TransportEvent::Ignored,
    }
}

/// The friend and file of a direct-chat file message.
fn direct_file(info: &ChatMessage) -> Option<(i64, &simplex_client::Media)> {
    let ChatRef::Direct(friend) = info.chat else {
        return None;
    };
    match &info.body {
        MessageBody::File(media) => Some((friend, media)),
        _ => None,
    }
}

/// A friend's new file message, while it is still offered.
fn offered(info: &ChatMessage) -> TransportEvent {
    match direct_file(info) {
        Some((friend, media)) if !info.mine() && media.state == FileState::Offered => {
            TransportEvent::FileOffered {
                friend,
                item: info.id,
                caption: media.caption.clone(),
                size: media.size,
            }
        }
        _ => TransportEvent::Ignored,
    }
}

/// A file message that changed: a receive or a send ended.
fn file_update(info: &ChatMessage) -> TransportEvent {
    let Some((friend, media)) = direct_file(info) else {
        return TransportEvent::Ignored;
    };
    let item = info.id;
    match (&media.state, info.mine()) {
        (FileState::Sent | FileState::Failed | FileState::Cancelled, true) => {
            TransportEvent::FileSendEnded {
                friend,
                caption: media.caption.clone(),
            }
        }
        (FileState::Received(path), false) => TransportEvent::FileArrived {
            friend,
            item,
            path: path.clone(),
        },
        (FileState::Failed | FileState::Cancelled, false) => {
            TransportEvent::FileFailed { friend, item }
        }
        _ => TransportEvent::Ignored,
    }
}

impl Port for SimplexTransport {
    fn accept(&self, request: i64) -> Result<(), TransportError> {
        self.client.accept(request).map_err(|e| describe(&e))
    }

    fn reject(&self, request: i64) -> Result<(), TransportError> {
        self.client.reject(request).map_err(|e| describe(&e))
    }

    fn send(&self, friend: i64, frame: &str) -> Result<u64, TransportError> {
        wire::send_frame(&self.client, friend, frame)
            .map(|handle| handle.0)
            .map_err(|e| describe(&e))
    }

    fn send_many(&self, friend: i64, frames: &[String]) -> Result<u64, TransportError> {
        wire::send_frames(&self.client, friend, frames)
            .map(|handle| handle.0)
            .map_err(|e| describe(&e))
    }

    fn remove(&self, friend: i64) -> Result<(), TransportError> {
        self.client.remove_friend(friend).map_err(|e| describe(&e))
    }

    fn connections(&self) -> usize {
        self.client.friends().len()
    }

    fn receive_file(&self, friend: i64, item: i64) -> Result<(), ReceiveError> {
        self.client
            .request(Request::ReceiveFile {
                chat: ChatRef::Direct(friend),
                item,
            })
            .map_err(|e| receive_error(&e))
    }

    /// `UploadFile` keeps an upload still usable and makes one that is missing, failed or
    /// about to expire; `SendUploaded` then waits for it if it is still going up.
    fn send_file(
        &self,
        friend: i64,
        upload: &str,
        path: &Path,
        caption: &str,
    ) -> Result<u64, TransportError> {
        self.client
            .upload_file(upload, path)
            .map_err(|e| describe(&e))?;
        self.client
            .send_uploaded(ChatRef::Direct(friend), upload, caption)
            .map(|handle| handle.0)
            .map_err(|e| describe(&e))
    }

    fn prepare_upload(&self, upload: &str, path: &Path) -> Result<(), TransportError> {
        self.client
            .request(Request::UploadFile {
                name: upload.to_owned(),
                path: path.to_owned(),
            })
            .map_err(|e| describe(&e))
    }

    fn drop_upload(&self, upload: &str) {
        // A file nobody downloaded has no upload; the refusal says only that.
        let _ = self.client.request(Request::DeleteUpload {
            name: upload.to_owned(),
        });
    }

    fn ready_friends(&self) -> Vec<(i64, bool)> {
        let friends = self.client.friends();
        friends
            .iter()
            .filter(|f| f.ready())
            .map(|f| (f.id(), f.info().pq))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed(detail: &str) -> simplex_client::Error {
        simplex_client::Error::Failed {
            request: simplex_client::RequestKind::SendFile,
            code: simplex_client::ErrorCode::RequestFailed,
            detail: detail.to_owned(),
        }
    }

    #[test]
    fn an_unapproved_file_server_is_told_apart_from_other_refusals() {
        assert_eq!(
            receive_error(&failed("file server not approved")),
            ReceiveError::UnknownServer
        );
        assert!(matches!(
            receive_error(&failed("too many files in transfer")),
            ReceiveError::Failed(_)
        ));
        assert!(matches!(
            receive_error(&simplex_client::Error::Closed),
            ReceiveError::Failed(_)
        ));
    }
}
