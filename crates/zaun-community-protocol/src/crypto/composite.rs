//! RFC 10073 composite signing and verification (specification §3.3).

use ed25519_dalek::Signer as _;
use ml_dsa::{B32, MlDsa65};
use sha2::{Digest, Sha512};
use zeroize::Zeroizing;

use super::context::Context;
use super::error::{SignError, VerifyError};
use super::secret::SecretKey;
use crate::ids::fill_random;
use crate::keys::{
    ED25519_PK_LEN, ED25519_SIG_LEN, MLDSA65_PK_LEN, MLDSA65_SIG_LEN, PublicKey, Signature, Suite,
};

/// RFC 10073 `Prefix` (ASCII, 32 bytes).
pub const PREFIX: &[u8; 32] = b"CompositeAlgorithmSignatures2025";
/// RFC 10073 `Label` for `id-MLDSA65-Ed25519-SHA512` (ASCII, 30 bytes); the ML-DSA context.
pub const LABEL: &[u8; 30] = b"COMPSIG-MLDSA65-Ed25519-SHA512";
// FIPS 204 Algorithm 2 prefix for the ML-DSA context `Label`: 0x00 (pure) ‖ len(Label).
const MLDSA_CTX_PREFIX: [u8; 2] = [0x00, 30];
const _: () = assert!(LABEL.len() == MLDSA_CTX_PREFIX[1] as usize);

/// `M' = Prefix ‖ Label ‖ len(ctx) u8 ‖ ctx ‖ SHA-512(M)`, or `None` when `ctx` exceeds
/// 255 bytes.
#[must_use]
pub fn message_prime(ctx: &[u8], message: &[u8]) -> Option<Vec<u8>> {
    let len = u8::try_from(ctx.len()).ok()?;
    let mut out = Vec::with_capacity(PREFIX.len() + LABEL.len() + 1 + ctx.len() + 64);
    out.extend_from_slice(PREFIX);
    out.extend_from_slice(LABEL);
    out.push(len);
    out.extend_from_slice(ctx);
    out.extend_from_slice(&Sha512::digest(message));
    Some(out)
}

/// Signs `message` (the canonical bytes `B`) with context `ctx`, hedged: ML-DSA draws 32 fresh
/// bytes from the OS CSPRNG (FIPS 204 Algorithm 2 with the context prefix built here).
///
/// # Errors
/// [`SignError::Rng`] when the CSPRNG fails.
pub fn sign(sk: &SecretKey, ctx: Context, message: &[u8]) -> Result<Signature, SignError> {
    let mut rnd = Zeroizing::new([0u8; 32]);
    fill_random(rnd.as_mut())?;
    let m_prime = message_prime(ctx.as_bytes(), message).ok_or(SignError::ContextTooLong)?;
    let rnd = Zeroizing::new(B32::from(*rnd));
    let mldsa = sk
        .mldsa()
        .sign_internal(&[&MLDSA_CTX_PREFIX, LABEL, &m_prime], &rnd);
    let ed = sk.ed25519().sign(&m_prime);
    Ok(assemble_signature(&mldsa.encode(), &ed.to_bytes()))
}

/// Deterministic signing (FIPS 204 deterministic variant). **Golden test vectors only**; real
/// signatures use [`sign`].
///
/// # Errors
/// [`SignError::MlDsa`] if ML-DSA signing fails.
pub fn sign_deterministic(
    sk: &SecretKey,
    ctx: Context,
    message: &[u8],
) -> Result<Signature, SignError> {
    let m_prime = message_prime(ctx.as_bytes(), message).ok_or(SignError::ContextTooLong)?;
    let mldsa = sk
        .mldsa()
        .sign_deterministic(&m_prime, LABEL)
        .map_err(|_| SignError::MlDsa)?;
    let ed = sk.ed25519().sign(&m_prime);
    Ok(assemble_signature(&mldsa.encode(), &ed.to_bytes()))
}

