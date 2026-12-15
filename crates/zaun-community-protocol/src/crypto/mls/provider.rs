//! The OpenMLS crypto, randomness and provider bundle for [`super::CIPHERSUITE`].

use std::fmt;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use hpke::aead::AesGcm256;
use hpke::kdf::HkdfSha512;
use hpke::kem::XWing;
use hpke::{Deserializable, Kem, OpModeR, OpModeS, Serializable};
use openmls_traits::OpenMlsProvider;
use openmls_traits::crypto::OpenMlsCrypto;
use openmls_traits::random::OpenMlsRand;
use openmls_traits::storage::{CURRENT_VERSION, StorageProvider};
use openmls_traits::types::{
    AeadType, Ciphersuite, CryptoError, ExporterSecret, HashType, HpkeAeadType, HpkeCiphertext,
    HpkeConfig, HpkeKdfType, HpkeKemType, HpkeKeyPair, KemOutput, SignatureScheme,
};
use sha2::{Digest, Sha256, Sha384, Sha512};
use tls_codec::SecretVLBytes;
use zeroize::Zeroizing;

use super::{CIPHERSUITE, SIGNATURE_SCHEME};
use crate::crypto::rng::Predrawn;
use crate::crypto::{Context, SECRET_KEY_LEN, SecretKey, sign, verify};
use crate::ids::{RngError, fill_random};
use crate::keys::{PublicKey, Signature};

/// The suite byte below which a leaf signature is refused (suite 1 is the only one).
const MIN_SUITE: u8 = 0x01;

/// Every primitive of [`CIPHERSUITE`], and nothing else: any other algorithm is refused.
#[derive(Debug, Default, Clone, Copy)]
pub struct ZaunCrypto;

/// Randomness from the OS CSPRNG (`getrandom`).
#[derive(Debug, Default, Clone, Copy)]
pub struct ZaunRand;

/// [`ZaunCrypto`] and [`ZaunRand`] with the caller's MLS group storage.
pub struct MlsProvider<S> {
    crypto: ZaunCrypto,
    rand: ZaunRand,
    storage: S,
}

impl<S> fmt::Debug for MlsProvider<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MlsProvider").finish_non_exhaustive()
    }
}

impl<S> MlsProvider<S> {
    /// A provider over `storage`.
    pub const fn new(storage: S) -> Self {
        Self {
            crypto: ZaunCrypto,
            rand: ZaunRand,
            storage,
        }
    }

    /// The group storage.
    pub const fn storage_ref(&self) -> &S {
        &self.storage
    }

    /// The group storage, by value.
    pub fn into_storage(self) -> S {
        self.storage
    }
}

impl<S: StorageProvider<CURRENT_VERSION>> OpenMlsProvider for MlsProvider<S> {
    type CryptoProvider = ZaunCrypto;
    type RandProvider = ZaunRand;
    type StorageProvider = S;

    fn storage(&self) -> &S {
        &self.storage
    }

    fn crypto(&self) -> &ZaunCrypto {
        &self.crypto
    }

    fn rand(&self) -> &ZaunRand {
        &self.rand
    }
}

impl OpenMlsRand for ZaunRand {
    type Error = RngError;

    fn random_array<const N: usize>(&self) -> Result<[u8; N], RngError> {
        let mut out = [0u8; N];
        fill_random(&mut out)?;
        Ok(out)
    }

    fn random_vec(&self, len: usize) -> Result<Vec<u8>, RngError> {
        let mut out = vec![0u8; len];
        fill_random(&mut out)?;
        Ok(out)
    }
}

/// The only HPKE configuration of [`CIPHERSUITE`].
fn check_hpke(config: HpkeConfig) -> Result<(), CryptoError> {
    match config {
        HpkeConfig(
            HpkeKemType::XWingKemDraft6,
            HpkeKdfType::HkdfSha512,
            HpkeAeadType::AesGcm256,
        ) => Ok(()),
        HpkeConfig(HpkeKemType::XWingKemDraft6, HpkeKdfType::HkdfSha512, _) => {
            Err(CryptoError::UnsupportedAeadAlgorithm)
        }
        HpkeConfig(HpkeKemType::XWingKemDraft6, _, _) => Err(CryptoError::UnsupportedKdf),
        _ => Err(CryptoError::UnsupportedCiphersuite),
    }
}

fn public_key(pk_r: &[u8]) -> Result<<XWing as Kem>::PublicKey, CryptoError> {
    <XWing as Kem>::PublicKey::from_bytes(pk_r).map_err(|_| CryptoError::InvalidPublicKey)
}

fn private_key(sk_r: &[u8]) -> Result<<XWing as Kem>::PrivateKey, CryptoError> {
    <XWing as Kem>::PrivateKey::from_bytes(sk_r).map_err(|_| CryptoError::CryptoLibraryError)
}

