//! The engine reads uploaded `.zbot` packages from attachment storage through this.

use zaun_community_engine::bot_policy::PackageFiles;
use zaun_community_engine::transport::FileRef;

use crate::files::Files;

/// Largest package read (specification §4.9: header, manifest and a 64 MiB component).
const PACKAGE_MAX: u64 = (64 << 20) + (1 << 20);

/// Reads an attachment's bytes for `bot.install` / `bot.update`.
#[derive(Debug)]
pub struct AttachmentPackages(pub Files);

impl PackageFiles for AttachmentPackages {
    fn read(&self, file: FileRef) -> Option<Vec<u8>> {
        let path = self.0.path(file);
        let len = std::fs::metadata(&path).ok()?.len();
        (len <= PACKAGE_MAX)
            .then(|| std::fs::read(&path).ok())
            .flatten()
    }
}
