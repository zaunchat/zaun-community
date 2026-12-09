//! Golden vectors for every v1 signed object and context (specification §3.5, §4): fixed test
//! seeds, deterministic signatures, canonical bytes pinned in `tests/data/signed-golden.json`.
//!
//! Regenerate (only after an intended format change) with
//! `ZAUN_WRITE_GOLDEN=1 cargo test -p zaun-community-protocol --test it signed_golden::`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::signed_fixtures as fixtures;

use fixtures::*;
use zaun_community_protocol::crypto::{self, Context, ContextStatus};
use zaun_community_protocol::ids::{CommunityId, HostId};
use zaun_community_protocol::json::SignedJson;
use zaun_community_protocol::keys::{PublicKey, Signature};
use zaun_community_protocol::signed::{
    BotPackage, CommunityDescriptor, ExportApproval, ExportManifest, HostDelegation,
    HostSessionProof, MemberKeyRegistration, MemberReauth, RootRotation, Signed, SignedObject,
};

const PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/signed-golden.json");

struct Vector {
    name: &'static str,
    ctx: Context,
    seed: u8,
    bytes: Vec<u8>,
    sig: Signature,
}

fn vector<T: SignedObject>(name: &'static str, seed: u8, object: T) -> Vector {
    let signed = object.sign_deterministic(&key(seed)).unwrap();
    Vector {
        name,
        ctx: T::CONTEXT,
        seed,
        bytes: signed.bytes().to_vec(),
        sig: signed.signature().clone(),
    }
}

fn computed() -> Vec<Vector> {
    let community = genesis_community();
    let delegation = delegation(community, 1);
    let rotation = rotation(1, ROOT0, ROOT1);
    vec![
        vector(
            "descriptor",
            ROOT0,
            descriptor(ROOT0, 1, vec![], Some(&delegation)),
        ),
        vector("delegation", ROOT0, delegation),
        vector("root-rotation", ROOT1, rotation),
        vector("member-key", MEMBER, registration([0xc3; 32])),
        vector(
            "host-session",
            HOST,
            session_proof([0xb2; 32], Some((community, 1))),
        ),
        vector("member-reauth", MEMBER, reauth([0xc4; 32], 2)),
        vector("export-manifest", HOST, manifest(2)),
        vector("bot-package", PUBLISHER, bot_package()),
        vector("export-approval", ROOT0, approval()),
    ]
}

fn to_json(vectors: &[Vector]) -> serde_json::Value {
    let entries: Vec<_> = vectors
        .iter()
        .map(|v| {
            serde_json::json!({
                "name": v.name,
                "ctx": String::from_utf8(v.ctx.as_bytes().to_vec()).unwrap(),
                "seed": hex(&[v.seed; 64]),
                "pk": hex(key(v.seed).public_key().as_bytes()),
                "bytes": hex(&v.bytes),
                "bytes_sha3_256": hex(&crypto::content_hash(&v.bytes)),
                "sig": hex(v.sig.as_bytes()),
            })
        })
        .collect();
    serde_json::json!({
        "note": "Zaun signed-object golden vectors: deterministic ML-DSA-65 + Ed25519 (RFC 10073 suite 1) over canonical bytes. Hex. Test seeds, not secrets.",
        "vectors": entries,
    })
}

#[test]
fn golden_vectors_match_the_pinned_file() {
    let computed = computed();
    if std::env::var_os("ZAUN_WRITE_GOLDEN").is_some() {
        let text = serde_json::to_string_pretty(&to_json(&computed)).unwrap();
        std::fs::write(PATH, text + "\n").unwrap();
    }
    let pinned: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(PATH).unwrap()).unwrap();
    assert_eq!(pinned, to_json(&computed));
    for entry in pinned["vectors"].as_array().unwrap() {
        let field = |name: &str| unhex(entry[name].as_str().unwrap());
        let pk = PublicKey::from_bytes(&field("pk")).unwrap();
        let sig = Signature::from_bytes(&field("sig")).unwrap();
        let ctx = Context::ALL
            .into_iter()
            .find(|c| c.as_bytes() == entry["ctx"].as_str().unwrap().as_bytes())
            .unwrap();
        assert_eq!(crypto::verify(&pk, &sig, ctx, &field("bytes"), 1), Ok(()));
    }
}