fn encapped_key(enc: &[u8]) -> Result<<XWing as Kem>::EncappedKey, CryptoError> {
    <XWing as Kem>::EncappedKey::from_bytes(enc).map_err(|_| CryptoError::HpkeDecryptionError)
}

fn rng() -> Result<Predrawn, CryptoError> {
    Predrawn::new().map_err(|_| CryptoError::InsufficientRandomness)
}

/// Runs `$body` with `$h` bound to the SHA-2 type of `$hash`.
macro_rules! with_hash {
    ($hash:expr, $h:ident => $body:expr) => {
        match $hash {
            HashType::Sha2_256 => {
                type $h = Sha256;
                $body
            }
            HashType::Sha2_384 => {
                type $h = Sha384;
                $body
            }
            HashType::Sha2_512 => {
                type $h = Sha512;
                $body
            }
        }
    };
}

impl OpenMlsCrypto for ZaunCrypto {
    fn supports(&self, ciphersuite: Ciphersuite) -> Result<(), CryptoError> {
        if ciphersuite == CIPHERSUITE {
            Ok(())
        } else {
            Err(CryptoError::UnsupportedCiphersuite)
        }
    }

    fn supported_ciphersuites(&self) -> Vec<Ciphersuite> {
        vec![CIPHERSUITE]
    }

    fn hkdf_extract(
        &self,
        hash_type: HashType,
        salt: &[u8],
        ikm: &[u8],
    ) -> Result<SecretVLBytes, CryptoError> {
        Ok(with_hash!(hash_type, H => {
            let (prk, _) = Hkdf::<H>::extract(Some(salt), ikm);
            prk.to_vec().into()
        }))
    }

    fn hmac(
        &self,
        hash_type: HashType,
        key: &[u8],
        message: &[u8],
    ) -> Result<SecretVLBytes, CryptoError> {
        with_hash!(hash_type, H => {
            let mut m = <Hmac<H> as KeyInit>::new_from_slice(key)
                .map_err(|_| CryptoError::CryptoLibraryError)?;
            m.update(message);
            Ok(m.finalize().into_bytes().to_vec().into())
        })
    }

    fn hkdf_expand(
        &self,
        hash_type: HashType,
        prk: &[u8],
        info: &[u8],
        okm_len: usize,
    ) -> Result<SecretVLBytes, CryptoError> {
        with_hash!(hash_type, H => {
            let hk =
                Hkdf::<H>::from_prk(prk).map_err(|_| CryptoError::HkdfOutputLengthInvalid)?;
            let mut okm = vec![0u8; okm_len];
            hk.expand(info, &mut okm)
                .map_err(|_| CryptoError::HkdfOutputLengthInvalid)?;
            Ok(okm.into())
        })
    }

    fn hash(&self, hash_type: HashType, data: &[u8]) -> Result<Vec<u8>, CryptoError> {
        Ok(with_hash!(hash_type, H => H::digest(data).to_vec()))
    }

