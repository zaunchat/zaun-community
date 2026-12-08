//! [`DevPort`]: the transport of a dev session. Members are in-process: what the engine sends
//! a friend goes to the session's channel, and nothing reaches a relay or a file server.

use std::path::Path;
use std::sync::{Mutex, PoisonError};

use crossbeam_channel::Sender;
use zaun_community_engine::transport::RelayFile;

use crate::transport::{FetchDone, Port, ReceiveError, TransportError, TransportEvent, UploadEnd};

/// What the engine sent a dev member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortOut {
    /// A frame message to `friend`.
    Frame(i64, String),
    /// A file to `friend`: its caption and where the host keeps it.
    File(i64, String, std::path::PathBuf),
}

/// The in-process port.
#[derive(Debug)]
pub struct DevPort {
    /// Where sends go.
    pub out: Sender<PortOut>,
    /// The transport's own events (uploads end at once: there is no file server); taken
    /// at the end, so the reader's input ends with the members'.
    pub events: Mutex<Option<Sender<TransportEvent>>>,
    /// The members' friend ids.
    pub friends: Vec<i64>,
}

impl DevPort {
    /// Lets go of the transport's events, so the reader ends once the members are gone.
    pub fn close(&self) {
        drop(
            self.events
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        );
    }

    fn event(&self, e: TransportEvent) {
        let g = self.events.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(tx) = g.as_ref() {
            drop(tx.send(e));
        }
    }

    fn put(&self, out: PortOut) -> Result<(), TransportError> {
        self.out
            .send(out)
            .map_err(|_| TransportError("the dev session ended".into()))
    }
}

impl Port for DevPort {
    fn accept(&self, _request: i64) -> Result<(), TransportError> {
        Ok(())
    }
    fn reject(&self, _request: i64) -> Result<(), TransportError> {
        Ok(())
    }
    fn send(&self, friend: i64, frame: &str) -> Result<u64, TransportError> {
        self.put(PortOut::Frame(friend, frame.to_owned()))?;
        Ok(0)
    }
    fn remove(&self, friend: i64) -> Result<(), TransportError> {
        self.event(TransportEvent::Closed(friend));
        Ok(())
    }
    fn connections(&self) -> usize {
        self.friends.len()
    }
    fn ready_friends(&self) -> Vec<(i64, bool)> {
        Vec::new()
    }
    fn receive_file(&self, _friend: i64, _item: i64) -> Result<(), ReceiveError> {
        Err(ReceiveError::Failed(TransportError(
            "dev members send no files".into(),
        )))
    }
    fn send_file(
        &self,
        friend: i64,
        _upload: &str,
        path: &Path,
        caption: &str,
    ) -> Result<u64, TransportError> {
        self.put(PortOut::File(friend, caption.to_owned(), path.to_owned()))?;
        let ended = TransportEvent::FileSendEnded {
            friend,
            caption: caption.to_owned(),
        };
        self.event(ended);
        Ok(friend.unsigned_abs())
    }
    fn prepare_upload(&self, upload: &str, _path: &Path) -> Result<(), TransportError> {
        let up = TransportEvent::UploadEnded {
            name: upload.to_owned(),
            end: UploadEnd::Up,
        };
        self.event(up);
        Ok(())
    }
    fn drop_upload(&self, _upload: &str) {}
    fn send_relay(
        &self,
        _friend: i64,
        _upload: &str,
        _file_name: &str,
        _relay: &RelayFile,
        _caption: &str,
    ) -> Result<u64, TransportError> {
        Err(TransportError("no file servers in dev mode".into()))
    }
    fn delete_relay(&self, _upload: &str, _file_name: &str, _relay: &RelayFile) {}
    fn forget_relay(&self, _upload: &str) {}
    fn fetch_relay(&self, _relay: &RelayFile, _work_dir: &Path, done: FetchDone) {
        done(Err("no file servers in dev mode".into()));
    }
}
