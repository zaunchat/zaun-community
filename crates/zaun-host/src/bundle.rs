//! The `zaun-export/v1` bundle file: the engine's records, encrypted at rest (ADR-0013).
//!
//! ```text
//! file    := header ‖ record*
//! header  := "ZAUNEXP1" ‖ kdf u8 (0x01 = Argon2id v1.3) ‖ m_cost_kib u32 ‖ t_cost u32 ‖
//!            p_cost u32 ‖ salt [16]
//! record  := len u32 ‖ nonce [24] ‖ XChaCha20-Poly1305(key, nonce, plaintext,
//!            aad = header ‖ index u64 ‖ last u8)
//! key     := Argon2id(passphrase, salt, m_cost, t_cost, p_cost) → 32 bytes   (RFC 9106)
//! ```
//!
//! Integers are big-endian. Each record has a fresh random nonce. The associated data binds
//! every record to this file's header (and so its salt), to its position, and to whether it
//! is the last one: records cannot be moved between files, reordered, dropped or appended
//! without the decryption failing, and a file cut short has no last record. Only the final
//! record is the manifest. Nothing here is new cryptography: Argon2id and XChaCha20-Poly1305
//! are the RustCrypto crates `simplex-client` already uses, used as their documentation says.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zaun_community_engine::export::{RECORD_MAX, Record, RecordSink, RecordSource};
use zeroize::Zeroizing;

const MAGIC: &[u8; 8] = b"ZAUNEXP1";
const KDF_ARGON2ID: u8 = 0x01;
const HEADER_LEN: usize = 8 + 1 + 4 + 4 + 4 + 16;
const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;

/// Argon2id costs for a new bundle: 64 MiB, 3 passes, 1 lane (RFC 9106 §4, the second
/// recommended option with one lane, within a 512 MB host).
pub const DEFAULT_COSTS: Costs = Costs {
    m_cost_kib: 64 * 1024,
    t_cost: 3,
    p_cost: 1,
};

/// The shortest passphrase accepted, in bytes.
pub const PASSPHRASE_MIN: usize = 16;

/// Argon2id costs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Costs {
    /// Memory in KiB.
    pub m_cost_kib: u32,
    /// Passes.
    pub t_cost: u32,
    /// Lanes.
    pub p_cost: u32,
}

impl Costs {
    /// Whether a bundle's costs are sane to run here: at least the OWASP minimum
    /// (19 MiB, 2 passes) and at most 1 GiB, 10 passes, 8 lanes.
    const fn acceptable(self) -> bool {
        self.m_cost_kib >= 19 * 1024
            && self.m_cost_kib <= 1024 * 1024
            && self.t_cost >= 2
            && self.t_cost <= 10
            && self.p_cost >= 1
            && self.p_cost <= 8
    }
}

/// The bundle cannot be written or read.
#[derive(Debug, thiserror::Error)]
pub enum BundleError {
    /// The passphrase is too short.
    #[error("the passphrase must be at least {PASSPHRASE_MIN} bytes")]
    WeakPassphrase,
    /// The file is not a bundle, or uses parameters this host refuses.
    #[error("not a zaun-export/v1 bundle, or one with unsupported parameters")]
    NotABundle,
    /// Key derivation failed.
    #[error("key derivation failed")]
    Kdf,
    /// The operating system's random source failed.
    #[error("the random number generator failed")]
    Rng,
    /// An I/O error.
    #[error(transparent)]
    Io(#[from] io::Error),
}

fn header(costs: Costs, salt: &[u8; 16]) -> Vec<u8> {
    let mut h = Vec::with_capacity(HEADER_LEN);
    h.extend_from_slice(MAGIC);
    h.push(KDF_ARGON2ID);
    h.extend_from_slice(&costs.m_cost_kib.to_be_bytes());
    h.extend_from_slice(&costs.t_cost.to_be_bytes());
    h.extend_from_slice(&costs.p_cost.to_be_bytes());
    h.extend_from_slice(salt);
    h
}

fn parse_header(h: &[u8; HEADER_LEN]) -> Option<(Costs, [u8; 16])> {
    if &h[..8] != MAGIC || h[8] != KDF_ARGON2ID {
        return None;
    }
    let u32_at = |i: usize| h.get(i..i + 4)?.try_into().ok().map(u32::from_be_bytes);
    let costs = Costs {
        m_cost_kib: u32_at(9)?,
        t_cost: u32_at(13)?,
        p_cost: u32_at(17)?,
    };
    let salt = h[21..37].try_into().ok()?;
    costs.acceptable().then_some((costs, salt))
}

fn derive(
    passphrase: &[u8],
    salt: &[u8; 16],
    costs: Costs,
) -> Result<XChaCha20Poly1305, BundleError> {
    if passphrase.len() < PASSPHRASE_MIN {
        return Err(BundleError::WeakPassphrase);
    }
    let params = Params::new(costs.m_cost_kib, costs.t_cost, costs.p_cost, Some(32))
        .map_err(|_| BundleError::Kdf)?;
    let mut key = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(passphrase, salt, key.as_mut())
        .map_err(|_| BundleError::Kdf)?;
    Ok(XChaCha20Poly1305::new(&(*key).into()))
}

fn aad(header: &[u8], index: u64, last: bool) -> Vec<u8> {
    let mut a = header.to_vec();
    a.extend_from_slice(&index.to_be_bytes());
    a.push(u8::from(last));
    a
}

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

#[cfg(test)]
mod tests {
    use super::*;