    fn aead_encrypt(
        &self,
        alg: AeadType,
        key: &[u8],
        data: &[u8],
        nonce: &[u8],
        aad: &[u8],
    ) -> Result<Vec<u8>, CryptoError> {
        if alg != AeadType::Aes256Gcm {
            return Err(CryptoError::UnsupportedAeadAlgorithm);
        }
        let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| CryptoError::InvalidLength)?;
        let nonce: [u8; 12] = nonce.try_into().map_err(|_| CryptoError::InvalidLength)?;
        cipher
            .encrypt(&Nonce::from(nonce), Payload { msg: data, aad })
            .map_err(|_| CryptoError::CryptoLibraryError)
    }

    fn aead_decrypt(
        &self,
        alg: AeadType,
        key: &[u8],
        ct_tag: &[u8],
        nonce: &[u8],
        aad: &[u8],
    ) -> Result<Vec<u8>, CryptoError> {
        if alg != AeadType::Aes256Gcm {
            return Err(CryptoError::UnsupportedAeadAlgorithm);
        }
        let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| CryptoError::InvalidLength)?;
        let nonce: [u8; 12] = nonce.try_into().map_err(|_| CryptoError::InvalidLength)?;
        cipher
            .decrypt(&Nonce::from(nonce), Payload { msg: ct_tag, aad })
            .map_err(|_| CryptoError::AeadDecryptionError)
    }

    /// A fresh member key: `(secret 64 B, composite public key 1 985 B)`. Members sign with the
    /// key the host registered ([`super::MemberSigner`]); this exists for OpenMLS's own uses.
    fn signature_key_gen(&self, alg: SignatureScheme) -> Result<(Vec<u8>, Vec<u8>), CryptoError> {
        if alg != SIGNATURE_SCHEME {
            return Err(CryptoError::UnsupportedSignatureScheme);
        }
        let sk = SecretKey::generate().map_err(|_| CryptoError::InsufficientRandomness)?;
        Ok((
            sk.expose_secret().to_vec(),
            sk.public_key().as_bytes().to_vec(),
        ))
    }

    fn verify_signature(
        &self,
        alg: SignatureScheme,
        data: &[u8],
        pk: &[u8],
        signature: &[u8],
    ) -> Result<(), CryptoError> {
        if alg != SIGNATURE_SCHEME {
            return Err(CryptoError::UnsupportedSignatureScheme);
        }
        let pk = PublicKey::from_bytes(pk).map_err(|_| CryptoError::InvalidPublicKey)?;
        let sig = Signature::from_bytes(signature).map_err(|_| CryptoError::InvalidSignature)?;
        verify(&pk, &sig, Context::MlsLeaf, data, MIN_SUITE)
            .map_err(|_| CryptoError::InvalidSignature)
    }

    fn sign(&self, alg: SignatureScheme, data: &[u8], key: &[u8]) -> Result<Vec<u8>, CryptoError> {
        if alg != SIGNATURE_SCHEME {
            return Err(CryptoError::UnsupportedSignatureScheme);
        }
        let bytes: Zeroizing<[u8; SECRET_KEY_LEN]> = Zeroizing::new(
            key.try_into()
                .map_err(|_| CryptoError::CryptoLibraryError)?,
        );
        let sk = SecretKey::from_bytes(&bytes);
        sign(&sk, Context::MlsLeaf, data)
            .map(|s| s.as_bytes().to_vec())
            .map_err(|_| CryptoError::CryptoLibraryError)
    }

    fn hpke_seal(
        &self,
        config: HpkeConfig,
        pk_r: &[u8],
        info: &[u8],
        aad: &[u8],
        ptxt: &[u8],
    ) -> Result<HpkeCiphertext, CryptoError> {
        check_hpke(config)?;
        let pk = public_key(pk_r)?;
        let (enc, ct) = hpke::single_shot_seal_with_rng::<AesGcm256, HkdfSha512, XWing>(
            &OpModeS::Base,
            &pk,
            info,
            ptxt,
            aad,
            &mut rng()?,
        )
        .map_err(|_| CryptoError::HpkeEncryptionError)?;
        Ok(HpkeCiphertext {
            kem_output: enc.to_bytes().to_vec().into(),
            ciphertext: ct.into(),
        })
    }

    fn hpke_open(
        &self,
        config: HpkeConfig,
        input: &HpkeCiphertext,
        sk_r: &[u8],
        info: &[u8],
        aad: &[u8],
    ) -> Result<Vec<u8>, CryptoError> {
        check_hpke(config)?;
        let sk = private_key(sk_r)?;
        let enc = encapped_key(input.kem_output.as_slice())?;
        hpke::single_shot_open::<AesGcm256, HkdfSha512, XWing>(
            &OpModeR::Base,
            &sk,
            &enc,
            info,
            input.ciphertext.as_slice(),
            aad,
        )
        .map_err(|_| CryptoError::HpkeDecryptionError)
    }

    fn hpke_setup_sender_and_export(
        &self,
        config: HpkeConfig,
        pk_r: &[u8],
        info: &[u8],
        exporter_context: &[u8],
        exporter_length: usize,
    ) -> Result<(KemOutput, ExporterSecret), CryptoError> {
        check_hpke(config)?;
        let pk = public_key(pk_r)?;
        let (enc, ctx) = hpke::setup_sender_with_rng::<AesGcm256, HkdfSha512, XWing>(
            &OpModeS::Base,
            &pk,
            info,
            &mut rng()?,
        )
        .map_err(|_| CryptoError::SenderSetupError)?;
        let mut out = vec![0u8; exporter_length];
        ctx.export(exporter_context, &mut out)
            .map_err(|_| CryptoError::ExporterError)?;
        Ok((enc.to_bytes().to_vec(), out.into()))
    }

    fn hpke_setup_receiver_and_export(
        &self,
        config: HpkeConfig,
        enc: &[u8],
        sk_r: &[u8],
        info: &[u8],
        exporter_context: &[u8],
        exporter_length: usize,
    ) -> Result<ExporterSecret, CryptoError> {
        check_hpke(config)?;
        let sk = private_key(sk_r)?;
        let enc = encapped_key(enc)?;
        let ctx =
            hpke::setup_receiver::<AesGcm256, HkdfSha512, XWing>(&OpModeR::Base, &sk, &enc, info)
                .map_err(|_| CryptoError::ReceiverSetupError)?;
        let mut out = vec![0u8; exporter_length];
        ctx.export(exporter_context, &mut out)
            .map_err(|_| CryptoError::ExporterError)?;
        Ok(out.into())
    }

    fn derive_hpke_keypair(
        &self,
        config: HpkeConfig,
        ikm: &[u8],
    ) -> Result<HpkeKeyPair, CryptoError> {
        check_hpke(config)?;
        let (sk, pk) = XWing::derive_keypair(ikm);
        Ok(HpkeKeyPair {
            private: sk.to_bytes().to_vec().into(),
            public: pk.to_bytes().to_vec(),
        })
    }
}