#[test]
fn golden_vectors_cover_every_v1_context() {
    let computed = computed();
    for ctx in Context::ALL
        .into_iter()
        .filter(|c| c.status() == ContextStatus::V1)
    {
        assert!(computed.iter().any(|v| v.ctx == ctx), "{ctx:?}");
    }
}

fn reencodes<T: SignedObject>(v: &Vector) {
    let json = SignedJson {
        bytes: v.bytes.clone(),
        sig: v.sig.as_bytes().to_vec(),
    };
    let signed = Signed::<T>::from_json(&json, &key(v.seed).public_key(), 1).unwrap();
    assert_eq!(signed.object().to_bytes().unwrap(), v.bytes, "{}", v.name);
    assert_eq!(signed.to_json(), json);
    assert_eq!(SignedJson::from(signed), json);
}

#[test]
fn decoding_then_reencoding_yields_the_original_bytes() {
    for v in &computed() {
        match v.ctx {
            Context::Descriptor => reencodes::<CommunityDescriptor>(v),
            Context::Delegation => reencodes::<HostDelegation>(v),
            Context::RootRotation => reencodes::<RootRotation>(v),
            Context::MemberKey => reencodes::<MemberKeyRegistration>(v),
            Context::HostSession => reencodes::<HostSessionProof>(v),
            Context::MemberReauth => reencodes::<MemberReauth>(v),
            Context::ExportManifest => reencodes::<ExportManifest>(v),
            Context::BotPackage => reencodes::<BotPackage>(v),
            Context::ExportApproval => reencodes::<ExportApproval>(v),
            other => panic!("unexpected {other:?}"),
        }
    }
}

#[test]
fn host_session_proof_bytes_are_hand_derived() {
    let proof = HostSessionProof {
        host_id: HostId::from_bytes([0xa1; 32]),
        client_nonce: zaun_community_protocol::ids::Nonce::from_bytes([0xb2; 32]),
        host_challenge: zaun_community_protocol::ids::Challenge::from_bytes([0xc3; 32]),
        community_id: Some(CommunityId::from_bytes([0xd4; 32])),
        delegation_epoch: Some(7),
        issued_at: NOW,
    };
    // Written from the §4.5 table and §3.1: format, three bytes[32], option tag 01 + bytes[32],
    // option tag 01 + u64 7, u64 issued_at = 1 795 478 400 000 = 0x000001a20ada2c00.
    let expected = [
        "01".to_owned(),
        "a1".repeat(32),
        "b2".repeat(32),
        "c3".repeat(32),
        "01".to_owned() + &"d4".repeat(32),
        "01".to_owned() + "0000000000000007",
        "000001a20ada2c00".to_owned(),
    ]
    .concat();
    let bytes = proof.to_bytes().unwrap();
    assert_eq!(hex(&bytes), expected);
    assert_eq!(bytes.len(), 1 + 32 * 3 + 33 + 9 + 8);
    assert_eq!(HostSessionProof::decode_unverified(&bytes).unwrap(), proof);
    // Both options none: tags 00 00.
    let none = HostSessionProof {
        community_id: None,
        delegation_epoch: None,
        ..proof
    };
    assert_eq!(
        hex(&none.to_bytes().unwrap()),
        [
            "01",
            &"a1".repeat(32),
            &"b2".repeat(32),
            &"c3".repeat(32),
            "00",
            "00",
            "000001a20ada2c00"
        ]
        .concat()
    );
}

#[test]
fn member_key_registration_layout_is_hand_derived() {
    let reg = registration([0xc3; 32]);
    let bytes = reg.to_bytes().unwrap();
    let pk = key(MEMBER).public_key();
    // format 01 ‖ purpose 02 ‖ community_id ‖ host_id ‖ challenge ‖ PublicKey (no prefix) ‖ u64.
    assert_eq!(&bytes[..2], &[0x01, 0x02]);
    assert_eq!(&bytes[2..34], genesis_community().as_bytes());
    assert_eq!(
        &bytes[34..66],
        crypto::host_id(&key(HOST).public_key()).as_bytes()
    );
    assert_eq!(&bytes[66..98], &[0xc3; 32]);
    assert_eq!(&bytes[98..98 + 1_985], pk.as_bytes());
    assert_eq!(&bytes[98 + 1_985..], &NOW.to_be_bytes());
}

