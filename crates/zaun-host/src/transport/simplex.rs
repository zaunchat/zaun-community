//! `SimplexTransport`: the engine seam over `simplex_client::Client` (ADR-0003, ADR-0012).

use std::path::Path;

use simplex_client::types::model::SenderDescription;
use simplex_client::{ChatRef, Client, ClientBuilder, Request};
use zaun_community_engine::transport::{FileRef, RelayFile};
use zeroize::Zeroizing;

use super::{Port, ReceiveError, TransportError, TransportEvent, classify, wire};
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

    /// The names of the uploads the store on `store_dir` holds while no client runs on it;
    /// opening it checks the passphrase and that no client has it.
    ///
    /// # Errors
    /// [`TransportError`] when the store is open elsewhere or does not open.
    pub fn stored(
        store_dir: &Path,
        passphrase: &Passphrase,
    ) -> Result<Vec<String>, TransportError> {
        Client::builder(store_dir)
            .key_zeroizing(Zeroizing::new(passphrase.expose().to_owned()))
            .stored_uploads()
            .map_err(|e| describe(&e))
    }

    /// Forgets the uploads of `files` in the store on `store_dir` while no client runs on it
    /// (`zaun-host purge`): a relay-only file's adopted sender description and the host's own
    /// upload of a kept file leave the store, without starting the client (which would
    /// take in messages nobody serves) and without deleting anything from the servers.
    /// Returns how many the store held.
    ///
    /// # Errors
    /// [`TransportError`] when the store is open elsewhere or does not open.
    pub fn forget_stored(
        store_dir: &Path,
        passphrase: &Passphrase,
        files: &[FileRef],
        images: &[String],
    ) -> Result<usize, TransportError> {
        let names: Vec<String> = files
            .iter()
            .flat_map(|f| {
                [
                    crate::files::relay::relay_name(*f),
                    crate::files::upload_name(*f),
                ]
            })
            .chain(images.iter().cloned())
            .collect();
        Client::builder(store_dir)
            .key_zeroizing(Zeroizing::new(passphrase.expose().to_owned()))
            .release_stored_uploads(&names)
            .map(|released| released.len())
            .map_err(|e| describe(&e))
    }
}

impl SimplexTransport {
    /// Adopts a relay-only attachment's upload as `upload`, usable until its end (the client
    /// stops two hours before the expiry it is given, so it is given the end plus that).
    fn adopt(
        &self,
        upload: &str,
        file_name: &str,
        relay: &RelayFile,
    ) -> Result<(), TransportError> {
        let expires = relay.expires_at.saturating_add(ADOPT_MARGIN_MS) / 1000;
        self.client
            .adopt_upload(
                upload,
                SenderDescription::new(relay.sender.to_string()),
                file_name,
                relay.size,
                i64::try_from(expires).ok(),
            )
            .map_err(|e| describe(&e))
    }
}

/// The margin `simplex-client` keeps before an upload's expiry (`shared.rs` `MARGIN_MS`).
const ADOPT_MARGIN_MS: u64 = 2 * 3_600_000;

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

    fn reports_sent(&self) -> bool {
        true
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

    /// `AdoptUpload` keeps an adoption of the same description; `SendUploaded` then adds the
    /// friend a recipient. The client processes both in order.
    fn send_relay(
        &self,
        friend: i64,
        upload: &str,
        file_name: &str,
        relay: &RelayFile,
        caption: &str,
    ) -> Result<u64, TransportError> {
        self.adopt(upload, file_name, relay)?;
        self.client
            .send_uploaded(ChatRef::Direct(friend), upload, caption)
            .map(|handle| handle.0)
            .map_err(|e| describe(&e))
    }

    fn delete_relay(&self, upload: &str, file_name: &str, relay: &RelayFile) {
        // A refusal says only that there is nothing to delete; the servers drop it in time.
        if self.adopt(upload, file_name, relay).is_ok() {
            let _ = self.client.delete_upload(upload);
        } else {
            // An adoption from before (its server since taken off the list) still holds the
            // sender description: it leaves the store all the same.
            let _ = self.client.release_upload(upload);
        }
    }

    fn forget_relay(&self, upload: &str) {
        // An upload never adopted (nobody downloaded it) has nothing to forget.
        let _ = self.client.release_upload(upload);
    }

    fn fetch_relay(&self, relay: &RelayFile, work_dir: &Path, done: super::FetchDone) {
        super::relay_fetch::start(relay, work_dir, done);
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
#[path = "simplex_tests.rs"]
mod tests;
