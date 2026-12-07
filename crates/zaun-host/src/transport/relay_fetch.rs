//! Fetching a relay-only attachment the host now keeps (specification §8.5): the host adds
//! itself one recipient with the member's sender description (`FADD`) and downloads the file
//! as any reader does, on a thread of its own, so the transport loops never wait for it.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};

use simplex_client::xftp::description::FileDescription;
use simplex_client::xftp::{DownloadParams, add_recipients, download};
use zaun_community_engine::transport::RelayFile;

use super::FetchDone;
use crate::files::relay::max_encrypted;

/// Starts the fetch; `done` hears how it ended, also when no thread could start.
pub(super) fn start(relay: &RelayFile, work_dir: &Path, done: FetchDone) {
    let slot = Arc::new(Mutex::new(Some(done)));
    let theirs = Arc::clone(&slot);
    let (sender, max, work) = (
        relay.sender.clone(),
        max_encrypted(relay.size),
        work_dir.to_owned(),
    );
    let spawned = std::thread::Builder::new()
        .name("zaun-relay-fetch".into())
        .spawn(move || finish(&theirs, fetch(&sender, max, &work)));
    if spawned.is_err() {
        finish(&slot, Err("no thread for the fetch".into()));
    }
}

fn finish(slot: &Mutex<Option<FetchDone>>, result: Result<PathBuf, String>) {
    let done = slot.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(done) = done {
        done(result);
    }
}

/// One recipient added, then the file downloaded into `work`: its path.
fn fetch(sender: &str, max_size: u64, work: &Path) -> Result<PathBuf, String> {
    let fd = FileDescription::parse_valid(sender).map_err(|_| "unreadable description")?;
    let cancel = AtomicBool::new(false);
    let mut mine = add_recipients(&fd, 1, &cancel).map_err(|e| e.to_string())?;
    let description = mine.pop().ok_or("no recipient was added")?;
    std::fs::create_dir_all(work).map_err(|e| e.kind().to_string())?;
    let params = DownloadParams {
        description: &description,
        work_dir: work,
        dest_dir: work,
        max_size,
    };
    let got = download(&params, &cancel, &mut |_, _| {}).map_err(|e| e.to_string())?;
    Ok(got.path)
}
