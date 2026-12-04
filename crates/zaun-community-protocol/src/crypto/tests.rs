use super::*;
use crate::keys::{PUBLIC_KEY_LEN, SIGNATURE_LEN, Signature};

fn key(fill: u8) -> SecretKey {
    SecretKey::from_bytes(&[fill; SECRET_KEY_LEN])
}

#[test]
fn hedged_sign_internal_with_zero_rnd_is_the_deterministic_variant() {
    // Pins the FIPS 204 Algorithm 2 prefix built in `sign`: 0x00 ‖ len(Label) ‖ Label ‖ M'.
    let sk = key(3);
    let m_prime = message_prime(Context::Descriptor.as_bytes(), b"hello").unwrap();
    let mldsa = sk.mldsa();
    let internal = mldsa.sign_internal(&[&[0x00, 30], LABEL, &m_prime], &[0u8; 32].into());
    let deterministic = mldsa.sign_deterministic(&m_prime, LABEL).unwrap();
    assert_eq!(internal.encode(), deterministic.encode());
    let whole = sign_deterministic(&sk, Context::Descriptor, b"hello").unwrap();
    assert_eq!(&whole.mldsa(), &deterministic.encode().as_slice());
}

#[test]
fn message_prime_layout() {
    let m_prime = message_prime(b"ab", b"").unwrap();
    assert_eq!(&m_prime[..32], b"CompositeAlgorithmSignatures2025");
    assert_eq!(&m_prime[32..62], b"COMPSIG-MLDSA65-Ed25519-SHA512");
    assert_eq!(m_prime[62], 2);
    assert_eq!(&m_prime[63..65], b"ab");
    // SHA-512("") begins cf83e135.
    assert_eq!(&m_prime[65..69], &[0xcf, 0x83, 0xe1, 0x35]);
    assert_eq!(m_prime.len(), 65 + 64);
    assert!(message_prime(&[0u8; 255], b"").is_some());
    assert!(message_prime(&[0u8; 256], b"").is_none());
}

#[test]
fn contexts_are_distinct_short_and_classified() {
    for (i, a) in Context::ALL.iter().enumerate() {
        assert!(a.as_bytes().len() <= 255 && a.as_bytes().starts_with(b"zaun/v1/"));
        for b in &Context::ALL[i + 1..] {
            assert_ne!(a.as_bytes(), b.as_bytes());
        }
    }
    let v1 = Context::ALL
        .iter()
        .filter(|c| c.status() == ContextStatus::V1);
    assert_eq!(v1.count(), 8);
    assert_eq!(Context::Checkpoint.status(), ContextStatus::Experimental);
    assert_eq!(
        Context::RegistryCatalog.status(),
        ContextStatus::Experimental
    );
    assert_eq!(
        Context::RegistryCatalog.as_bytes(),
        b"zaun/v1/registry-catalog"
    );
}

#[test]
fn secret_key_is_redacted_and_regenerates_its_public_key() {
    let sk = SecretKey::generate().unwrap();
    assert_eq!(format!("{sk:?}"), "SecretKey(<redacted>)");
    let pk = sk.public_key();
    assert_eq!(pk.as_bytes().len(), PUBLIC_KEY_LEN);
    let again = SecretKey::from_bytes(sk.expose_secret());
    assert_eq!(again.public_key(), pk);
    assert_ne!(SecretKey::generate().unwrap().public_key(), pk);
}

#[test]
fn hedged_signatures_differ_but_both_verify() {
    let sk = key(9);
    let pk = sk.public_key();
    let a = sign(&sk, Context::MemberKey, b"m").unwrap();
    let b = sign(&sk, Context::MemberKey, b"m").unwrap();
    assert_eq!(a.as_bytes().len(), SIGNATURE_LEN);
    assert_ne!(a.mldsa(), b.mldsa());
    // Ed25519 is deterministic.
    assert_eq!(a.ed25519(), b.ed25519());
    for sig in [&a, &b] {
        assert_eq!(verify(&pk, sig, Context::MemberKey, b"m", 1), Ok(()));
    }
}

#[test]
fn either_component_alone_is_rejected() {
    let sk = key(4);
    let pk = sk.public_key();
    let good = sign(&sk, Context::HostSession, b"m").unwrap();
    let other = sign(&key(5), Context::HostSession, b"m").unwrap();
    // Good ML-DSA half, foreign Ed25519 half, and the reverse.
    let mut mixed = good.as_bytes().to_vec();
    mixed[1 + 3_309..].copy_from_slice(other.ed25519());
    let mixed = Signature::from_bytes(&mixed).unwrap();
    assert_eq!(
        verify(&pk, &mixed, Context::HostSession, b"m", 1),
        Err(VerifyError::Ed25519)
    );
    let mut mixed = other.as_bytes().to_vec();
    mixed[1 + 3_309..].copy_from_slice(good.ed25519());
    let mixed = Signature::from_bytes(&mixed).unwrap();
    assert_eq!(
        verify(&pk, &mixed, Context::HostSession, b"m", 1),
        Err(VerifyError::MlDsa)
    );
}

#[test]
fn raw_verification_rejects_bad_lengths_and_long_contexts() {
    let sk = key(6);
    let pk = sk.public_key();
    let sig = sign(&sk, Context::Descriptor, b"m").unwrap();
    let (pk, sig) = (&pk.as_bytes()[1..], &sig.as_bytes()[1..]);
    let ctx = Context::Descriptor.as_bytes();
    assert_eq!(verify_raw(pk, sig, ctx, b"m"), Ok(()));
    assert_eq!(
        verify_raw(&pk[1..], sig, ctx, b"m"),
        Err(VerifyError::Malformed)
    );
    assert_eq!(
        verify_raw(pk, &sig[1..], ctx, b"m"),
        Err(VerifyError::Malformed)
    );
    assert_eq!(
        verify_raw(pk, sig, &[0u8; 256], b"m"),
        Err(VerifyError::ContextTooLong)
    );
}
