//! The draft-connolly-cfrg-xwing-kem test vectors (as shipped with RustCrypto `x-wing`).

use hpke::kem::XWing;
use hpke::{Deserializable, Kem};
use serde::Deserialize;

use super::hex::unhex;
use crate::crypto::voice::identity::VoiceIdentity;
use crate::crypto::voice::{KEM_CIPHERTEXT_LEN, KEM_PUBLIC_LEN};

#[derive(Deserialize)]
struct XWingVector {
    seed: String,
    eseed: String,
    ss: String,
    sk: String,
    pk: String,
    ct: String,
}

#[test]
fn xwing_draft_vectors_through_hpke_and_voice_identity() {
    let vectors: Vec<XWingVector> =
        serde_json::from_str(include_str!("xwing-test-vectors.json")).unwrap();
    assert_eq!(vectors.len(), 3);
    for v in vectors {
        // Key generation: the decapsulation key is the 32-byte seed (draft §5.2).
        let seed: [u8; 32] = unhex(&v.seed).try_into().unwrap();
        assert_eq!(seed.to_vec(), unhex(&v.sk));
        let identity = VoiceIdentity::from_seed(&seed).unwrap();
        let pk = unhex(&v.pk);
        assert_eq!(pk.len(), KEM_PUBLIC_LEN);
        assert_eq!(identity.public_key().as_bytes().to_vec(), pk);

        // Encapsulation with the vector's randomness.
        let eseed: [u8; 64] = unhex(&v.eseed).try_into().unwrap();
        let ek = x_wing::EncapsulationKey::try_from(pk.as_slice()).unwrap();
        let (ct, ss) = ek.encapsulate_deterministic(&eseed.into());
        assert_eq!(ct.to_vec(), unhex(&v.ct));
        assert_eq!(ct.len(), KEM_CIPHERTEXT_LEN);
        assert_eq!(ss.to_vec(), unhex(&v.ss));

        // Decapsulation through HPKE's X-Wing KEM, the path `SenderKey::unwrap` uses.
        let enc = <XWing as Kem>::EncappedKey::from_bytes(&unhex(&v.ct)).unwrap();
        let shared = XWing::decap(identity.secret(), None, &enc).unwrap();
        assert_eq!(shared.0.to_vec(), unhex(&v.ss));
    }
}
