//! How a stay trusts peers' member keys. A member's client pins each key on first sight, so
//! a host cannot swap it later (zaun-client keeps those pins on disk). A hosted bot runs
//! inside the host, which is already the authority on its roster: [`TrustHost`] accepts the
//! keys the host lists.

use std::collections::BTreeMap;

use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::ids::MemberId;
use zaun_community_protocol::keys::PublicKey;

/// A key's SHA3-256 (over its whole encoding, suite byte included).
pub type KeyHash = [u8; 32];

/// One community's pins.
pub(crate) type PinMap = BTreeMap<MemberId, KeyHash>;

/// The hash a key is pinned under.
#[must_use]
pub fn key_hash(key: &PublicKey) -> KeyHash {
    content_hash(key.as_bytes())
}

/// How a key compares with a member's pin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    /// No pin yet: this is the first sight.
    New,
    /// The pinned key.
    Same,
    /// Another key than the pinned one.
    Changed,
}

/// Compares `hash` with `member`'s pin.
pub(crate) fn seen(pins: &PinMap, member: &MemberId, hash: &KeyHash) -> Seen {
    match pins.get(member) {
        None => Seen::New,
        Some(pinned) if pinned == hash => Seen::Same,
        Some(_) => Seen::Changed,
    }
}

/// How a stay looks up and records pins.
pub trait Pins: Send {
    /// The member's pin, if any.
    fn pinned(&self, member: &MemberId) -> Option<KeyHash>;
    /// Pins `hash` on first sight and returns once it is saved, or compares it with the pin.
    ///
    /// # Errors
    /// The pin could not be saved; it is not kept then.
    fn pin(&mut self, member: MemberId, hash: KeyHash) -> Result<Seen, String>;
}

/// Pins for a participant that runs inside the host (a hosted bot): the host's roster is the
/// truth, so each key is kept for the stay only, and a key that changes mid-stay is refused.
#[derive(Debug, Default)]
pub struct TrustHost(PinMap);

impl Pins for TrustHost {
    fn pinned(&self, member: &MemberId) -> Option<KeyHash> {
        self.0.get(member).copied()
    }

    fn pin(&mut self, member: MemberId, hash: KeyHash) -> Result<Seen, String> {
        let verdict = seen(&self.0, &member, &hash);
        if verdict == Seen::New {
            self.0.insert(member, hash);
        }
        Ok(verdict)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    use zaun_community_protocol::crypto::SecretKey;

    /// Pins in memory, counting saves; clones share them, as a stay and its client do.
    #[derive(Clone, Default)]
    pub(crate) struct Memory(Arc<Mutex<State>>);

    #[derive(Default)]
    pub(crate) struct State {
        pub(crate) map: PinMap,
        pub(crate) saves: usize,
        pub(crate) fail: bool,
    }

    impl Memory {
        pub(crate) fn state(&self) -> std::sync::MutexGuard<'_, State> {
            self.0.lock().unwrap()
        }
    }

    impl Pins for Memory {
        fn pinned(&self, member: &MemberId) -> Option<KeyHash> {
            self.state().map.get(member).copied()
        }

        fn pin(&mut self, member: MemberId, hash: KeyHash) -> Result<Seen, String> {
            let mut state = self.state();
            let State { map, saves, fail } = &mut *state;
            let verdict = seen(map, &member, &hash);
            if verdict != Seen::New {
                return Ok(verdict);
            }
            *saves += 1;
            if *fail {
                return Err("disk full".into());
            }
            map.insert(member, hash);
            Ok(Seen::New)
        }
    }

    const M: MemberId = MemberId::from_bytes([4; 16]);

    #[test]
    fn the_first_key_is_pinned_and_saved_and_only_that_key_matches_later() {
        let (a, b) = (
            key_hash(&SecretKey::generate().unwrap().public_key()),
            key_hash(&SecretKey::generate().unwrap().public_key()),
        );
        let mut pins = Memory::default();
        assert_eq!(pins.pin(M, a), Ok(Seen::New));
        assert_eq!((pins.pinned(&M), pins.state().saves), (Some(a), 1));
        assert_eq!(pins.pin(M, a), Ok(Seen::Same));
        assert_eq!(pins.pin(M, b), Ok(Seen::Changed));
        // Neither a repeat nor a change is saved, and the change does not replace the pin.
        assert_eq!((pins.pinned(&M), pins.state().saves), (Some(a), 1));
    }

    #[test]
    fn a_pin_that_could_not_be_saved_is_not_kept() {
        let a = key_hash(&SecretKey::generate().unwrap().public_key());
        let mut pins = Memory::default();
        pins.state().fail = true;
        assert!(pins.pin(M, a).is_err());
        assert_eq!(pins.pinned(&M), None);
    }

    #[test]
    fn trust_host_keeps_the_first_key_of_a_stay() {
        let (a, b) = (
            key_hash(&SecretKey::generate().unwrap().public_key()),
            key_hash(&SecretKey::generate().unwrap().public_key()),
        );
        let mut pins = TrustHost::default();
        assert_eq!(pins.pin(M, a), Ok(Seen::New));
        assert_eq!(pins.pin(M, a), Ok(Seen::Same));
        assert_eq!(pins.pin(M, b), Ok(Seen::Changed));
        assert_eq!(pins.pinned(&M), Some(a));
    }
}
