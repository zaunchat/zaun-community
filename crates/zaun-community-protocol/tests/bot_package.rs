//! `BotPackage` and the `.zbot` container (specification §4.9).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "signed_fixtures.rs"]
mod fixtures;

use std::cmp::Ordering;

use fixtures::*;
use zaun_community_protocol::crypto::{self, Context, content_hash, publisher_id};
use zaun_community_protocol::encoding::DecodeError;
use zaun_community_protocol::keys::{PUBLIC_KEY_LEN, SIGNATURE_LEN};
use zaun_community_protocol::limits::{BOT_COMPONENT_MAX, BOT_MANIFEST_MAX};
use zaun_community_protocol::signed::{
    BotPackage, PackageError, SignedObject, compare_versions, parse_package, valid_app_id,
    valid_version, valid_world, verify_package, write_package, write_unsigned_package,
};

const MANIFEST: &[u8] = br#"{"app_id":"chat.zaun.ping","version":"1.2.3-beta.1","name":"Ping"}"#;
const COMPONENT: &[u8] = b"\0asm fake component bytes";

fn header() -> BotPackage {
    BotPackage {
        manifest_sha3: content_hash(MANIFEST),
        component_sha3: content_hash(COMPONENT),
        ..bot_package()
    }
}

fn signed_file() -> Vec<u8> {
    let signed = header().sign(&key(PUBLISHER)).unwrap();
    write_package(&signed, MANIFEST, COMPONENT).unwrap()
}

fn verify(file: &[u8], allow_unsigned: bool) -> Result<bool, PackageError> {
    verify_package(parse_package(file)?, allow_unsigned).map(|v| v.signed())
}

#[test]
fn signed_package_round_trips() {
    let file = signed_file();
    assert_eq!(&file[..5], b"ZBOT\x01");
    let parsed = parse_package(&file).unwrap();
    assert_eq!(parsed.header, header());
    let verified = verify_package(parsed, false).unwrap();
    assert_eq!(
        verified.publisher,
        Some(publisher_id(&key(PUBLISHER).public_key()))
    );
    assert_eq!(verified.manifest, MANIFEST);
    assert_eq!(verified.component, COMPONENT);
    assert_eq!(
        verified.header_hash,
        content_hash(&header().to_bytes().unwrap())
    );
}

#[test]
fn encoding_is_deterministic_and_reencodes() {
    let a = header().to_bytes().unwrap();
    assert_eq!(a, header().to_bytes().unwrap());
    assert_eq!(
        BotPackage::decode_unverified(&a)
            .unwrap()
            .to_bytes()
            .unwrap(),
        a
    );
    // format, then "zaun-bot/v1" with its u32 length.
    assert_eq!(&a[..16], b"\x01\0\0\0\x0bzaun-bot/v1");
}

#[test]
fn signature_is_bound_to_the_bot_package_context() {
    let bytes = header().to_bytes().unwrap();
    let sig = crypto::sign(&key(PUBLISHER), Context::ExportManifest, &bytes).unwrap();
    let mut file = signed_file();
    let start = 5 + 4 + bytes.len();
    file[start..start + SIGNATURE_LEN].copy_from_slice(sig.as_bytes());
    assert!(matches!(
        verify(&file, false),
        Err(PackageError::Signature(_))
    ));
    // Signed by another key than the one in the header.
    let other = header().sign(&key(HOST)).unwrap();
    let file = write_package(&other, MANIFEST, COMPONENT).unwrap();
    assert!(matches!(
        verify(&file, true),
        Err(PackageError::Signature(_))
    ));
}

#[test]
fn tampered_manifest_or_component_is_rejected() {
    let signed = header().sign(&key(PUBLISHER)).unwrap();
    let manifest = br#"{"app_id":"chat.zaun.ping","version":"1.2.3-beta.1","name":"Pong"}"#;
    let file = write_package(&signed, manifest, COMPONENT).unwrap();
    assert_eq!(verify(&file, false), Err(PackageError::ManifestHash));
    let file = write_package(&signed, MANIFEST, b"\0asm other").unwrap();
    assert_eq!(verify(&file, false), Err(PackageError::ComponentHash));
}

