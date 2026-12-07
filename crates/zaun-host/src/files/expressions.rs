//! Custom emoji and sticker images on disk (specification §8.16): the engine's
//! [`ExpressionStore`] as files `<simplex dir>/zaun-expressions/<community b64>/<sha3 b64>`,
//! named by ids and hashes only, folders mode 0700 and files 0600. Under the SimpleX folder,
//! so `simplex-client` could send one as a file. A file is written aside and renamed into
//! place, so a reader never sees half an image.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use zaun_community_engine::expression_store::ExpressionStore;
use zaun_community_protocol::b64;
use zaun_community_protocol::ids::CommunityId;

/// The folder name under the SimpleX store.
pub const EXPRESSIONS: &str = "zaun-expressions";

/// The name a big image's upload goes under in `simplex-client` (§8.16): one upload, a
/// recipient per member who fetches it, made again when the servers are about to expire it.
/// Derived from ids and the hash only, so a restarted host finds the same upload.
#[must_use]
pub fn image_upload_name(c: CommunityId, sha3: &[u8; 32]) -> String {
    format!("zaun-image/{}/{}", c.to_b64(), b64::encode(sha3))
}

impl super::Files {
    /// Where image `sha3` of `c` is (beside the attachment folder, under the SimpleX folder,
    /// from which `simplex-client` sends files).
    #[must_use]
    pub fn image_path(&self, c: CommunityId, sha3: &[u8; 32]) -> PathBuf {
        let simplex = self.dir.parent().unwrap_or(&self.dir);
        ExpressionFiles::new(simplex).path(c, sha3)
    }
}

/// The image folder of one data directory.
#[derive(Debug, Clone)]
pub struct ExpressionFiles {
    dir: PathBuf,
}

impl ExpressionFiles {
    /// The image folder under `simplex_dir`.
    #[must_use]
    pub fn new(simplex_dir: &Path) -> Self {
        Self {
            dir: simplex_dir.join(EXPRESSIONS),
        }
    }

    fn folder(&self, c: CommunityId) -> PathBuf {
        self.dir.join(c.to_b64())
    }

    pub(super) fn path(&self, c: CommunityId, sha3: &[u8; 32]) -> PathBuf {
        self.folder(c).join(b64::encode(sha3))
    }
}

fn private_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

fn private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

impl ExpressionStore for ExpressionFiles {
    fn put(&self, c: CommunityId, sha3: &[u8; 32], bytes: &[u8]) -> io::Result<()> {
        let to = self.path(c, sha3);
        if fs::metadata(&to).is_ok_and(|m| m.len() == bytes.len() as u64) {
            return Ok(());
        }
        private_dir(&self.folder(c))?;
        let aside = to.with_extension("part");
        let mut file = private_file(&aside)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&aside, &to)
    }

    fn read(
        &self,
        c: CommunityId,
        sha3: &[u8; 32],
        offset: u64,
        max: usize,
    ) -> io::Result<Option<Vec<u8>>> {
        let mut file = match File::open(self.path(c, sha3)) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        file.seek(SeekFrom::Start(offset))?;
        let mut out = Vec::new();
        file.take(max as u64).read_to_end(&mut out)?;
        Ok(Some(out))
    }

    fn remove(&self, c: CommunityId, sha3: &[u8; 32]) -> io::Result<()> {
        match fs::remove_file(self.path(c, sha3)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            Ok(()) | Err(_) => Ok(()),
        }
    }

    fn list(&self, c: CommunityId) -> io::Result<Vec<[u8; 32]>> {
        let entries = match fs::read_dir(self.folder(c)) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut out = Vec::new();
        for entry in entries {
            let name = entry?.file_name();
            if let Some(hash) = name.to_str().and_then(|n| b64::decode_array(n).ok()) {
                out.push(hash);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_are_private_files_named_by_hash_and_read_in_pieces() {
        let dir = tempfile::tempdir().unwrap();
        let store = ExpressionFiles::new(dir.path());
        let c = CommunityId::from_bytes([1; 32]);
        let hash = [7u8; 32];
        store.put(c, &hash, b"0123456789").unwrap();
        assert_eq!(store.read(c, &hash, 4, 3).unwrap().unwrap(), b"456");
        assert_eq!(store.list(c).unwrap(), vec![hash]);
        let path = store.path(c, &hash);
        assert!(path.ends_with(format!("{}/{}", c.to_b64(), b64::encode(&hash))));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
            let folder = fs::metadata(path.parent().unwrap()).unwrap();
            assert_eq!(folder.permissions().mode() & 0o777, 0o700);
        }
        store.remove(c, &hash).unwrap();
        store.remove(c, &hash).unwrap();
        assert_eq!(store.read(c, &hash, 0, 10).unwrap(), None);
    }
}
