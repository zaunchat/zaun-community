#![allow(clippy::unwrap_used, clippy::expect_used)]

use openmls::prelude::tls_codec::{Deserialize as _, Serialize as _};
use openmls::prelude::*;
use openmls_memory_storage::MemoryStorage;

use super::{CIPHERSUITE, MemberSigner, MlsProvider};
use crate::crypto::SecretKey;

type Provider = MlsProvider<MemoryStorage>;

struct Member {
    key: SecretKey,
    provider: Provider,
    name: &'static str,
}

impl Member {
    fn new(name: &'static str) -> Self {
        Self {
            key: SecretKey::generate().unwrap(),
            provider: MlsProvider::new(MemoryStorage::default()),
            name,
        }
    }

    fn credential(&self) -> CredentialWithKey {
        CredentialWithKey {
            credential: BasicCredential::new(self.name.as_bytes().to_vec()).into(),
            signature_key: self.key.public_key().as_bytes().to_vec().into(),
        }
    }

    fn key_package(&self) -> KeyPackage {
        KeyPackage::builder()
            .build(
                CIPHERSUITE,
                &self.provider,
                &MemberSigner::new(&self.key),
                self.credential(),
            )
            .unwrap()
            .key_package()
            .clone()
    }
}

fn create_config() -> MlsGroupCreateConfig {
    MlsGroupCreateConfig::builder()
        .ciphersuite(CIPHERSUITE)
        .wire_format_policy(MIXED_PLAINTEXT_WIRE_FORMAT_POLICY)
        .use_ratchet_tree_extension(false)
        .build()
}

fn join_config() -> MlsGroupJoinConfig {
    MlsGroupJoinConfig::builder()
        .wire_format_policy(MIXED_PLAINTEXT_WIRE_FORMAT_POLICY)
        .build()
}

fn wire(m: &MlsMessageOut) -> Vec<u8> {
    m.tls_serialize_detached().unwrap()
}

fn parse(bytes: &[u8]) -> MlsMessageIn {
    MlsMessageIn::tls_deserialize_exact(bytes).unwrap()
}

fn join(m: &Member, welcome: &[u8], tree: RatchetTreeIn) -> MlsGroup {
    let MlsMessageBodyIn::Welcome(welcome) = parse(welcome).extract() else {
        panic!("not a welcome");
    };
    StagedWelcome::new_from_welcome(&m.provider, &join_config(), welcome, Some(tree))
        .unwrap()
        .into_group(&m.provider)
        .unwrap()
}

fn open(m: &Member, group: &mut MlsGroup, bytes: &[u8]) -> Result<Vec<u8>, String> {
    let msg = parse(bytes)
        .try_into_protocol_message()
        .map_err(|e| format!("{e:?}"))?;
    let processed = group
        .process_message(&m.provider, msg)
        .map_err(|e| format!("{e:?}"))?;
    match processed.into_content() {
        ProcessedMessageContent::ApplicationMessage(a) => Ok(a.into_bytes()),
        ProcessedMessageContent::StagedCommitMessage(c) => {
            group.merge_staged_commit(&m.provider, *c).unwrap();
            Ok(Vec::new())
        }
        other => Err(format!("unexpected {other:?}")),
    }
}

#[test]
fn group_lifecycle_with_the_zaun_suite() {
    let alice = Member::new("alice");
    let bob = Member::new("bob");
    let carol = Member::new("carol");
    let a_sign = MemberSigner::new(&alice.key);

    let mut a = MlsGroup::new(
        &alice.provider,
        &a_sign,
        &create_config(),
        alice.credential(),
    )
    .unwrap();
    assert_eq!(a.ciphersuite(), CIPHERSUITE);

    // Alice adds Bob and Carol in one commit.
    let (commit, welcome, _info) = a
        .add_members(
            &alice.provider,
            &a_sign,
            &[bob.key_package(), carol.key_package()],
        )
        .unwrap();
    // Commits travel as PublicMessage so the host can check adds and removes.
    assert!(matches!(
        parse(&wire(&commit)).extract(),
        MlsMessageBodyIn::PublicMessage(_)
    ));
    a.merge_pending_commit(&alice.provider).unwrap();
    let welcome = wire(&welcome);
    let mut b = join(&bob, &welcome, a.export_ratchet_tree().into());
    let mut c = join(&carol, &welcome, a.export_ratchet_tree().into());
    assert_eq!(b.epoch(), a.epoch());

    // Alice speaks; Bob and Carol read it. The application message is ciphertext.
    let msg = wire(
        &a.create_message(&alice.provider, &a_sign, b"hello")
            .unwrap(),
    );
    assert!(!msg.windows(5).any(|w| w == b"hello"));
    assert_eq!(open(&bob, &mut b, &msg).unwrap(), b"hello");
    assert_eq!(open(&carol, &mut c, &msg).unwrap(), b"hello");

    // Bob removes Carol; Alice merges the commit; Carol cannot read the next message.
    let b_sign = MemberSigner::new(&bob.key);
    let carol_leaf = c.own_leaf_index();
    let (remove, _, _) = b
        .remove_members(&bob.provider, &b_sign, &[carol_leaf])
        .unwrap();
    b.merge_pending_commit(&bob.provider).unwrap();
    let remove = wire(&remove);
    open(&alice, &mut a, &remove).unwrap();
    let _ = open(&carol, &mut c, &remove);
    assert_eq!(a.epoch(), b.epoch());

    let secret = wire(&b.create_message(&bob.provider, &b_sign, b"after").unwrap());
    assert_eq!(open(&alice, &mut a, &secret).unwrap(), b"after");
    assert!(open(&carol, &mut c, &secret).is_err());
}

