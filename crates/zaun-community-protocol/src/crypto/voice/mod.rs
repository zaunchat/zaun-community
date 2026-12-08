//! Voice media encryption (ADR-0018): an end-to-end layer over WebRTC whose keys come only from
//! post-quantum or hybrid primitives, authenticated by the members' composite keys.
//!
//! ```text
//! member key (ML-DSA-65 + Ed25519) ──signs──▶ KeyPackage { X-Wing public key, voice session }
//!                                  ──signs──▶ SenderKeys { epoch, KID, H(wrapped) per recipient }
//! sender base key (32 random bytes, one per epoch)
//!     ──HPKE base mode (X-Wing, HKDF-SHA256, AES-256-GCM)──▶ WrappedKey, one per recipient
//!     ──SFrame (RFC 9605, AES_256_GCM_SHA512_128)──────────▶ sealed frames
//! signalling (SDP, ICE) to one peer
//!     ──HPKE base mode to its key package, then signed (ctx zaun/v1/voice-signal)──▶ voice.signal
//! ```
//!
//! Everything here is sans-IO. The host relays key packages, sender keys, wrapped keys and
//! sealed signals as opaque bytes; it cannot read frames or signals, or substitute keys,
//! without breaking a member signature.
//! The trust root is the roster's member public keys, which the host serves.

mod error;
mod group;
mod identity;
mod package;
mod rng;
mod sender;
mod session;
mod sframe;
mod signal;
mod suite;

#[cfg(test)]
mod known_answers;
#[cfg(test)]
mod signal_tests;
#[cfg(test)]
mod tests;

pub use error::VoiceError;
pub use group::{GroupKeys, Rekey, RekeyTarget};
pub use identity::{VoiceIdentity, VoicePublicKey};
pub use package::{KeyPackage, PackageExpectation, SignedKeyPackage};
pub use sender::{
    RecipientEntry, SenderKey, SenderKeys, SenderKeysExpectation, SignedSenderKeys, WrapContext,
    WrappedKey,
};
pub use session::VoiceSessionId;
pub use sframe::{
    FRAME_REPLAY_WINDOW, FRAMES_PER_KEY, FrameOpener, FrameSealer, HEADER_MAX, Header,
    REPLAY_WINDOW, SFRAME_CIPHER_SUITE, SFRAME_OVERHEAD_MAX, derive_key_salt, kid_for,
};
pub use signal::{
    OpenedSignal, SIGNAL_HEADER_LEN, SIGNAL_OVERHEAD, SIGNAL_PAYLOAD_MAX, SIGNAL_WIRE_MAX,
    SignalRoute,
};
pub use suite::{
    BASE_KEY_LEN, KEM_CIPHERTEXT_LEN, KEM_PUBLIC_LEN, KEY_PACKAGE_BYTES_LEN, KEY_PACKAGE_WIRE_LEN,
    MAX_RECIPIENTS, RECIPIENT_ENTRY_LEN, SENDER_KEYS_BYTES_MAX, SENDER_KEYS_FIXED_LEN,
    SENDER_KEYS_WIRE_MAX, SUITE_V1, TAG_LEN, WRAPPED_KEY_LEN,
};
