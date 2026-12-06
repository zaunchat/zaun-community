//! Downloads the host is sending, and sends the client refused.

use std::collections::HashMap;

use zaun_community_engine::transport::FileRef;
use zaun_community_protocol::ids::AttachmentId;

use super::folder::{Files, lock};

impl Files {
    /// Remembers a download being sent.
    pub fn sending(&self, friend: i64, file: FileRef) {
        lock(&self.sending)
            .files
            .insert((friend, file.attachment), (file, None));
    }

    /// The client took the download to `friend` of `file` as send `handle`. `true` when the
    /// client refused that send already ([`Files::refused`] came first): the download ended.
    pub fn sent_as(&self, friend: i64, file: FileRef, handle: u64) -> bool {
        let mut s = lock(&self.sending);
        if let Some(at) = s.refused.iter().position(|h| *h == handle) {
            s.refused.remove(at);
            s.files.remove(&(friend, file.attachment));
            return true;
        }
        if let Some(entry) = s.files.get_mut(&(friend, file.attachment)) {
            entry.1 = Some(handle);
        }
        false
    }

    /// The client refused send `handle`: the download it carried ended without an offer, as
    /// `(friend, file)`. `None` when no download is known by that handle yet (it is kept for
    /// [`Files::sent_as`]) or it was a frame send.
    pub fn refused(&self, handle: u64) -> Option<(i64, FileRef)> {
        let mut s = lock(&self.sending);
        let key = s
            .files
            .iter()
            .find(|(_, (_, h))| *h == Some(handle))
            .map(|(k, _)| *k);
        let Some(key) = key else {
            if s.refused.len() >= EARLY_REFUSALS {
                s.refused.pop_front();
            }
            s.refused.push_back(handle);
            return None;
        };
        s.files.remove(&key).map(|(file, _)| (key.0, file))
    }

    /// The download to `friend` of attachment `id` ended (`None` if not one of ours).
    pub fn sent(&self, friend: i64, id: AttachmentId) -> Option<FileRef> {
        lock(&self.sending)
            .files
            .remove(&(friend, id))
            .map(|(f, _)| f)
    }
}

/// Refused send handles kept until the send they name is recorded (the client may refuse a
/// send before [`Files::sent_as`] runs); frame sends' refusals pass through here too.
const EARLY_REFUSALS: usize = 64;

/// Downloads being sent: `(friend, attachment)` → the file and the client's send handle, once
/// known; and refusals that came before their handle was recorded.
#[derive(Debug, Default)]
pub(super) struct Sending {
    pub(super) files: HashMap<(i64, AttachmentId), (FileRef, Option<u64>)>,
    pub(super) refused: std::collections::VecDeque<u64>,
}