#[test]
fn a_leaf_signed_by_another_key_is_refused() {
    let alice = Member::new("alice");
    let bob = Member::new("bob");
    let a_sign = MemberSigner::new(&alice.key);
    let mut a = MlsGroup::new(
        &alice.provider,
        &a_sign,
        &create_config(),
        alice.credential(),
    )
    .unwrap();

    // A key package claiming Bob's member key but signed by another key (what a host
    // substituting keys would have to produce) does not build or verify.
    let forger = SecretKey::generate().unwrap();
    let forged = KeyPackage::builder().build(
        CIPHERSUITE,
        &bob.provider,
        &MemberSigner::new(&forger),
        bob.credential(),
    );
    if let Ok(bundle) = forged {
        let bytes = bundle.key_package().tls_serialize_detached().unwrap();
        let kp_in = KeyPackageIn::tls_deserialize_exact(bytes.as_slice()).unwrap();
        assert!(
            kp_in
                .validate(alice.provider.crypto(), ProtocolVersion::Mls10)
                .is_err()
        );
    }
    // A genuine one is accepted.
    a.add_members(&alice.provider, &a_sign, &[bob.key_package()])
        .unwrap();
}

/// Sizes at 10, 100 and 250 members (ADR-0023): run with `--ignored --nocapture`.
#[test]
#[ignore = "measurement"]
fn sizes() {
    for n in [10usize, 100, 250] {
        let owner = Member::new("owner");
        let sign = MemberSigner::new(&owner.key);
        let mut g =
            MlsGroup::new(&owner.provider, &sign, &create_config(), owner.credential()).unwrap();
        let others: Vec<Member> = (1..n).map(|_| Member::new("m")).collect();
        let kps: Vec<KeyPackage> = others.iter().map(Member::key_package).collect();
        let (commit, welcome, _) = g.add_members(&owner.provider, &sign, &kps).unwrap();
        g.merge_pending_commit(&owner.provider).unwrap();
        let tree = g.export_ratchet_tree().tls_serialize_detached().unwrap();
        let kp = kps[0].tls_serialize_detached().unwrap();
        let (upd, _, _) = g
            .self_update(&owner.provider, &sign, LeafNodeParameters::default())
            .unwrap()
            .into_contents();
        g.merge_pending_commit(&owner.provider).unwrap();
        let msg = g
            .create_message(&owner.provider, &sign, &[0u8; 100])
            .unwrap();
        println!(
            "n={n}: key package {} B, add-all commit {} B, welcome {} B, tree {} B, \
             self-update commit {} B, 100-B message {} B",
            kp.len(),
            wire(&commit).len(),
            wire(&welcome).len(),
            tree.len(),
            wire(&upd).len(),
            wire(&msg).len(),
        );
    }
}

