//! Uploads the host starts before anyone downloads ([`Control::PrepareFile`]).
//!
//! # Why
//!
//! An attachment reaches a reader as an ordinary SimpleX file: `simplex-client` puts it on the
//! XFTP servers once as the upload [`upload_name`](super::upload_name) and gives each download
//! its own recipient (`UploadFile`, then `SendUploaded`, which takes a spare recipient or adds
//! more with `FADD`; the bytes never go up twice while the upload is usable). Until now that
//! one upload started with the first `attachment.download`, so the first reader of every file
//! waited for the whole upload (tens of seconds for 20 MB over the public servers), and the
//! readers who opened it meanwhile waited with them. A posted file is opened at once (pictures
//! show inline), so the upload now starts when a message carries it.
//!
//! # Bounds
//!
//! `simplex-client` runs at most 16 transfers (receives of members' uploads included) on two
//! worker threads, and refuses more. Preparing must not take those from members' uploads or
//! from downloads, so at most [`RUNNING`] prepare runs at once; the rest wait here, at most
//! [`QUEUED`] (the oldest is dropped first). A prepare whose end the client never reports (a
//! refused request names no upload) stops counting after [`STALE_MS`]. A dropped prepare costs
//! nothing but speed: the first download makes the upload as before. Nothing here is persisted;
//! after a restart the first download makes any upload that is missing.
//!
//! # Security
//!
//! A prepared upload is the upload the first download would have made, under the same name
//! and with the same keys. What changes is when, and that a file nobody opens is uploaded too:
//! the file servers receive the host's ciphertext copy of every posted file at post time (they
//! already held the member's own upload of it), and see the host's address upload it then
//! rather than at the first download. The bound is one upload per posted attachment, so at
//! most the community's byte quota (`community_bytes`), kept on the servers until they expire
//! it (48 h by default) or the host deletes it.
//!
//! The client keeps the sender's keys and the spare recipient descriptions in its own sealed
//! store; no description leaves the host until a download sends it. Each download gets a
//! recipient of its own (a fresh key pair added to every chunk), so no member ever holds
//! another member's credentials, and a description is never given twice. Every
//! `attachment.download` still runs the engine's checks (channel visibility, read permission,
//! the message still readable, the member's download and the host's transfer limits) before
//! anything is sent. Removing the attachment (its message deleted or purged, its channel
//! deleted, an unattached row expired) takes the upload off the servers
//! ([`Control::RemoveFile`] → `DeleteUpload`) and drops a waiting prepare, under the same lock
//! that starts prepares, so one never starts after its `DeleteUpload`. Message edits never
//! change a message's files. What a member already received stays fetchable until the
//! servers expire it, as before.
//!
//! [`Control::PrepareFile`]: zaun_community_engine::transport::Control::PrepareFile
//! [`Control::RemoveFile`]: zaun_community_engine::transport::Control::RemoveFile

use std::collections::{HashMap, VecDeque};

use zaun_community_engine::transport::FileRef;

use super::upload_name;

/// Prepares running at once. `simplex-client` has two transfer threads; one stays free for
/// members' uploads, `FADD`s and the downloads' own uploads, which must not wait behind a
/// whole prepare.
pub const RUNNING: usize = 1;
/// Prepares waiting to run; the oldest is dropped past this.
pub const QUEUED: usize = 64;
/// A running prepare not reported back after this long (ms) stops counting.
pub const STALE_MS: u64 = 5 * 60_000;

/// The prepares running and waiting.
#[derive(Debug, Default)]
pub struct Prepares {
    /// Upload name → the file and when its prepare started (ms since the epoch).
    running: HashMap<String, (FileRef, u64)>,
    waiting: VecDeque<FileRef>,
}

impl Prepares {
    /// Queues `file`; returns the files to start now (at most one).
    pub fn add(&mut self, file: FileRef, now: u64) -> Vec<FileRef> {
        let name = upload_name(file);
        if self.running.contains_key(&name) || self.waiting.contains(&file) {
            return Vec::new();
        }
        if self.waiting.len() >= QUEUED {
            self.waiting.pop_front();
        }
        self.waiting.push_back(file);
        self.next(now)
    }

    /// The upload `name` ended (up, failed or deleted): returns the files to start now.
    pub fn ended(&mut self, name: &str, now: u64) -> Vec<FileRef> {
        self.running.remove(name);
        self.next(now)
    }

    /// `file` is gone: it is not prepared, and stops counting if it runs.
    pub fn forget(&mut self, file: FileRef, now: u64) -> Vec<FileRef> {
        self.waiting.retain(|f| *f != file);
        self.running.remove(&upload_name(file));
        self.next(now)
    }

    /// Starts waiting files while fewer than [`RUNNING`] run.
    fn next(&mut self, now: u64) -> Vec<FileRef> {
        self.running
            .retain(|_, (_, started)| now.saturating_sub(*started) < STALE_MS);
        let mut start = Vec::new();
        while self.running.len() < RUNNING {
            let Some(file) = self.waiting.pop_front() else {
                break;
            };
            self.running.insert(upload_name(file), (file, now));
            start.push(file);
        }
        start
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zaun_community_protocol::ids::{AttachmentId, CommunityId};

    fn file(n: u8) -> FileRef {
        FileRef {
            community: CommunityId::from_bytes([1; 32]),
            attachment: AttachmentId::from_bytes([n; 16]),
        }
    }

    #[test]
    fn one_runs_at_a_time_and_the_next_starts_when_it_ends() {
        let mut p = Prepares::default();
        let t = 1_000_000;
        assert_eq!(p.add(file(1), t), [file(1)]);
        assert!(p.add(file(2), t).is_empty());
        // The same file twice is one prepare.
        assert!(p.add(file(2), t).is_empty());
        assert!(p.add(file(1), t).is_empty());
        // An upload the host did not prepare ending changes nothing.
        assert!(p.ended("zaun/other", t).is_empty());
        assert_eq!(p.ended(&upload_name(file(1)), t), [file(2)]);
        assert!(p.ended(&upload_name(file(2)), t).is_empty());
    }

    #[test]
    fn a_removed_file_is_not_prepared_and_frees_its_place() {
        let mut p = Prepares::default();
        let t = 1_000_000;
        p.add(file(1), t);
        p.add(file(2), t);
        p.add(file(3), t);
        assert!(p.forget(file(2), t).is_empty());
        assert_eq!(p.forget(file(1), t), [file(3)]);
    }

    #[test]
    fn the_queue_is_bounded_and_a_prepare_never_reported_back_stops_counting() {
        let mut p = Prepares::default();
        let t = 1_000_000;
        p.add(file(0), t);
        for n in 1..=u8::try_from(QUEUED + 1).unwrap() {
            assert!(p.add(file(n), t).is_empty());
        }
        assert_eq!(p.waiting.len(), QUEUED);
        // The oldest waiting (1) was dropped; once the running one goes stale, 2 starts.
        assert!(p.ended("zaun/none", t + STALE_MS - 1).is_empty());
        assert_eq!(p.ended("zaun/none", t + STALE_MS), [file(2)]);
    }
}
