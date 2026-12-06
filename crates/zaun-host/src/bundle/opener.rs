//! [`Opener`]: reads a bundle file, every record checked in place.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zaun_community_engine::export::{RECORD_MAX, Record, RecordSource};

use super::format::{BundleError, HEADER_LEN, NONCE_LEN, TAG_LEN, aad, derive, parse_header};

/// Reads a bundle file; decrypting proves every record is this file's, in place.
pub struct Opener {
    input: BufReader<File>,
    cipher: XChaCha20Poly1305,
    header: Vec<u8>,
    index: u64,
    ended: bool,
}

impl std::fmt::Debug for Opener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Opener")
            .field("index", &self.index)
            .finish_non_exhaustive()
    }
}

fn damaged(why: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

impl Opener {
    /// Opens `path` and derives the key from `passphrase` and the header.
    ///
    /// # Errors
    /// [`BundleError`].
    pub fn open(path: &Path, passphrase: &[u8]) -> Result<Self, BundleError> {
        let mut input = BufReader::new(File::open(path)?);
        let mut h = [0u8; HEADER_LEN];
        input
            .read_exact(&mut h)
            .map_err(|_| BundleError::NotABundle)?;
        let (costs, salt) = parse_header(&h).ok_or(BundleError::NotABundle)?;
        let cipher = derive(passphrase, &salt, costs)?;
        Ok(Self {
            input,
            cipher,
            header: h.to_vec(),
            index: 0,
            ended: false,
        })
    }

    /// Reads exactly `buf.len()` bytes; `Ok(false)` at a clean end before the first byte.
    fn fill(&mut self, buf: &mut [u8]) -> io::Result<bool> {
        let mut at = 0;
        while at < buf.len() {
            match self.input.read(&mut buf[at..])? {
                0 if at == 0 => return Ok(false),
                0 => return Err(damaged("the bundle is cut short")),
                n => at += n,
            }
        }
        Ok(true)
    }
}

impl RecordSource for Opener {
    fn rewind(&mut self) -> io::Result<()> {
        self.input.seek(SeekFrom::Start(HEADER_LEN as u64))?;
        self.index = 0;
        self.ended = false;
        Ok(())
    }

    fn next_record(&mut self) -> io::Result<Option<Record>> {
        let mut len = [0u8; 4];
        if !self.fill(&mut len)? {
            return if self.ended {
                Ok(None)
            } else {
                Err(damaged("the bundle is cut short: no manifest"))
            };
        }
        if self.ended {
            return Err(damaged("data after the manifest"));
        }
        let len = u32::from_be_bytes(len) as usize;
        if !(TAG_LEN..=RECORD_MAX + TAG_LEN).contains(&len) {
            return Err(damaged("a record of an impossible length"));
        }
        let mut nonce = [0u8; NONCE_LEN];
        let mut sealed = vec![0u8; len];
        if !self.fill(&mut nonce)? || !self.fill(&mut sealed)? {
            return Err(damaged("the bundle is cut short"));
        }
        let nonce = XNonce::from(nonce);
        // The last record is the manifest: try it as a chunk first, then as the last.
        for last in [false, true] {
            let aad = aad(&self.header, self.index, last);
            if let Ok(plain) = self.cipher.decrypt(
                &nonce,
                Payload {
                    msg: &sealed,
                    aad: &aad,
                },
            ) {
                self.index += 1;
                self.ended = last;
                return Ok(Some(if last {
                    Record::Manifest(plain)
                } else {
                    Record::Chunk(plain)
                }));
            }
        }
        Err(damaged(
            "a record does not decrypt: wrong passphrase, or the bundle was changed",
        ))
    }
}