/// Realistic growth: adds four at a time, each batch committed by a different member, then one
/// add, one removal and one self-update at the final size. Run with `--ignored --nocapture`.
#[test]
#[ignore = "measurement"]
fn sizes_batched() {
    for n in [25usize, 50, 64, 100] {
        let members: Vec<Member> = (0..n).map(|_| Member::new("m")).collect();
        let signers: Vec<MemberSigner<'_>> =
            members.iter().map(|m| MemberSigner::new(&m.key)).collect();
        let mut groups: Vec<Option<MlsGroup>> = (0..n).map(|_| None).collect();
        groups[0] = Some(
            MlsGroup::new(
                &members[0].provider,
                &signers[0],
                &create_config(),
                members[0].credential(),
            )
            .unwrap(),
        );
        let mut worst = 0usize;
        let mut joined = 1usize;
        let mut batch_no = 0usize;
        while joined < n - 1 {
            let end = (joined + 4).min(n - 1);
            let committer = batch_no % joined;
            batch_no += 1;
            let kps: Vec<KeyPackage> = members[joined..end]
                .iter()
                .map(Member::key_package)
                .collect();
            let g = groups[committer].as_mut().unwrap();
            let (commit, welcome, _) = g
                .add_members(&members[committer].provider, &signers[committer], &kps)
                .unwrap();
            g.merge_pending_commit(&members[committer].provider)
                .unwrap();
            let commit = wire(&commit);
            worst = worst.max(commit.len());
            let tree: RatchetTreeIn = g.export_ratchet_tree().into();
            let welcome = wire(&welcome);
            for i in 0..joined {
                if i != committer {
                    let g = groups[i].as_mut().unwrap();
                    open(&members[i], g, &commit).unwrap();
                }
            }
            for i in joined..end {
                groups[i] = Some(join(&members[i], &welcome, tree.clone()));
            }
            joined = end;
        }
        let last = &members[n - 1];
        let leaf = groups[2].as_ref().unwrap().own_leaf_index();
        let g = groups[1].as_mut().unwrap();
        let (add_one, _, _) = g
            .add_members(&members[1].provider, &signers[1], &[last.key_package()])
            .unwrap();
        g.merge_pending_commit(&members[1].provider).unwrap();
        let (remove, _, _) = g
            .remove_members(&members[1].provider, &signers[1], &[leaf])
            .unwrap();
        g.merge_pending_commit(&members[1].provider).unwrap();
        let (upd, _, _) = g
            .self_update(
                &members[1].provider,
                &signers[1],
                LeafNodeParameters::default(),
            )
            .unwrap()
            .into_contents();
        g.merge_pending_commit(&members[1].provider).unwrap();
        let tree = g.export_ratchet_tree().tls_serialize_detached().unwrap();
        println!(
            "n={n}: worst batch-of-4 add commit {worst} B, one-add commit {} B, remove commit {} B, \
             self-update {} B, tree {} B",
            wire(&add_one).len(),
            wire(&remove).len(),
            wire(&upd).len(),
            tree.len()
        );
    }
}