#[test]
fn member_reauth_layout_is_hand_derived() {
    let bytes = reauth([0xc4; 32], 2).to_bytes().unwrap();
    let pk = key(MEMBER).public_key();
    // format 01 ‖ community_id ‖ host_id ‖ epoch u64 ‖ challenge ‖ PublicKey ‖ issued_at u64.
    assert_eq!(bytes[0], 0x01);
    assert_eq!(&bytes[1..33], genesis_community().as_bytes());
    assert_eq!(
        &bytes[33..65],
        crypto::host_id(&key(HOST).public_key()).as_bytes()
    );
    assert_eq!(&bytes[65..73], &2u64.to_be_bytes());
    assert_eq!(&bytes[73..105], &[0xc4; 32]);
    assert_eq!(&bytes[105..105 + 1_985], pk.as_bytes());
    assert_eq!(&bytes[105 + 1_985..], &NOW.to_be_bytes());
}

#[test]
fn export_manifest_layout_is_hand_derived() {
    let bytes = manifest(1).to_bytes().unwrap();
    // format 01 ‖ "zaun-export/v1" ‖ community_id ‖ host key ‖ schema u32 ‖ revision ‖ epoch ‖
    // exported_at ‖ list<name ‖ size ‖ sha3>.
    assert_eq!(bytes[0], 0x01);
    assert_eq!(&bytes[1..5], &14u32.to_be_bytes());
    assert_eq!(&bytes[5..19], b"zaun-export/v1");
    assert_eq!(&bytes[19..51], genesis_community().as_bytes());
    let at = 51 + 1_985;
    assert_eq!(&bytes[51..at], key(HOST).public_key().as_bytes());
    assert_eq!(&bytes[at..at + 4], &3u32.to_be_bytes());
    assert_eq!(&bytes[at + 4..at + 12], &2u64.to_be_bytes());
    assert_eq!(&bytes[at + 12..at + 20], &2u64.to_be_bytes());
    assert_eq!(&bytes[at + 20..at + 28], &NOW.to_be_bytes());
    let list = &bytes[at + 28..];
    assert_eq!(&list[..4], &1u32.to_be_bytes());
    assert_eq!(&list[4..8], &15u32.to_be_bytes());
    assert_eq!(&list[8..23], b"table/members/0");
    assert_eq!(&list[23..31], &1_000u64.to_be_bytes());
    assert_eq!(&list[31..], &[0u8; 32]);
}

#[test]
fn export_approval_and_rotation_layouts_are_hand_derived() {
    // ExportApproval: format 01 ‖ community_id ‖ manifest_hash ‖ issued_at u64.
    let bytes = approval().to_bytes().unwrap();
    assert_eq!(bytes[0], 0x01);
    assert_eq!(&bytes[1..33], genesis_community().as_bytes());
    let manifest_hash = crypto::content_hash(&manifest(2).to_bytes().unwrap());
    assert_eq!(&bytes[33..65], &manifest_hash);
    assert_eq!(&bytes[65..], &NOW.to_be_bytes());
    // RootRotation: format ‖ community_id ‖ seq ‖ old_root ‖ new_root ‖ next_root_hash ‖ u64.
    let bytes = rotation(1, ROOT0, ROOT1).to_bytes().unwrap();
    assert_eq!(&bytes[1..33], genesis_community().as_bytes());
    assert_eq!(&bytes[33..41], &1u64.to_be_bytes());
    assert_eq!(&bytes[41..2_026], key(ROOT0).public_key().as_bytes());
    assert_eq!(&bytes[2_026..4_011], key(ROOT1).public_key().as_bytes());
    assert_eq!(&bytes[4_011..4_043], &commit(ROOT2));
    assert_eq!(&bytes[4_043..], &(NOW - 1_000).to_be_bytes());
}