#[test]
fn manifest_ids_must_match_the_header() {
    let manifest = br#"{"app_id":"chat.zaun.other","version":"1.2.3-beta.1"}"#;
    let h = BotPackage {
        manifest_sha3: content_hash(manifest),
        ..header()
    };
    let file = write_package(&h.sign(&key(PUBLISHER)).unwrap(), manifest, COMPONENT).unwrap();
    assert_eq!(verify(&file, false), Err(PackageError::Manifest));
    let h = BotPackage {
        manifest_sha3: content_hash(b"not json"),
        ..header()
    };
    let file = write_package(&h.sign(&key(PUBLISHER)).unwrap(), b"not json", COMPONENT).unwrap();
    assert_eq!(verify(&file, false), Err(PackageError::Manifest));
}

#[test]
fn unsigned_only_when_allowed() {
    let file = write_unsigned_package(&header(), MANIFEST, COMPONENT).unwrap();
    assert_eq!(verify(&file, false), Err(PackageError::Unsigned));
    assert_eq!(verify(&file, true), Ok(false));
    assert_eq!(verify(&signed_file(), true), Ok(true));
    // The unsigned writer always writes the all-zero publisher key.
    let parsed = parse_package(&file).unwrap();
    assert_eq!(parsed.header.publisher_key, None);
}

#[test]
fn a_zero_signature_beside_a_publisher_key_is_not_unsigned() {
    // A signed file whose signature was zeroed still names a publisher: it is a signature
    // that fails, even on a host that accepts unsigned packages (§4.9).
    let mut file = signed_file();
    let header_len = header().to_bytes().unwrap().len();
    // "ZBOT", the container version, the header's 4-byte length, the header.
    let at = 9 + header_len;
    file[at..at + SIGNATURE_LEN].fill(0);
    let parsed = parse_package(&file).unwrap();
    assert!(parsed.header.publisher_key.is_some());
    assert!(matches!(
        verify(&file, true),
        Err(PackageError::Signature(_))
    ));
}

#[test]
fn trailing_truncated_and_foreign_files_are_rejected() {
    let mut file = signed_file();
    file.push(0);
    assert_eq!(
        parse_package(&file),
        Err(PackageError::Malformed(DecodeError::TrailingBytes(1)))
    );
    let file = signed_file();
    assert!(parse_package(&file[..file.len() - 1]).is_err());
    let mut bad = signed_file();
    bad[0] = b'X';
    assert!(parse_package(&bad).is_err());
    let mut bad = signed_file();
    bad[4] = 2;
    assert!(parse_package(&bad).is_err());
}

#[test]
fn oversize_parts_are_rejected() {
    let signed = header().sign(&key(PUBLISHER)).unwrap();
    let big = vec![b' '; BOT_MANIFEST_MAX + 1];
    assert!(write_package(&signed, &big, COMPONENT).is_err());
    let big = vec![0u8; BOT_COMPONENT_MAX + 1];
    assert!(write_package(&signed, MANIFEST, &big).is_err());
    // A length prefix above the limit is refused before reading the bytes.
    let mut file = signed_file();
    let at = file.len() - COMPONENT.len() - 4;
    let too_long = u32::try_from(BOT_COMPONENT_MAX + 1).unwrap();
    file[at..at + 4].copy_from_slice(&too_long.to_be_bytes());
    assert!(matches!(
        parse_package(&file),
        Err(PackageError::Malformed(DecodeError::OverLimit { .. }))
    ));
}