#[test]
fn sealed_body_and_files_round_trip() {
    use super::{SealedBody, open_file, seal_file};
    let body = SealedBody::text("hi");
    assert_eq!(SealedBody::decode(&body.encode()).unwrap(), body);
    assert!(SealedBody::decode(br#"{"v":2,"content":"x"}"#).is_err());
    let (key, sealed) = seal_file(b"file bytes").unwrap();
    assert!(!sealed.windows(4).any(|w| w == b"file"));
    assert_eq!(&*open_file(key.as_ref(), &sealed).unwrap(), b"file bytes");
    let mut bad = sealed.clone();
    *bad.last_mut().unwrap() ^= 1;
    assert!(open_file(key.as_ref(), &bad).is_err());
}

mod host {
    use super::*;
    use crate::crypto::mls::ds::{DsError, HostGroup, check_key_package, group_id, sealed_epoch};
    use crate::ids::{ChannelId, MemberId};

    struct M {
        id: MemberId,
        key: SecretKey,
        provider: Provider,
    }

    impl M {
        fn new(n: u8) -> Self {
            Self {
                id: MemberId::from_bytes([n; 16]),
                key: SecretKey::generate().unwrap(),
                provider: MlsProvider::new(MemoryStorage::default()),
            }
        }
        fn signer(&self) -> MemberSigner<'_> {
            MemberSigner::new(&self.key)
        }
        fn credential(&self) -> CredentialWithKey {
            CredentialWithKey {
                credential: BasicCredential::new(self.id.as_bytes().to_vec()).into(),
                signature_key: self.key.public_key().as_bytes().to_vec().into(),
            }
        }
        fn key_package(&self) -> Vec<u8> {
            KeyPackage::builder()
                .build(
                    CIPHERSUITE,
                    &self.provider,
                    &self.signer(),
                    self.credential(),
                )
                .unwrap()
                .key_package()
                .tls_serialize_detached()
                .unwrap()
        }
    }

    fn kp(bytes: &[u8]) -> KeyPackage {
        KeyPackageIn::tls_deserialize_exact(bytes)
            .unwrap()
            .validate(&super::super::ZaunCrypto, ProtocolVersion::Mls10)
            .unwrap()
    }

    fn info(g: &MlsGroup, m: &M) -> Vec<u8> {
        wire(
            &g.export_group_info(m.provider.crypto(), &m.signer(), false)
                .unwrap(),
        )
    }

    fn channel() -> ChannelId {
        ChannelId::from_bytes([9; 16])
    }

    fn new_group(owner: &M) -> MlsGroup {
        let config = MlsGroupCreateConfig::builder()
            .ciphersuite(CIPHERSUITE)
            .wire_format_policy(MIXED_PLAINTEXT_WIRE_FORMAT_POLICY)
            .use_ratchet_tree_extension(false)
            .build();
        MlsGroup::new_with_group_id(
            &owner.provider,
            &owner.signer(),
            &config,
            group_id(channel()),
            owner.credential(),
        )
        .unwrap()
    }

    #[test]
    fn the_host_tracks_and_checks_a_group() {
        let alice = M::new(1);
        let bob = M::new(2);
        let carol = M::new(3);
        let mut a = new_group(&alice);
        let tree = a.export_ratchet_tree().tls_serialize_detached().unwrap();
        let mut host = HostGroup::create(channel(), &info(&a, &alice), &tree).unwrap();
        assert_eq!(host.epoch(), 0);
        assert_eq!(host.members()[0].member, alice.id);
        // Stored and loaded again.
        host = HostGroup::load(channel(), &host.to_bytes().unwrap()).unwrap();

        // Key packages are checked against the roster's member and key.
        let bob_kp = bob.key_package();
        let bob_pk = bob.key.public_key();
        check_key_package(&bob_kp, bob.id, bob_pk.as_bytes()).unwrap();
        assert!(check_key_package(&bob_kp, carol.id, bob_pk.as_bytes()).is_err());
        assert!(check_key_package(&bob_kp, bob.id, carol.key.public_key().as_bytes()).is_err());

        // An add-only commit without an update path.
        let (commit, _welcome, _) = a
            .add_members_without_update(&alice.provider, &alice.signer(), &[kp(&bob_kp)])
            .unwrap();
        let commit = wire(&commit);
        let staged = host.stage(&commit).unwrap();
        assert_eq!(staged.committer, alice.id);
        assert_eq!(staged.adds, vec![(bob.id, bob_kp.clone())]);
        assert!(staged.removes.is_empty());
        assert!(!staged.has_path);
        a.merge_pending_commit(&alice.provider).unwrap();
        host.merge(staged, &info(&a, &alice)).unwrap();
        assert_eq!(host.epoch(), 1);
        let members: Vec<_> = host.members().into_iter().map(|m| m.member).collect();
        assert_eq!(members, vec![alice.id, bob.id]);
        // The commit cannot be applied twice.
        assert_eq!(host.stage(&commit).unwrap_err(), DsError::Stale);

        // A sealed message names the group and the epoch; the host reads no more.
        let sealed = wire(
            &a.create_message(&alice.provider, &alice.signer(), b"x")
                .unwrap(),
        );
        assert_eq!(sealed_epoch(channel(), &sealed).unwrap(), 1);
        assert!(sealed_epoch(ChannelId::from_bytes([8; 16]), &sealed).is_err());
        assert!(sealed_epoch(channel(), &commit).is_err());

        // A removal carries an update path.
        let bob_leaf = LeafNodeIndex::new(1);
        let (remove, _, _) = a
            .remove_members(&alice.provider, &alice.signer(), &[bob_leaf])
            .unwrap();
        let staged = host.stage(&wire(&remove)).unwrap();
        assert_eq!(staged.removes, vec![bob.id]);
        assert!(staged.has_path);
        a.merge_pending_commit(&alice.provider).unwrap();
        host.merge(staged, &info(&a, &alice)).unwrap();
        assert_eq!(host.members().len(), 1);
        assert!(host.tree().unwrap().len() > 1_000);
    }

    #[test]
    fn the_host_refuses_a_forged_or_foreign_group() {
        let alice = M::new(1);
        let a = new_group(&alice);
        let tree = a.export_ratchet_tree().tls_serialize_detached().unwrap();
        let other = ChannelId::from_bytes([1; 16]);
        assert!(HostGroup::create(other, &info(&a, &alice), &tree).is_err());
        let mut forged = info(&a, &alice);
        let n = forged.len();
        forged[n - 10] ^= 1;
        assert!(HostGroup::create(channel(), &forged, &tree).is_err());
    }
}
