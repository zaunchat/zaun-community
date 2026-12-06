//! The header, the key and the associated data every record is sealed with.

use std::io;

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305};
use zeroize::Zeroizing;

const MAGIC: &[u8; 8] = b"ZAUNEXP1";
const KDF_ARGON2ID: u8 = 0x01;
pub(super) const HEADER_LEN: usize = 8 + 1 + 4 + 4 + 4 + 16;
pub(super) const NONCE_LEN: usize = 24;
pub(super) const TAG_LEN: usize = 16;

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
    pub(super) const fn acceptable(self) -> bool {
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

pub(super) fn header(costs: Costs, salt: &[u8; 16]) -> Vec<u8> {
    let mut h = Vec::with_capacity(HEADER_LEN);
    h.extend_from_slice(MAGIC);
    h.push(KDF_ARGON2ID);
    h.extend_from_slice(&costs.m_cost_kib.to_be_bytes());
    h.extend_from_slice(&costs.t_cost.to_be_bytes());
    h.extend_from_slice(&costs.p_cost.to_be_bytes());
    h.extend_from_slice(salt);
    h
}

pub(super) fn parse_header(h: &[u8; HEADER_LEN]) -> Option<(Costs, [u8; 16])> {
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

pub(super) fn derive(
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

pub(super) fn aad(header: &[u8], index: u64, last: bool) -> Vec<u8> {
    let mut a = header.to_vec();
    a.extend_from_slice(&index.to_be_bytes());
    a.push(u8::from(last));
    a
}