#[test]
fn field_rules_hold_on_encode_and_decode() {
    for bad in [
        "ping",
        "Chat.zaun.ping",
        "chat..ping",
        "chat.zaun_ping",
        ".a.b",
        "a.",
    ] {
        assert!(!valid_app_id(bad), "{bad}");
        let h = BotPackage {
            app_id: bad.to_owned(),
            ..header()
        };
        assert!(h.to_bytes().is_err());
    }
    assert!(!valid_app_id(&format!("a.{}", "b".repeat(63))));
    assert!(valid_app_id("a.b"));
    for bad in [
        "1.2",
        "01.2.3",
        "1.2.3+build",
        "1.2.3-",
        "1.2.3-01",
        "v1.2.3",
        "",
    ] {
        assert!(!valid_version(bad), "{bad}");
        let h = BotPackage {
            version: bad.to_owned(),
            ..header()
        };
        assert!(h.to_bytes().is_err());
    }
    assert!(valid_version("0.0.0-rc.1.x-y"));
    assert!(valid_world("zaun:bot/bot@0.1.0"));
    assert!(!valid_world("zaun:bot/other@0.1.0"));
    assert!(!valid_world("zaun:bot/bot@0.1"));
    // A header that breaks a rule does not decode either.
    let mut bytes = header().to_bytes().unwrap();
    let at = 1 + 4 + 11 + 4;
    bytes[at] = b'C';
    assert_eq!(
        BotPackage::decode_unverified(&bytes),
        Err(DecodeError::Invalid("app_id"))
    );
}

#[test]
fn versions_follow_semver_precedence() {
    let order = [
        "1.0.0-alpha",
        "1.0.0-alpha.1",
        "1.0.0-alpha.beta",
        "1.0.0-beta",
        "1.0.0-beta.2",
        "1.0.0-beta.11",
        "1.0.0-rc.1",
        "1.0.0",
        "1.0.1",
        "1.10.0",
        "2.0.0",
    ];
    for pair in order.windows(2) {
        assert_eq!(
            compare_versions(pair[0], pair[1]),
            Some(Ordering::Less),
            "{pair:?}"
        );
        assert_eq!(compare_versions(pair[1], pair[0]), Some(Ordering::Greater));
    }
    assert_eq!(compare_versions("1.0.0", "1.0.0"), Some(Ordering::Equal));
    assert_eq!(compare_versions("1.0", "1.0.0"), None);
    // Numeric pre-release identifiers compare as numbers even past u64::MAX.
    assert_eq!(
        compare_versions("1.0.0-99999999999999999999", "1.0.0-100000000000000000000"),
        Some(Ordering::Less)
    );
    assert_eq!(
        compare_versions("1.0.0-18446744073709551616", "1.0.0-a"),
        Some(Ordering::Less)
    );
}

#[test]
fn an_all_zero_publisher_key_marks_an_unsigned_package() {
    // `zbot pack --unsigned` writes the key as PUBLIC_KEY_LEN zero bytes.
    let unsigned = BotPackage {
        publisher_key: None,
        ..header()
    };
    let bytes = unsigned.to_bytes().unwrap();
    assert_eq!(BotPackage::decode_unverified(&bytes).unwrap(), unsigned);
    let file = write_unsigned_package(&unsigned, MANIFEST, COMPONENT).unwrap();
    assert_eq!(verify(&file, true), Ok(false));
    assert_eq!(verify(&file, false), Err(PackageError::Unsigned));
    // A signature needs a real key.
    let signed = header().sign(&key(PUBLISHER)).unwrap();
    let mut forged = write_package(&signed, MANIFEST, COMPONENT).unwrap();
    let at = bytes
        .windows(PUBLIC_KEY_LEN)
        .position(|w| w.iter().all(|b| *b == 0))
        .unwrap();
    let real = header().to_bytes().unwrap();
    let mut zeroed = real.clone();
    zeroed[at..at + PUBLIC_KEY_LEN].fill(0);
    // The header follows "ZBOT", the container version and its 4-byte length.
    forged.splice(9..9 + real.len(), zeroed);
    assert!(matches!(
        verify(&forged, true),
        Err(PackageError::Signature(_))
    ));
    // Suite byte 0 with anything else after it is not a key.
    let mut bad = bytes;
    bad[at + 1_000] = 1;
    assert!(BotPackage::decode_unverified(&bad).is_err());
}

#[test]
fn packages_from_zbot_pack_unsigned_verify() {
    // The zaun-bot checkout next to this one, when present (its `dist/` holds the examples
    // `zbot pack --unsigned` wrote); skipped otherwise.
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../zaun-bot/dist");
    let Ok(entries) = std::fs::read_dir(dir) else {
        eprintln!("{dir} not present; skipped");
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "zbot") {
            let file = std::fs::read(&path).unwrap();
            assert_eq!(verify(&file, true), Ok(false), "{}", path.display());
        }
    }
}
