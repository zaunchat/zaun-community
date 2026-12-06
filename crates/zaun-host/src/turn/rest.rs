//! Ephemeral TURN credentials (`[voice] turn_secret_file`, `hosting.md`, "Voice"): the TURN
//! REST API scheme (draft-uberti-behave-turn-rest), which coturn calls `use-auth-secret`. The
//! host shares a secret with the TURN server and mints a credential for each `voice.join`:
//!
//! ```text
//! username   = "<expiry, unix seconds>:<16 random bytes, base64url>"
//! credential = base64(HMAC-SHA1(secret, username))
//! ```
//!
//! The username names no member, so the TURN server's logs cannot tie relayed media to one,
//! and a credential stops working at its expiry: a member removed from the community keeps
//! relay access only until then.

use std::path::Path;
use std::sync::Arc;

use base64::Engine as _;
use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;
use zaun_community_engine::IceCredentialSource;
use zaun_community_engine::clock::Clock;
use zaun_community_protocol::b64;
use zeroize::Zeroizing;

use crate::error::HostError;
use crate::keys::private_file;

/// Largest secret file.
const SECRET_MAX: usize = 4_096;

const BAD_SECRET: HostError =
    HostError::Invalid("voice.turn_secret_file must hold the TURN server's shared secret");

/// Reads the shared secret: mode 0600 or stricter, the text without surrounding whitespace
/// (coturn's `static-auth-secret`). Errors never repeat it.
pub(crate) fn read_secret(path: &Path) -> Result<Zeroizing<Vec<u8>>, HostError> {
    let bytes = private_file::read(path, SECRET_MAX).map_err(HostError::TurnSecret)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| BAD_SECRET)?.trim();
    if text.is_empty() {
        return Err(BAD_SECRET);
    }
    Ok(Zeroizing::new(text.as_bytes().to_vec()))
}

/// The credential for `username` under `secret`.
// SPEC: hosting.md "Voice": HMAC-SHA1 is what the TURN REST API and coturn require. It only
// authenticates a relay allocation for a few hours; no Zaun object depends on it, and media
// stays end-to-end encrypted under the post-quantum keys of ADR-0018.
fn credential(secret: &[u8], username: &str) -> String {
    let Ok(mut mac) = <Hmac<Sha1> as KeyInit>::new_from_slice(secret) else {
        // HMAC takes a key of any length.
        return String::new();
    };
    mac.update(username.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes())
}

/// The username and credential valid until `expiry_s` (unix seconds), with `nonce` as the
/// username's random part.
fn mint(secret: &[u8], expiry_s: u64, nonce: &[u8; 16]) -> (String, String) {
    let username = format!("{expiry_s}:{}", b64::encode(nonce));
    let credential = credential(secret, &username);
    (username, credential)
}

/// Mints fresh credentials for each `voice.join`.
pub(crate) struct TurnRest {
    secret: Zeroizing<Vec<u8>>,
    ttl_s: u64,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for TurnRest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TurnRest")
            .field("ttl_s", &self.ttl_s)
            .finish_non_exhaustive()
    }
}

impl TurnRest {
    /// Reads the secret at `path` now; credentials last `ttl_s` seconds from their minting.
    ///
    /// # Errors
    /// [`HostError`] when the file is missing, too open or empty.
    pub(crate) fn open(path: &Path, ttl_s: u64, clock: Arc<dyn Clock>) -> Result<Self, HostError> {
        Ok(Self {
            secret: read_secret(path)?,
            ttl_s,
            clock,
        })
    }
}

impl IceCredentialSource for TurnRest {
    fn current(&self) -> Option<(String, String)> {
        let mut nonce = [0u8; 16];
        // No randomness: hand the servers out without credentials rather than a guessable
        // username (the join then fails at the relay, and the client can retry).
        getrandom::fill(&mut nonce).ok()?;
        let expiry = (self.clock.now_ms() / 1_000).saturating_add(self.ttl_s);
        Some(mint(&self.secret, expiry, &nonce))
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use zaun_community_engine::clock::ManualClock;

    #[test]
    fn credentials_follow_the_turn_rest_api() {
        // Computed independently: base64(HMAC-SHA1("north-secret", username)).
        let (username, credential) = mint(b"north-secret", 1_733_321_600, &[1; 16]);
        assert_eq!(username, "1733321600:AQEBAQEBAQEBAQEBAQEBAQ");
        assert_eq!(credential, "bRG5WyT4qEQCRXSNls+wFj2aiEs=");
    }

    #[test]
    fn each_join_gets_its_own_short_lived_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("turn-secret");
        private_file::create(&path, b"  north-secret\n").unwrap();
        let clock: Arc<dyn Clock> = Arc::new(ManualClock::new(1_733_300_000_000));
        let rest = TurnRest::open(&path, 21_600, clock).unwrap();
        let (u1, c1) = rest.current().unwrap();
        let (u2, c2) = rest.current().unwrap();
        assert_ne!(u1, u2, "a random part per join");
        assert_ne!(c1, c2);
        let (expiry, nonce) = u1.split_once(':').unwrap();
        assert_eq!(expiry, "1733321600");
        assert_eq!(nonce.len(), 22);
        assert_eq!(
            c1,
            credential(b"north-secret", &u1),
            "the secret is trimmed"
        );
        assert!(!format!("{rest:?}").contains("north"));
    }

    #[test]
    fn an_open_or_empty_secret_file_is_refused_without_repeating_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("turn-secret");
        let clock: Arc<dyn Clock> = Arc::new(ManualClock::new(0));
        assert!(
            TurnRest::open(&path, 60, Arc::clone(&clock)).is_err(),
            "missing"
        );
        private_file::create(&path, b"hunter2\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let e = TurnRest::open(&path, 60, Arc::clone(&clock)).unwrap_err();
        assert!(matches!(e, HostError::TurnSecret(_)));
        assert!(!e.to_string().contains("hunter2"), "{e}");
        let empty = dir.path().join("empty");
        private_file::create(&empty, b" \n").unwrap();
        assert!(TurnRest::open(&empty, 60, clock).is_err(), "empty");
    }
}
