//! Test doubles for the runtime: a recording port and a scripted engine.

use crossbeam_channel::Sender;
use zaun_community_engine::transport::{Control, Effects, Inbound, Outbound, TransportRef};

use super::Core;
use crate::transport::{Port, TransportError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    Accept(i64),
    Reject(i64),
    Send(i64, String),
    Remove(i64),
    Receive(i64, i64),
    /// Friend, upload name, path, caption.
    SendFile(i64, String, std::path::PathBuf, String),
    DropUpload(String),
    /// Upload name, path.
    PrepareUpload(String, std::path::PathBuf),
}

pub struct FakePort {
    pub calls: Sender<Call>,
    pub connections: usize,
    pub friends: Vec<(i64, bool)>,
    /// What `receive_file` answers after recording the call (`None`: it starts).
    pub refuse_files: Option<crate::transport::ReceiveError>,
}

impl Port for FakePort {
    fn accept(&self, request: i64) -> Result<(), TransportError> {
        self.calls.send(Call::Accept(request)).unwrap();
        Ok(())
    }
    fn reject(&self, request: i64) -> Result<(), TransportError> {
        self.calls.send(Call::Reject(request)).unwrap();
        Ok(())
    }
    fn send(&self, friend: i64, frame: &str) -> Result<u64, TransportError> {
        self.calls
            .send(Call::Send(friend, frame.to_owned()))
            .unwrap();
        Ok(0)
    }
    fn remove(&self, friend: i64) -> Result<(), TransportError> {
        self.calls.send(Call::Remove(friend)).unwrap();
        Ok(())
    }
    fn connections(&self) -> usize {
        self.connections
    }
    fn ready_friends(&self) -> Vec<(i64, bool)> {
        self.friends.clone()
    }
    fn receive_file(&self, friend: i64, item: i64) -> Result<(), crate::transport::ReceiveError> {
        self.calls.send(Call::Receive(friend, item)).unwrap();
        self.refuse_files.clone().map_or(Ok(()), Err)
    }
    fn send_file(
        &self,
        friend: i64,
        upload: &str,
        path: &std::path::Path,
        caption: &str,
    ) -> Result<u64, TransportError> {
        let call = Call::SendFile(
            friend,
            upload.to_owned(),
            path.to_owned(),
            caption.to_owned(),
        );
        self.calls.send(call).unwrap();
        Ok(friend.unsigned_abs())
    }
    fn prepare_upload(&self, upload: &str, path: &std::path::Path) -> Result<(), TransportError> {
        let call = Call::PrepareUpload(upload.to_owned(), path.to_owned());
        self.calls.send(call).unwrap();
        Ok(())
    }
    fn drop_upload(&self, upload: &str) {
        self.calls
            .send(Call::DropUpload(upload.to_owned()))
            .unwrap();
    }
}

/// Echoes texts back as `re:<text>`, closes on `bye`, writes to `abc` on `bad`, ticks once at
/// `deadline` with a `tick` text to connection 7, and reports every input.
pub struct FakeCore {
    pub seen: Sender<Inbound>,
    pub deadline: Option<u64>,
}

impl Core for FakeCore {
    fn handle(&mut self, input: Inbound) -> Effects {
        self.seen.send(input.clone()).unwrap();
        let mut out = Effects::default();
        if let Inbound::Text(to, text) = input {
            let target = if text == "bad" {
                TransportRef("abc".into())
            } else {
                to.clone()
            };
            out.send.push(Outbound {
                to: target,
                text: format!("re:{text}"),
            });
            if text == "bye" {
                out.control.push(Control::Close(to));
            }
        }
        out
    }
    fn tick(&mut self) -> Effects {
        let mut out = Effects::default();
        if self.deadline.take().is_some() {
            let to = TransportRef("7".into());
            out.send.push(Outbound {
                to,
                text: "tick".into(),
            });
        }
        out
    }
    fn next_deadline_ms(&self) -> Option<u64> {
        self.deadline
    }
}
