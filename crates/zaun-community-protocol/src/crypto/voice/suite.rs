//! The voice suite of protocol version 1 and the fixed sizes of its wire objects.

use crate::keys::SIGNATURE_LEN;

/// The voice suite of protocol version 1: X-Wing KEM, HPKE (HKDF-SHA256, AES-256-GCM), SFrame
/// `AES_256_GCM_SHA512_128`. Unknown suites are rejected (ADR-0011 agility rules).
pub const SUITE_V1: u8 = 0x01;

/// X-Wing encapsulation (public) key length.
pub const KEM_PUBLIC_LEN: usize = 1216;
/// X-Wing ciphertext (HPKE `enc`) length.
pub const KEM_CIPHERTEXT_LEN: usize = 1120;
/// An SFrame base key: 32 bytes.
pub const BASE_KEY_LEN: usize = 32;
/// AES-256-GCM tag length (HPKE and SFrame).
pub const TAG_LEN: usize = 16;
/// A wrapped sender key: `enc ‖ AES-256-GCM(base key) ‖ tag`, 1 168 bytes.
pub const WRAPPED_KEY_LEN: usize = KEM_CIPHERTEXT_LEN + BASE_KEY_LEN + TAG_LEN;

/// Canonical bytes of a key package (all fields are fixed width): 1 306 bytes.
pub const KEY_PACKAGE_BYTES_LEN: usize = 1 + 1 + 32 + 16 + 16 + 16 + KEM_PUBLIC_LEN + 8;
/// A key package on the wire: canonical bytes ‖ composite signature, 4 680 bytes.
pub const KEY_PACKAGE_WIRE_LEN: usize = KEY_PACKAGE_BYTES_LEN + SIGNATURE_LEN;

/// Most recipients one sender-keys message names (a mesh of 32 participants).
pub const MAX_RECIPIENTS: usize = 31;
/// One recipient entry: member id ‖ voice session ‖ SHA3-256 of the wrapped key.
pub const RECIPIENT_ENTRY_LEN: usize = 16 + 16 + 32;
/// Canonical bytes of a sender-keys message without its recipients.
pub const SENDER_KEYS_FIXED_LEN: usize = 1 + 1 + 32 + 16 + 16 + 16 + 4 + 8 + 4 + 8;
/// Largest canonical sender-keys message: 2 090 bytes.
pub const SENDER_KEYS_BYTES_MAX: usize =
    SENDER_KEYS_FIXED_LEN + MAX_RECIPIENTS * RECIPIENT_ENTRY_LEN;
/// Largest sender-keys message on the wire: `u32` length ‖ bytes ‖ signature, 5 468 bytes.
pub const SENDER_KEYS_WIRE_MAX: usize = 4 + SENDER_KEYS_BYTES_MAX + SIGNATURE_LEN;
