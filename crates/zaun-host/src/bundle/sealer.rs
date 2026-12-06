//! [`Sealer`]: writes a bundle file record by record.

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zaun_community_engine::export::RecordSink;

use super::format::{BundleError, Costs, NONCE_LEN, aad, derive, header};

/// Writes a bundle file record by record.
pub struct Sealer {
    out: BufWriter<File>,
    cipher: XChaCha20Poly1305,
    header: Vec<u8>,
    index: u64,
}

impl std::fmt::Debug for Sealer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sealer")
            .field("index", &self.index)
            .finish_non_exhaustive()
    }
}

impl Sealer {
    /// Creates `path` (mode 0600, never overwriting) and writes the header.
    ///
    /// # Errors
    /// [`BundleError`].
    pub fn create(path: &Path, passphrase: &[u8], costs: Costs) -> Result<Self, BundleError> {
        let mut salt = [0u8; 16];
        getrandom::fill(&mut salt).map_err(|_| BundleError::Rng)?;
        let cipher = derive(passphrase, &salt, costs)?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut out = BufWriter::new(options.open(path)?);
        let header = header(costs, &salt);
        out.write_all(&header)?;
        Ok(Self {
            out,
            cipher,
            header,
            index: 0,
        })
    }

    fn seal(&mut self, record: &[u8], last: bool) -> io::Result<()> {
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce).map_err(|_| io::Error::other("random number generator"))?;
        let aad = aad(&self.header, self.index, last);
        let sealed = self
            .cipher
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: record,
                    aad: &aad,
                },
            )
            .map_err(|_| io::Error::other("encryption failed"))?;
        let len = u32::try_from(sealed.len()).map_err(|_| io::Error::other("record too large"))?;
        self.out.write_all(&len.to_be_bytes())?;
        self.out.write_all(&nonce)?;
        self.out.write_all(&sealed)?;
        self.index += 1;
        Ok(())
    }
}

impl RecordSink for Sealer {
    fn chunk(&mut self, record: &[u8]) -> io::Result<()> {
        self.seal(record, false)
    }

    fn manifest(&mut self, record: &[u8]) -> io::Result<()> {
        self.seal(record, true)?;
        self.out.flush()?;
        self.out.get_ref().sync_all()
    }
}