/// Verifies `sig` over `message` with context `ctx` against `pk` (§3.3 steps 1–5).
///
/// `min_suite` is the community's minimum suite (§4.1), or `0x01` outside a community.
///
/// # Errors
/// [`VerifyError`] on a suite mismatch or downgrade, or when either component fails.
pub fn verify(
    pk: &PublicKey,
    sig: &Signature,
    ctx: Context,
    message: &[u8],
    min_suite: u8,
) -> Result<(), VerifyError> {
    let (key, suite) = (pk.suite().byte(), sig.suite().byte());
    if key != suite {
        return Err(VerifyError::SuiteMismatch { key, sig: suite });
    }
    if suite < min_suite || suite != Suite::MlDsa65Ed25519.byte() {
        return Err(VerifyError::SuiteBelowMinimum { suite, min_suite });
    }
    verify_raw(
        &pk.as_bytes()[1..],
        &sig.as_bytes()[1..],
        ctx.as_bytes(),
        message,
    )
}

/// RFC 10073 `id-MLDSA65-Ed25519-SHA512` verification over raw components (no suite byte):
/// `pk = mldsaPK ‖ edPK` (1 984 B), `sig = mldsaSig ‖ edSig` (3 373 B), any `ctx` ≤ 255 B.
/// Both components must verify. Ed25519, the cheaper one, is checked first: a signature it
/// rejects is refused without the ML-DSA check, so a forged signature costs the verifier
/// little; a valid signature always runs both. Protocol code uses [`verify`]; this exists
/// for the RFC test vectors, whose `ctx` is not a protocol context.
///
/// # Errors
/// [`VerifyError`] for malformed input or when either component fails
/// ([`VerifyError::Ed25519`] when both do).
pub fn verify_raw(pk: &[u8], sig: &[u8], ctx: &[u8], message: &[u8]) -> Result<(), VerifyError> {
    if pk.len() != MLDSA65_PK_LEN + ED25519_PK_LEN || sig.len() != MLDSA65_SIG_LEN + ED25519_SIG_LEN
    {
        return Err(VerifyError::Malformed);
    }
    let m_prime = message_prime(ctx, message).ok_or(VerifyError::ContextTooLong)?;
    let (ml_pk, ed_pk) = pk.split_at(MLDSA65_PK_LEN);
    let (ml_sig, ed_sig) = sig.split_at(MLDSA65_SIG_LEN);
    if !verify_ed25519(ed_pk, ed_sig, &m_prime)? {
        return Err(VerifyError::Ed25519);
    }
    if !verify_mldsa(ml_pk, ml_sig, &m_prime)? {
        return Err(VerifyError::MlDsa);
    }
    Ok(())
}

fn verify_mldsa(pk: &[u8], sig: &[u8], m_prime: &[u8]) -> Result<bool, VerifyError> {
    let pk = pk.try_into().map_err(|_| VerifyError::Malformed)?;
    let sig = sig.try_into().map_err(|_| VerifyError::Malformed)?;
    let vk = ml_dsa::VerifyingKey::<MlDsa65>::decode(pk);
    Ok(ml_dsa::Signature::<MlDsa65>::decode(sig)
        .is_some_and(|sig| vk.verify_with_context(m_prime, LABEL, &sig)))
}

fn verify_ed25519(pk: &[u8], sig: &[u8], m_prime: &[u8]) -> Result<bool, VerifyError> {
    let pk: &[u8; ED25519_PK_LEN] = pk.try_into().map_err(|_| VerifyError::Malformed)?;
    let sig: &[u8; ED25519_SIG_LEN] = sig.try_into().map_err(|_| VerifyError::Malformed)?;
    let Ok(vk) = ed25519_dalek::VerifyingKey::from_bytes(pk) else {
        return Ok(false);
    };
    let sig = ed25519_dalek::Signature::from_bytes(sig);
    Ok(vk.verify_strict(m_prime, &sig).is_ok())
}

fn suite_prefixed(mldsa: &[u8], ed: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(1 + mldsa.len() + ed.len());
    out.push(Suite::MlDsa65Ed25519.byte());
    out.extend_from_slice(mldsa);
    out.extend_from_slice(ed);
    out
}

#[allow(
    clippy::expect_used,
    reason = "component lengths are fixed by the types"
)]
pub(super) fn assemble_public_key(mldsa: &[u8], ed: &[u8]) -> PublicKey {
    PublicKey::from_bytes(&suite_prefixed(mldsa, ed)).expect("suite-1 public key layout")
}

#[allow(
    clippy::expect_used,
    reason = "component lengths are fixed by the types"
)]
fn assemble_signature(mldsa: &[u8], ed: &[u8]) -> Signature {
    Signature::from_bytes(&suite_prefixed(mldsa, ed)).expect("suite-1 signature layout")
}
