//! RFC 9605 Appendix C.1 (every header vector) and C.3 (suite `0x0005`).

use hkdf::Hkdf;
use sha2::Sha512;

use super::hex::unhex;
use crate::crypto::voice::VoiceError;
use crate::crypto::voice::sframe::{FrameOpener, FrameSealer, Header, derive_key_salt};

const HEADERS: &[(u64, u64, &str)] = &include!("sframe-headers.rs");

#[test]
fn rfc9605_c1_every_header_encodes_and_decodes() {
    assert_eq!(HEADERS.len(), 289);
    for &(kid, ctr, hex) in HEADERS {
        let bytes = unhex(hex);
        let header = Header { kid, ctr };
        assert_eq!(header.to_bytes(), bytes, "encode kid={kid:#x} ctr={ctr:#x}");
        assert_eq!(
            Header::parse(&bytes),
            Ok((header, bytes.len())),
            "decode {hex}"
        );
    }
}

#[test]
fn non_minimal_and_truncated_headers_are_rejected() {
    // KID 5 written in one extended byte (X=1, KLEN=0) instead of inline.
    assert_eq!(Header::parse(&[0x80, 0x05]), Err(VoiceError::Header));
    // CTR 0x0100 with a leading zero byte (CLEN=2 for a 2-byte value is minimal; 3 is not).
    assert_eq!(
        Header::parse(&[0x0a, 0x00, 0x01, 0x00]),
        Err(VoiceError::Header)
    );
    assert_eq!(Header::parse(&[0x09, 0x01]), Err(VoiceError::Header));
    assert_eq!(Header::parse(&[]), Err(VoiceError::Header));
    assert_eq!(
        Header::parse(&[0x09, 0x01, 0x00]),
        Ok((Header { kid: 0, ctr: 0x100 }, 3))
    );
}

#[test]
fn rfc9605_c3_aes_256_gcm_sha512_128() {
    let kid = 0x123;
    let ctr = 0x4567;
    let base_key = unhex("000102030405060708090a0b0c0d0e0f");
    let (secret, _) = Hkdf::<Sha512>::extract(Some(&[]), &base_key);
    assert_eq!(
        secret.as_slice(),
        unhex(
            "0fc3ea6de6aac97a35f194cf9bed94d4 b5230f1cb45a785c9fe5dce9c188938a
             b6ba005bc4c0a19181599e9d1bcf7b74 aca48b60bf5e254e546d809313e083a3"
        )
    );
    let (key, salt) = derive_key_salt(kid, &base_key);
    assert_eq!(
        key.as_slice(),
        unhex("d3e27b0d4a5ae9e55df01a70e6d4d28d 969b246e2936f4b7a5d9b494da6b9633")
    );
    assert_eq!(salt.to_vec(), unhex("84991c167b8cd23c93708ec7"));
    let metadata = unhex("4945544620534672616d65205747");
    let pt = unhex("64726166742d696574662d736672616d 652d656e63");
    let ct = unhex(
        "990123456794f509d36e9beacb0e261d 99c7d1e972f1fed787d4049f17ca2135
         3c1cc24d56ceabced279",
    );
    let sealer = FrameSealer::from_raw(&base_key, kid);
    assert_eq!(sealer.seal_at(ctr, &metadata, &pt).unwrap(), ct);
    let mut opener = FrameOpener::from_raw(&base_key, kid);
    assert_eq!(opener.open(&metadata, &ct).unwrap(), pt);
    assert_eq!(opener.open(&metadata, &ct), Err(VoiceError::Replay));
}