    /// Cheap costs for tests (still within what a reader accepts).
    const TEST: Costs = Costs {
        m_cost_kib: 19 * 1024,
        t_cost: 2,
        p_cost: 1,
    };
    const PASS: &[u8] = b"correct horse battery staple";

    fn write(path: &Path, chunks: &[&[u8]], manifest: &[u8]) {
        let mut s = Sealer::create(path, PASS, TEST).unwrap();
        for c in chunks {
            s.chunk(c).unwrap();
        }
        s.manifest(manifest).unwrap();
    }

    fn read_all(path: &Path, pass: &[u8]) -> io::Result<Vec<Record>> {
        let mut o = Opener::open(path, pass).map_err(io::Error::other)?;
        let mut out = Vec::new();
        while let Some(r) = o.next_record()? {
            out.push(r);
        }
        Ok(out)
    }

    #[test]
    fn records_round_trip_and_rewind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b.zaun-export");
        write(&path, &[b"one", b"two"], b"manifest");
        let want = vec![
            Record::Chunk(b"one".to_vec()),
            Record::Chunk(b"two".to_vec()),
            Record::Manifest(b"manifest".to_vec()),
        ];
        assert_eq!(read_all(&path, PASS).unwrap(), want);
        let mut o = Opener::open(&path, PASS).unwrap();
        o.next_record().unwrap();
        o.rewind().unwrap();
        assert_eq!(o.next_record().unwrap(), Some(want[0].clone()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        // Never overwrites.
        assert!(Sealer::create(&path, PASS, TEST).is_err());
    }

    #[test]
    fn the_plaintext_is_not_in_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b");
        write(&path, &[b"a very recognisable message"], b"m");
        let raw = std::fs::read(&path).unwrap();
        assert!(!raw.windows(11).any(|w| w == b"recognisabl"));
    }

    #[test]
    fn a_wrong_passphrase_a_flipped_bit_a_cut_or_a_reorder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b");
        write(&path, &[b"one", b"two"], b"manifest");
        assert!(read_all(&path, b"another passphrase, long enough").is_err());
        let raw = std::fs::read(&path).unwrap();
        let record = 4 + NONCE_LEN + 3 + TAG_LEN;
        let cases: Vec<(&str, Vec<u8>)> = vec![
            ("flipped", {
                let mut b = raw.clone();
                b[HEADER_LEN + 4 + NONCE_LEN] ^= 1;
                b
            }),
            ("header salt", {
                let mut b = raw.clone();
                b[30] ^= 1;
                b
            }),
            (
                "cut before the manifest",
                raw[..HEADER_LEN + 2 * record].to_vec(),
            ),
            ("cut inside a record", raw[..raw.len() - 3].to_vec()),
            ("swapped", {
                let mut b = raw[..HEADER_LEN].to_vec();
                b.extend_from_slice(&raw[HEADER_LEN + record..HEADER_LEN + 2 * record]);
                b.extend_from_slice(&raw[HEADER_LEN..HEADER_LEN + record]);
                b.extend_from_slice(&raw[HEADER_LEN + 2 * record..]);
                b
            }),
            ("appended", {
                let mut b = raw.clone();
                b.extend_from_slice(&raw[HEADER_LEN..HEADER_LEN + record]);
                b
            }),
        ];
        for (what, bytes) in cases {
            let p = dir.path().join(what);
            std::fs::write(&p, bytes).unwrap();
            assert!(read_all(&p, PASS).is_err(), "{what} was accepted");
        }
    }

    #[test]
    fn short_passphrases_and_extreme_costs_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            Sealer::create(&dir.path().join("x"), b"short", TEST),
            Err(BundleError::WeakPassphrase)
        ));
        let mut h = [0u8; HEADER_LEN];
        h.copy_from_slice(&header(
            Costs {
                m_cost_kib: u32::MAX,
                ..TEST
            },
            &[0; 16],
        ));
        assert!(parse_header(&h).is_none());
        assert!(DEFAULT_COSTS.acceptable());
    }
}
