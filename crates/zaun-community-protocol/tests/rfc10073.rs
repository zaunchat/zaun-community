//! RFC 10073 `id-MLDSA65-Ed25519-SHA512`: the official test vector (lamps-wg
//! `draft-composite-sigs` `testvectors.json`) through the public `crypto` API, plus round trips
//! for every protocol context.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use zaun_community_protocol::crypto::{
    self, Context, SECRET_KEY_LEN, SecretKey, VerifyError, verify, verify_raw,
};
use zaun_community_protocol::keys::{PublicKey, Signature};

struct Vector {
    m: Vec<u8>,
    ctx: Vec<u8>,
    pk: Vec<u8>,
    sk: Vec<u8>,
    s: Vec<u8>,
    s_with_context: Vec<u8>,
}

fn vector() -> Vector {
    let text = include_str!("data/rfc10073-mldsa65-ed25519.json");
    let json: serde_json::Value = serde_json::from_str(text).unwrap();
    let field = |name: &str| STANDARD.decode(json[name].as_str().unwrap()).unwrap();
    assert_eq!(json["tcId"], "id-MLDSA65-Ed25519-SHA512");
    Vector {
        m: field("m"),
        ctx: field("ctx"),
        pk: field("pk"),
        sk: field("sk"),
        s: field("s"),
        s_with_context: field("sWithContext"),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn official_vector_sizes() {
    let v = vector();
    assert_eq!((v.pk.len(), v.sk.len()), (1_984, 64));
    assert_eq!((v.s.len(), v.s_with_context.len()), (3_373, 3_373));
}

#[test]
fn official_signature_with_empty_context_verifies() {
    let v = vector();
    assert_eq!(verify_raw(&v.pk, &v.s, b"", &v.m), Ok(()));
    // The same signature is not valid under the vector's context.
    assert!(verify_raw(&v.pk, &v.s, &v.ctx, &v.m).is_err());
}

#[test]
fn official_signature_with_context_verifies() {
    let v = vector();
    assert_eq!(verify_raw(&v.pk, &v.s_with_context, &v.ctx, &v.m), Ok(()));
    assert!(verify_raw(&v.pk, &v.s_with_context, b"", &v.m).is_err());
}

#[test]
fn official_secret_key_regenerates_the_public_key() {
    let v = vector();
    let sk = SecretKey::from_bytes(&<[u8; SECRET_KEY_LEN]>::try_from(v.sk.as_slice()).unwrap());
    let pk = sk.public_key();
    assert_eq!(pk.as_bytes()[0], 0x01);
    assert_eq!(&pk.as_bytes()[1..], v.pk.as_slice());
}

#[test]
fn tampering_with_the_message_or_either_half_fails() {
    let v = vector();
    let mut m = v.m.clone();
    m[0] ^= 1;
    // Both halves fail; Ed25519 is checked first and stops the check.
    assert_eq!(
        verify_raw(&v.pk, &v.s_with_context, &v.ctx, &m),
        Err(VerifyError::Ed25519)
    );
    let mut s = v.s_with_context.clone();
    s[100] ^= 1;
    assert_eq!(verify_raw(&v.pk, &s, &v.ctx, &v.m), Err(VerifyError::MlDsa));
    let mut s = v.s_with_context.clone();
    s[3_309 + 5] ^= 1;
    assert_eq!(
        verify_raw(&v.pk, &s, &v.ctx, &v.m),
        Err(VerifyError::Ed25519)
    );
    let mut ctx = v.ctx.clone();
    ctx.push(b'.');
    assert!(verify_raw(&v.pk, &v.s_with_context, &ctx, &v.m).is_err());
}

#[test]
fn identifiers_match_an_independent_sha3_computation() {
    // Expected values computed with Python `hashlib.sha3_256` over the domain, 0x00 and the
    // vector's public key with the suite byte 0x01 prepended (specification §2); for the
    // community id, followed by a genesis commitment of 32 bytes 0x5a.
    let v = vector();
    let mut encoded = vec![0x01];
    encoded.extend_from_slice(&v.pk);
    let pk = PublicKey::from_bytes(&encoded).unwrap();
    assert_eq!(
        hex(crypto::community_id(&pk, &[0x5a; 32]).as_bytes()),
        "f5305d456c7f4531aaa573dd7bf2108c85be3a6ac60681a889b226a1a9f34dc3"
    );
    assert_eq!(
        hex(&crypto::next_root_hash(&pk)),
        "972a831d8df7411bf09355e5252af23c2bb1de7ec17a288fc329cdb0755ef77e"
    );
    assert_eq!(
        hex(crypto::host_id(&pk).as_bytes()),
        "f196bf16f429eea8bd93f4d86c11260cbbdb4199119b6a51266f5ad0c6f01ebd"
    );
    assert_eq!(
        hex(&crypto::content_hash(b"")),
        "a7ffc6f8bf1ed76651c14756a061d662f580ff4de43b49fa82d80a4b80f8434a"
    );
}

#[test]
fn every_context_round_trips_and_is_bound_to_its_context() {
    let sk = SecretKey::from_bytes(&[0x42; SECRET_KEY_LEN]);
    let pk = sk.public_key();
    for ctx in Context::ALL {
        let sig = crypto::sign(&sk, ctx, b"canonical bytes").unwrap();
        assert_eq!(
            verify(&pk, &sig, ctx, b"canonical bytes", 1),
            Ok(()),
            "{ctx:?}"
        );
        let det = crypto::sign_deterministic(&sk, ctx, b"canonical bytes").unwrap();
        assert_eq!(verify(&pk, &det, ctx, b"canonical bytes", 1), Ok(()));
        for other in Context::ALL.into_iter().filter(|o| *o != ctx) {
            assert!(verify(&pk, &sig, other, b"canonical bytes", 1).is_err());
        }
        // Raw verification with the context bytes agrees with the typed API.
        assert_eq!(
            verify_raw(
                &pk.as_bytes()[1..],
                &sig.as_bytes()[1..],
                ctx.as_bytes(),
                b"canonical bytes"
            ),
            Ok(())
        );
    }
}

#[test]
fn wrong_key_and_min_suite_are_enforced() {
    let sk = SecretKey::from_bytes(&[1; SECRET_KEY_LEN]);
    let pk = sk.public_key();
    let sig = crypto::sign(&sk, Context::Descriptor, b"B").unwrap();
    assert_eq!(verify(&pk, &sig, Context::Descriptor, b"B", 0x01), Ok(()));
    assert_eq!(
        verify(&pk, &sig, Context::Descriptor, b"B", 0x02),
        Err(VerifyError::SuiteBelowMinimum {
            suite: 1,
            min_suite: 2
        })
    );
    let other = SecretKey::from_bytes(&[2; SECRET_KEY_LEN]).public_key();
    assert!(verify(&other, &sig, Context::Descriptor, b"B", 1).is_err());
    // Unknown suite bytes never reach verification: the encodings reject them.
    let mut bad = sig.as_bytes().to_vec();
    bad[0] = 0x02;
    assert!(Signature::from_bytes(&bad).is_err());
    bad[0] = 0x00;
    assert!(Signature::from_bytes(&bad).is_err());
}
