//! The attachment folder as an export's source and an import's sink (ADR-0013). An import
//! writes each file into a private staging folder first and moves them in only when the
//! engine is about to commit; [`FileSink::discard`] removes everything it wrote.

use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use zaun_community_engine::export::{FileSink, FileSource};
use zaun_community_engine::transport::FileRef;

use super::FOLDER;

/// The attachment folder of one data directory.
#[derive(Debug)]
pub struct Store {
    dir: PathBuf,
    staging: Option<PathBuf>,
    current: Option<BufWriter<File>>,
    staged: Vec<(PathBuf, PathBuf)>,
    placed: Vec<PathBuf>,
}

fn private_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

impl Store {
    /// The attachment folder under `simplex_dir` (as [`super::Files`] uses it).
    #[must_use]
    pub fn new(simplex_dir: &Path) -> Self {
        Self {
            dir: simplex_dir.join(FOLDER),
            staging: None,
            current: None,
            staged: Vec::new(),
            placed: Vec::new(),
        }
    }

    fn path(&self, file: FileRef) -> PathBuf {
        self.dir.join(file.relative_path())
    }

    fn staging(&mut self) -> io::Result<PathBuf> {
        if let Some(s) = &self.staging {
            return Ok(s.clone());
        }
        let mut tag = [0u8; 8];
        getrandom::fill(&mut tag).map_err(|_| io::Error::other("random number generator"))?;
        let name: String = tag.iter().map(|b| format!("{b:02x}")).collect();
        let s = self.dir.join(format!(".import-{name}"));
        private_dir(&s)?;
        self.staging = Some(s.clone());
        Ok(s)
    }

    fn close_current(&mut self) -> io::Result<()> {
        if let Some(mut w) = self.current.take() {
            w.flush()?;
            w.get_ref().sync_all()?;
        }
        Ok(())
    }
}

impl FileSource for Store {
    fn size(&mut self, file: FileRef) -> io::Result<Option<u64>> {
        match fs::metadata(self.path(file)) {
            Ok(m) if m.is_file() => Ok(Some(m.len())),
            Ok(_) => Ok(None),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn open(&mut self, file: FileRef) -> io::Result<Box<dyn Read + '_>> {
        Ok(Box::new(io::BufReader::new(File::open(self.path(file))?)))
    }
}

impl FileSink for Store {
    fn create(&mut self, file: FileRef) -> io::Result<()> {
        self.close_current()?;
        let staging = self.staging()?;
        let at = staging.join(self.staged.len().to_string());
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        self.current = Some(BufWriter::new(options.open(&at)?));
        self.staged.push((at, self.path(file)));
        Ok(())
    }

    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        self.current
            .as_mut()
            .ok_or_else(|| io::Error::other("no file is being written"))?
            .write_all(data)
    }

    fn commit(&mut self) -> io::Result<()> {
        self.close_current()?;
        for (from, to) in std::mem::take(&mut self.staged) {
            if let Some(parent) = to.parent() {
                private_dir(parent)?;
            }
            if to.exists() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "an attachment file is already there",
                ));
            }
            fs::rename(&from, &to)?;
            self.placed.push(to);
        }
        if let Some(s) = self.staging.take() {
            let _ = fs::remove_dir(&s);
        }
        Ok(())
    }

    fn discard(&mut self) {
        self.current = None;
        for (from, _) in self.staged.drain(..) {
            let _ = fs::remove_file(from);
        }
        for to in self.placed.drain(..) {
            let _ = fs::remove_file(to);
        }
        if let Some(s) = self.staging.take() {
            let _ = fs::remove_dir_all(s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zaun_community_protocol::ids::{AttachmentId, CommunityId};

    fn file(n: u8) -> FileRef {
        FileRef {
            community: CommunityId::from_bytes([7; 32]),
            attachment: AttachmentId::from_bytes([n; 16]),
        }
    }

    #[test]
    fn staged_files_appear_only_on_commit_and_discard_removes_them() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::new(dir.path());
        s.create(file(1)).unwrap();
        s.write(b"one").unwrap();
        s.create(file(2)).unwrap();
        s.write(b"two").unwrap();
        assert_eq!(s.size(file(1)).unwrap(), None, "not in place before commit");
        s.commit().unwrap();
        assert_eq!(s.size(file(1)).unwrap(), Some(3));
        let mut got = Vec::new();
        s.open(file(2)).unwrap().read_to_end(&mut got).unwrap();
        assert_eq!(got, b"two");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(s.path(file(1))).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let leftovers: Vec<_> = fs::read_dir(dir.path().join(FOLDER))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().starts_with(".import-"))
            .collect();
        assert!(leftovers.is_empty());
        s.discard();
        assert_eq!(s.size(file(1)).unwrap(), None);
        assert_eq!(s.size(file(2)).unwrap(), None);

        let mut t = Store::new(dir.path());
        t.create(file(3)).unwrap();
        t.write(b"three").unwrap();
        t.discard();
        assert_eq!(t.size(file(3)).unwrap(), None);
    }
}
