//! The CSPRNG handed to HPKE.
//!
//! HPKE wants an infallible `rand_core::CryptoRng`; our RNG (`getrandom` 0.3) is fallible. An
//! X-Wing base-mode seal draws exactly 64 bytes, so they are drawn up front, where a failure is
//! an ordinary error. Only a draw beyond them, which HPKE never makes today, goes to the OS at
//! the call and panics on failure.

use std::convert::Infallible;

use hpke::rand_core::{TryCryptoRng, TryRng, utils};
use zeroize::Zeroizing;

use crate::ids::{RngError, fill_random};

const PREDRAWN: usize = 64;

pub(super) struct Predrawn {
    buf: Zeroizing<[u8; PREDRAWN]>,
    used: usize,
}

impl Predrawn {
    pub(super) fn new() -> Result<Self, RngError> {
        let mut buf = Zeroizing::new([0u8; PREDRAWN]);
        fill_random(buf.as_mut())?;
        Ok(Self { buf, used: 0 })
    }
}

impl TryRng for Predrawn {
    type Error = Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Infallible> {
        utils::next_word_via_fill(self)
    }

    fn try_next_u64(&mut self) -> Result<u64, Infallible> {
        utils::next_word_via_fill(self)
    }

    #[allow(
        clippy::expect_used,
        reason = "HPKE needs an infallible RNG; the 64 bytes it uses are drawn fallibly up front"
    )]
    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), Infallible> {
        let left = PREDRAWN - self.used;
        let n = left.min(dest.len());
        dest[..n].copy_from_slice(&self.buf[self.used..self.used + n]);
        self.buf[self.used..self.used + n].fill(0);
        self.used += n;
        if n < dest.len() {
            fill_random(&mut dest[n..]).expect("the OS CSPRNG failed");
        }
        Ok(())
    }
}

impl TryCryptoRng for Predrawn {}
