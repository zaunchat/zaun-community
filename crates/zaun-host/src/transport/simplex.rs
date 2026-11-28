//! `SimplexTransport`: the engine seam over `simplex_client::Client` (ADR-0003, ADR-0012).

use std::path::Path;

use simplex_client::{ChatRef, Client, ClientBuilder, Event, SendStatus, types};
use zeroize::Zeroizing;

use super::{Port, TransportError, TransportEvent, wire};
use crate::log::{Logger, SimplexLogSink};
use crate::passphrase::Passphrase;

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

impl SimplexTransport {
    /// The client the host needs on `store_dir`: Zaun frames taken as application data,
    /// roster changes as deltas, the passphrase handed over in a buffer the client wipes once
    /// the store is open, and the client's log lines in the host's log. Relays are the
    /// caller's to add.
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
            SendStatus::Refused { code, .. } => {
                TransportEvent::Failed(format!("send {}: refused with {code}", handle.0))
            }
            SendStatus::Failed { .. } => {
                TransportEvent::Failed(format!("send {}: not delivered", handle.0))
            }
            SendStatus::Queued { .. } | SendStatus::Sent => TransportEvent::Ignored,
        },
        Event::Offline(offline) => TransportEvent::Offline(offline),
        Event::Raw(types::Event::Failed { request, code, .. }) => {
            TransportEvent::Failed(format!("{request:?}: {code}"))
        }
        Event::Raw(types::Event::Exited { .. }) => TransportEvent::Exited,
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

    fn remove(&self, friend: i64) -> Result<(), TransportError> {
        self.client.remove_friend(friend).map_err(|e| describe(&e))
    }

    fn connections(&self) -> usize {
        self.client.friends().len()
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
