//! Whose signature makes a release genuine (ADR-0021 §1): the release keys compiled into this
//! binary, never anything a server says.

use base64::Engine as _;
use ed25519_dalek::{Signature, VerifyingKey};

use super::UpdateError;

/// A public Ed25519 key that signs zaun-host releases.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReleaseKey {
    /// A short name for logs and `update check` (the first 8 hex digits of the key).
    pub id: &'static str,
    /// The raw 32-byte public key.
    pub key: [u8; 32],
}

/// The keys whose signatures this binary accepts. More than one only while a key is rotated:
/// a release lists the old and the next key, the signing secret moves to the next, and a later
/// release drops the old one. The private half of each is the `ZAUN_RELEASE_SIGNING_KEY`
/// secret of the `release` environment (`release.yml`), kept offline too.
pub const RELEASE_KEYS: &[ReleaseKey] = &[ReleaseKey {
    // Made 2026-12-09.
    id: "92113daf",
    key: [
        0x92, 0x11, 0x3d, 0xaf, 0xb3, 0x54, 0x9b, 0x30, 0xeb, 0x57, 0x53, 0x77, 0xfc, 0x06, 0x82,
        0x98, 0xd0, 0xf2, 0x33, 0xe9, 0xd4, 0xf9, 0x7c, 0x95, 0xc3, 0x30, 0x79, 0x4c, 0x09, 0x33,
        0xf6, 0x09,
    ],
}];

/// Largest `release.json.sig` read: base64 of 64 bytes and a newline, with room.
pub const MAX_SIGNATURE: u64 = 1024;

/// Checks `sig` (base64 of 64 Ed25519 bytes, surrounding whitespace ignored) over the exact
/// bytes of `manifest`, against each of `keys`; returns the key that signed it.
///
/// # Errors
/// [`UpdateError::Signature`] when the text is not a signature or no key verifies it.
pub fn verify<'k>(
    manifest: &[u8],
    sig: &[u8],
    keys: &'k [ReleaseKey],
) -> Result<&'k ReleaseKey, UpdateError> {
    let text = std::str::from_utf8(sig)
        .map_err(|_| UpdateError::Signature("release.json.sig is not text"))?;
    let raw = base64::engine::general_purpose::STANDARD
        .decode(text.trim())
        .map_err(|_| UpdateError::Signature("release.json.sig is not base64"))?;
    let bytes: [u8; 64] = raw
        .try_into()
        .map_err(|_| UpdateError::Signature("release.json.sig is not 64 bytes"))?;
    let signature = Signature::from_bytes(&bytes);
    keys.iter()
        .find(|k| {
            VerifyingKey::from_bytes(&k.key)
                .is_ok_and(|key| key.verify_strict(manifest, &signature).is_ok())
        })
        .ok_or(UpdateError::Signature(
            "no release key of this binary signed release.json",
        ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests {
    use ed25519_dalek::{Signer, SigningKey};

    use super::*;

    /// A throwaway release key for tests, and its signature over `bytes` as `.sig` text.
    pub(crate) fn test_key(seed: u8) -> (SigningKey, ReleaseKey) {
        let signing = SigningKey::from_bytes(&[seed; 32]);
        let key = ReleaseKey {
            id: "test",
            key: signing.verifying_key().to_bytes(),
        };
        (signing, key)
    }

    pub(crate) fn sign(signing: &SigningKey, bytes: &[u8]) -> Vec<u8> {
        let sig = signing.sign(bytes).to_bytes();
        let mut text = base64::engine::general_purpose::STANDARD.encode(sig);
        text.push('\n');
        text.into_bytes()
    }

    #[test]
    fn a_listed_key_verifies_and_anything_else_is_refused() {
        let (a, ka) = test_key(1);
        let (b, kb) = test_key(2);
        let msg = b"{\"product\":\"zaun-host\"}\n";
        let sig = sign(&a, msg);
        assert_eq!(
            verify(msg, &sig, &[kb, ka]).unwrap(),
            &ka,
            "rotation: any listed key"
        );
        assert!(verify(msg, &sig, &[kb]).is_err(), "another key");
        assert!(
            verify(b"{\"product\":\"zaun-hosu\"}\n", &sig, &[ka]).is_err(),
            "other bytes"
        );
        assert!(verify(msg, &sign(&b, msg), &[ka]).is_err());
        assert!(verify(msg, b"not base64!", &[ka]).is_err());
        assert!(verify(msg, b"AAAA", &[ka]).is_err(), "too short");
        assert!(verify(msg, &[0xff, 0xfe], &[ka]).is_err(), "not text");
        assert!(verify(msg, &sig, &[]).is_err(), "no keys, no trust");
    }

    /// Made with the release key exactly as `release.yml` signs (`openssl pkeyutl -sign
    /// -rawin`, then `base64 -w0` and a newline): the formats agree.
    #[test]
    fn the_release_key_verifies_what_the_workflow_signs() {
        let manifest =
            b"{\"product\":\"zaun-host\",\"note\":\"signed by release.yml's openssl step\"}\n";
        let sig = b"7UMh0mzG4lOfyip9d4OpD56rj8ci6pV77GSGEiU9owBlPcCdZU2hkLRvubWQTLnRFvIEa4kL3Lc+Y55ZVf3kAg==\n";
        assert_eq!(verify(manifest, sig, RELEASE_KEYS).unwrap().id, "92113daf");
    }

    #[test]
    fn the_compiled_in_keys_are_valid_points() {
        assert!(!RELEASE_KEYS.is_empty());
        for k in RELEASE_KEYS {
            assert!(VerifyingKey::from_bytes(&k.key).is_ok(), "{}", k.id);
            let hex: String = k.key[..4].iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(hex, k.id, "the id is the key's first 8 hex digits");
        }
    }
}
